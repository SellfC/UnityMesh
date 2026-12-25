use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use tempfile::tempdir;
use unitymesh_core::atomic_io::write_file_atomic_utf8;
use unitymesh_core::models::{default_apps, AppEntry, DaemonState, TunPlan};
use unitymesh_core::singbox::{
    build_active_tun_plan, build_hy2_config, build_singbox_runtime_config, tun_plan_signature,
    SingBoxRuntimeParams,
};
use unitymesh_core::uri::parse_subscription_uri;
use unitymesh_core::xray::{
    build_sub_xray_outbound, build_xray_inbounds, build_xray_routing, build_xray_rules_payload,
    build_xray_runtime_config, is_valid_base64_bytes, XrayRuntimeParams,
};

fn repo_bin_dir() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // crates/unitymesh-core -> crates -> rust -> repo root -> payload/bin
    manifest_dir
        .join("..")
        .join("..")
        .join("..")
        .join("payload")
        .join("bin")
}

fn assert_xray_test_passes(cfg: &Value, label: &str) {
    let bin_dir = repo_bin_dir();
    let xray_exe = bin_dir.join("xray.exe");
    assert!(
        xray_exe.is_file(),
        "missing real xray.exe at {}",
        xray_exe.display()
    );
    let tmp = tempdir().unwrap();
    let cfg_path = tmp.path().join(format!("{label}.json"));
    let json_text = serde_json::to_string(cfg).unwrap();
    write_file_atomic_utf8(&cfg_path, &json_text, false).unwrap();

    let out = Command::new(&xray_exe)
        .args(["run", "-test", "-c"])
        .arg(&cfg_path)
        .current_dir(&bin_dir)
        .output()
        .expect("spawn xray.exe");
    assert!(
        out.status.success(),
        "xray.exe run -test failed for {label}:\nstdout={}\nstderr={}\ncfg={json_text}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn assert_singbox_check_passes(cfg: &Value, label: &str) {
    let bin_dir = repo_bin_dir();
    let sb_exe = bin_dir.join("sing-box.exe");
    assert!(
        sb_exe.is_file(),
        "missing real sing-box.exe at {}",
        sb_exe.display()
    );
    let tmp = tempdir().unwrap();
    let cfg_path = tmp.path().join(format!("{label}.json"));
    let json_text = serde_json::to_string(cfg).unwrap();
    write_file_atomic_utf8(&cfg_path, &json_text, false).unwrap();

    let out = Command::new(&sb_exe)
        .args(["check", "-c"])
        .arg(&cfg_path)
        .current_dir(&bin_dir)
        .output()
        .expect("spawn sing-box.exe");
    assert!(
        out.status.success(),
        "sing-box.exe check failed for {label}:\nstdout={}\nstderr={}\ncfg={json_text}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn sub_xray_outbounds_match_ps_golden_json() {
    let n_vless = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Test",
        "sub1",
    )
    .unwrap();
    let ob_vless = build_sub_xray_outbound(&n_vless, "proxy").unwrap();
    assert_eq!(
        ob_vless,
        json!({
            "tag": "proxy",
            "protocol": "vless",
            "settings": {"vnext": [{"address": "93.184.216.34", "port": 443, "users": [{"id": "11111111-2222-3333-4444-555555555555", "encryption": "none"}]}]},
            "streamSettings": {
                "network": "xhttp",
                "xhttpSettings": {"path": "/", "mode": "auto"},
                "security": "tls",
                "tlsSettings": {"serverName": "example.com", "fingerprint": "chrome"},
                "sockopt": {"tcpKeepAliveIdle": 15, "tcpKeepAliveInterval": 5, "tcpNoDelay": true}
            }
        })
    );

    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let n_real = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=reality&pbk={pbk}&sid=a1b2&sni=www.cloudflare.com&fp=firefox&flow=xtls-rprx-vision#FI%20Helsinki"),
        "sub1",
    )
    .unwrap();
    let ob_real = build_sub_xray_outbound(&n_real, "proxy").unwrap();
    assert_eq!(
        ob_real,
        json!({
            "tag": "proxy",
            "protocol": "vless",
            "settings": {"vnext": [{"address": "93.184.216.34", "port": 443, "users": [{"id": "11111111-2222-3333-4444-555555555555", "encryption": "none", "flow": "xtls-rprx-vision"}]}]},
            "streamSettings": {
                "network": "tcp",
                "security": "reality",
                "realitySettings": {
                    "fingerprint": "firefox",
                    "serverName": "www.cloudflare.com",
                    "publicKey": pbk,
                    "shortId": "a1b2",
                    "spiderX": "/"
                },
                "sockopt": {"tcpKeepAliveIdle": 15, "tcpKeepAliveInterval": 5, "tcpNoDelay": true}
            }
        })
    );

    let n_tr = parse_subscription_uri(
        "trojan://pass123@example.org:443?sni=example.org#TR1",
        "sub1",
    )
    .unwrap();
    let ob_tr = build_sub_xray_outbound(&n_tr, "proxy").unwrap();
    assert_eq!(
        ob_tr,
        json!({
            "tag": "proxy",
            "protocol": "trojan",
            "settings": {"servers": [{"address": "example.org", "port": 443, "password": "pass123"}]},
            "streamSettings": {
                "network": "tcp",
                "security": "tls",
                "tlsSettings": {"serverName": "example.org", "fingerprint": "chrome"},
                "sockopt": {"tcpKeepAliveIdle": 15, "tcpKeepAliveInterval": 5, "tcpNoDelay": true}
            }
        })
    );

    let vm_raw = STANDARD.encode(r#"{"v":"2","ps":"VM6","add":"[2001:db8::1]","port":"443","id":"11111111-2222-3333-4444-555555555555","aid":"0","net":"ws","tls":"tls","path":"/ws","host":"ws.example.com"}"#);
    let n_vm = parse_subscription_uri(&format!("vmess://{vm_raw}"), "sub1").unwrap();
    let ob_vm = build_sub_xray_outbound(&n_vm, "proxy").unwrap();
    assert_eq!(
        ob_vm,
        json!({
            "tag": "proxy",
            "protocol": "vmess",
            "settings": {"vnext": [{"address": "2001:db8::1", "port": 443, "users": [{"id": "11111111-2222-3333-4444-555555555555", "alterId": 0, "security": "auto"}]}]},
            "streamSettings": {
                "network": "ws",
                "wsSettings": {"path": "/ws", "host": "ws.example.com"},
                "security": "tls",
                "tlsSettings": {"serverName": "ws.example.com", "fingerprint": "chrome"},
                "sockopt": {"tcpKeepAliveIdle": 15, "tcpKeepAliveInterval": 5, "tcpNoDelay": true}
            }
        })
    );

    let ss_cred = STANDARD.encode("aes-256-gcm:sec@ret");
    let n_ss = parse_subscription_uri(
        &format!("ss://{ss_cred}@example.net:8388/?plugin=obfs-local#SS1"),
        "sub1",
    )
    .unwrap();
    let ob_ss = build_sub_xray_outbound(&n_ss, "proxy").unwrap();
    assert_eq!(
        ob_ss,
        json!({
            "tag": "proxy",
            "protocol": "shadowsocks",
            "settings": {"servers": [{"address": "example.net", "port": 8388, "method": "aes-256-gcm", "password": "sec@ret"}]}
        })
    );
}

#[test]
fn outbound_validation_rejects_poisoned_or_unencrypted_public_configs() {
    assert!(is_valid_base64_bytes(
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        32,
        true
    ));
    // Non-canonical trailing bits in 43-char Reality pbk (accepted by both .NET and xray.exe)
    assert!(is_valid_base64_bytes(
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB",
        32,
        true
    ));
    assert!(!is_valid_base64_bytes("short", 32, true));
    assert!(is_valid_base64_bytes(
        &STANDARD.encode([7u8; 16]),
        16,
        false
    ));
    assert!(!is_valid_base64_bytes(
        &STANDARD.encode([7u8; 15]),
        16,
        false
    ));

    // Public unencrypted VLESS rejected, private unencrypted VLESS allowed
    let pub_plain = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=none#Plain",
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&pub_plain, "proxy").is_err());

    let priv_plain = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@192.168.1.50:443?type=tcp&security=none#Lan",
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&priv_plain, "proxy").is_ok());

    // Public explicit security=none Trojan rejected
    let tr_plain = parse_subscription_uri(
        "trojan://pass123@example.org:443?security=none#PlainTr",
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&tr_plain, "proxy").is_err());

    // Empty / invalid Reality pbk rejected, odd sid rejected
    let bad_pbk = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=reality&pbk=bad#BadReal",
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&bad_pbk, "proxy").is_err());

    let bad_sid = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abc#BadSid",
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&bad_sid, "proxy").is_err());

    // Invalid VMess UUID rejected
    let bad_vm_raw = STANDARD.encode(r#"{"v":"2","ps":"BadVM","add":"93.184.216.34","port":"443","id":"not-a-uuid","aid":"0","net":"tcp","tls":"tls"}"#);
    let bad_vm = parse_subscription_uri(&format!("vmess://{bad_vm_raw}"), "s1").unwrap();
    assert!(build_sub_xray_outbound(&bad_vm, "proxy").is_err());

    // SS-2022 wrong key length rejected, valid 16-byte key accepted
    let bad_ss22 = parse_subscription_uri(
        &format!(
            "ss://{}@93.184.216.34:8388#Bad22",
            STANDARD.encode("2022-blake3-aes-128-gcm:notbase64")
        ),
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&bad_ss22, "proxy").is_err());

    let psk16 = STANDARD.encode([0x11u8; 16]);
    let ok_ss22 = parse_subscription_uri(
        &format!(
            "ss://{}@93.184.216.34:8388#Ok22",
            STANDARD.encode(format!("2022-blake3-aes-128-gcm:{psk16}"))
        ),
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&ok_ss22, "proxy").is_ok());

    // Fail-closed when vpn_on=true and active_profile is None
    let state = DaemonState::default();
    let res = build_xray_runtime_config(&XrayRuntimeParams {
        vpn_on: true,
        state: &state,
        active_profile: None,
        local_dns_ip: "77.88.8.8",
        access_log_path: r"C:\Temp\xray-access.log",
        has_geosite: true,
        has_geoip: true,
    });
    assert!(res.is_err());

    // Malformed / short VLESS mlkem768x25519plus encryption strings (which crash/panic xray.exe) are rejected
    for bad_enc in [
        "mlkem768x25519plus.bad",
        "mlkem768x25519plus.native.0rtt.AAAA",
        "mlkem768x25519plus.native.600s.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "mlkem768x25519plus.bogus.0rtt.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "mlkem768x25519plus.native.0rtt.100-111-1111",
    ] {
        let bad_node = parse_subscription_uri(
            &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=none&encryption={bad_enc}#BadEnc"),
            "s1",
        )
        .unwrap();
        assert!(
            build_sub_xray_outbound(&bad_node, "proxy").is_err(),
            "must reject poisoned VLESS encryption: {bad_enc}"
        );
    }

    // Valid X25519 & ML-KEM-768 VLESS encryption (with optional padding & uppercase prefix) passes real xray.exe run -test!
    let k32 = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let k1184 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0u8; 1184]);
    for (lbl, enc) in [
        (
            "vless_mlkem_x25519",
            format!("MLKEM768X25519PLUS.NATIVE.0RTT.{k32}"),
        ),
        (
            "vless_mlkem_pq_padded",
            format!("mlkem768x25519plus.xorpub.1rtt.100-111-1111.{k1184}"),
        ),
    ] {
        let node = parse_subscription_uri(
            &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=none&encryption={enc}#OkEnc"),
            "s1",
        )
        .unwrap();
        let cfg = build_xray_runtime_config(&XrayRuntimeParams {
            vpn_on: true,
            state: &state,
            active_profile: Some(&node),
            local_dns_ip: "0.0.0.0",
            access_log_path: "none",
            has_geosite: false,
            has_geoip: false,
        })
        .expect(lbl);
        assert_eq!(cfg["dns"]["servers"][2]["address"], "77.88.8.8");
        assert_xray_test_passes(&cfg, lbl);
    }

    // Duplicate app IDs, blank IDs, reserved internal IDs ("singbox"), and metrics port collision (814 -> 10814)
    // must never emit duplicate inbound tags or fail xray.exe run -test
    let dup_state = DaemonState {
        apps: vec![
            AppEntry {
                id: "singbox".into(),
                name: "BadReserved".into(),
                exe: "x.exe".into(),
                mode: "proxy_env".into(),
                port: 10808,
                http_port: 0,
                enabled: true,
                builtin: false,
                domains: String::new(),
                extra_cidrs: String::new(),
            },
            AppEntry {
                id: "dup".into(),
                name: "Dup1".into(),
                exe: "d1.exe".into(),
                mode: "proxy_env".into(),
                port: 10820,
                http_port: 10920,
                enabled: true,
                builtin: false,
                domains: String::new(),
                extra_cidrs: String::new(),
            },
            AppEntry {
                id: "dup".into(),
                name: "Dup2".into(),
                exe: "d2.exe".into(),
                mode: "proxy_env".into(),
                port: 10821,
                http_port: 10921,
                enabled: true,
                builtin: false,
                domains: String::new(),
                extra_cidrs: String::new(),
            },
            AppEntry {
                id: "metrics-clash".into(),
                name: "Metrics".into(),
                exe: "m.exe".into(),
                mode: "proxy_env".into(),
                port: 814,
                http_port: 0,
                enabled: true,
                builtin: false,
                domains: String::new(),
                extra_cidrs: String::new(),
            },
        ],
        ..Default::default()
    };
    let dup_inb = build_xray_inbounds(&dup_state.apps);
    let tags: Vec<&str> = dup_inb
        .inbounds
        .iter()
        .filter_map(|v| v.get("tag").and_then(Value::as_str))
        .collect();
    let unique_tags: HashSet<&str> = tags.iter().copied().collect();
    assert_eq!(
        tags.len(),
        unique_tags.len(),
        "duplicate inbound tags: {tags:?}"
    );
    assert!(unique_tags.contains("in-socks-default"));
    assert!(!unique_tags.contains("in-metrics-clash"));
    let dup_cfg = build_xray_runtime_config(&XrayRuntimeParams {
        vpn_on: false,
        state: &dup_state,
        active_profile: None,
        local_dns_ip: "77.88.8.8",
        access_log_path: "none",
        has_geosite: false,
        has_geoip: false,
    })
    .unwrap();
    assert_xray_test_passes(&dup_cfg, "xray_dedup_inbounds");
}

