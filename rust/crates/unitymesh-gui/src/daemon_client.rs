use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use serde_json::Value;
use unitymesh_core::client_helpers::{
    redact_sensitive_text, AppAutoFixResult, AppDiagResult, CaptureStatusResult,
    GeodataUpdateResult, LeakCheckResult,
};
use unitymesh_core::models::{StatusResponse, SubscriptionView, SubscriptionsResponse};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::{DEFAULT_API_BASE, DEFAULT_BASE_DIR, XRAY_METRICS_ADDR};

#[derive(Debug, Clone)]
pub struct DaemonClientConfig {
    pub api_base: String,
    pub base_dir: PathBuf,
    pub metrics_addr: String,
}

impl Default for DaemonClientConfig {
    fn default() -> Self {
        Self {
            api_base: DEFAULT_API_BASE.to_string(),
            base_dir: PathBuf::from(DEFAULT_BASE_DIR),
            metrics_addr: XRAY_METRICS_ADDR.to_string(),
        }
    }
}

/// Complete client view of daemon status + optional Xray traffic byte counters.
#[derive(Debug, Clone)]
pub struct GuiStatus {
    pub online: bool,
    pub status: StatusResponse,
    pub traffic_down_bytes: i64,
    pub traffic_up_bytes: i64,
}

impl Default for GuiStatus {
    fn default() -> Self {
        Self {
            online: false,
            status: StatusResponse {
                vpn_enabled: false,
                discord_tun_enabled: false,
                autostart_vpn: false,
                bypass_ru: true,
                full_vpn: false,
                xray_running: false,
                xray_mode: String::new(),
                singbox_running: false,
                socks_listening: false,
                tun_up: false,
                tun_metric: 0,
                default_route_iface: String::new(),
                nrpt_active: false,
                uptime_sec: 0,
                active_profile: String::new(),
                active_profile_label: String::new(),
                active_port: 0,
                preferred_profile: "auto".to_string(),
                latency_ms: -1,
                custom_direct_domains: Vec::new(),
                custom_proxy_domains: Vec::new(),
                apps: Vec::new(),
                server_host: String::new(),
                starting: false,
                subscriptions_count: 0,
                total_nodes: 0,
                last_error_code: String::new(),
                last_error_detail: String::new(),
            },
            traffic_down_bytes: -1,
            traffic_up_bytes: -1,
        }
    }
}

pub struct DaemonClient {
    cfg: DaemonClientConfig,
    token_cache: Mutex<String>,
}

impl DaemonClient {
    pub fn new(cfg: DaemonClientConfig) -> Self {
        Self {
            cfg,
            token_cache: Mutex::new(String::new()),
        }
    }

    pub fn config(&self) -> &DaemonClientConfig {
        &self.cfg
    }

