use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener as StdTcpListener};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::process::Command;
use tokio::sync::Semaphore;
use unitymesh_core::models::SubscriptionNode;
use unitymesh_core::scoring::{
    profile_tier, smart_profile_score, ProbeKind, ProfilePenaltyTracker,
};
use unitymesh_core::singbox::{build_hy2_config, build_hy2_outbound};
use unitymesh_core::uri::{decode_safe_base64_utf8, decode_subscription_payload};
use unitymesh_core::xray::build_sub_xray_outbound;
use uuid::Uuid;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::{DaemonConfig, HTTP_SHIELD_PORT};
use crate::logging::DaemonLogger;
use crate::net_watcher::{has_global_ipv6, system32_exe};
use crate::win_acl::{ensure_admin_only_probe_dir, write_admin_only_file};
use crate::win_job::{spawn_hidden_child, ProcessJob};

pub const PROBE_36K_PRIMARY_URL: &str =
    "https://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js";
pub const PROBE_36K_FALLBACK_URL: &str = "https://speed.cloudflare.com/__down?bytes=36864";
pub const PROBE_36K_MIN_BYTES: usize = 32_768;
const MAX_SUB_BODY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct RaceCandidateResult {
    pub node: SubscriptionNode,
    pub rtt_ms: i32,
    pub payload_ms: i32,
    pub tier: u8,
    pub score: i32,
}

#[derive(Debug, Clone, Default)]
pub struct RaceOutcome {
    pub winner: Option<RaceCandidateResult>,
    pub results: HashMap<String, RaceCandidateResult>,
}

pub fn find_free_loopback_ports(count: usize, min_port: u16, max_port: u16) -> Vec<u16> {
    if count == 0 || min_port > max_port {
        return Vec::new();
    }
    let start = min_port.max(1024);
    let mut found = Vec::with_capacity(count);
    for p in start..=max_port {
        if found.len() >= count {
            break;
        }
        if let Ok(listener) = StdTcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, p))) {
            drop(listener);
            found.push(p);
        }
    }
    found
}

pub async fn test_port_listening(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    tokio::time::timeout(
        Duration::from_millis(150),
        TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
    )
    .await
    .is_ok_and(|r| r.is_ok())
}

pub async fn test_socks_listening() -> bool {
    test_port_listening(20808).await && test_port_listening(20812).await
}

async fn probe_single_tcp_direct(
    host: &str,
    port: u16,
    timeout: Duration,
    dns_cache: &Arc<Mutex<HashMap<String, Option<IpAddr>>>>,
) -> i32 {
    let ip: Option<IpAddr> = if let Ok(parsed) = host.parse::<IpAddr>() {
        Some(parsed)
    } else {
        let cached = dns_cache.lock().ok().and_then(|m| m.get(host).copied());
        if let Some(entry) = cached {
            entry
        } else {
            let resolved = tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
                .await
                .ok()
                .and_then(|r| r.ok())
                .and_then(|iter| {
                    let addrs: Vec<SocketAddr> = iter.collect();
                    addrs
                        .iter()
                        .find(|a| a.is_ipv4())
                        .or_else(|| addrs.iter().find(|a| a.is_ipv6()))
                        .map(SocketAddr::ip)
                });
            if let Ok(mut m) = dns_cache.lock() {
                m.insert(host.to_string(), resolved);
            }
            resolved
        }
    };

    let Some(ip) = ip else {
        return -1;
    };

    let sw = Instant::now();
    match tokio::time::timeout(timeout, TcpStream::connect(SocketAddr::new(ip, port))).await {
        Ok(Ok(stream)) => {
            let _ = stream.set_nodelay(true);
            (sw.elapsed().as_millis() as i32).max(1)
        }
        _ => -1,
    }
}

async fn probe_single_tcp_socks5(host: &str, port: u16, timeout: Duration, socks_port: u16) -> i32 {
    let fut = async move {
        let mut tcp = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, socks_port)))
            .await
            .ok()?;
        let _ = tcp.set_nodelay(true);
        tcp.write_all(&[0x05, 0x01, 0x00]).await.ok()?;
        let mut greet = [0u8; 2];
        tcp.read_exact(&mut greet).await.ok()?;
        if greet != [0x05, 0x00] {
            return None;
        }

        let mut req = Vec::with_capacity(4 + host.len() + 3);
        req.extend_from_slice(&[0x05, 0x01, 0x00]);
        if let Ok(ip) = host.parse::<IpAddr>() {
            match ip {
                IpAddr::V4(v4) => {
                    req.push(0x01);
                    req.extend_from_slice(&v4.octets());
                }
                IpAddr::V6(v6) => {
                    req.push(0x04);
                    req.extend_from_slice(&v6.octets());
                }
            }
        } else {
            let hb = host.as_bytes();
            if hb.is_empty() || hb.len() > 255 {
                return None;
            }
            req.push(0x03);
            req.push(hb.len() as u8);
            req.extend_from_slice(hb);
        }
        req.extend_from_slice(&port.to_be_bytes());

        let sw = Instant::now();
        tcp.write_all(&req).await.ok()?;
        let mut rep = [0u8; 4];
        tcp.read_exact(&mut rep).await.ok()?;
        if rep[0] != 0x05 || rep[1] != 0x00 {
            return None;
        }
        let mut drain = [0u8; 260];
        match rep[3] {
            0x01 => {
                tcp.read_exact(&mut drain[..6]).await.ok()?;
            }
            0x04 => {
                tcp.read_exact(&mut drain[..18]).await.ok()?;
            }
            0x03 => {
                let mut l = [0u8; 1];
                tcp.read_exact(&mut l).await.ok()?;
                let dlen = l[0] as usize;
                tcp.read_exact(&mut drain[..dlen + 2]).await.ok()?;
            }
            _ => return None,
        }
        Some((sw.elapsed().as_millis() as i32).max(1))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .ok()
        .flatten()
        .unwrap_or(-1)
}

pub async fn probe_tcp_batch(
    targets: &[(String, u16)],
    timeout_ms: u64,
    socks_port: Option<u16>,
) -> Vec<i32> {
    if targets.is_empty() {
        return Vec::new();
    }
    let timeout = Duration::from_millis(timeout_ms.max(100));
    let dns_cache: Arc<Mutex<HashMap<String, Option<IpAddr>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let sem = Arc::new(Semaphore::new(32));
    let mut handles = Vec::with_capacity(targets.len());

    for (raw_host, port) in targets {
        let host = raw_host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let port = *port;
        let sem_c = Arc::clone(&sem);
        let cache_c = Arc::clone(&dns_cache);
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem_c.acquire().await else {
                return -1;
            };
            if host.is_empty() || port == 0 {
                return -1;
            }
            if let Some(sp) = socks_port {
                probe_single_tcp_socks5(&host, port, timeout, sp).await
            } else {
                probe_single_tcp_direct(&host, port, timeout, &cache_c).await
            }
        }));
    }

    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        out.push(h.await.unwrap_or(-1));
    }
    out
}