#[test]
fn real_xray_exe_validates_direct_and_all_vpn_protocol_configs_without_ai_bypass() {
    let mut state = DaemonState {
        custom_direct_domains: vec!["custom-direct.example".into()],
        custom_proxy_domains: vec!["youtube.com".into(), "chatgpt.com".into()],
        ..Default::default()
    };
    state.apps.push(AppEntry {
        id: "browser-chrome".into(),
        name: "Google Chrome".into(),
        exe: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
        mode: "chromium_policy".into(),
        port: 10820,
        http_port: 10920,
        enabled: true,
        builtin: false,
        domains: String::new(),
        extra_cidrs: String::new(),
    });
    state.apps.push(AppEntry {
        id: "browser-edge".into(),
        name: "Microsoft Edge".into(),
        exe: r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".into(),
        mode: "chromium_policy".into(),
        port: 10821,
        http_port: 10921,
        enabled: false,
        builtin: false,
        domains: String::new(),
        extra_cidrs: String::new(),
    });

    let inb = build_xray_inbounds(&state.apps);
    assert!(inb.proxy_tags.contains(&"in-browser-chrome".to_string()));
    assert!(inb.direct_tags.contains(&"in-browser-edge".to_string()));

    // Verify AI domains are NEVER forced direct across all (full_vpn, bypass_ru) combinations
    for full_vpn in [false, true] {
        for bypass_ru in [false, true] {
            let mut st = state.clone();
            st.full_vpn = full_vpn;
            st.bypass_ru = bypass_ru;
            let routing =
                build_xray_routing(&st, &inb.proxy_tags, &inb.direct_tags, true, true, true);
            let rules = routing["rules"].as_array().unwrap();
            let mut has_custom_direct = false;
            for r in rules {
                if r.get("outboundTag").and_then(Value::as_str) == Some("direct") {
                    if let Some(doms) = r.get("domain").and_then(Value::as_array) {
                        let strs: Vec<&str> = doms.iter().filter_map(Value::as_str).collect();
                        if strs.contains(&"domain:custom-direct.example") {
                            has_custom_direct = true;
                        }
                        for ai in [
                            "domain:gemini.google.com",
                            "domain:chatgpt.com",
                            "domain:claude.ai",
                            "domain:aistudio.google.com",
                            "domain:notebooklm.google.com",
                            "domain:labs.google",
                        ] {
                            assert!(!strs.contains(&ai), "AI domain {ai} must not be direct");
                        }
                    }
                }
            }
            assert!(has_custom_direct);
        }
    }

    // 1. Direct mode
    let direct_cfg = build_xray_runtime_config(&XrayRuntimeParams {
        vpn_on: false,
        state: &state,
        active_profile: None,
        local_dns_ip: "77.88.8.8",
        access_log_path: "none",
        has_geosite: true,
        has_geoip: true,
    })
    .unwrap();
    assert_xray_test_passes(&direct_cfg, "xray_direct");

    // 2-7. All supported protocols tested against real xray.exe
    let tmp_log_dir = tempdir().unwrap();
    let cyr_log_dir = tmp_log_dir.path().join("Тест Логи");
    std::fs::create_dir_all(&cyr_log_dir).unwrap();
    let access_log = cyr_log_dir.join("xray-access.log");
    let access_log_str = access_log.to_string_lossy().into_owned();
    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let vm_raw = STANDARD.encode(r#"{"v":"2","ps":"VM6","add":"[2001:db8::1]","port":"443","id":"11111111-2222-3333-4444-555555555555","aid":"0","net":"ws","tls":"tls","path":"/ws","host":"ws.example.com"}"#);
    let ss_raw = STANDARD.encode("aes-256-gcm:sec@ret");
    let ss22_psk1 = STANDARD.encode([0x42u8; 16]);
    let ss22_psk2 = STANDARD.encode([0x24u8; 16]);
    let ss22_raw = STANDARD.encode(format!("2022-blake3-aes-128-gcm:{ss22_psk1}:{ss22_psk2}"));

    let cases = [
        ("vless_xhttp", "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Test", true, false),
        ("vless_reality_upper_params", &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=reality&pbk={pbk}&sid=a1b2&sni=www.cloudflare.com&fp=firefox&flow=XTLS-RPRX-VISION&encryption=NONE#FI"), false, true),
        ("trojan_tls", "trojan://pass123@example.org:443?sni=example.org#TR1", true, false),
        ("vmess_ws", &format!("vmess://{vm_raw}"), true, false),
        ("ss_aead", &format!("ss://{ss_raw}@example.net:8388#SS1"), true, false),
        ("ss_2022_multi", &format!("ss://{ss22_raw}@93.184.216.34:8388#SS22"), false, false),
        ("hy2_socks_relay", "hysteria2://mypw@93.184.216.34:8443/?insecure=1&obfs=salamander&obfs-password=a@b#HY1", true, false),
    ];

    for (label, uri, bypass_ru, full_vpn) in cases {
        let mut st = state.clone();
        st.bypass_ru = bypass_ru;
        st.full_vpn = full_vpn;
        let node = parse_subscription_uri(uri, "s1").expect(label);
        let cfg = build_xray_runtime_config(&XrayRuntimeParams {
            vpn_on: true,
            state: &st,
            active_profile: Some(&node),
            local_dns_ip: "77.88.8.8",
            access_log_path: &access_log_str,
            has_geosite: true,
            has_geoip: true,
        })
        .expect(label);
        assert_xray_test_passes(&cfg, label);
    }

    let rules_payload = build_xray_rules_payload(&state, true, true);
    assert!(rules_payload.get("routing").is_some());
}

#[test]
fn real_singbox_exe_validates_hy2_split_tun_and_full_vpn_configs() {
    // 1. Hy2 relay golden JSON + real sing-box check
    let hy2_node = parse_subscription_uri(
        "hysteria2://mypw@93.184.216.34:8443/?insecure=1&obfs=salamander&obfs-password=a@b&sni=hy2.example.com#HY1",
        "sub1",
    )
    .unwrap();
    let hy2_cfg = build_hy2_config(&hy2_node, 10895, 0).unwrap();
    assert_eq!(
        hy2_cfg,
        json!({
            "log": {"level": "warn"},
            "inbounds": [{"type": "socks", "tag": "socks-in", "listen": "127.0.0.1", "listen_port": 10895}],
            "outbounds": [{
                "type": "hysteria2",
                "tag": "hy2",
                "server": "93.184.216.34",
                "server_port": 8443,
                "up_mbps": 100,
                "down_mbps": 200,
                "password": "mypw",
                "tls": {"enabled": true, "server_name": "hy2.example.com", "alpn": ["h3"], "insecure": true},
                "obfs": {"type": "salamander", "password": "a@b"}
            }],
            "route": {"final": "hy2"}
        })
    );
    assert_singbox_check_passes(&hy2_cfg, "singbox_hy2");

    // 2. Active TUN plan keeps AI custom_proxy_domains and excludes custom_direct_domains + external NRPT
    let state = DaemonState {
        apps: default_apps(true),
        custom_direct_domains: vec!["direct-only.example".into()],
        custom_proxy_domains: vec![
            "youtube.com".into(),
            "chatgpt.com".into(),
            "gemini.google.com".into(),
            "direct-only.example".into(),
            "ext-nrpt.example".into(),
        ],
        ..Default::default()
    };
    let mut ext_nrpt = HashSet::new();
    ext_nrpt.insert("ext-nrpt.example".to_string());

    let plan = build_active_tun_plan(
        &state,
        &ext_nrpt,
        &[],
        Some("93.184.216.34"),
        Some("77.88.8.8"),
    );
    assert!(plan.need_singbox);
    assert!(plan.domains.contains(&"youtube.com".to_string()));
    assert!(plan.domains.contains(&"chatgpt.com".to_string()));
    assert!(plan.domains.contains(&"gemini.google.com".to_string()));
    assert!(!plan.domains.contains(&"direct-only.example".to_string()));
    assert!(!plan.domains.contains(&"ext-nrpt.example".to_string()));
    let sig_a = tun_plan_signature(&plan);
    assert!(!sig_a.is_empty());
    let mut plan_voice = plan.clone();
    plan_voice.custom_discord_voice = !plan_voice.custom_discord_voice;
    assert_ne!(sig_a, tun_plan_signature(&plan_voice));
    let mut plan_cd = plan.clone();
    plan_cd.custom_domains.push("extra-only.example".into());
    assert_ne!(sig_a, tun_plan_signature(&plan_cd));

    let tmp = tempdir().unwrap();
    let cyr_dir = tmp.path().join("Тест Папка");
    std::fs::create_dir_all(&cyr_dir).unwrap();
    let cache_db = cyr_dir.join("sing-box-cache.db");
    let cache_db_str = cache_db.to_string_lossy().into_owned();

    // IPv6 Hy2 relay passes sing-box check
    let hy2_v6 = parse_subscription_uri("hysteria2://pw@[2001:db8::1]:8443#HY6", "sub1").unwrap();
    let hy2_v6_cfg = build_hy2_config(&hy2_v6, 10895, 10896).unwrap();
    assert_singbox_check_passes(&hy2_v6_cfg, "singbox_hy2_v6");

    // 3. Split-TUN (bypass_ru=true and false)
    for bypass_ru in [true, false] {
        let mut st = state.clone();
        st.bypass_ru = bypass_ru;
        st.full_vpn = false;
        let sb_cfg = build_singbox_runtime_config(&SingBoxRuntimeParams {
            plan: &plan,
            state: &st,
            local_dns_ip: "77.88.8.8",
            cache_db_path: &cache_db_str,
            vpn_server_host: Some("93.184.216.34"),
            active_profile_host: Some("93.184.216.34"),
            resolved_server_ipv4s: &[],
            resolved_spotify_cidrs: &["35.186.224.25/32".into()],
        })
        .unwrap();
        assert_singbox_check_passes(&sb_cfg, &format!("singbox_split_ru_{bypass_ru}"));
    }

    // 4. Full-VPN (bypass_ru=true and false, with domain server host + resolved IPv4 exclude)
    for bypass_ru in [true, false] {
        let mut st = state.clone();
        st.bypass_ru = bypass_ru;
        st.full_vpn = true;
        let full_plan = TunPlan {
            full_vpn: true,
            need_singbox: true,
            ..plan.clone()
        };
        let sb_cfg = build_singbox_runtime_config(&SingBoxRuntimeParams {
            plan: &full_plan,
            state: &st,
            local_dns_ip: "192.168.1.1",
            cache_db_path: &cache_db_str,
            vpn_server_host: Some("vpn.example.org"),
            active_profile_host: Some("vpn.example.org"),
            resolved_server_ipv4s: &["93.184.216.34".into()],
            resolved_spotify_cidrs: &[],
        })
        .unwrap();
        assert_singbox_check_passes(&sb_cfg, &format!("singbox_full_ru_{bypass_ru}"));

        // Verify AI domains are NOT bypassed in route or dns-local
        for rr in sb_cfg["route"]["rules"].as_array().unwrap() {
            if rr.get("outbound").and_then(Value::as_str) == Some("direct") {
                if let Some(ds) = rr.get("domain_suffix").and_then(Value::as_array) {
                    let s: Vec<&str> = ds.iter().filter_map(Value::as_str).collect();
                    assert!(!s.contains(&"chatgpt.com") && !s.contains(&"gemini.google.com"));
                }
            }
        }
    }

    // 5. Full-VPN with IPv6 VPN server excludes {v6}/128 and sanitizes dirty custom_direct_domains
    let st_v6 = DaemonState {
        full_vpn: true,
        custom_direct_domains: vec!["https://Example.COM:443/path".into(), " .Foo.Bar ".into()],
        ..Default::default()
    };
    let plan_v6 = build_active_tun_plan(&st_v6, &HashSet::new(), &[], None, None);
    let sb_v6 = build_singbox_runtime_config(&SingBoxRuntimeParams {
        plan: &plan_v6,
        state: &st_v6,
        local_dns_ip: "192.168.1.1",
        cache_db_path: &cache_db_str,
        vpn_server_host: Some("2001:db8::1"),
        active_profile_host: Some("2001:db8::1"),
        resolved_server_ipv4s: &[],
        resolved_spotify_cidrs: &[],
    })
    .unwrap();
    let ex = sb_v6["inbounds"][0]["route_exclude_address"]
        .as_array()
        .unwrap();
    assert!(ex.iter().any(|v| v.as_str() == Some("2001:db8::1/128")));
    let rr_str = serde_json::to_string(&sb_v6["route"]["rules"]).unwrap();
    assert!(rr_str.contains("\"example.com\"") && rr_str.contains("\"foo.bar\""));
    assert!(!rr_str.contains("https://"));
    assert_singbox_check_passes(&sb_v6, "singbox_full_ipv6_srv");
}

#[test]
fn stream_transports_flow_gating_inbounds_edge_cases_and_tun_plan_presets() {
    // 1. grpc multiMode (case-insensitive), httpupgrade, splithttp->xhttp, tls alpn/insecure, bad spx fallback, flow stripped on non-tcp
    let grpc_node = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=grpc&mode=MULTI&serviceName=svc&security=tls&alpn=h2,http/1.1&allowInsecure=1&flow=xtls-rprx-vision#GRPC",
        "s1",
    )
    .unwrap();
    let grpc_ob = build_sub_xray_outbound(&grpc_node, "proxy").unwrap();
    assert_eq!(grpc_ob["streamSettings"]["network"], "grpc");
    assert_eq!(
        grpc_ob["streamSettings"]["grpcSettings"]["serviceName"],
        "svc"
    );
    assert_eq!(grpc_ob["streamSettings"]["grpcSettings"]["multiMode"], true);
    assert_eq!(
        grpc_ob["streamSettings"]["tlsSettings"]["allowInsecure"],
        true
    );
    assert_eq!(
        grpc_ob["streamSettings"]["tlsSettings"]["alpn"],
        json!(["h2", "http/1.1"])
    );
    assert!(grpc_ob["settings"]["vnext"][0]["users"][0]
        .get("flow")
        .is_none());

    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let bad_spx_node = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=splithttp&mode=packet-up&security=reality&pbk={pbk}&spx=%ZZ&flow=badflow#XH"),
        "s1",
    )
    .unwrap();
    let xh_ob = build_sub_xray_outbound(&bad_spx_node, "proxy").unwrap();
    assert_eq!(xh_ob["streamSettings"]["network"], "xhttp");
    assert_eq!(
        xh_ob["streamSettings"]["xhttpSettings"]["mode"],
        "packet-up"
    );
    assert_eq!(xh_ob["streamSettings"]["realitySettings"]["spiderX"], "/");
    assert!(xh_ob["settings"]["vnext"][0]["users"][0]
        .get("flow")
        .is_none());

    let hu_node = parse_subscription_uri(
        "trojan://pw@example.org:443?type=httpupgrade&path=/up&host=cdn.example.org#HU",
        "s1",
    )
    .unwrap();
    let hu_ob = build_sub_xray_outbound(&hu_node, "proxy").unwrap();
    assert_eq!(hu_ob["streamSettings"]["network"], "httpupgrade");
    assert_eq!(
        hu_ob["streamSettings"]["httpupgradeSettings"]["path"],
        "/up"
    );
    assert_eq!(
        hu_ob["streamSettings"]["httpupgradeSettings"]["host"],
        "cdn.example.org"
    );

    // 2. App owning port 10808 suppresses duplicate in-socks-default, and port=60000 does not overflow
    let apps = vec![
        AppEntry {
            id: "browser-zen".into(),
            name: "Zen".into(),
            exe: r"C:\Program Files\Zen Browser\zen.exe".into(),
            mode: "gecko".into(),
            port: 10808,
            http_port: 10809,
            enabled: false, // 10808 stays in proxy_tags even if disabled (matches PS)
            builtin: false,
            domains: String::new(),
            extra_cidrs: String::new(),
        },
        AppEntry {
            id: "overflow-port".into(),
            name: "Overflow".into(),
            exe: r"C:\Apps\ov.exe".into(),
            mode: "proxy_env".into(),
            port: 60000,
            http_port: 60100,
            enabled: true,
            builtin: false,
            domains: String::new(),
            extra_cidrs: String::new(),
        },
    ];
    let inb = build_xray_inbounds(&apps);
    assert!(!inb.proxy_tags.contains(&"in-socks-default".to_string()));
    assert!(inb.proxy_tags.contains(&"in-browser-zen".to_string()));
    assert!(inb.direct_tags.contains(&"in-browser-zen-http".to_string()));

    // 3. Local DNS sanitizes loopback/TUN IPs in both xray and sing-box, and dirty custom domains are normalized
    let mut state = DaemonState {
        bypass_ru: true,
        custom_direct_domains: vec![
            "https://Direct.Example.COM:443/p".into(),
            " .Sub.Test ".into(),
        ],
        custom_proxy_domains: vec!["http://Proxy.Example.ORG/a".into()],
        ..Default::default()
    };
    let xr_cfg = build_xray_runtime_config(&XrayRuntimeParams {
        vpn_on: true,
        state: &state,
        active_profile: Some(&grpc_node),
        local_dns_ip: "127.0.0.1",
        access_log_path: "none",
        has_geosite: false,
        has_geoip: false,
    })
    .unwrap();
    assert_eq!(xr_cfg["dns"]["servers"][2]["address"], "77.88.8.8");
    let xr_routing_str = serde_json::to_string(&xr_cfg["routing"]).unwrap();
    assert!(xr_routing_str.contains("domain:direct.example.com"));
    assert!(xr_routing_str.contains("domain:sub.test"));
    assert!(xr_routing_str.contains("domain:proxy.example.org"));
    assert!(!xr_routing_str.contains("https://") && !xr_routing_str.contains("http://"));

    // Case-insensitive app id/mode lookup in build_active_tun_plan
    state.apps[1].id = "Discord".into();
    state.apps[1].mode = "Discord_Tun".into();

    // 4. Antigravity + MCP + Cursor + extra_cidrs (unsafe filtered) + Chrome ignored in TUN plan
    state.apps.push(AppEntry {
        id: "app-ag".into(),
        name: "Antigravity".into(),
        exe: r"C:\Apps\Antigravity\antigravity.exe".into(),
        mode: "proxy_env".into(),
        port: 10822,
        http_port: 10922,
        enabled: true,
        builtin: false,
        domains: String::new(),
        extra_cidrs: "93.184.216.0/24, 192.168.1.0/24".into(),
    });
    state.apps.push(AppEntry {
        id: "app-cursor".into(),
        name: "Cursor".into(),
        exe: r"C:\Apps\Cursor\Cursor.exe".into(),
        mode: "chromium".into(),
        port: 10823,
        http_port: 10923,
        enabled: true,
        builtin: false,
        domains: String::new(),
        extra_cidrs: String::new(),
    });
    state.apps.push(AppEntry {
        id: "browser-chrome".into(),
        name: "Google Chrome".into(),
        exe: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
        mode: "chromium_policy".into(),
        port: 10820,
        http_port: 10920,
        enabled: true,
        builtin: false,
        domains: String::new(),
        extra_cidrs: String::new(),
    });

    let plan = build_active_tun_plan(
        &state,
        &HashSet::new(),
        &["mcp.custom.dev".into()],
        Some("45.10.20.30"),
        Some("172.20.0.2"),
    );
    assert!(plan.discord_on);
    assert!(plan.domains.contains(&"antigravity.google".to_string()));
    assert!(plan.domains.contains(&"mcp.custom.dev".to_string()));
    assert!(plan.domains.contains(&"cursor.com".to_string()));
    assert!(plan.procs.contains(&"language_server.exe".to_string()));
    assert!(!plan.procs.contains(&"chrome.exe".to_string()));
    assert_eq!(plan.extra_cidrs, vec!["93.184.216.0/24"]);

    // Case-insensitive deduplication in plan.procs matches PowerShell -notcontains
    let lower_procs: Vec<String> = plan.procs.iter().map(|p| p.to_ascii_lowercase()).collect();
    let unique_lower: HashSet<&str> = lower_procs.iter().map(String::as_str).collect();
    assert_eq!(
        lower_procs.len(),
        unique_lower.len(),
        "plan.procs must not contain case-variant duplicates: {:?}",
        plan.procs
    );
    assert!(plan.procs.contains(&"Discord.exe".to_string()));
    assert!(!plan.procs.contains(&"discord.exe".to_string()));
    assert!(plan.procs.contains(&"Spotify.exe".to_string()));
    assert!(!plan.procs.contains(&"spotify.exe".to_string()));
    assert!(plan.procs.contains(&"serein.exe".to_string()));
    assert!(!plan.procs.contains(&"Serein.exe".to_string()));
    assert!(plan.procs.contains(&"Telegram.exe".to_string()));
    assert!(!plan.procs.contains(&"telegram.exe".to_string()));
    assert!(plan.procs.contains(&"AyuGram.exe".to_string()));
    assert!(!plan.procs.contains(&"ayugram.exe".to_string()));
    assert!(plan.procs.contains(&"Cursor.exe".to_string()));
    assert!(!plan.procs.contains(&"cursor.exe".to_string()));

    let sb_cfg = build_singbox_runtime_config(&SingBoxRuntimeParams {
        plan: &plan,
        state: &state,
        local_dns_ip: "172.20.0.2",
        cache_db_path: "cache.db",
        vpn_server_host: Some("45.10.20.30"),
        active_profile_host: Some("45.10.20.30"),
        resolved_server_ipv4s: &[],
        resolved_spotify_cidrs: &[],
    })
    .unwrap();
    assert_eq!(sb_cfg["dns"]["servers"][2]["server"], "1.1.1.1");
}

