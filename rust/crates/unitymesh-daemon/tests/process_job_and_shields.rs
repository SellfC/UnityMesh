use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use unitymesh_daemon::shield::{AppProxyShield, AppShieldPortSpec, HttpProxyShield};
use unitymesh_daemon::win_job::{is_pid_alive, spawn_hidden_child, ProcessJob};

#[tokio::test]
async fn job_object_guarantees_zero_orphaned_children_on_drop() {
    let job = ProcessJob::new().expect("create Windows Job Object");
    // Spawn a harmless long-running system binary (`ping.exe -n 30 127.0.0.1`) inside the Job Object
    let sys32 = PathBuf::from(r"C:\Windows\System32\ping.exe");
    let args = vec!["-n".to_string(), "30".to_string(), "127.0.0.1".to_string()];
    let mut child = spawn_hidden_child(
        &sys32,
        &args,
        &PathBuf::from(r"C:\Windows\System32"),
        None,
        None,
        false,
        Some(&job),
    )
    .expect("spawn child in job");
    let pid = child.pid();
    assert!(pid > 4);
    assert!(child.is_running());
    assert!(is_pid_alive(pid));

    // Dropping the Job Object MUST kill the assigned child process automatically
    drop(job);

    let mut exited = false;
    for _ in 0..40 {
        if !is_pid_alive(pid) || !child.is_running() {
            exited = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        exited,
        "Child process PID={pid} survived ProcessJob drop (orphan leak!)"
    );
}

#[tokio::test]
async fn app_proxy_shield_direct_http_and_vpn_recovery_gate() {
    // Local HTTP origin server
    let origin = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let origin_port = origin.local_addr().unwrap().port();
    let origin_task = tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = origin.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let _ = s
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                    )
                    .await;
            });
        }
    });

    let shield_port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let shield = AppProxyShield::new();
    let cnt = shield
        .sync_ports(&[AppShieldPortSpec {
            listen_port: shield_port,
            backend_port: origin_port,
            is_socks: false,
            strict_vpn_only: false,
        }])
        .await;
    assert_eq!(cnt, 1);

    // 1. Direct HTTP proxy mode (VPN off): plain GET forwarding
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, shield_port))
        .await
        .unwrap();
    let req = format!(
        "GET http://127.0.0.1:{origin_port}/hello HTTP/1.1\r\nHost: 127.0.0.1:{origin_port}\r\nProxy-Connection: keep-alive\r\n\r\n"
    );
    c.write_all(req.as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    c.read_to_end(&mut resp).await.unwrap();
    let resp_str = String::from_utf8_lossy(&resp);
    assert!(resp_str.contains("200 OK") && resp_str.ends_with("OK"));

    // 2. Direct HTTP proxy rejects absolute https:// URI with 501
    let mut c2 = TcpStream::connect((Ipv4Addr::LOCALHOST, shield_port))
        .await
        .unwrap();
    c2.write_all(b"GET https://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n")
        .await
        .unwrap();
    let mut resp2 = Vec::new();
    c2.read_to_end(&mut resp2).await.unwrap();
    assert!(String::from_utf8_lossy(&resp2).contains("501 Not Implemented"));

    // 3. VPN active + BeginRecovery gate holds connection until SetBackendReady(true)
    shield.set_vpn_active(true);
    shield.begin_recovery();
    let shield_c = std::sync::Arc::clone(&shield);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        shield_c.set_backend_ready(true);
    });
    let mut c3 = TcpStream::connect((Ipv4Addr::LOCALHOST, shield_port))
        .await
        .unwrap();
    c3.write_all(b"GET /after-recovery HTTP/1.1\r\nHost: test\r\n\r\n")
        .await
        .unwrap();
    let mut resp3 = Vec::new();
    c3.read_to_end(&mut resp3).await.unwrap();
    assert!(String::from_utf8_lossy(&resp3).contains("200 OK"));

    shield.stop();
    origin_task.abort();
}

#[tokio::test]
async fn http_proxy_shield_closes_sessions_on_begin_recovery() {
    let backend = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let backend_port = backend.local_addr().unwrap().port();
    let backend_task = tokio::spawn(async move {
        if let Ok((mut s, _)) = backend.accept().await {
            let mut b = [0u8; 16];
            let _ = s.read(&mut b).await;
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });

    let shield = HttpProxyShield::new(0, backend_port);
    shield.start(0, backend_port).await.unwrap();
    let lp = shield.listen_port();
    shield.set_vpn_active(true);
    shield.set_backend_ready(true);

    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, lp)).await.unwrap();
    client.write_all(b"HOLD").await.unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(shield.active_session_count(), 1);

    shield.begin_recovery();
    let mut buf = [0u8; 8];
    let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut buf))
        .await
        .expect("session must close promptly on BeginRecovery")
        .unwrap_or(0);
    assert_eq!(n, 0);

    shield.stop();
    backend_task.abort();
}