    pub fn read_token(&self, force_reload: bool) -> String {
        if !force_reload {
            if let Ok(guard) = self.token_cache.lock() {
                if !guard.is_empty() {
                    return guard.clone();
                }
            }
        }
        let path = self.cfg.base_dir.join("auth.token");
        if let Ok(raw) = fs::read_to_string(&path) {
            let trimmed = raw.trim().to_string();
            if !trimmed.is_empty() {
                if let Ok(mut guard) = self.token_cache.lock() {
                    *guard = trimmed.clone();
                }
                return trimmed;
            }
        }
        self.token_cache
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn api_host_port(&self) -> (String, u16) {
        let stripped = self
            .cfg
            .api_base
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .split('/')
            .next()
            .unwrap_or("127.0.0.1:10810");
        match stripped.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(10810)),
            None => (stripped.to_string(), 10810),
        }
    }

    pub fn call_raw_json(
        &self,
        method: &str,
        path: &str,
        json_body: Option<&str>,
        timeout_ms: u64,
    ) -> Option<String> {
        let (host, port) = self.api_host_port();
        for attempt in 0..2 {
            let token = self.read_token(attempt > 0);
            if token.is_empty() {
                return None;
            }
            let res = loopback_http_request(
                &host,
                port,
                method,
                path,
                Some(&token),
                json_body,
                timeout_ms,
            );
            match res {
                Ok((200..=299, body)) => return Some(body),
                Ok((401 | 403, _)) if attempt == 0 => {
                    if let Ok(mut guard) = self.token_cache.lock() {
                        guard.clear();
                    }
                    continue;
                }
                _ => return None,
            }
        }
        None
    }

    pub fn fetch_status(&self, poll_traffic: bool) -> GuiStatus {
        let Some(raw) = self.call_raw_json("GET", "/status", None, 6000) else {
            return GuiStatus::default();
        };
        let Ok(st) = serde_json::from_str::<StatusResponse>(&raw) else {
            return GuiStatus::default();
        };
        let mut gs = GuiStatus {
            online: true,
            status: st,
            traffic_down_bytes: -1,
            traffic_up_bytes: -1,
        };
        if poll_traffic && gs.status.vpn_enabled {
            if let Some((dn, up)) = self.fetch_xray_traffic_bytes() {
                gs.traffic_down_bytes = dn;
                gs.traffic_up_bytes = up;
            }
        }
        gs
    }

    pub fn post_status_action(
        &self,
        path: &str,
        json_body: Option<&str>,
        timeout_ms: u64,
    ) -> GuiStatus {
        let Some(raw) = self.call_raw_json("POST", path, json_body, timeout_ms) else {
            return GuiStatus::default();
        };
        match serde_json::from_str::<StatusResponse>(&raw) {
            Ok(st) => GuiStatus {
                online: true,
                status: st,
                traffic_down_bytes: -1,
                traffic_up_bytes: -1,
            },
            Err(_) => GuiStatus::default(),
        }
    }

    pub fn fetch_subscriptions(&self) -> Option<Vec<SubscriptionView>> {
        let raw = self.call_raw_json("GET", "/subscriptions", None, 5000)?;
        let parsed = serde_json::from_str::<SubscriptionsResponse>(&raw).ok()?;
        Some(parsed.subscriptions)
    }

    pub fn diagnose_app(&self, app_id: &str) -> AppDiagResult {
        let body = serde_json::json!({ "id": app_id }).to_string();
        let Some(raw) = self.call_raw_json("POST", "/apps/diagnose", Some(&body), 20000) else {
            return AppDiagResult::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn autofix_app(&self, app_id: &str) -> AppAutoFixResult {
        let body = serde_json::json!({ "id": app_id }).to_string();
        let Some(raw) = self.call_raw_json("POST", "/apps/autofix", Some(&body), 60000) else {
            return AppAutoFixResult::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn check_leaks(&self) -> Option<LeakCheckResult> {
        let raw = self.call_raw_json("POST", "/diag/leaks", Some("{}"), 15000)?;
        serde_json::from_str(&raw).ok()
    }

    pub fn trigger_geodata_update(&self) -> Option<GeodataUpdateResult> {
        let raw = self.call_raw_json("POST", "/geodata/update", Some("{}"), 6000)?;
        serde_json::from_str(&raw).ok()
    }

    pub fn capture_start(&self) -> bool {
        self.call_raw_json("POST", "/domains/capture/start", Some("{}"), 4000)
            .is_some()
    }

    pub fn capture_poll(&self) -> Option<CaptureStatusResult> {
        let raw = self.call_raw_json("GET", "/domains/capture", None, 3000)?;
        serde_json::from_str(&raw).ok()
    }

    pub fn capture_stop(&self) {
        let _ = self.call_raw_json("POST", "/domains/capture/stop", Some("{}"), 2500);
    }

    pub fn fetch_xray_traffic_bytes(&self) -> Option<(i64, i64)> {
        let (host, port) = match self.cfg.metrics_addr.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().unwrap_or(10814)),
            None => ("127.0.0.1", 10814),
        };
        let (status, body) =
            loopback_http_request(host, port, "GET", "/debug/vars", None, None, 400).ok()?;
        if !(200..=299).contains(&status) {
            return None;
        }
        parse_xray_traffic_json(&body)
    }

    pub fn is_api_port_open(&self, timeout_ms: u64) -> bool {
        let (_, port) = self.api_host_port();
        is_local_port_open(port, timeout_ms)
    }

    /// Builds a sanitized diagnostic report matching `MainWindow.BuildDiagnosticReport` (zero secrets).
    pub fn build_diagnostic_report(&self, snapshot: &GuiStatus, app_version: &str) -> String {
        let mut lines = Vec::new();
        let exe_path = self.cfg.base_dir.join("UnityMeshVPN.exe");
        let exe_build = fs::metadata(&exe_path)
            .and_then(|m| m.modified())
            .ok()
            .map(|t| {
                let dt: chrono::DateTime<Utc> = t.into();
                format!("{} UTC", dt.format("%Y-%m-%d %H:%M:%S"))
            })
            .unwrap_or_else(|| "unknown".to_string());

        lines.push("=== UnityMesh VPN Diagnostic Report ===".to_string());
        lines.push(format!(
            "Generated: {} (UTC {})",
            Local::now().format("%Y-%m-%d %H:%M:%S"),
            Utc::now().format("%Y-%m-%d %H:%M:%S")
        ));
        lines.push(format!(
            "GUI Build: {} | Version: {} | Runtime: Native Rust Direct2D",
            exe_build,
            if app_version.is_empty() {
                "unknown".to_string()
            } else {
                format!("v{app_version}")
            }
        ));

        if snapshot.online {
            let st = &snapshot.status;
            lines.push(format!(
                "Daemon: ONLINE | VPN={} | XrayRunning={} ({}) | SingBox={}",
                st.vpn_enabled, st.xray_running, st.xray_mode, st.singbox_running
            ));
            lines.push(format!(
                "Profile: active={} ({}, :{}) | preferred={}",
                st.active_profile, st.active_profile_label, st.active_port, st.preferred_profile
            ));
            lines.push(format!(
                "Metrics: LatencyMs={} | UptimeSec={} | SocksListening={}",
                st.latency_ms, st.uptime_sec, st.socks_listening
            ));
            lines.push(format!(
                "Network: DefaultIface={} | TunUp={} (metric={}) | NrptActive={}",
                st.default_route_iface, st.tun_up, st.tun_metric, st.nrpt_active
            ));
            lines.push(format!(
                "Options: BypassRu={} | FullVpn={} | AutostartVpn={} | Subs={} ({} nodes) | CustomDirect={} | CustomProxy={}",
                st.bypass_ru,
                st.full_vpn,
                st.autostart_vpn,
                st.subscriptions_count,
                st.total_nodes,
                st.custom_direct_domains.len(),
                st.custom_proxy_domains.len()
            ));
            if !st.last_error_code.is_empty() {
                let detail = if st.last_error_detail.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", st.last_error_detail)
                };
                lines.push(format!("LastError: {}{detail}", st.last_error_code));
            }
            if !st.apps.is_empty() {
                lines.push(format!("Apps ({}):", st.apps.len()));
                for a in &st.apps {
                    let leaf = Path::new(&a.exe)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    lines.push(format!(
                        "  - {} [{}] mode={} port={} http={} enabled={} exe={}",
                        a.name, a.id, a.mode, a.port, a.http_port, a.enabled, leaf
                    ));
                }
            }
        } else {
            lines.push("Daemon: OFFLINE".to_string());
        }

        let logs_dir = self.cfg.base_dir.join("logs");
        for (name, max_lines) in [
            ("daemon.log", 35usize),
            ("xray.err.log", 15),
            ("sing-box.err.log", 15),
            ("service.log", 20),
            ("geodata-last-result.txt", 20),
        ] {
            lines.push(String::new());
            lines.push(format!("--- {name} (tail {max_lines}) ---"));
            lines.push(read_log_tail_safe(&logs_dir.join(name), max_lines));
        }

        let raw = lines.join("\r\n");
        let tok = self.read_token(false);
        redact_sensitive_text(&raw, if tok.is_empty() { None } else { Some(&tok) })
    }
}

