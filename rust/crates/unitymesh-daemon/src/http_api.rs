use std::collections::HashMap;
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Mutex, Semaphore};
use unitymesh_core::domains::{build_pac_script, is_valid_pac_port};

use crate::daemon::DaemonEngine;

const MAX_HEADER_BYTES: usize = 16_384;
const MAX_BODY_BYTES: usize = 65_536;
const IO_TIMEOUT_MS: u64 = 4_000;
const MAX_CONCURRENT_REQUESTS: usize = 64;

/// Constant-time token comparison to prevent timing side-channels on `X-UnityMesh-Token`.
pub fn constant_time_eq(provided: &[u8], expected: &[u8]) -> bool {
    if expected.is_empty() {
        return false;
    }
    let len_diff = provided.len() ^ expected.len();
    let max_len = provided.len().max(expected.len());
    let mut diff: u8 = 0;
    for i in 0..max_len {
        let a = provided.get(i).copied().unwrap_or(0);
        let b = expected.get(i).copied().unwrap_or(0);
        diff |= black_box(a ^ b);
    }
    black_box(diff) == 0 && len_diff == 0
}

#[allow(clippy::too_many_arguments)]
pub async fn serve_control_http(
    listener: TcpListener,
    engine: Arc<Mutex<DaemonEngine>>,
    status_snapshot: Arc<RwLock<String>>,
    pac_domains: Arc<RwLock<Vec<String>>>,
    auth_token: Arc<RwLock<String>>,
    vpn_starting: Arc<AtomicBool>,
    shutdown_requested: Arc<AtomicBool>,
    shutdown_tx: watch::Sender<bool>,
) {
    let concurrency = Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS));
    let mut shutdown_rx = shutdown_tx.subscribe();

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            res = listener.accept() => {
                match res {
                    Ok((stream, _peer)) => {
                        let eng = Arc::clone(&engine);
                        let snap = Arc::clone(&status_snapshot);
                        let pac = Arc::clone(&pac_domains);
                        let tok = Arc::clone(&auth_token);
                        let starting = Arc::clone(&vpn_starting);
                        let shut = Arc::clone(&shutdown_requested);
                        let shut_tx = shutdown_tx.clone();
                        let sem = Arc::clone(&concurrency);
                        tokio::spawn(async move {
                            handle_http_client(
                                stream, eng, snap, pac, tok, starting, shut, shut_tx, sem,
                            )
                            .await;
                        });
                    }
                    Err(_) => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(15)).await;
                    }
                }
            }
        }
    }
}