#[tokio::test]
async fn real_xray_child_terminated_cleanly_by_job_object() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root");
    let bin_dir = repo_root.join("payload").join("bin");
    let xray_exe = bin_dir.join("xray.exe");
    assert!(xray_exe.is_file(), "missing payload/bin/xray.exe");

    let tmp = tempfile::tempdir().unwrap();
    let free_port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cfg_path = tmp.path().join("xray_test.json");
    let cfg_json = format!(
        r#"{{"log":{{"loglevel":"none"}},"inbounds":[{{"tag":"t","listen":"127.0.0.1","port":{free_port},"protocol":"http"}}],"outbounds":[{{"tag":"direct","protocol":"freedom"}}]}}"#
    );
    std::fs::write(&cfg_path, cfg_json.as_bytes()).unwrap();

    let job = ProcessJob::new().expect("create ProcessJob");
    let args = vec![
        "run".to_string(),
        "-c".to_string(),
        cfg_path.to_string_lossy().into_owned(),
    ];
    let mut child = spawn_hidden_child(&xray_exe, &args, &bin_dir, None, None, false, Some(&job))
        .expect("spawn real xray.exe");
    let pid = child.pid();

    let mut listening = false;
    for _ in 0..60 {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, free_port))
            .await
            .is_ok()
        {
            listening = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(listening, "xray.exe did not open ephemeral HTTP port");
    assert!(is_pid_alive(pid));

    // Dropping ProcessJob must terminate real xray.exe with zero orphans
    drop(job);

    let mut exited = false;
    for _ in 0..60 {
        if !is_pid_alive(pid) || !child.is_running() {
            exited = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(exited, "real xray.exe PID={pid} survived ProcessJob drop!");
}

#[tokio::test]
async fn real_singbox_child_terminated_cleanly_by_job_object() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root");
    let bin_dir = repo_root.join("payload").join("bin");
    let sb_exe = bin_dir.join("sing-box.exe");
    assert!(sb_exe.is_file(), "missing payload/bin/sing-box.exe");

    let tmp = tempfile::tempdir().unwrap();
    let free_port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cfg_path = tmp.path().join("sb_test.json");
    let cfg_json = format!(
        r#"{{"log":{{"level":"error"}},"inbounds":[{{"type":"socks","tag":"s-in","listen":"127.0.0.1","listen_port":{free_port}}}],"outbounds":[{{"type":"direct","tag":"direct"}}],"route":{{"final":"direct"}}}}"#
    );
    std::fs::write(&cfg_path, cfg_json.as_bytes()).unwrap();

    let job = ProcessJob::new().expect("create ProcessJob");
    let args = vec![
        "run".to_string(),
        "-c".to_string(),
        cfg_path.to_string_lossy().into_owned(),
    ];
    let mut child = spawn_hidden_child(&sb_exe, &args, &bin_dir, None, None, false, Some(&job))
        .expect("spawn real sing-box.exe");
    let pid = child.pid();

    let mut listening = false;
    for _ in 0..60 {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, free_port))
            .await
            .is_ok()
        {
            listening = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(listening, "sing-box.exe did not open ephemeral SOCKS port");
    assert!(is_pid_alive(pid));

    drop(job);

    let mut exited = false;
    for _ in 0..60 {
        if !is_pid_alive(pid) || !child.is_running() {
            exited = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        exited,
        "real sing-box.exe PID={pid} survived ProcessJob drop!"
    );
}

#[tokio::test]
async fn real_xray_routing_api_hot_update_adrules_succeeds() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root");
    let bin_dir = repo_root.join("payload").join("bin");
    let xray_exe = bin_dir.join("xray.exe");
    assert!(xray_exe.is_file(), "missing payload/bin/xray.exe");

    let tmp = tempfile::tempdir().unwrap();
    let api_port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cfg_path = tmp.path().join("xray_api_test.json");
    let cfg_json = format!(
        r#"{{"log":{{"loglevel":"error"}},"api":{{"tag":"api","services":["RoutingService"]}},"inbounds":[{{"tag":"api-in","listen":"127.0.0.1","port":{api_port},"protocol":"dokodemo-door","settings":{{"address":"127.0.0.1"}}}}],"outbounds":[{{"tag":"proxy","protocol":"freedom"}},{{"tag":"direct","protocol":"freedom"}}],"routing":{{"domainStrategy":"AsIs","rules":[{{"type":"field","inboundTag":["api-in"],"outboundTag":"api"}}]}}}}"#
    );
    std::fs::write(&cfg_path, cfg_json.as_bytes()).unwrap();

    let job = ProcessJob::new().expect("create ProcessJob");
    let args = vec![
        "run".to_string(),
        "-c".to_string(),
        cfg_path.to_string_lossy().into_owned(),
    ];
    let mut child = spawn_hidden_child(&xray_exe, &args, &bin_dir, None, None, false, Some(&job))
        .expect("spawn real xray.exe with RoutingService");
    let pid = child.pid();

    let mut listening = false;
    for _ in 0..60 {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, api_port))
            .await
            .is_ok()
        {
            listening = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        listening,
        "xray.exe did not open ephemeral Routing API port"
    );

    let st = unitymesh_core::models::DaemonState {
        custom_direct_domains: vec!["custom-direct.example".to_string()],
        custom_proxy_domains: vec!["custom-proxy.example".to_string()],
        ..Default::default()
    };
    let has_geosite = bin_dir.join("geosite.dat").is_file();
    let has_geoip = bin_dir.join("geoip.dat").is_file();

    let rules_val = unitymesh_core::xray::build_xray_rules_payload(&st, has_geosite, has_geoip);
    let rules_path = tmp.path().join("xray.rules.json");
    std::fs::write(
        &rules_path,
        serde_json::to_string(&rules_val).unwrap().as_bytes(),
    )
    .unwrap();

    let out = tokio::process::Command::new(&xray_exe)
        .args([
            "api",
            "adrules",
            "-s",
            &format!("127.0.0.1:{api_port}"),
            "-t",
            "3",
            &rules_path.to_string_lossy(),
        ])
        .current_dir(&bin_dir)
        .output()
        .await
        .expect("run xray api adrules");
    assert!(
        out.status.success(),
        "xray api adrules failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // Drop ProcessJob and confirm zero orphans
    drop(job);
    let mut exited = false;
    for _ in 0..60 {
        if !is_pid_alive(pid) || !child.is_running() {
            exited = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(exited, "xray.exe PID={pid} survived ProcessJob drop!");
}