async fn wait_loopback_port_open(
    port: u16,
    max_wait_ms: u64,
    global_sw: Instant,
    deadline_ms: &AtomicU64,
    stop: &AtomicBool,
) -> bool {
    let wait_sw = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let elapsed = global_sw.elapsed().as_millis() as u64;
        let dl = deadline_ms.load(Ordering::Acquire);
        if elapsed >= dl || (wait_sw.elapsed().as_millis() as u64) >= max_wait_ms {
            return false;
        }
        let rem_global = dl - elapsed;
        let rem_local = max_wait_ms - (wait_sw.elapsed().as_millis() as u64);
        let slice = rem_global.min(rem_local).min(80);
        if slice > 0
            && tokio::time::timeout(
                Duration::from_millis(slice),
                TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
            )
            .await
            .is_ok_and(|r| r.is_ok())
        {
            return true;
        }
        if stop.load(Ordering::Acquire) {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    false
}

async fn measure_http_payload_36k(
    client: &reqwest::Client,
    url: &str,
    req_timeout: Duration,
    min_bytes: usize,
    stop: &AtomicBool,
) -> Option<i32> {
    if stop.load(Ordering::Acquire) {
        return None;
    }
    let sw = Instant::now();
    let fut = async {
        let mut resp = client.get(url).send().await.ok()?;
        let mut total = 0usize;
        while !stop.load(Ordering::Acquire) {
            let chunk = resp.chunk().await.ok()?;
            let Some(bytes) = chunk else {
                break;
            };
            total += bytes.len();
            if total >= min_bytes {
                return Some((sw.elapsed().as_millis() as i32).max(1));
            }
        }
        None
    };
    tokio::time::timeout(req_timeout, fut).await.ok().flatten()
}

async fn measure_http_204(
    client: &reqwest::Client,
    url: &str,
    req_timeout: Duration,
    stop: &AtomicBool,
) -> Option<i32> {
    if stop.load(Ordering::Acquire) {
        return None;
    }
    let sw = Instant::now();
    let fut = async {
        let resp = client.get(url).send().await.ok()?;
        let code = resp.status().as_u16();
        if (200..400).contains(&code) {
            Some((sw.elapsed().as_millis() as i32).max(1))
        } else {
            None
        }
    };
    tokio::time::timeout(req_timeout, fut).await.ok().flatten()
}

/// Parallel HTTP proxy race matching `UnityMeshFastProber.RaceHttpProxies`.
/// Returns `(clean_rtt_ms, payload_ms)` per slot (`(-1, -1)` if failed/timed out).
#[allow(clippy::too_many_arguments)]
pub async fn race_http_proxies(
    proxy_ports: &[u16],
    primary_36k: &str,
    fallback_36k: &str,
    rtt_204: &str,
    rtt_204_fallback: &str,
    min_bytes: usize,
    timeout_ms: u64,
    compare_window_ms: u64,
    external_cancel: Option<&AtomicBool>,
) -> Vec<(i32, i32)> {
    if proxy_ports.is_empty() || external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return vec![(-1, -1); proxy_ports.len()];
    }
    let timeout_ms = timeout_ms.max(500);
    let compare_window_ms = compare_window_ms.max(100);
    let count = proxy_ports.len();

    let results = Arc::new(Mutex::new(vec![(-1i32, -1i32); count]));
    let deadline_ms = Arc::new(AtomicU64::new(timeout_ms));
    let first_completed = Arc::new(AtomicBool::new(false));
    let stop_requested = Arc::new(AtomicBool::new(false));
    let global_sw = Instant::now();

    let mut handles = Vec::with_capacity(count);
    for (idx, &port) in proxy_ports.iter().enumerate() {
        let results_c = Arc::clone(&results);
        let dl_c = Arc::clone(&deadline_ms);
        let first_c = Arc::clone(&first_completed);
        let stop_c = Arc::clone(&stop_requested);
        let p36 = primary_36k.to_string();
        let f36 = fallback_36k.to_string();
        let r204 = rtt_204.to_string();
        let r204f = rtt_204_fallback.to_string();

        handles.push(tokio::spawn(async move {
            if port == 0 {
                return;
            }
            let el1 = global_sw.elapsed().as_millis() as u64;
            let dl1 = dl_c.load(Ordering::Acquire);
            if el1 >= dl1 {
                return;
            }
            let wait_cap = (dl1 - el1).min(2200);
            if !wait_loopback_port_open(port, wait_cap, global_sw, &dl_c, &stop_c).await {
                return;
            }

            let Ok(proxy) = reqwest::Proxy::all(format!("http://127.0.0.1:{port}")) else {
                return;
            };
            let Ok(client) = reqwest::Client::builder()
                .proxy(proxy)
                .redirect(reqwest::redirect::Policy::none())
                .pool_max_idle_per_host(0)
                .build()
            else {
                return;
            };

            let el2 = global_sw.elapsed().as_millis() as u64;
            let dl2 = dl_c.load(Ordering::Acquire);
            if dl2.saturating_sub(el2) <= 200 || stop_c.load(Ordering::Acquire) {
                return;
            }

            let mut payload_ms: Option<i32> = None;
            if !p36.is_empty() {
                let budget = Duration::from_millis((dl2 - el2).max(500));
                payload_ms =
                    measure_http_payload_36k(&client, &p36, budget, min_bytes, &stop_c).await;
            }
            if payload_ms.is_none() && !stop_c.load(Ordering::Acquire) && !f36.is_empty() {
                let rem2b = dl_c
                    .load(Ordering::Acquire)
                    .saturating_sub(global_sw.elapsed().as_millis() as u64);
                if rem2b >= 1200 {
                    payload_ms = measure_http_payload_36k(
                        &client,
                        &f36,
                        Duration::from_millis(rem2b),
                        min_bytes,
                        &stop_c,
                    )
                    .await;
                }
            }
            let Some(payload_ms) = payload_ms.filter(|&v| v > 0) else {
                return;
            };

            let mut clean_rtt: Option<i32> = None;
            let rem3 = dl_c
                .load(Ordering::Acquire)
                .saturating_sub(global_sw.elapsed().as_millis() as u64);
            if !stop_c.load(Ordering::Acquire) && rem3 >= 300 && !r204.is_empty() {
                clean_rtt =
                    measure_http_204(&client, &r204, Duration::from_millis(rem3), &stop_c).await;
            }
            if clean_rtt.is_none() && !stop_c.load(Ordering::Acquire) && !r204f.is_empty() {
                let rem3b = dl_c
                    .load(Ordering::Acquire)
                    .saturating_sub(global_sw.elapsed().as_millis() as u64);
                if rem3b >= 800 {
                    clean_rtt =
                        measure_http_204(&client, &r204f, Duration::from_millis(rem3b), &stop_c)
                            .await;
                }
            }
            let clean_rtt_ms = match clean_rtt.filter(|&v| v > 0) {
                Some(v) => v,
                None => {
                    if stop_c.load(Ordering::Acquire) {
                        return;
                    }
                    (payload_ms / 2).max(1)
                }
            };

            if let Ok(mut guard) = results_c.lock() {
                if stop_c.load(Ordering::Acquire) {
                    return;
                }
                if let Some(slot) = guard.get_mut(idx) {
                    *slot = (clean_rtt_ms, payload_ms);
                }
            }

            let el = global_sw.elapsed().as_millis() as u64;
            let narrowed = timeout_ms.min(el.saturating_add(compare_window_ms));
            if first_c
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                dl_c.store(narrowed, Ordering::Release);
            }
        }));
    }

    // Monitor deadline / completion / external cancellation
    loop {
        if external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            stop_requested.store(true, Ordering::Release);
            break;
        }
        if handles.iter().all(|h| h.is_finished()) {
            break;
        }
        let el = global_sw.elapsed().as_millis() as u64;
        if el >= deadline_ms.load(Ordering::Acquire) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let snapshot = {
        stop_requested.store(true, Ordering::Release);
        results
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| vec![(-1, -1); count])
    };
    for h in &handles {
        h.abort();
    }
    snapshot
}

