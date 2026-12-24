use std::collections::{HashMap, HashSet};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use unitymesh_core::domains::{
    build_pac_script, is_safe_extra_cidr, parse_clean_domains, resolve_browser_spec,
    resolve_custom_app_preset,
};
use unitymesh_core::models::{
    default_apps, mask_url, sanitize_daemon_error, AppEntry, DaemonState,
};
use unitymesh_core::scoring::{
    is_health_probe_stall_artifact, profile_tier, smart_profile_score_with_tier, DegradeAntiFlap,
    ProfilePenaltyTracker, ProfileQuality,
};
use unitymesh_core::singbox::{
    build_active_tun_plan, build_hy2_outbound, build_singbox_runtime_config, SingBoxRuntimeParams,
};
use unitymesh_core::uri::{
    decode_safe_base64_utf8, decode_subscription_payload, detect_node_country,
    is_blocked_node_host, is_private_host_address, is_ru_node, parse_subscription_uri,
    parse_uri_query_map,
};
use unitymesh_core::xray::{build_sub_xray_outbound, build_xray_inbounds};

/// Frozen golden regression parity vectors verified byte-for-byte against the retired
/// PowerShell 5.1 modules (`core-types`, `subscriptions`, `config-builders`, `hooks-tun`, `prober`).
#[test]
fn golden_legacy_powershell_parity_vectors() {
    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let vmess_b64 = STANDARD.encode(
        r#"{"v":"2","ps":"VM6","add":"[2001:db8::1]","port":"443","id":"11111111-2222-3333-4444-555555555555","aid":"0","net":"ws","tls":"tls","path":"/ws","host":"ws.example.com"}"#,
    );
    let ss_cred = STANDARD.encode("aes-256-gcm:sec@ret");

    // 1. URI + Scoring + Tier parity
    let n0 = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Test",
        "sub1",
    )
    .expect("vless xhttp");
    assert_eq!(n0.scheme, "vless");
    assert_eq!(n0.network, "sub_xray");
    assert_eq!(n0.host, "93.184.216.34");
    assert_eq!(n0.port, 443);
    assert_eq!(n0.country, "DE");
    assert!(!n0.is_ru);
    assert_eq!(profile_tier(Some(&n0)), 1);

    let n1 = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=reality&pbk={pbk}&sid=a1b2&sni=www.cloudflare.com&fp=firefox&flow=xtls-rprx-vision#FI%20Helsinki"),
        "sub1",
    )
    .expect("vless reality");
    assert_eq!(n1.scheme, "vless");
    assert_eq!(n1.network, "sub_xray");
    assert_eq!(n1.country, "FI");
    assert!(!n1.is_ru);
    assert_eq!(profile_tier(Some(&n1)), 1);

    let n2 =
        parse_subscription_uri("trojan://p@ss/word@example.org:443#TR", "sub1").expect("trojan");
    assert_eq!(n2.scheme, "trojan");
    assert_eq!(n2.host, "example.org");
    assert_eq!(n2.port, 443);

    let n3 = parse_subscription_uri(&format!("vmess://{vmess_b64}"), "sub1").expect("vmess ipv6");
    assert_eq!(n3.scheme, "vmess");
    assert_eq!(n3.host, "2001:db8::1");
    assert_eq!(n3.network, "sub_xray");

    let n4 = parse_subscription_uri(
        &format!("ss://{ss_cred}@example.net:8388/?plugin=obfs-local#SS1"),
        "sub1",
    )
    .expect("shadowsocks");
    assert_eq!(n4.scheme, "ss");
    assert_eq!(n4.port, 8388);

    let n5 = parse_subscription_uri(
        "hysteria2://mypw@93.184.216.34:8443/?insecure=1&obfs=salamander&obfs-password=a@b#HY1",
        "sub1",
    )
    .expect("hysteria2");
    assert_eq!(n5.scheme, "hysteria2");
    assert_eq!(n5.network, "hy2_udp");
    assert_eq!(n5.port, 8443);

    // SSRF loopback blocked
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@127.0.0.1:443?security=tls#Loopback",
        "sub1"
    )
    .is_none());

    // RU node detection
    let n_ru = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=tls#🇷🇺%20Москва",
        "sub1",
    )
    .expect("ru node");
    assert!(n_ru.is_ru);
    assert_eq!(n_ru.country, "RU");
    assert_eq!(
        smart_profile_score_with_tier(Some(&n0), 120, 400, None, 0, None),
        245,
        "xhttp subscription node gets -15 bonus: 120 + 0.35*400 - 15 = 245"
    );
    assert_eq!(
        smart_profile_score_with_tier(Some(&n1), 120, 400, None, 0, None),
        290,
        "vision flow subscription node gets +30 penalty: 120 + 0.35*400 + 30 = 290"
    );
    assert_eq!(
        smart_profile_score_with_tier(None, 50, 0, None, 0, None),
        999_999
    );
    assert_eq!(profile_tier(None), 3);

    // 2. mask_url parity
    assert_eq!(mask_url(""), "");
    assert_eq!(
        mask_url("https://sub.example.com/secret/token?a=1"),
        "https://sub.example.com/***"
    );
    assert_eq!(
        mask_url("https://SUB.Example.COM:8443/x"),
        "https://sub.example.com/***"
    );
    assert_eq!(
        mask_url("https://user:pass@Sub.Example.COM/a"),
        "https://sub.example.com/***"
    );
    assert_eq!(
        mask_url(r"https://example.com\secret/token"),
        "https://***/"
    );
    assert_eq!(mask_url("https://bad<host>/secret"), "https://***/");
    assert_eq!(mask_url("not-a-url"), "https://***/");

    // 3. Get-ActiveTunPlan parity (procs, domains, extra_cidrs with private CIDR filtered out)
    let mut state = DaemonState {
        apps: default_apps(true),
        custom_direct_domains: vec!["direct-only.example".into()],
        custom_proxy_domains: vec![
            "youtube.com".into(),
            "chatgpt.com".into(),
            "direct-only.example".into(),
        ],
        ..Default::default()
    };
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
        extra_cidrs: "93.184.216.0/24, 192.168.1.0/24".into(),
    });
    let rust_plan = build_active_tun_plan(
        &state,
        &HashSet::new(),
        &[],
        Some("45.10.20.30"),
        Some("77.88.8.8"),
    );
    assert!(rust_plan
        .procs
        .iter()
        .any(|p| p.eq_ignore_ascii_case("Discord.exe")));
    assert!(rust_plan.domains.iter().any(|d| d == "discord.com"));
    assert!(rust_plan.domains.iter().any(|d| d == "youtube.com"));
    assert!(rust_plan.domains.iter().any(|d| d == "chatgpt.com"));
    assert!(
        !rust_plan.domains.iter().any(|d| d == "direct-only.example"),
        "custom_direct_domains must override custom_proxy_domains"
    );
    assert_eq!(rust_plan.extra_cidrs, vec!["93.184.216.0/24".to_string()]);

    // 4. PAC script invariants (SOCKS5 + no dnsResolve + custom direct bypasses)
    let rust_pac = build_pac_script(
        10821,
        &["custom-direct.example".into(), "example.org".into()],
    );
    assert!(rust_pac.contains("SOCKS5 127.0.0.1:10821"));
    assert!(rust_pac.contains("custom-direct.example"));
    assert!(rust_pac.contains("example.org"));
    assert!(!rust_pac.contains("dnsResolve"));
}