pub fn parse_xray_traffic_json(json: &str) -> Option<(i64, i64)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let proxy = root.get("stats")?.get("outbound")?.get("proxy")?;
    let dn = proxy
        .get("downlink")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0);
    let up = proxy
        .get("uplink")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0);
    Some((dn, up))
}

pub fn is_local_port_open(port: u16, timeout_ms: u64) -> bool {
    if port == 0 {
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)).is_ok()
}

pub fn measure_tcp_ping_ms(host: &str, port: u16, timeout_ms: u64) -> Option<u128> {
    let clean = host.trim().trim_matches(|c| c == '[' || c == ']');
    if clean.is_empty() || port == 0 {
        return None;
    }
    let addr = if let Ok(ip) = clean.parse::<IpAddr>() {
        SocketAddr::new(ip, port)
    } else {
        (clean, port).to_socket_addrs().ok()?.next()?
    };
    let start = Instant::now();
    TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)).ok()?;
    Some(start.elapsed().as_millis())
}

pub fn read_log_tail_safe(path: &Path, max_lines: usize) -> String {
    let Ok(mut f) = File::open(path) else {
        return "(file not found)".to_string();
    };
    let Ok(meta) = f.metadata() else {
        return "(read error)".to_string();
    };
    if meta.len() == 0 {
        return "(empty)".to_string();
    }
    let skipped_partial = if meta.len() > 65_536 {
        let _ = f.seek(SeekFrom::End(-65_536));
        true
    } else {
        false
    };
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return "(read error)".to_string();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    if skipped_partial && !lines.is_empty() {
        lines.remove(0);
    }
    if lines.is_empty() {
        return "(empty)".to_string();
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\r\n")
}

/// Fast synchronous HTTP/1.1 client for loopback endpoints (`127.0.0.1:10810` & `:10814`).
pub fn loopback_http_request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
    timeout_ms: u64,
) -> Result<(u16, String), String> {
    let ip: IpAddr = host.parse().unwrap_or(IpAddr::from([127, 0, 0, 1]));
    let addr = SocketAddr::new(ip, port);
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms.min(3000)))
        .map_err(|e| format!("connect {addr}: {e}"))?;
    let dur = Duration::from_millis(timeout_ms);
    let _ = stream.set_read_timeout(Some(dur));
    let _ = stream.set_write_timeout(Some(dur));

    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n");
    if let Some(tok) = token {
        req.push_str(&format!("X-UnityMesh-Token: {tok}\r\n"));
    }
    if method == "POST" {
        if !body_bytes.is_empty() {
            req.push_str("Content-Type: application/json; charset=utf-8\r\n");
        }
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write hdr: {e}"))?;
    if !body_bytes.is_empty() {
        stream
            .write_all(body_bytes)
            .map_err(|e| format!("write body: {e}"))?;
    }

    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 4096];
    let mut total = 0usize;
    const MAX_RESP: usize = 8 * 1024 * 1024;
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total += n;
                if total > MAX_RESP {
                    return Err("Response exceeded 8 MiB".to_string());
                }
                raw.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                if raw.is_empty() {
                    return Err(format!("read: {e}"));
                }
                break;
            }
        }
    }

    let hdr_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("Malformed HTTP response")?;
    let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]);
    let status_code = hdr_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    let is_chunked = hdr_str.lines().any(|l| {
        l.to_ascii_lowercase().starts_with("transfer-encoding:")
            && l.to_ascii_lowercase().contains("chunked")
    });
    let body_slice = &raw[hdr_end + 4..];
    let body_str = if is_chunked {
        decode_chunked_body(body_slice)
    } else {
        String::from_utf8_lossy(body_slice).into_owned()
    };
    Ok((status_code, body_str))
}