#[test]
fn audit_c1_xray_reality_padding_ctl_and_leading_zero_cidr_rejected() {
    use unitymesh_core::domains::is_safe_extra_cidr;
    use unitymesh_core::xray::build_sub_xray_outbound;

    assert!(!is_safe_extra_cidr("93.184.216.0/024", None, None));
    assert!(!is_safe_extra_cidr("93.184.216.0/0024", None, None));
    assert!(is_safe_extra_cidr("93.184.216.0/24", None, None));

    // Reality over ws must be rejected
    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"; // 43 rawurl chars -> 32 bytes
    let n_ws = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=ws&security=reality&pbk={pbk}&sni=example.com#RWS"),
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&n_ws, "proxy").is_err());

    // Unrecognized stream security must fail closed (never downgrade to plaintext)
    let n_sec = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=bogus#BS",
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&n_sec, "proxy").is_err());

    // First mlkem768x25519plus padding token with middle < 35 or zero must fail
    let n_pad = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=tls&encryption=mlkem768x25519plus.native.0rtt.100-0-35.{pbk}#BP"),
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&n_pad, "proxy").is_err());
    let n_pad_ok = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=tls&encryption=mlkem768x25519plus.native.0rtt.100-35-35.{pbk}#GP"),
        "s1",
    )
    .unwrap();
    assert!(build_sub_xray_outbound(&n_pad_ok, "proxy").is_ok());

    // Control char in spx sanitizes to "/"
    let n_spx = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=reality&pbk={pbk}&sni=example.com&spx=%0D%0Aevil#SPX"),
        "s1",
    )
    .unwrap();
    let ob = build_sub_xray_outbound(&n_spx, "proxy").unwrap();
    assert_eq!(ob["streamSettings"]["realitySettings"]["spiderX"], "/");

    // FakeIP DNS IP must be rejected by sing-box sanitizer
    let st = DaemonState::default();
    let plan = build_active_tun_plan(&st, &HashSet::new(), &[], None, None);
    let sb_fake = build_singbox_runtime_config(&SingBoxRuntimeParams {
        plan: &plan,
        state: &st,
        local_dns_ip: "198.18.0.1",
        cache_db_path: "cache.db",
        vpn_server_host: None,
        active_profile_host: None,
        resolved_server_ipv4s: &[],
        resolved_spotify_cidrs: &[],
    })
    .unwrap();
    assert_eq!(sb_fake["dns"]["servers"][2]["server"], "1.1.1.1");
}