/// Raw UDP DNS A-record batch resolver matching `UnityMeshFastProber.ResolveIpv4UdpBatch`.
pub async fn resolve_ipv4_udp_batch(
    hostnames: &[String],
    dns_server: &str,
    timeout_ms: u64,
) -> Vec<String> {
    let Ok(dns_ip) = dns_server.trim().parse::<Ipv4Addr>() else {
        return Vec::new();
    };
    let timeout = Duration::from_millis(timeout_ms.max(200));
    let hosts: Vec<String> = hostnames
        .iter()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .collect();
    if hosts.is_empty() {
        return Vec::new();
    }

    let mut handles = Vec::with_capacity(hosts.len());
    for (idx, host) in hosts.into_iter().enumerate() {
        handles.push(tokio::spawn(async move {
            resolve_single_ipv4_udp(&host, dns_ip, idx as u8, timeout).await
        }));
    }

    let mut uniq = HashSet::new();
    let mut out = Vec::new();
    for h in handles {
        if let Ok(ips) = h.await {
            for ip in ips {
                if uniq.insert(ip.clone()) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

async fn resolve_single_ipv4_udp(
    host: &str,
    dns_ip: Ipv4Addr,
    seed: u8,
    timeout: Duration,
) -> Vec<String> {
    let fut = async move {
        let tx_hi = 1u8.wrapping_add(seed.wrapping_mul(31) & 0x7E);
        let tx_lo = 1u8.wrapping_add(seed.wrapping_mul(73).wrapping_add(17) & 0xFE);
        let mut pkt = Vec::with_capacity(64);
        pkt.extend_from_slice(&[tx_hi, tx_lo, 0x01, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
        for label in host.split('.') {
            if label.is_empty() {
                continue;
            }
            let lb = label.as_bytes();
            if lb.len() > 63 {
                continue;
            }
            pkt.push(lb.len() as u8);
            pkt.extend_from_slice(lb);
        }
        pkt.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01]);

        let sock = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
            .await
            .ok()?;
        sock.send_to(&pkt, SocketAddr::from((dns_ip, 53)))
            .await
            .ok()?;
        let mut resp = [0u8; 1024];
        let (n, _) = sock.recv_from(&mut resp).await.ok()?;
        if n < 12 || resp[0] != tx_hi || resp[1] != tx_lo || (resp[3] & 0x0F) != 0 {
            return None;
        }
        let ancount = u16::from_be_bytes([resp[6], resp[7]]) as usize;
        let mut pos = 12usize;
        let mut guard = 0usize;
        let mut hit_ptr = false;
        while pos < n && resp[pos] != 0 && guard < 128 {
            guard += 1;
            if (resp[pos] & 0xC0) == 0xC0 {
                pos += 2;
                hit_ptr = true;
                break;
            }
            pos += resp[pos] as usize + 1;
        }
        if !hit_ptr && pos < n && resp[pos] == 0 {
            pos += 1;
        }
        pos += 4; // QTYPE + QCLASS

        let mut ips = Vec::new();
        for _ in 0..ancount {
            if pos + 12 > n {
                break;
            }
            let mut agu = 0usize;
            while pos < n && agu < 128 {
                agu += 1;
                if (resp[pos] & 0xC0) == 0xC0 {
                    pos += 2;
                    break;
                } else if resp[pos] == 0 {
                    pos += 1;
                    break;
                } else {
                    pos += resp[pos] as usize + 1;
                }
            }
            if pos + 10 > n {
                break;
            }
            let rtype = u16::from_be_bytes([resp[pos], resp[pos + 1]]);
            let rdlen = u16::from_be_bytes([resp[pos + 8], resp[pos + 9]]) as usize;
            pos += 10;
            if pos + rdlen > n {
                break;
            }
            if rtype == 1 && rdlen == 4 {
                ips.push(format!(
                    "{}.{}.{}.{}",
                    resp[pos],
                    resp[pos + 1],
                    resp[pos + 2],
                    resp[pos + 3]
                ));
            }
            pos += rdlen;
        }
        Some(ips)
    };

    tokio::time::timeout(timeout, fut)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub async fn test_vpn_server_reachable(targets: &[(String, u16)]) -> bool {
    if targets.is_empty() {
        return false;
    }
    let mut join_set = tokio::task::JoinSet::new();
    for (h, p) in targets {
        let host = h
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let port = *p;
        if host.is_empty() || port == 0 {
            continue;
        }
        join_set.spawn(async move {
            tokio::time::timeout(
                Duration::from_millis(1500),
                TcpStream::connect((host.as_str(), port)),
            )
            .await
            .is_ok_and(|r| r.is_ok())
        });
    }
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1600);
    while let Ok(Some(res)) = tokio::time::timeout_at(deadline, join_set.join_next()).await {
        if matches!(res, Ok(true)) {
            join_set.abort_all();
            return true;
        }
    }
    join_set.abort_all();
    false
}

/// Tests a single subscription node via an ephemeral `xray.exe` / `sing-box.exe` instance
/// (204 RTT + 36 KB payload verification). Returns `Some((rtt_ms, payload_ms))` on success.
pub async fn test_profile_live(
    cfg: &DaemonConfig,
    node: &SubscriptionNode,
    job: Option<&ProcessJob>,
    logger: &DaemonLogger,
    external_cancel: Option<&AtomicBool>,
) -> Option<(i32, i32)> {
    if external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return None;
    }
    let free_ports = find_free_loopback_ports(1, 10898, 10935);
    let probe_port = free_ports.first().copied().unwrap_or(10898);
    let p_dir = ensure_admin_only_probe_dir(&cfg.probe_dir(), &cfg.log_dir(), cfg.no_os_hooks);
    let probe_cfg = p_dir.join(format!(
        "probe_{}.json",
        &Uuid::new_v4().simple().to_string()[..6]
    ));

    let (exe_path, cfg_json) = if node.network == "hy2_udp" {
        let v = build_hy2_config(node, 0, probe_port).ok()?;
        let s = serde_json::to_string(&v).ok()?;
        (cfg.singbox_exe(), s)
    } else {
        let ob = build_sub_xray_outbound(node, "proxy").ok()?;
        let v = json!({
            "log": {"loglevel": "none"},
            "inbounds": [{"tag": "probe-http", "listen": "127.0.0.1", "port": probe_port, "protocol": "http"}],
            "outbounds": [ob, {"tag": "direct", "protocol": "freedom"}],
            "routing": {"domainStrategy": "AsIs", "rules": [{"type": "field", "inboundTag": ["probe-http"], "outboundTag": "proxy"}]}
        });
        let s = serde_json::to_string(&v).ok()?;
        (cfg.xray_exe(), s)
    };

    if write_admin_only_file(&probe_cfg, cfg_json.as_bytes(), cfg.no_os_hooks).is_err() {
        return None;
    }

    let args = vec![
        "run".to_string(),
        "-c".to_string(),
        DaemonConfig::path_str(&probe_cfg),
    ];
    let mut child = match spawn_hidden_child(&exe_path, &args, &cfg.bin_dir, None, None, false, job)
    {
        Ok(c) => c,
        Err(_) => {
            let _ = fs::remove_file(&probe_cfg);
            return None;
        }
    };

    let mut result: Option<(i32, i32)> = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) || !child.is_running() {
            break;
        }
        if test_port_listening(probe_port).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    let cancelled = external_cancel.is_some_and(|c| c.load(Ordering::Acquire));
    if !cancelled && child.is_running() && test_port_listening(probe_port).await {
        if let Ok(proxy) = reqwest::Proxy::all(format!("http://127.0.0.1:{probe_port}")) {
            if let Ok(client) = reqwest::Client::builder()
                .proxy(proxy)
                .redirect(reqwest::redirect::Policy::none())
                .pool_max_idle_per_host(0)
                .build()
            {
                let fallback_stop = AtomicBool::new(false);
                let stop_ref = external_cancel.unwrap_or(&fallback_stop);
                for url in [
                    "http://www.gstatic.com/generate_204",
                    "http://cp.cloudflare.com/generate_204",
                ] {
                    if stop_ref.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(rtt) =
                        measure_http_204(&client, url, Duration::from_millis(3500), stop_ref).await
                    {
                        let primary_payload = measure_http_payload_36k(
                            &client,
                            PROBE_36K_PRIMARY_URL,
                            Duration::from_millis(5500),
                            PROBE_36K_MIN_BYTES,
                            stop_ref,
                        )
                        .await;
                        // Lazy short-circuit: only fetch fallback 36KB URL if primary failed.
                        let payload_ms = if primary_payload.is_some() {
                            primary_payload
                        } else if !stop_ref.load(Ordering::Acquire) {
                            measure_http_payload_36k(
                                &client,
                                PROBE_36K_FALLBACK_URL,
                                Duration::from_millis(5500),
                                PROBE_36K_MIN_BYTES,
                                stop_ref,
                            )
                            .await
                        } else {
                            None
                        };

                        if let Some(p_ms) = payload_ms {
                            result = Some((rtt, p_ms));
                        } else if !stop_ref.load(Ordering::Acquire) {
                            logger.log(&format!(
                                "Profile {} passed 204 but failed 36KB payload check (possible TSPU cutoff)",
                                node.id
                            ));
                        }
                        break;
                    }
                }
            }
        }
    }

    child.kill_and_wait(Duration::from_millis(1500)).await;
    let _ = fs::remove_file(&probe_cfg);
    result
}

/// Multi-contender parallel race over unified `xray.exe` and/or `sing-box.exe` with automatic
/// binary-split recursion on premature exit (matching `Select-FastestProfileParallel`).
#[allow(clippy::too_many_arguments)]
pub fn select_fastest_profile_parallel<'a>(
    cfg: &'a DaemonConfig,
    candidates: &'a [SubscriptionNode],
    timeout_ms: u64,
    return_all: bool,
    split_depth: u8,
    tracker: &'a mut ProfilePenaltyTracker,
    job: Option<&'a ProcessJob>,
    logger: &'a DaemonLogger,
    external_cancel: Option<&'a AtomicBool>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = RaceOutcome> + Send + 'a>> {
    Box::pin(async move {
        if candidates.is_empty() || external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return RaceOutcome::default();
        }
        if candidates.len() == 1 && (!return_all || split_depth > 0) {
            let only = &candidates[0];
            if let Some((rtt, payload_ms)) =
                test_profile_live(cfg, only, job, logger, external_cancel).await
            {
                tracker.record_probe(&only.id, true, rtt, ProbeKind::Race, payload_ms);
                let mut node_c = only.clone();
                if node_c.is_sub {
                    node_c.rtt_ms = rtt;
                }
                let tier = profile_tier(Some(&node_c));
                let score = smart_profile_score(
                    &node_c,
                    rtt,
                    payload_ms,
                    tracker.quality(&node_c.id),
                    tracker.fail_streak(&node_c.id),
                );
                let entry = RaceCandidateResult {
                    node: node_c,
                    rtt_ms: rtt,
                    payload_ms,
                    tier,
                    score,
                };
                let mut map = HashMap::new();
                map.insert(entry.node.id.clone(), entry.clone());
                return RaceOutcome {
                    winner: Some(entry),
                    results: map,
                };
            }
            if !external_cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                tracker.record_probe(&only.id, false, -1, ProbeKind::Race, -1);
            }
            return RaceOutcome::default();
        }

        let free_ports = find_free_loopback_ports(candidates.len(), 10898, 10965);
        if free_ports.is_empty() {
            return RaceOutcome::default();
        }

        let mut xray_inbounds = Vec::new();
        let mut xray_outbounds = Vec::new();
        let mut xray_rules = Vec::new();
        let mut hy2_inbounds = Vec::new();
        let mut hy2_outbounds = Vec::new();
        let mut hy2_rules = Vec::new();
        let mut race_slots: Vec<(SubscriptionNode, u16)> = Vec::new();

        let mut port_idx = 0usize;
        let mut k = 0usize;
        for cand in candidates {
            if port_idx >= free_ports.len() {
                break;
            }
            let probe_port = free_ports[port_idx];
            if cand.network == "hy2_udp" {
                if let Ok(hy2_ob) = build_hy2_outbound(cand, &format!("hy2-{k}")) {
                    let in_tag = format!("http-in-{k}");
                    hy2_inbounds.push(json!({
                        "type": "http",
                        "tag": in_tag,
                        "listen": "127.0.0.1",
                        "listen_port": probe_port
                    }));
                    hy2_outbounds.push(hy2_ob);
                    hy2_rules.push(json!({"inbound": [in_tag], "outbound": format!("hy2-{k}")}));
                    race_slots.push((cand.clone(), probe_port));
                    port_idx += 1;
                    k += 1;
                }
            } else if let Ok(x_ob) = build_sub_xray_outbound(cand, &format!("proxy-{k}")) {
                let in_tag = format!("probe-in-{k}");
                xray_inbounds.push(json!({
                    "tag": in_tag,
                    "listen": "127.0.0.1",
                    "port": probe_port,
                    "protocol": "http"
                }));
                xray_outbounds.push(x_ob);
                xray_rules.push(json!({
                    "type": "field",
                    "inboundTag": [in_tag],
                    "outboundTag": format!("proxy-{k}")
                }));
                race_slots.push((cand.clone(), probe_port));
                port_idx += 1;
                k += 1;
            }
        }

        if race_slots.is_empty() {
            return RaceOutcome::default();
        }

        let p_dir = ensure_admin_only_probe_dir(&cfg.probe_dir(), &cfg.log_dir(), cfg.no_os_hooks);
        let uid = format!(
            "{split_depth}_{}",
            &Uuid::new_v4().simple().to_string()[..6]
        );
        let xray_cfg_path = p_dir.join(format!("probe_xray_multi_{uid}.json"));
        let xray_out_log = p_dir.join(format!("probe_xray_multi_{uid}.out.log"));
        let xray_err_log = p_dir.join(format!("probe_xray_multi_{uid}.err.log"));
        let hy2_cfg_path = p_dir.join(format!("probe_hy2_multi_{uid}.json"));
        let hy2_err_log = p_dir.join(format!("probe_hy2_multi_{uid}.err.log"));

        let mut xray_proc = None;
        let mut hy2_proc = None;

        if !xray_inbounds.is_empty() {
            xray_outbounds.push(json!({"tag": "direct", "protocol": "freedom"}));
            let x_obj = json!({
                "log": {"loglevel": "error"},
                "inbounds": xray_inbounds,
                "outbounds": xray_outbounds,
                "routing": {"domainStrategy": "AsIs", "rules": xray_rules}
            });
            if let Ok(x_json) = serde_json::to_string(&x_obj) {
                if write_admin_only_file(&xray_cfg_path, x_json.as_bytes(), cfg.no_os_hooks).is_ok()
                {
                    let args = vec![
                        "run".to_string(),
                        "-c".to_string(),
                        DaemonConfig::path_str(&xray_cfg_path),
                    ];
                    xray_proc = spawn_hidden_child(
                        &cfg.xray_exe(),
                        &args,
                        &cfg.bin_dir,
                        Some(&xray_out_log),
                        Some(&xray_err_log),
                        false,
                        job,
                    )
                    .ok();
                }
            }
        }

        if !hy2_inbounds.is_empty() {
            let first_tag = hy2_outbounds
                .first()
                .and_then(|v| v.get("tag"))
                .and_then(Value::as_str)
                .unwrap_or("hy2-0")
                .to_string();
            let sb_obj = json!({
                "log": {"level": "warn"},
                "inbounds": hy2_inbounds,
                "outbounds": hy2_outbounds,
                "route": {"rules": hy2_rules, "final": first_tag}
            });
            if let Ok(sb_json) = serde_json::to_string(&sb_obj) {
                if write_admin_only_file(&hy2_cfg_path, sb_json.as_bytes(), cfg.no_os_hooks).is_ok()
                {
                    let args = vec![
                        "run".to_string(),
                        "-c".to_string(),
                        DaemonConfig::path_str(&hy2_cfg_path),
                    ];
                    hy2_proc = spawn_hidden_child(
                        &cfg.singbox_exe(),
                        &args,
                        &cfg.bin_dir,
                        None,
                        Some(&hy2_err_log),
                        false,
                        job,
                    )
                    .ok();
                }
            }
        }

        let ports_arr: Vec<u16> = race_slots.iter().map(|(_, p)| *p).collect();
        let race_raw = if xray_proc.is_some() || hy2_proc.is_some() {
            race_http_proxies(
                &ports_arr,
                PROBE_36K_PRIMARY_URL,
                PROBE_36K_FALLBACK_URL,
                "http://www.gstatic.com/generate_204",
                "https://www.gstatic.com/generate_204",
                PROBE_36K_MIN_BYTES,
                timeout_ms,
                1100,
                external_cancel,
            )
            .await
        } else {
            Vec::new()
        };

        let mut completed: Vec<RaceCandidateResult> = Vec::new();
        let mut completed_by_id: HashMap<String, RaceCandidateResult> = HashMap::new();
        for (i, (cand, _)) in race_slots.iter().enumerate() {
            let (clean_rtt, payload_ms) = race_raw.get(i).copied().unwrap_or((-1, -1));
            if clean_rtt > 0 && payload_ms > 0 {
                tracker.record_probe(&cand.id, true, clean_rtt, ProbeKind::Race, payload_ms);
                let mut node_c = cand.clone();
                if node_c.is_sub {
                    node_c.rtt_ms = clean_rtt;
                }
                let tier = profile_tier(Some(&node_c));
                let score = smart_profile_score(
                    &node_c,
                    clean_rtt,
                    payload_ms,
                    tracker.quality(&node_c.id),
                    tracker.fail_streak(&node_c.id),
                );
                let entry = RaceCandidateResult {
                    node: node_c,
                    rtt_ms: clean_rtt,
                    payload_ms,
                    tier,
                    score,
                };
                completed_by_id.insert(entry.node.id.clone(), entry.clone());
                completed.push(entry);
            }
        }

        let mut xray_premature = false;
        let mut hy2_premature = false;

        if let Some(mut xp) = xray_proc {
            if let Some(code) = xp.try_exit_code() {
                xray_premature = true;
                let snippet = read_err_snippet(&xray_err_log);
                logger.log(&format!(
                    "WARNING: Parallel race xray.exe exited prematurely (depth={split_depth}, code={code}) stderr='{snippet}'"
                ));
            } else {
                xp.kill_and_wait(Duration::from_millis(800)).await;
            }
        }
        if let Some(mut hp) = hy2_proc {
            if let Some(code) = hp.try_exit_code() {
                hy2_premature = true;
                let snippet = read_err_snippet(&hy2_err_log);
                logger.log(&format!(
                    "WARNING: Parallel race sing-box.exe exited prematurely (depth={split_depth}, code={code}) stderr='{snippet}'"
                ));
            } else {
                hp.kill_and_wait(Duration::from_millis(800)).await;
            }
        }

        for tmp in [
            &xray_cfg_path,
            &xray_out_log,
            &xray_err_log,
            &hy2_cfg_path,
            &hy2_err_log,
        ] {
            let _ = fs::remove_file(tmp);
        }

        if !completed.is_empty() {
            completed.sort_by_key(|e| (e.score, e.rtt_ms));
            let winner = completed[0].clone();
            logger.log(&format!(
                "Parallel race compared {}/{} contenders; winner={} rtt={}ms payload={}ms score={}",
                completed.len(),
                race_slots.len(),
                winner.node.id,
                winner.rtt_ms,
                winner.payload_ms,
                winner.score
            ));
            return RaceOutcome {
                winner: Some(winner),
                results: completed_by_id,
            };
        }

        if candidates.len() > 1
            && split_depth < 4
            && (xray_premature || hy2_premature)
            && !external_cancel.is_some_and(|c| c.load(Ordering::Acquire))
        {
            let mid = candidates.len() / 2;
            if mid > 0 && mid < candidates.len() {
                logger.log(&format!(
                    "Parallel race binary-split fallback (depth={split_depth}, n={} -> {mid} + {})",
                    candidates.len(),
                    candidates.len() - mid
                ));
                let left = select_fastest_profile_parallel(
                    cfg,
                    &candidates[..mid],
                    timeout_ms,
                    return_all,
                    split_depth + 1,
                    tracker,
                    job,
                    logger,
                    external_cancel,
                )
                .await;
                let right = select_fastest_profile_parallel(
                    cfg,
                    &candidates[mid..],
                    timeout_ms,
                    return_all,
                    split_depth + 1,
                    tracker,
                    job,
                    logger,
                    external_cancel,
                )
                .await;

                let mut merged = HashMap::new();
                let mut wins = Vec::new();
                for (k, v) in left.results.into_iter().chain(right.results) {
                    wins.push(v.clone());
                    merged.insert(k, v);
                }
                if wins.is_empty() {
                    if let Some(w) = left.winner {
                        wins.push(w);
                    }
                    if let Some(w) = right.winner {
                        wins.push(w);
                    }
                }
                wins.sort_by_key(|e| (e.score, e.rtt_ms));
                return RaceOutcome {
                    winner: wins.into_iter().next(),
                    results: merged,
                };
            }
        }

        RaceOutcome::default()
    })
}