async fn send_raw_response(
    stream: &mut TcpStream,
    status_code: u16,
    status_text: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) {
    let header = format!(
        "HTTP/1.1 {status_code} {status_text}\r\n\
Content-Type: {content_type}\r\n\
{extra_headers}\
Content-Length: {}\r\n\
Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    if !body.is_empty() {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
    // On early-rejection error responses (e.g. 413/501/400) unread request bytes may still
    // sit in the kernel receive buffer; draining them prevents Windows from sending TCP RST
    // that could clobber the error response before the client reads it.
    if status_code >= 400 {
        let mut drain = [0u8; 4096];
        for _ in 0..8 {
            match tokio::time::timeout(Duration::from_millis(5), stream.read(&mut drain)).await {
                Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
                Ok(Ok(_)) => continue,
            }
        }
    }
}

async fn send_json(stream: &mut TcpStream, code: u16, text: &str, json_body: &str) {
    send_raw_response(
        stream,
        code,
        text,
        "application/json; charset=utf-8",
        "",
        json_body.as_bytes(),
    )
    .await;
}

async fn send_pac(stream: &mut TcpStream, pac_body: &str) {
    send_raw_response(
        stream,
        200,
        "OK",
        "application/x-ns-proxy-autoconfig; charset=utf-8",
        "Cache-Control: no-store\r\n",
        pac_body.as_bytes(),
    )
    .await;
}

fn find_crlf_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

#[allow(clippy::too_many_arguments)]
async fn handle_http_client(
    mut stream: TcpStream,
    engine: Arc<Mutex<DaemonEngine>>,
    status_snapshot: Arc<RwLock<String>>,
    pac_domains: Arc<RwLock<Vec<String>>>,
    auth_token: Arc<RwLock<String>>,
    vpn_starting: Arc<AtomicBool>,
    shutdown_requested: Arc<AtomicBool>,
    shutdown_tx: watch::Sender<bool>,
    concurrency: Arc<Semaphore>,
) {
    let _ = stream.set_nodelay(true);
    let io_start = Instant::now();
    let io_budget = Duration::from_millis(IO_TIMEOUT_MS);

    let mut raw_buf: Vec<u8> = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let mut header_end: Option<usize> = None;

    while raw_buf.len() < MAX_HEADER_BYTES {
        let Some(rem) = io_budget.checked_sub(io_start.elapsed()) else {
            break;
        };
        let to_read = (MAX_HEADER_BYTES - raw_buf.len()).min(chunk.len());
        match tokio::time::timeout(rem, stream.read(&mut chunk[..to_read])).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                raw_buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = find_crlf_crlf(&raw_buf) {
                    header_end = Some(pos);
                    break;
                }
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }

    if raw_buf.len() >= MAX_HEADER_BYTES && header_end.is_none() {
        send_json(
            &mut stream,
            413,
            "Payload Too Large",
            r#"{"error":"headers_too_large"}"#,
        )
        .await;
        return;
    }
    let Some(header_end) = header_end else {
        if !raw_buf.is_empty() {
            send_json(
                &mut stream,
                400,
                "Bad Request",
                r#"{"error":"malformed_http"}"#,
            )
            .await;
        }
        return;
    };

    let header_text = String::from_utf8_lossy(&raw_buf[..header_end]);
    let lines: Vec<&str> = header_text.split("\r\n").collect();
    if lines.is_empty() || lines[0].is_empty() {
        send_json(
            &mut stream,
            400,
            "Bad Request",
            r#"{"error":"empty_request"}"#,
        )
        .await;
        return;
    }
    let req_parts: Vec<&str> = lines[0].split(' ').collect();
    if req_parts.len() < 2 {
        send_json(
            &mut stream,
            400,
            "Bad Request",
            r#"{"error":"malformed_request_line"}"#,
        )
        .await;
        return;
    }
    let method = req_parts[0].to_ascii_uppercase();
    let raw_path = req_parts[1];
    let path = raw_path
        .split_once('?')
        .map(|(p, _)| p)
        .unwrap_or(raw_path)
        .to_string();

    let mut headers: HashMap<String, String> = HashMap::new();
    for &line in &lines[1..] {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                if let Some(prev) = headers.get(&key) {
                    if prev != &val {
                        send_json(
                            &mut stream,
                            400,
                            "Bad Request",
                            r#"{"error":"invalid_content_length"}"#,
                        )
                        .await;
                        return;
                    }
                }
                headers.insert(key, val);
            } else if key == "transfer-encoding" {
                headers
                    .entry(key)
                    .and_modify(|e| {
                        e.push(',');
                        e.push_str(&val);
                    })
                    .or_insert(val);
            } else {
                headers.insert(key, val);
            }
        }
    }

    if headers.contains_key("transfer-encoding") {
        send_json(
            &mut stream,
            501,
            "Not Implemented",
            r#"{"error":"chunked_unsupported"}"#,
        )
        .await;
        return;
    }

    let content_len: usize = match headers.get("content-length") {
        Some(cl_str) => {
            let trimmed = cl_str.trim();
            if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                send_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    r#"{"error":"invalid_content_length"}"#,
                )
                .await;
                return;
            }
            match trimmed.parse::<usize>() {
                Ok(v) if v > MAX_BODY_BYTES => {
                    send_json(
                        &mut stream,
                        413,
                        "Payload Too Large",
                        r#"{"error":"body_too_large"}"#,
                    )
                    .await;
                    return;
                }
                Ok(v) => v,
                Err(_) => {
                    send_json(
                        &mut stream,
                        413,
                        "Payload Too Large",
                        r#"{"error":"body_too_large"}"#,
                    )
                    .await;
                    return;
                }
            }
        }
        None => 0,
    };

    // Unauthenticated loopback-only PAC endpoint: GET /pac/{10808..10899}.pac
    if method == "GET" {
        if let Some(port_part) = path
            .strip_prefix("/pac/")
            .and_then(|s| s.strip_suffix(".pac"))
        {
            if port_part.len() == 5 && port_part.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(pac_port) = port_part.parse::<u16>() {
                    if is_valid_pac_port(pac_port) {
                        let bypass = pac_domains.read().map(|g| g.clone()).unwrap_or_default();
                        let script = build_pac_script(pac_port, &bypass);
                        send_pac(&mut stream, &script).await;
                        return;
                    }
                }
            }
        }
    }

    // Strict constant-time X-UnityMesh-Token check for all 36 Control API routes
    let req_tok = headers
        .get("x-unitymesh-token")
        .map(String::as_str)
        .unwrap_or("");
    let expected_tok = auth_token.read().map(|g| g.clone()).unwrap_or_default();
    if !constant_time_eq(req_tok.as_bytes(), expected_tok.as_bytes()) {
        send_json(&mut stream, 403, "Forbidden", r#"{"error":"forbidden"}"#).await;
        return;
    }

    // Read body if Content-Length > 0
    let body_start = header_end + 4;
    let mut body_bytes = Vec::with_capacity(content_len);
    if content_len > 0 {
        // Support HTTP/1.1 `Expect: 100-continue` after auth passes so standard clients don't stall.
        if headers
            .get("expect")
            .is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
            && raw_buf.len() <= body_start
        {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
            let _ = stream.flush().await;
        }
        if raw_buf.len() > body_start {
            let take = (raw_buf.len() - body_start).min(content_len);
            body_bytes.extend_from_slice(&raw_buf[body_start..body_start + take]);
        }
        while body_bytes.len() < content_len {
            let Some(rem) = io_budget.checked_sub(io_start.elapsed()) else {
                break;
            };
            let need = (content_len - body_bytes.len()).min(chunk.len());
            match tokio::time::timeout(rem, stream.read(&mut chunk[..need])).await {
                Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
                Ok(Ok(n)) => body_bytes.extend_from_slice(&chunk[..n]),
            }
        }
        if body_bytes.len() < content_len {
            send_json(
                &mut stream,
                400,
                "Bad Request",
                r#"{"error":"incomplete_body"}"#,
            )
            .await;
            return;
        }
    }
    let body_text = String::from_utf8_lossy(&body_bytes).into_owned();

    // Fast lock-free path for `GET /status`
    if method == "GET" && path == "/status" {
        let snap = status_snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        if !snap.is_empty() {
            send_json(&mut stream, 200, "OK", &snap).await;
            return;
        }
    }

    // Gate during `vpn_starting`: only `GET /status` and `POST /vpn/disable` are allowed
    if vpn_starting.load(Ordering::Acquire)
        && !(method == "GET" && path == "/status")
        && !(method == "POST" && path == "/vpn/disable")
    {
        send_json(
            &mut stream,
            503,
            "Service Unavailable",
            r#"{"error":"starting"}"#,
        )
        .await;
        return;
    }

    // Bound concurrent queued requests to 64
    let Ok(_permit) = concurrency.try_acquire() else {
        send_json(
            &mut stream,
            503,
            "Service Unavailable",
            r#"{"error":"busy"}"#,
        )
        .await;
        return;
    };

    // Signal shutdown immediately if `/vpn/disable` arrives during startup so `enable_vpn` yields fast.
    let is_disable_req = method == "POST" && path == "/vpn/disable";
    if is_disable_req {
        shutdown_requested.store(true, Ordering::Release);
    }

    let (code, text, resp_body) = if is_disable_req {
        let mut eng = engine.lock().await;
        eng.handle_route(&method, &path, &body_text).await
    } else {
        let mut shutdown_rx = shutdown_tx.subscribe();
        let req_res = tokio::select! {
            biased;
            _ = async {
                let _ = shutdown_rx.wait_for(|&s| s).await;
            } => None,
            res = async {
                let mut eng = engine.lock().await;
                eng.handle_route(&method, &path, &body_text).await
            } => Some(res),
        };
        match req_res {
            Some(res) => res,
            None => {
                send_json(
                    &mut stream,
                    503,
                    "Service Unavailable",
                    r#"{"error":"shutting_down"}"#,
                )
                .await;
                return;
            }
        }
    };
    send_json(&mut stream, code, text, &resp_body).await;
    if is_disable_req {
        let _ = stream.shutdown().await;
        shutdown_tx.send_replace(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_token_comparison() {
        assert!(constant_time_eq(b"secret-123", b"secret-123"));
        assert!(!constant_time_eq(b"secret-124", b"secret-123"));
        assert!(!constant_time_eq(b"secret-12", b"secret-123"));
        assert!(!constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"anything", b""));
    }
}