/// Deterministic adversarial / fuzz-like zero-panic test suite across all public parsers,
/// sanitizers, config builders, and scoring functions with hostile UTF-8, boundary numbers,
/// and malformed inputs.
#[test]
fn adversarial_hostile_inputs_never_panic() {
    let hostile_strings: Vec<String> = vec![
        String::new(),
        " ".repeat(1024),
        "\0\r\n\t\u{FEFF}".to_string(),
        "%%%".to_string(),
        "%F0%9F%87%A9%".to_string(),
        "%C0%AF%E0%80%AF%FF%FE".to_string(),
        "🚀🇷🇺🇩🇪🔥".repeat(120),
        "vless://".to_string(),
        "vless://@".to_string(),
        "vless://@@@///???###".to_string(),
        "vless://u@[]:0".to_string(),
        "vless://u@[::1]:999999999999999999999999".to_string(),
        "vless://u@[жжж]:443?pbk=🔥🔥🔥&sid=%FF&spx=%&encryption=MLKEM768X25519PLUS.ж".to_string(),
        "trojan://p@ss/word@127.0.0.1:443/foo@93.184.216.34:443#⬇".to_string(),
        "vmess://e30=".to_string(),
        "vmess://!!!not-base64!!!".to_string(),
        format!(
            "vmess://{}",
            STANDARD.encode(r#"{"add":123,"port":-5,"aid":999999,"tls":{},"id":null}"#)
        ),
        "ss://@@@:@:0/#".to_string(),
        "hy2://pw@[fe80::1%eth0]:443?obfs=salamander&obfs-password=\0".to_string(),
        "https://[::::]/\0\\secret".to_string(),
        "https://user:pass@host:999999999999/secret".to_string(),
        "93.184.216.0/99999999999999999".to_string(),
        "93.184.216.0/-1".to_string(),
        "0xFFFFFFFF/24".to_string(),
        "Я".repeat(500),
    ];

    let mut tracker = ProfilePenaltyTracker::new();
    let mut anti_flap = DegradeAntiFlap::new();

    for s in &hostile_strings {
        let _ = decode_safe_base64_utf8(s);
        let _ = parse_uri_query_map(s);
        let _ = is_blocked_node_host(s);
        let _ = is_private_host_address(s);
        let _ = is_ru_node(s, s);
        let _ = detect_node_country(s, false);
        let _ = decode_subscription_payload(s);
        let _ = mask_url(s);
        let _ = sanitize_daemon_error(s, s);
        let _ = parse_clean_domains(s);
        let _ = is_safe_extra_cidr(s, Some(s), Some(s));
        let _ = build_pac_script(10808, std::slice::from_ref(s));
        let _ = resolve_browser_spec(s, Some(s));
        let _ = resolve_custom_app_preset(s);

        if let Some(node) = parse_subscription_uri(s, s) {
            let _ = build_sub_xray_outbound(&node, "proxy");
            let _ = build_hy2_outbound(&node, "hy2");
            for rtt in [i32::MIN, -1, 0, 1, i32::MAX] {
                for payload in [i32::MIN, -1, 0, i32::MAX] {
                    let _ = smart_profile_score_with_tier(
                        Some(&node),
                        rtt,
                        payload,
                        Some(&ProfileQuality {
                            ema_rtt: f64::NAN,
                            race_rtt_ema: f64::INFINITY,
                            race_payload_ema: f64::NEG_INFINITY,
                            health_rtt_ema: f64::NAN,
                            ok_streak: u32::MAX,
                            fail_count: u32::MAX,
                        }),
                        u32::MAX,
                        Some(u8::MAX),
                    );
                }
            }
        }

        for ts in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 1e12] {
            let _ = tracker.mark_failed(s, ts);
            let _ = tracker.is_penalized(s, ts);
            let _ = tracker.clear_penalty_if_stable(s, ts, i32::MIN);
            let _ = tracker.clear_penalty_if_stable(s, ts, i32::MAX);
            let _ = anti_flap.evaluate(s, i32::MAX, false, ts, ts);
            let _ = is_health_probe_stall_artifact(i32::MAX, ts, ts);
        }
    }

    // Extreme state with hostile strings & ports in Xray/sing-box builders must never panic
    let hostile_state = DaemonState {
        full_vpn: true,
        custom_direct_domains: hostile_strings.clone(),
        custom_proxy_domains: hostile_strings.clone(),
        apps: vec![AppEntry {
            id: "🔥".into(),
            name: "Hostile".into(),
            exe: r"C:\🔥\hostile.exe".into(),
            mode: "proxy_env".into(),
            port: u16::MAX,
            http_port: u16::MAX,
            enabled: true,
            builtin: false,
            domains: hostile_strings.join(","),
            extra_cidrs: hostile_strings.join(","),
        }],
        ..Default::default()
    };
    let _ = build_xray_inbounds(&hostile_state.apps);
    let plan = build_active_tun_plan(
        &hostile_state,
        &HashSet::new(),
        &hostile_strings,
        Some("0.0.0.0"),
        Some("198.19.0.1"),
    );
    let _ = build_singbox_runtime_config(&SingBoxRuntimeParams {
        plan: &plan,
        state: &hostile_state,
        local_dns_ip: "0.0.0.0",
        cache_db_path: "cache.db",
        vpn_server_host: Some("0.0.0.0"),
        active_profile_host: Some("198.19.0.1"),
        resolved_server_ipv4s: &hostile_strings,
        resolved_spotify_cidrs: &hostile_strings,
    });
    let _ = HashMap::<String, ProfileQuality>::new();
}