fn read_err_snippet(path: &Path) -> String {
    let Ok(raw) = fs::read_to_string(path) else {
        return String::new();
    };
    let clean: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '\r' | '\n' | '\t') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = clean.trim();
    if trimmed.chars().count() > 350 {
        let mut t: String = trimmed.chars().take(350).collect();
        t.push_str("...");
        t
    } else {
        trimmed.to_string()
    }
}

/// Fetches a remote subscription URL (direct, then falling back to HTTP proxy shield `:10813`).
pub async fn fetch_subscription_payload(url: &str) -> Option<(String, Vec<String>)> {
    let clean_url = url.trim();
    if !(clean_url.starts_with("http://") || clean_url.starts_with("https://")) {
        return None;
    }

    let mut attempts: Vec<Option<String>> = vec![None];
    if test_port_listening(HTTP_SHIELD_PORT).await {
        attempts.push(Some(format!("http://127.0.0.1:{HTTP_SHIELD_PORT}")));
    }

    let mut raw_body = String::new();
    let mut prof_title = String::new();

    for px in attempts {
        let mut builder = reqwest::Client::builder()
            .user_agent("v2rayN/6.45")
            .timeout(Duration::from_secs(15));
        builder = match px {
            Some(ref p) => match reqwest::Proxy::all(p) {
                Ok(pr) => builder.proxy(pr),
                Err(_) => continue,
            },
            None => builder.no_proxy(),
        };
        let Ok(client) = builder.build() else {
            continue;
        };
        let Ok(mut resp) = client.get(clean_url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        if resp
            .content_length()
            .is_some_and(|cl| cl as usize > MAX_SUB_BODY_BYTES)
        {
            continue;
        }
        if let Some(hdr) = resp
            .headers()
            .get("profile-title")
            .and_then(|v| v.to_str().ok())
        {
            let ht = hdr.trim();
            if let Some(b64) = ht
                .strip_prefix("base64:")
                .or_else(|| ht.strip_prefix("BASE64:"))
            {
                if let Some(dec) = decode_safe_base64_utf8(b64) {
                    let t = dec.trim();
                    if !t.is_empty() {
                        prof_title = t.to_string();
                    }
                }
            } else if !ht.is_empty() {
                prof_title = ht.to_string();
            }
        }
        let mut body_buf = Vec::new();
        let mut oversized = false;
        let mut stream_err = false;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if body_buf.len().saturating_add(chunk.len()) > MAX_SUB_BODY_BYTES {
                        oversized = true;
                        break;
                    }
                    body_buf.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => {
                    stream_err = true;
                    break;
                }
            }
        }
        if !oversized && !stream_err {
            let text = String::from_utf8_lossy(&body_buf).into_owned();
            if !text.trim().is_empty() {
                raw_body = text;
                break;
            }
        }
    }

    if raw_body.trim().is_empty() {
        return None;
    }
    let uris = decode_subscription_payload(&raw_body);
    Some((prof_title, uris))
}