fn decode_chunked_body(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut pos = 0usize;
    while pos < raw.len() {
        let Some(rel_nl) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_line = String::from_utf8_lossy(&raw[pos..pos + rel_nl]);
        let hex_part = len_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(hex_part, 16) else {
            break;
        };
        pos += rel_nl + 2;
        if chunk_len == 0 || pos + chunk_len > raw.len() {
            break;
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
        if raw.get(pos..pos + 2) == Some(b"\r\n") {
            pos += 2;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct WinHttpGuard(*mut core::ffi::c_void);
impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Native WinHTTP GET helper (TLS 1.2/1.3 via Windows Schannel, direct or HTTP proxy, zero extra crates).
pub fn winhttp_get(url: &str, http_proxy: Option<&str>, timeout_ms: i32) -> Option<String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        let r = url.strip_prefix("http://")?;
        (false, r)
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 })),
        None => (host_port, if secure { 443 } else { 80 }),
    };

    let ua_w = to_wide_nul("UnityMeshVPN/3.20");
    let proxy_w = http_proxy.map(|p| {
        let cleaned = p
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://");
        to_wide_nul(cleaned)
    });

    let session = unsafe {
        match &proxy_w {
            Some(pw) => WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_NAMED_PROXY,
                PCWSTR(pw.as_ptr()),
                PCWSTR::null(),
                0,
            ),
            None => WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
        }
    };
    if session.is_null() {
        return None;
    }
    let _g_sess = WinHttpGuard(session);
    unsafe {
        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
    }

    let host_w = to_wide_nul(host);
    let conn = unsafe { WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0) };
    if conn.is_null() {
        return None;
    }
    let _g_conn = WinHttpGuard(conn);

    let verb_w = to_wide_nul("GET");
    let path_w = to_wide_nul(path);
    let flags = if secure {
        WINHTTP_FLAG_SECURE
    } else {
        windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let req = unsafe {
        WinHttpOpenRequest(
            conn,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        )
    };
    if req.is_null() {
        return None;
    }
    let _g_req = WinHttpGuard(req);

    unsafe {
        if WinHttpSendRequest(req, None, None, 0, 0, 0).is_err() {
            return None;
        }
        if WinHttpReceiveResponse(req, std::ptr::null_mut()).is_err() {
            return None;
        }
        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut status_len,
            std::ptr::null_mut(),
        );
        if !(200..=299).contains(&status) {
            return None;
        }

        let mut out = Vec::with_capacity(2048);
        const MAX_BODY: usize = 512 * 1024;
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(req, &mut avail).is_err() || avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(16384);
            let mut chunk = vec![0u8; to_read];
            let mut read = 0u32;
            if WinHttpReadData(
                req,
                chunk.as_mut_ptr() as *mut core::ffi::c_void,
                to_read as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
            if out.len() >= MAX_BODY {
                break;
            }
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }
}

