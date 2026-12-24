use std::fs;
use std::net::Ipv4Addr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use unitymesh_core::models::{StatusResponse, SubscriptionsResponse};
use unitymesh_daemon::config::DaemonConfig;
use unitymesh_daemon::daemon::RunningDaemon;

async fn send_raw_http(port: u16, raw: &[u8]) -> (u16, String, String) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .expect("connect to control API");
    stream.write_all(raw).await.expect("write HTTP request");
    stream.flush().await.expect("flush HTTP request");
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(20), stream.read_to_end(&mut buf)).await;
    let resp = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
    let code = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    (code, head.to_string(), body.to_string())
}

async fn api_req(
    port: u16,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> (u16, String, String) {
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    if let Some(tok) = token {
        req.push_str(&format!("X-UnityMesh-Token: {tok}\r\n"));
    }
    if body.is_some() || method == "POST" {
        req.push_str("Content-Type: application/json; charset=utf-8\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("Connection: close\r\n\r\n");
    let mut raw = req.into_bytes();
    raw.extend_from_slice(body_bytes);
    send_raw_http(port, &raw).await
}

async fn start_mock_sub_server(payload: String) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("bind mock sub server");
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            let p = payload.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 2048];
                let _ = s.read(&mut req_buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nprofile-title: MockSub\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    p.len(),
                    p
                );
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    (port, handle)
}

async fn wait_daemon_ready(port: u16, token: &str) {
    for _ in 0..50 {
        let (code, _, body) = api_req(port, Some(token), "GET", "/status", None).await;
        if code == 200 {
            if let Ok(st) = serde_json::from_str::<StatusResponse>(&body) {
                if !st.starting {
                    return;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn all_36_control_api_routes_and_security_guards() {
    let tmp = tempdir().unwrap();
    let base = tmp.path().to_path_buf();
    let tok = "test-secret-token-a1b2c3d4e5f6";
    fs::write(base.join("auth.token"), tok).unwrap();

    // Pre-seed autostart_vpn = false so initial boot settles immediately in sandbox without external network
    fs::write(
        base.join("state.json"),
        r#"{"autostart_vpn":false,"discord_tun_enabled":true,"bypass_ru":true,"full_vpn":false}"#,
    )
    .unwrap();

    let cfg = DaemonConfig::new(base.clone(), None, 0, true, false);
    let daemon = RunningDaemon::start(cfg).await.expect("start daemon");
    let port = daemon.bind_port;
    wait_daemon_ready(port, tok).await;

    // --- Security & HTTP wire limit guards ---
    // 1. Missing token -> 403
    let (c, _, b) = api_req(port, None, "GET", "/status", None).await;
    assert_eq!(c, 403);
    assert!(b.contains("forbidden"));

    // 2. Wrong token -> 403
    let (c, _, _) = api_req(port, Some("wrong-token"), "GET", "/status", None).await;
    assert_eq!(c, 403);

    // 3. Transfer-Encoding: chunked -> 501
    let chunked = format!(
        "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
    );
    let (c, _, b) = send_raw_http(port, chunked.as_bytes()).await;
    assert_eq!(c, 501);
    assert!(b.contains("chunked_unsupported"));

    // 4. Content-Length > 64KB -> 413
    let big_body = format!(
        "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nContent-Length: 70000\r\n\r\n"
    );
    let (c, _, b) = send_raw_http(port, big_body.as_bytes()).await;
    assert_eq!(c, 413);
    assert!(b.contains("body_too_large"));

    // 5. Oversized headers (> 16KB) -> 413
    let mut big_hdr = format!("GET /status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Pad: ");
    big_hdr.push_str(&"A".repeat(17_000));
    big_hdr.push_str("\r\n\r\n");
    let (c, _, b) = send_raw_http(port, big_hdr.as_bytes()).await;
    assert_eq!(c, 413);
    assert!(b.contains("headers_too_large"));

    // 6. Negative and signed Content-Length -> 400
    let neg_cl = format!(
        "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nContent-Length: -5\r\n\r\n"
    );
    let (c, _, b) = send_raw_http(port, neg_cl.as_bytes()).await;
    assert_eq!(c, 400);
    assert!(b.contains("invalid_content_length"));

    let plus_cl = format!(
        "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nContent-Length: +2\r\n\r\n{{}}"
    );
    let (c, _, b) = send_raw_http(port, plus_cl.as_bytes()).await;
    assert_eq!(c, 400);
    assert!(b.contains("invalid_content_length"));

    // 6e. Expect: 100-continue handshake works without stalling
    {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let body = r#"{"direct":["expect-ok.example"],"proxy":[]}"#;
        let hdr = format!(
            "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nExpect: 100-continue\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        s.write_all(hdr.as_bytes()).await.unwrap();
        s.flush().await.unwrap();
        let mut interim = [0u8; 64];
        let n = tokio::time::timeout(Duration::from_secs(2), s.read(&mut interim))
            .await
            .expect("must receive 100 Continue promptly")
            .unwrap();
        assert!(
            String::from_utf8_lossy(&interim[..n]).starts_with("HTTP/1.1 100 Continue"),
            "unexpected interim response: {}",
            String::from_utf8_lossy(&interim[..n])
        );
        s.write_all(body.as_bytes()).await.unwrap();
        s.flush().await.unwrap();
        let mut rest = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut rest)).await;
        let resp_str = String::from_utf8_lossy(&rest);
        assert!(resp_str.contains("200 OK") && resp_str.contains("expect-ok.example"));
    }

    // 6b. Conflicting duplicate Content-Length headers -> 400 (request smuggling guard)
    let dup_cl = format!(
        "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nContent-Length: 2\r\nContent-Length: 10\r\n\r\n{{}}"
    );
    let (c, _, b) = send_raw_http(port, dup_cl.as_bytes()).await;
    assert_eq!(c, 400);
    assert!(b.contains("invalid_content_length"));

    // 6c. Multi-header Transfer-Encoding hiding chunked -> 501
    let multi_te = format!(
        "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: identity\r\n\r\n0\r\n\r\n"
    );
    let (c, _, b) = send_raw_http(port, multi_te.as_bytes()).await;
    assert_eq!(c, 501);
    assert!(b.contains("chunked_unsupported"));

    // 6d. Incomplete body before EOF -> 400
    {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let partial = format!(
            "POST /config/domains HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UnityMesh-Token: {tok}\r\nContent-Length: 50\r\n\r\n12345"
        );
        s.write_all(partial.as_bytes()).await.unwrap();
        s.shutdown().await.unwrap();
        let mut resp = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut resp)).await;
        let text = String::from_utf8_lossy(&resp);
        assert!(text.contains("400 Bad Request") && text.contains("incomplete_body"));
    }

    // 7. Out-of-range PAC port without token -> 403
    let (c, _, _) = api_req(port, None, "GET", "/pac/80.pac", None).await;
    assert_eq!(c, 403);

    // 8. Valid PAC port without token -> 200 OK
    let (c, h, b) = api_req(port, None, "GET", "/pac/10821.pac", None).await;
    assert_eq!(c, 200);
    assert!(h.contains("application/x-ns-proxy-autoconfig"));
    assert!(b.contains("SOCKS5 127.0.0.1:10821"));
    assert!(!b.contains("dnsResolve"));
    assert!(!b.contains("chatgpt.com"));
    assert!(!b.contains("gemini.google.com"));

    // --- Route 1: GET /status (28 top-level keys) ---
    let (c, _, b) = api_req(port, Some(tok), "GET", "/status", None).await;
    assert_eq!(c, 200);
    let v: Value = serde_json::from_str(&b).expect("valid status json");
    assert_eq!(v.as_object().unwrap().len(), 28);
    let st: StatusResponse = serde_json::from_str(&b).expect("StatusResponse schema");
    assert!(!st.vpn_enabled);
    assert!(!st.autostart_vpn);

    // --- Route 2: POST /profiles/probe ---
    let (c, _, b) = api_req(port, Some(tok), "POST", "/profiles/probe", Some("{}")).await;
    assert_eq!(c, 200);
    assert_eq!(b, r#"{"results":{}}"#);

    // --- Route 3: POST /vpn/on (no subs -> error code no_subscription_nodes) ---
    let (c, _, b) = api_req(port, Some(tok), "POST", "/vpn/on", None).await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert!(!st.vpn_enabled);
    assert_eq!(st.last_error_code, "no_subscription_nodes");

    // --- Route 4: POST /vpn/off ---
    let (c, _, b) = api_req(port, Some(tok), "POST", "/vpn/off", None).await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert!(!st.vpn_enabled);
    assert_eq!(st.last_error_code, "");

    // --- Route 6: POST /vpn/reconnect ---
    let (c, _, _) = api_req(port, Some(tok), "POST", "/vpn/reconnect", None).await;
    assert_eq!(c, 200);

    // --- Routes 9-14 & 21-22: Config toggles ---
    for (path, field, expected) in [
        ("/config/autostart_vpn/on", "autostart_vpn", true),
        ("/config/autostart_vpn/off", "autostart_vpn", false),
        ("/config/bypass_ru/off", "bypass_ru", false),
        ("/config/bypass_ru/on", "bypass_ru", true),
        ("/config/full_vpn/on", "full_vpn", true),
        ("/config/full_vpn/off", "full_vpn", false),
        ("/config/discord_tun/off", "discord_tun_enabled", false),
        ("/config/discord_tun/on", "discord_tun_enabled", true),
    ] {
        let (c, _, b) = api_req(port, Some(tok), "POST", path, None).await;
        assert_eq!(c, 200, "route {path}");
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(
            v[field].as_bool(),
            Some(expected),
            "field {field} on {path}"
        );
    }

    // --- Route 15: POST /config/domains + PAC sync ---
    let (c, _, _) = api_req(port, Some(tok), "POST", "/config/domains", Some("bad-json")).await;
    assert_eq!(c, 400);
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/config/domains",
        Some(r#"{"direct":["custom-direct.example","overlap.example"],"proxy":["overlap.example","youtube.com"]}"#),
    )
    .await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(
        st.custom_direct_domains,
        vec!["custom-direct.example", "overlap.example"]
    );
    assert_eq!(st.custom_proxy_domains, vec!["youtube.com"]);

    let (c, _, pac_body) = api_req(port, None, "GET", "/pac/10821.pac", None).await;
    assert_eq!(c, 200);
    assert!(pac_body.contains("custom-direct.example"));

    // --- Routes 16-18: Domain capture start / get / stop ---
    let acc_log = base.join("logs").join("xray-access.log");
    fs::write(&acc_log, b"").unwrap();
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/domains/capture/start",
        Some("{}"),
    )
    .await;
    assert_eq!(c, 200);
    assert!(b.contains("\"ok\":true"));

    fs::write(
        &acc_log,
        "2026/01/01 12:00:00 from 127.0.0.1:5000 accepted tcp:www.example.org:443 [in-browser-chrome -> proxy]\n\
         2026/01/01 12:00:01 from 127.0.0.1:5001 accepted tcp:gstatic.com:443 [in-browser-chrome -> proxy]\n",
    )
    .unwrap();
    let (c, _, b) = api_req(port, Some(tok), "GET", "/domains/capture", None).await;
    assert_eq!(c, 200);
    let cap: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(cap["active"], json!(true));
    assert_eq!(cap["items"].as_array().unwrap().len(), 1);
    assert_eq!(cap["items"][0]["domain"], json!("example.org"));

    let (c, _, b) = api_req(port, Some(tok), "POST", "/domains/capture/stop", Some("{}")).await;
    assert_eq!(c, 200);
    assert!(b.contains("\"ok\":true"));

    // --- Route 19: POST /diag/leaks ---
    let (c, _, b) = api_req(port, Some(tok), "POST", "/diag/leaks", Some("{}")).await;
    assert_eq!(c, 200);
    let diag: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(diag["vpn_enabled"], json!(false));
    assert!(diag.get("geosite_date").is_some());
    assert!(diag.get("geoip_date").is_some());
    assert!(diag.get("ipv6_state").is_some());

    // --- Route 20: POST /geodata/update ---
    let (c, _, b) = api_req(port, Some(tok), "POST", "/geodata/update", Some("{}")).await;
    assert_eq!(c, 200);
    let geo: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(geo["started"], json!(false));
    assert_eq!(geo["running"], json!(false));

    // --- Routes 23-29: Apps add / toggle / diagnose / autofix / remove + repair + rescan ---
    // Put fake installed apps in a separate temp dir outside `base_dir` (since `base_dir` itself is rejected by security guard)
    let apps_tmp = tempdir().unwrap();
    let fake_chrome_dir = apps_tmp.path().join(r"FakePF\Google\Chrome\Application");
    fs::create_dir_all(&fake_chrome_dir).unwrap();
    let fake_chrome_exe = fake_chrome_dir.join("chrome.exe");
    fs::write(&fake_chrome_exe, b"MZ_CHROME_api.openai.com").unwrap();

    // Reject SystemRoot / UNC / base_dir paths
    let (c, _, _) = api_req(
        port,
        Some(tok),
        "POST",
        "/apps/add",
        Some(r#"{"name":"Bad","exe":"\\\\evil\\share\\a.exe","mode":"proxy_env"}"#),
    )
    .await;
    assert_eq!(c, 400);
    let in_base_payload = json!({
        "name": "InsideBase",
        "exe": base.join("inside.exe").to_string_lossy(),
        "mode": "proxy_env"
    })
    .to_string();
    let (c, _, _) = api_req(port, Some(tok), "POST", "/apps/add", Some(&in_base_payload)).await;
    assert_eq!(c, 400);

    // Add Chrome -> canonical browser-chrome, mode=chromium_policy, no domains
    let add_payload = json!({
        "name": "Google Chrome",
        "exe": fake_chrome_exe.to_string_lossy(),
        "mode": "proxy_env",
        "domains": ""
    })
    .to_string();
    let (c, _, b) = api_req(port, Some(tok), "POST", "/apps/add", Some(&add_payload)).await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    let chrome = st
        .apps
        .iter()
        .find(|a| a.id == "browser-chrome")
        .expect("canonical browser-chrome entry");
    assert_eq!(chrome.mode, "chromium_policy");
    assert!(chrome.domains.is_empty());
    assert!((10820..=10890).contains(&chrome.port));

    // Toggle Chrome off -> on
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/apps/toggle",
        Some(r#"{"id":"browser-chrome","enabled":false}"#),
    )
    .await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert!(
        !st.apps
            .iter()
            .find(|a| a.id == "browser-chrome")
            .unwrap()
            .enabled
    );

    // Diagnose Chrome
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/apps/diagnose",
        Some(r#"{"id":"browser-chrome"}"#),
    )
    .await;
    assert_eq!(c, 200);
    let d: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(d["ok"], json!(true));
    assert_eq!(d["status"], json!("off"));

    // AutoFix Chrome
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/apps/autofix",
        Some(r#"{"id":"browser-chrome"}"#),
    )
    .await;
    assert_eq!(c, 200);
    let f: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(f["ok"], json!(true));
    assert_eq!(f["relaunch"], json!(true));

    // Cannot remove built-in app
    let (c, _, _) = api_req(
        port,
        Some(tok),
        "POST",
        "/apps/remove",
        Some(r#"{"id":"spotify"}"#),
    )
    .await;
    assert_eq!(c, 400);

    // Remove Chrome
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/apps/remove",
        Some(r#"{"id":"browser-chrome"}"#),
    )
    .await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert!(!st.apps.iter().any(|a| a.id == "browser-chrome"));

    // Repair & Browsers rescan
    let (c, _, _) = api_req(port, Some(tok), "POST", "/service/repair", None).await;
    assert_eq!(c, 200);
    let (c, _, _) = api_req(port, Some(tok), "POST", "/browsers/rescan", None).await;
    assert_eq!(c, 200);

    // --- Routes 30-36 + 7-8: Subscriptions & Profile Selection ---
    let (c, _, b) = api_req(port, Some(tok), "GET", "/subscriptions", None).await;
    assert_eq!(c, 200);
    let subs: SubscriptionsResponse = serde_json::from_str(&b).unwrap();
    assert!(subs.subscriptions.is_empty());

    let sub_uris = "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Fast1\n\
                    trojan://secretpass@93.184.216.35:443?security=tls&sni=example.org#NL%20Fast2\n";
    let (sub_port, sub_srv) = start_mock_sub_server(sub_uris.to_string()).await;
    let sub_url = format!("http://127.0.0.1:{sub_port}/sub");

    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/subscriptions/add",
        Some(&json!({"url": sub_url, "name": "TestSub"}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let subs: SubscriptionsResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(subs.subscriptions.len(), 1);
    let sub_id = subs.subscriptions[0].id.clone();
    assert_eq!(subs.subscriptions[0].nodes.len(), 2);
    let first_node_id = subs.subscriptions[0].nodes[0].id.clone();
    let second_node_key = subs.subscriptions[0].nodes[1].key.clone();

    // Route 7: POST /config/profile
    let (c, _, _) = api_req(
        port,
        Some(tok),
        "POST",
        "/config/profile",
        Some(r#"{"profile":"nonexistent"}"#),
    )
    .await;
    assert_eq!(c, 400);
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/config/profile",
        Some(&json!({"profile": first_node_id}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(st.preferred_profile, first_node_id);
    assert_eq!(st.active_profile, first_node_id);

    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/config/profile",
        Some(&json!({"profile": format!("sub_auto_{sub_id}")}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(st.preferred_profile, format!("sub_auto_{sub_id}"));

    // Route 8: POST /config/reselect
    let (c, _, _) = api_req(
        port,
        Some(tok),
        "POST",
        "/config/reselect",
        Some(r#"{"exclude_current":true}"#),
    )
    .await;
    assert_eq!(c, 200);

    // Route 32: POST /subscriptions/refresh
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/subscriptions/refresh",
        Some(&json!({"id": sub_id}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let subs: SubscriptionsResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(subs.subscriptions[0].nodes.len(), 2);

    // Route 34: POST /subscriptions/nodes/exclude
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/subscriptions/nodes/exclude",
        Some(&json!({"sub_id": sub_id, "keys": [second_node_key]}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let subs: SubscriptionsResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(subs.subscriptions[0].nodes.len(), 1);
    assert_eq!(subs.subscriptions[0].excluded_count, 1);

    // Route 35: POST /subscriptions/nodes/restore
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/subscriptions/nodes/restore",
        Some(&json!({"sub_id": sub_id}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let subs: SubscriptionsResponse = serde_json::from_str(&b).unwrap();
    assert_eq!(subs.subscriptions[0].nodes.len(), 2);
    assert_eq!(subs.subscriptions[0].excluded_count, 0);

    // Route 36: POST /subscriptions/probe
    let (c, _, _) = api_req(
        port,
        Some(tok),
        "POST",
        "/subscriptions/probe",
        Some(&json!({"sub_id": sub_id}).to_string()),
    )
    .await;
    assert_eq!(c, 200);

    // Route 33: POST /subscriptions/delete
    let (c, _, b) = api_req(
        port,
        Some(tok),
        "POST",
        "/subscriptions/delete",
        Some(&json!({"id": sub_id}).to_string()),
    )
    .await;
    assert_eq!(c, 200);
    let subs: SubscriptionsResponse = serde_json::from_str(&b).unwrap();
    assert!(subs.subscriptions.is_empty());

    sub_srv.abort();

    // --- Supervisor wake-event preservation under engine lock contention ---
    {
        let _eng_guard = daemon.engine.lock().await;
        daemon.net_watcher.signal_wake();
        // Hold lock past at least one 200ms supervisor tick; supervisor MUST NOT swallow wake event while try_lock fails
        tokio::time::sleep(Duration::from_millis(320)).await;
        assert!(
            daemon.net_watcher.has_pending_wake(),
            "supervisor swallowed wake event while engine lock was held!"
        );
    }
    // Once engine is unlocked, supervisor consumes the pending wake event on its next tick
    let mut consumed = false;
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if !daemon.net_watcher.has_pending_wake() {
            consumed = true;
            break;
        }
    }
    assert!(consumed, "supervisor did not process preserved wake event");

    // --- 503 starting gate verification ---
    daemon.vpn_starting.store(true, Ordering::Release);
    let (c, _, _) = api_req(port, Some(tok), "GET", "/status", None).await;
    assert_eq!(c, 200, "GET /status must remain 200 while starting");

    let (c, _, b) = api_req(port, Some(tok), "POST", "/config/bypass_ru/on", None).await;
    assert_eq!(c, 503, "mutating routes must return 503 while starting");
    assert_eq!(b, r#"{"error":"starting"}"#);

    let (c, _, b) = api_req(port, Some(tok), "GET", "/subscriptions", None).await;
    assert_eq!(c, 503);
    assert_eq!(b, r#"{"error":"starting"}"#);

    // Route 5: POST /vpn/disable MUST work even while `vpn_starting == true`!
    let (c, _, b) = api_req(port, Some(tok), "POST", "/vpn/disable", None).await;
    assert_eq!(c, 200);
    let st: StatusResponse = serde_json::from_str(&b).unwrap();
    assert!(!st.vpn_enabled);
    assert!(daemon.shutdown_requested.load(Ordering::Acquire));

    daemon.shutdown().await;

    // Verify auth token NEVER leaked into daemon.log
    let log_text = fs::read_to_string(base.join("logs").join("daemon.log")).unwrap_or_default();
    assert!(
        !log_text.contains(tok),
        "auth.token must never leak into daemon.log"
    );
}