#[derive(Debug, Clone)]
pub struct CapturedDomainItem {
    pub domain: String,
    pub route: String,
    pub count: u32,
    pub seq: u64,
}

/// Parses `xray-access.log` from `start_offset` matching `Get-CapturedDomainsJson`.
pub fn build_captured_domains_json(
    access_log_path: &Path,
    active: &mut bool,
    started_at: Option<Instant>,
    start_offset: u64,
) -> Value {
    if *active {
        if let Some(st) = started_at {
            if st.elapsed().as_secs_f64() >= 35.0 {
                *active = false;
            }
        } else {
            *active = false;
        }
    }
    let mut rem_sec = 0i32;
    if *active {
        if let Some(st) = started_at {
            let rem = (30.0 - st.elapsed().as_secs_f64()).ceil() as i32;
            rem_sec = rem.max(0);
            if rem_sec <= 0 {
                *active = false;
            }
        }
    }

    let ignore: HashSet<&str> = [
        "gstatic.com",
        "www.gstatic.com",
        "cp.cloudflare.com",
        "api.ipify.org",
        "speed.cloudflare.com",
        "ajax.googleapis.com",
    ]
    .into_iter()
    .collect();

    let mut stats: HashMap<String, CapturedDomainItem> = HashMap::new();
    let mut seq = 0u64;

    if started_at.is_some() && access_log_path.is_file() {
        if let Ok(mut f) = File::open(access_log_path) {
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let off = if start_offset <= len { start_offset } else { 0 };
            if f.seek(SeekFrom::Start(off)).is_ok() {
                let mut raw = String::new();
                let _ = f.read_to_string(&mut raw);
                for line in raw.lines() {
                    if let Some((dom, rt)) = parse_xray_access_line(line) {
                        if ignore.contains(dom.as_str()) {
                            continue;
                        }
                        seq += 1;
                        stats
                            .entry(dom.clone())
                            .and_modify(|e| {
                                e.route = rt.clone();
                                e.count += 1;
                                e.seq = seq;
                            })
                            .or_insert(CapturedDomainItem {
                                domain: dom,
                                route: rt,
                                count: 1,
                                seq,
                            });
                    }
                }
            }
        }
    }

    let mut sorted: Vec<CapturedDomainItem> = stats.into_values().collect();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.seq));
    sorted.truncate(40);

    let items: Vec<Value> = sorted
        .into_iter()
        .map(|it| json!({"domain": it.domain, "route": it.route, "count": it.count}))
        .collect();

    json!({
        "active": *active,
        "remaining_sec": rem_sec,
        "items": items
    })
}