pub fn fetch_ip_string(http_proxy: Option<&str>, timeout_ms: i32) -> String {
    let urls = ["https://api.ipify.org", "https://icanhazip.com"];
    for (attempt, url) in urls.iter().enumerate() {
        if let Some(body) = winhttp_get(url, http_proxy, timeout_ms) {
            let ip = body.trim();
            if !ip.is_empty() && ip.len() <= 45 {
                return ip.to_string();
            }
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    "ошибка".to_string()
}

pub fn check_ip_and_ping(diag_host: &str, diag_port: u16, vpn_on: bool, full_vpn: bool) -> String {
    let ping_str = if !diag_host.is_empty() && diag_port > 0 {
        match measure_tcp_ping_ms(diag_host, diag_port, 5000) {
            Some(ms) => format!("{ms} мс"),
            None => "таймаут".to_string(),
        }
    } else {
        "--".to_string()
    };

    let mut direct_ip = fetch_ip_string(None, 8000);
    if full_vpn {
        if direct_ip == "ошибка" {
            let p_ip = fetch_ip_string(Some("http://127.0.0.1:10813"), 8000);
            if p_ip != "ошибка" && p_ip != "выкл" {
                direct_ip = format!("{p_ip} (прокси)");
            }
        }
        return format!("Весь трафик (Full VPN): {direct_ip}  \u{2022}  Пинг: {ping_str}");
    }
    let proxy_ip = if vpn_on {
        fetch_ip_string(Some("http://127.0.0.1:10813"), 10000)
    } else {
        "выкл".to_string()
    };
    format!("Игры: {direct_ip}  \u{2022}  VPN: {proxy_ip}  \u{2022}  Пинг: {ping_str}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xray_debug_vars_traffic_counters() {
        let sample = r#"{"stats":{"outbound":{"proxy":{"downlink":1234567,"uplink":89012}}}}"#;
        assert_eq!(parse_xray_traffic_json(sample), Some((1234567, 89012)));
        assert_eq!(parse_xray_traffic_json("{}"), None);
    }

    #[test]
    fn decodes_chunked_http_body() {
        let raw = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        assert_eq!(decode_chunked_body(raw), "Wikipedia");
    }

    #[test]
    fn diagnostic_report_redacts_all_secrets() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("logs")).unwrap();
        fs::write(tmp.path().join("auth.token"), "supersecretauth123").unwrap();
        fs::write(
            tmp.path().join("logs").join("daemon.log"),
            "Token supersecretauth123 vless://11111111-2222-3333-4444-555555555555@example.com:443#x ghp_abcdef1234567890 C:\\Users\\Bob\\AppData\n",
        )
        .unwrap();
        let client = DaemonClient::new(DaemonClientConfig {
            api_base: DEFAULT_API_BASE.to_string(),
            base_dir: tmp.path().to_path_buf(),
            metrics_addr: XRAY_METRICS_ADDR.to_string(),
        });
        let report = client.build_diagnostic_report(&GuiStatus::default(), "3.20.2");
        assert!(!report.contains("supersecretauth123"));
        assert!(!report.contains("vless://"));
        assert!(!report.contains("ghp_abcdef1234567890"));
        assert!(!report.contains("Bob"));
        assert!(report.contains("<REDACTED_TOKEN>"));
        assert!(report.contains("<REDACTED_PROXY_URI>"));
    }
}