fn parse_xray_access_line(line: &str) -> Option<(String, String)> {
    let acc_idx = line.find("accepted ")?;
    let after_acc = line[acc_idx + 9..].trim_start();
    let stripped = after_acc
        .strip_prefix("tcp:")
        .or_else(|| after_acc.strip_prefix("udp:"))
        .or_else(|| after_acc.strip_prefix("http://"))
        .or_else(|| after_acc.strip_prefix("https://"))
        .or_else(|| after_acc.strip_prefix("//"))
        .unwrap_or(after_acc);
    let host_end = stripped
        .find([':', '/', ' ', '\t'])
        .unwrap_or(stripped.len());
    let raw_host = stripped[..host_end]
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !raw_host.contains('.')
        || !raw_host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return None;
    }
    if raw_host.parse::<Ipv4Addr>().is_ok() {
        return None;
    }
    let dom = raw_host
        .strip_prefix("www.")
        .filter(|s| !s.is_empty())
        .unwrap_or(&raw_host)
        .to_string();

    // Find `[... -> proxy]` or `[... >> direct]`
    let bracket_start = line.rfind('[')?;
    let bracket_end = line[bracket_start..].find(']')? + bracket_start;
    let inside = &line[bracket_start + 1..bracket_end];
    let after_arrow = inside
        .rsplit_once("->")
        .or_else(|| inside.rsplit_once(">>"))?
        .1
        .trim()
        .to_ascii_lowercase();
    if after_arrow == "proxy" || after_arrow == "direct" {
        Some((dom, after_arrow))
    } else {
        None
    }
}

async fn fetch_diag_text_safe(url: &str, proxy_url: Option<&str>, timeout_ms: u64) -> String {
    let mut builder = reqwest::Client::builder()
        .user_agent("UnityMeshVPN/3.20")
        .timeout(Duration::from_millis(timeout_ms));
    builder = match proxy_url {
        Some(p) => match reqwest::Proxy::all(p) {
            Ok(pr) => builder.proxy(pr),
            Err(_) => return String::new(),
        },
        None => builder.no_proxy(),
    };
    let Ok(client) = builder.build() else {
        return String::new();
    };
    let Ok(resp) = client.get(url).send().await else {
        return String::new();
    };
    if !resp.status().is_success() {
        return String::new();
    }
    resp.text()
        .await
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub async fn invoke_leak_and_ip_check(
    cfg: &DaemonConfig,
    vpn_enabled: bool,
    full_vpn: bool,
    need_singbox: bool,
    singbox_running: bool,
    geodata_updating: bool,
) -> Value {
    let mut vpn_ip = String::new();
    let mut vpn_loc = String::new();
    let proxy_url = format!("http://127.0.0.1:{HTTP_SHIELD_PORT}");

    if vpn_enabled && test_port_listening(HTTP_SHIELD_PORT).await {
        for u in ["https://api.ipify.org", "https://icanhazip.com"] {
            let cand = fetch_diag_text_safe(u, Some(&proxy_url), 4000).await;
            if cand.parse::<Ipv4Addr>().is_ok() {
                vpn_ip = cand;
                break;
            }
        }
        let trace_vpn =
            fetch_diag_text_safe("https://1.1.1.1/cdn-cgi/trace", Some(&proxy_url), 4000).await;
        for line in trace_vpn.lines() {
            if let Some(loc) = line.strip_prefix("loc=") {
                let l = loc.trim();
                if l.len() == 2 && l.bytes().all(|b| b.is_ascii_uppercase()) {
                    vpn_loc = l.to_string();
                }
            } else if vpn_ip.is_empty() {
                if let Some(ip) = line.strip_prefix("ip=") {
                    let t = ip.trim();
                    if !t.is_empty() {
                        vpn_ip = t.to_string();
                    }
                }
            }
        }
    }

    let mut direct_ip = String::new();
    for du in ["https://api.ipify.org", "https://icanhazip.com"] {
        let cand = fetch_diag_text_safe(du, None, 4000).await;
        if let Ok(ip) = cand.parse::<Ipv4Addr>() {
            if !ip.is_loopback() && !ip.is_unspecified() {
                direct_ip = cand;
                break;
            }
        }
    }
    if direct_ip.is_empty() {
        let trace_direct = fetch_diag_text_safe("https://1.1.1.1/cdn-cgi/trace", None, 4000).await;
        for line in trace_direct.lines() {
            if let Some(ip) = line.strip_prefix("ip=") {
                let t = ip.trim();
                if let Ok(parsed) = t.parse::<Ipv4Addr>() {
                    if !parsed.is_loopback() && !parsed.is_unspecified() {
                        direct_ip = t.to_string();
                        break;
                    }
                }
            }
        }
    }

    let split_ok = if full_vpn {
        vpn_enabled && !vpn_ip.is_empty()
    } else {
        vpn_enabled && !vpn_ip.is_empty() && !direct_ip.is_empty() && vpn_ip != direct_ip
    };

    let xray_doh_ok = fs::read_to_string(cfg.xray_runtime_cfg())
        .map(|s| s.contains("1.1.1.1/dns-query"))
        .unwrap_or(false);

    let sb_doh_ok = if !need_singbox {
        true
    } else if singbox_running {
        fs::read_to_string(cfg.singbox_runtime_cfg())
            .map(|s| {
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    let final_remote = v
                        .pointer("/dns/final")
                        .and_then(Value::as_str)
                        .is_some_and(|f| f == "dns-remote");
                    let has_remote_srv = v
                        .pointer("/dns/servers")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| {
                            arr.iter().any(|sv| {
                                sv.get("tag").and_then(Value::as_str) == Some("dns-remote")
                            })
                        });
                    final_remote && has_remote_srv
                } else {
                    s.contains("dns-remote") && s.contains("\"final\":\"dns-remote\"")
                }
            })
            .unwrap_or(false)
    } else {
        false
    };
    let doh_ok = vpn_enabled && xray_doh_ok && sb_doh_ok;

    let mut ipv6_state = "ok".to_string();
    let mut ipv6_note = "IPv6 неактивен — утечки нет".to_string();
    if has_global_ipv6() {
        let out = tokio::time::timeout(
            Duration::from_secs(4),
            Command::new(system32_exe("curl.exe"))
                .args([
                    "-6",
                    "--noproxy",
                    "*",
                    "-sS",
                    "--connect-timeout",
                    "2",
                    "--max-time",
                    "3",
                    "https://api64.ipify.org",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .creation_flags(CREATE_NO_WINDOW.0)
                .output(),
        )
        .await;
        if let Ok(Ok(o)) = out {
            let v6 = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if o.status.success() && v6.contains(':') {
                ipv6_state = "warn".to_string();
                ipv6_note = format!("Прямой IPv6 активен ({v6})");
            } else {
                ipv6_note = "Прямой выход по IPv6 недоступен".to_string();
            }
        } else {
            ipv6_note = "Прямой выход по IPv6 недоступен".to_string();
        }
    }

    let fmt_date = |p: &Path| -> String {
        fs::metadata(p)
            .and_then(|m| m.modified())
            .map(|st| {
                let dt: DateTime<Local> = st.into();
                dt.format("%d.%m.%Y").to_string()
            })
            .unwrap_or_else(|_| "нет".to_string())
    };
    let gs_date = fmt_date(&cfg.geosite_dat());
    let gi_date = fmt_date(&cfg.geoip_dat());
    let geo_res = fs::read_to_string(cfg.geodata_last_result_path())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    json!({
        "vpn_enabled": vpn_enabled,
        "full_vpn": full_vpn,
        "vpn_ip": vpn_ip,
        "vpn_loc": vpn_loc,
        "direct_ip": direct_ip,
        "split_ok": split_ok,
        "doh_ok": doh_ok,
        "ipv6_state": ipv6_state,
        "ipv6_note": ipv6_note,
        "geosite_date": gs_date,
        "geoip_date": gi_date,
        "geodata_updating": geodata_updating,
        "geodata_result": geo_res
    })
}

/// Pure-Rust background geodata update worker (zero `powershell.exe` spawned).
pub async fn run_geodata_update_worker(cfg: DaemonConfig, logger: DaemonLogger) {
    let stage_dir = cfg.geodata_stage_dir();
    let ready_dir = cfg.geodata_ready_dir();
    let res_path = cfg.geodata_last_result_path();
    let last_path = cfg.geodata_last_check_path();
    let _ = fs::remove_dir_all(&stage_dir);
    if fs::create_dir_all(&stage_dir).is_err() {
        let _ = fs::write(&res_path, b"error");
        return;
    }

    let outcome: Result<(), String> = async {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{HTTP_SHIELD_PORT}"))
            .map_err(|e| format!("proxy: {e}"))?;
        let client = reqwest::Client::builder()
            .proxy(proxy)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("client: {e}"))?;

        let base_url = "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download";
        let mut changed_names = Vec::new();
        let mut expected_hashes: HashMap<&str, String> = HashMap::new();
        let mut checked_count = 0usize;

        for name in ["geosite.dat", "geoip.dat"] {
            let url = format!("{base_url}/{name}.sha256sum");
            let Ok(resp) = client
                .get(&url)
                .timeout(Duration::from_secs(20))
                .send()
                .await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(txt) = resp.text().await else {
                continue;
            };
            let first_tok = txt
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if first_tok.len() != 64 || !first_tok.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            checked_count += 1;
            let local_file = cfg.bin_dir.join(name);
            let local_hash = sha256_file_hex(&local_file).unwrap_or_default();
            if local_hash != first_tok {
                expected_hashes.insert(name, first_tok);
                changed_names.push(name);
            }
        }

        if checked_count == 0 {
            return Err("Failed to fetch geodata checksums".to_string());
        }
        if changed_names.is_empty() {
            if checked_count >= 2 {
                let _ = fs::write(&last_path, Utc::now().to_rfc3339().as_bytes());
            }
            let _ = fs::write(&res_path, b"up_to_date");
            return Ok(());
        }

        for &name in &changed_names {
            let url = format!("{base_url}/{name}");
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("download {name}: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("download {name} HTTP {}", resp.status()));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("read {name}: {e}"))?;
            if bytes.len() < 500_000 {
                return Err(format!("Downloaded {name} too small ({}B)", bytes.len()));
            }
            let dst = stage_dir.join(name);
            fs::write(&dst, &bytes).map_err(|e| format!("write {name}: {e}"))?;
            let got = sha256_bytes_hex(&bytes);
            if expected_hashes.get(name).map(String::as_str) != Some(got.as_str()) {
                return Err(format!("SHA256 mismatch for {name}"));
            }
        }

        for name in ["geosite.dat", "geoip.dat"] {
            let stage_file = stage_dir.join(name);
            if !stage_file.exists() {
                let cur_file = cfg.bin_dir.join(name);
                if cur_file.is_file() {
                    fs::copy(&cur_file, &stage_file)
                        .map_err(|e| format!("copy {name} to stage: {e}"))?;
                }
            }
        }

        let test_cfg = if cfg.xray_runtime_cfg().is_file() {
            cfg.xray_runtime_cfg()
        } else {
            cfg.xray_direct_cfg()
        };
        if test_cfg.is_file() {
            let out = tokio::time::timeout(
                Duration::from_secs(30),
                Command::new(cfg.xray_exe())
                    .args(["run", "-test", "-c", &DaemonConfig::path_str(&test_cfg)])
                    .env("XRAY_LOCATION_ASSET", &stage_dir)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .creation_flags(CREATE_NO_WINDOW.0)
                    .status(),
            )
            .await
            .map_err(|_| "xray -test timed out after 30s".to_string())?
            .map_err(|e| format!("xray -test spawn: {e}"))?;
            if !out.success() {
                return Err(format!("xray -test failed with status {out}"));
            }
        }

        let _ = fs::remove_dir_all(&ready_dir);
        fs::create_dir_all(&ready_dir).map_err(|e| format!("mkdir ready: {e}"))?;
        for &name in &changed_names {
            fs::rename(stage_dir.join(name), ready_dir.join(name))
                .map_err(|e| format!("move {name} to ready: {e}"))?;
        }
        let joined = changed_names.join(",");
        fs::write(ready_dir.join("ready.flag"), joined.as_bytes())
            .map_err(|e| format!("write ready.flag: {e}"))?;
        if checked_count >= 2 {
            let _ = fs::write(&last_path, Utc::now().to_rfc3339().as_bytes());
        }
        let _ = fs::write(&res_path, format!("updated:{joined}").as_bytes());
        Ok(())
    }
    .await;

    let _ = fs::remove_dir_all(&stage_dir);
    if let Err(e) = outcome {
        logger.log(&format!("WARNING: Geodata update failed: {e}"));
        let _ = fs::write(&res_path, b"error");
    }
}

fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn sha256_file_hex(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xray_access_log_lines() {
        let l1 = "2026/01/01 12:00:00 from 127.0.0.1:5000 accepted tcp:www.youtube.com:443 [in-browser-chrome -> proxy]";
        assert_eq!(
            parse_xray_access_line(l1),
            Some(("youtube.com".to_string(), "proxy".to_string()))
        );
        let l2 = "2026/01/01 12:00:01 from 127.0.0.1:5001 accepted https://ozon.ru/api [in-browser-chrome >> direct]";
        assert_eq!(
            parse_xray_access_line(l2),
            Some(("ozon.ru".to_string(), "direct".to_string()))
        );
        let l3 = "2026/01/01 12:00:01 accepted tcp:1.1.1.1:443 [in-browser-chrome -> proxy]";
        assert_eq!(parse_xray_access_line(l3), None);
    }

    #[tokio::test]
    async fn tcp_probe_measures_open_and_closed_loopback() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open_port = listener.local_addr().unwrap().port();
        let closed_port = find_free_loopback_ports(1, 29100, 29900)[0];
        let rtts = probe_tcp_batch(
            &[
                ("127.0.0.1".to_string(), open_port),
                ("127.0.0.1".to_string(), closed_port),
            ],
            500,
            None,
        )
        .await;
        assert_eq!(rtts.len(), 2);
        assert!(rtts[0] >= 1);
        assert_eq!(rtts[1], -1);
    }

    #[tokio::test]
    async fn test_vpn_server_reachable_does_not_panic_when_one_target_fails_fast() {
        // Regression test for fatal `JoinHandle polled after completion` panic:
        // target 1 refuses immediately while target 2 connects (or stalls).
        let open_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open_port = open_listener.local_addr().unwrap().port();
        let closed_ports = find_free_loopback_ports(2, 29150, 29950);
        let closed_a = closed_ports[0];
        let closed_b = closed_ports[1];

        // Case A: closed + open -> returns true without panicking
        let ok = test_vpn_server_reachable(&[
            ("127.0.0.1".to_string(), closed_a),
            ("127.0.0.1".to_string(), open_port),
        ])
        .await;
        assert!(ok);

        // Case B: fast-refusing + non-routable (TEST-NET-1 blackhole) -> returns false cleanly on timeout without panicking
        let fail = test_vpn_server_reachable(&[
            ("127.0.0.1".to_string(), closed_a),
            ("127.0.0.1".to_string(), closed_b),
            ("192.0.2.1".to_string(), 443),
        ])
        .await;
        assert!(!fail);
    }

    #[tokio::test]
    async fn race_http_proxies_aborts_immediately_on_external_cancel() {
        let cancel = AtomicBool::new(false);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // Accept and stall forever so race would normally take 5000ms
        let stall_task = tokio::spawn(async move {
            if let Ok((_s, _)) = listener.accept().await {
                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });
        let sw = Instant::now();
        let cancel_arc = Arc::new(AtomicBool::new(false));
        let c_trig = Arc::clone(&cancel_arc);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            c_trig.store(true, Ordering::Release);
        });
        let res = race_http_proxies(
            &[port],
            PROBE_36K_PRIMARY_URL,
            PROBE_36K_FALLBACK_URL,
            "http://www.gstatic.com/generate_204",
            "",
            PROBE_36K_MIN_BYTES,
            5000,
            1000,
            Some(cancel_arc.as_ref()),
        )
        .await;
        assert_eq!(res, vec![(-1, -1)]);
        assert!(
            sw.elapsed() < Duration::from_millis(1200),
            "race_http_proxies ignored external_cancel: elapsed={:?}",
            sw.elapsed()
        );
        cancel.store(true, Ordering::Release);
        let immediate =
            race_http_proxies(&[port], "", "", "", "", 1024, 5000, 500, Some(&cancel)).await;
        assert_eq!(immediate, vec![(-1, -1)]);
        stall_task.abort();
    }

    #[tokio::test]
    async fn fetch_subscription_payload_caps_oversized_response_and_decodes_base64_title() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut req = [0u8; 1024];
                    let n = s.read(&mut req).await.unwrap_or(0);
                    let req_txt = String::from_utf8_lossy(&req[..n]);
                    if req_txt.contains("GET /big ") {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            MAX_SUB_BODY_BYTES + 1024
                        );
                        let _ = s.write_all(resp.as_bytes()).await;
                    } else if req_txt.contains("GET /truncated ") {
                        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\nvless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=tls#Cut";
                        let _ = s.write_all(resp.as_bytes()).await;
                    } else {
                        let body = "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=tls&sni=example.com#Node1\n";
                        // "TXlTdWI=" is base64 for "MySub"
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nprofile-title: base64:TXlTdWI=\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = s.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });

        let ok = fetch_subscription_payload(&format!("http://127.0.0.1:{port}/ok"))
            .await
            .expect("valid subscription response");
        assert_eq!(ok.0, "MySub");
        assert_eq!(ok.1.len(), 1);

        let big = fetch_subscription_payload(&format!("http://127.0.0.1:{port}/big")).await;
        assert!(
            big.is_none(),
            "oversized subscription response must be rejected"
        );

        let trunc = fetch_subscription_payload(&format!("http://127.0.0.1:{port}/truncated")).await;
        assert!(
            trunc.is_none(),
            "truncated mid-stream subscription response must be rejected"
        );

        srv.abort();
    }
}
