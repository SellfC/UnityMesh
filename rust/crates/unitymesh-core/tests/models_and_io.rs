use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;

use tempfile::tempdir;
use unitymesh_core::atomic_io::{
    load_state_file, load_state_file_with_status, load_subscriptions_file,
    load_subscriptions_file_with_status, read_text_with_backup_fallback,
    read_text_with_backup_status, save_state_file, save_subscriptions_file, write_file_atomic_utf8,
};
use unitymesh_core::models::{
    default_apps, mask_url, sanitize_daemon_error, AppEntry, DaemonState, DaemonStatus,
    StatusResponse, SubNode, Subscription, SubscriptionRecord, SubscriptionView, SubscriptionsFile,
    SubscriptionsResponse,
};
use unitymesh_core::uri::parse_subscription_uri;

#[test]
fn default_apps_match_builtin_ids_modes_and_ports() {
    let apps = default_apps(false);
    assert_eq!(apps.len(), 4);

    assert_eq!(apps[0].id, "spotify");
    assert_eq!(apps[0].mode, "spotify");
    assert_eq!(apps[0].port, 10811);
    assert_eq!(apps[0].http_port, 0);
    assert!(apps[0].enabled);
    assert!(apps[0].builtin);

    assert_eq!(apps[1].id, "discord");
    assert_eq!(apps[1].mode, "discord_tun");
    assert_eq!(apps[1].port, 0);
    assert!(!apps[1].enabled);
    assert!(apps[1].builtin);

    assert_eq!(apps[2].id, "serein");
    assert_eq!(apps[2].mode, "serein_tun");
    assert_eq!(apps[2].port, 10817);
    assert_eq!(apps[2].http_port, 10818);
    assert!(apps[2].enabled);

    assert_eq!(apps[3].id, "telegram");
    assert_eq!(apps[3].mode, "telegram_tun");
    assert_eq!(apps[3].port, 10815);
    assert_eq!(apps[3].http_port, 10816);
    assert!(apps[3].enabled);
}

#[test]
fn status_response_serializes_exact_28_top_level_keys_and_10_app_keys() {
    let status = StatusResponse {
        vpn_enabled: true,
        discord_tun_enabled: true,
        autostart_vpn: true,
        bypass_ru: true,
        full_vpn: false,
        xray_running: true,
        xray_mode: "vpn".into(),
        singbox_running: true,
        socks_listening: true,
        tun_up: true,
        tun_metric: 50,
        default_route_iface: "Wi-Fi".into(),
        nrpt_active: true,
        uptime_sec: 42,
        active_profile: "sub_s1_05a1cae9076a".into(),
        active_profile_label: "DE Test".into(),
        active_port: 443,
        preferred_profile: "auto".into(),
        latency_ms: 85,
        custom_direct_domains: vec!["example.ru".into()],
        custom_proxy_domains: vec!["youtube.com".into()],
        apps: default_apps(true),
        server_host: "93.184.216.34".into(),
        starting: false,
        subscriptions_count: 1,
        total_nodes: 5,
        last_error_code: String::new(),
        last_error_detail: String::new(),
    };

    let val = serde_json::to_value(&status).expect("serialize StatusResponse");
    let obj = val.as_object().expect("status is JSON object");
    let expected_keys: BTreeSet<&str> = [
        "vpn_enabled",
        "discord_tun_enabled",
        "autostart_vpn",
        "bypass_ru",
        "full_vpn",
        "xray_running",
        "xray_mode",
        "singbox_running",
        "socks_listening",
        "tun_up",
        "tun_metric",
        "default_route_iface",
        "nrpt_active",
        "uptime_sec",
        "active_profile",
        "active_profile_label",
        "active_port",
        "preferred_profile",
        "latency_ms",
        "custom_direct_domains",
        "custom_proxy_domains",
        "apps",
        "server_host",
        "starting",
        "subscriptions_count",
        "total_nodes",
        "last_error_code",
        "last_error_detail",
    ]
    .into_iter()
    .collect();
    let actual_keys: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(actual_keys, expected_keys);
    assert_eq!(actual_keys.len(), 28);

    let app0 = obj["apps"].as_array().unwrap()[0].as_object().unwrap();
    let expected_app_keys: BTreeSet<&str> = [
        "id",
        "name",
        "exe",
        "mode",
        "port",
        "http_port",
        "enabled",
        "builtin",
        "domains",
        "extra_cidrs",
    ]
    .into_iter()
    .collect();
    let actual_app_keys: BTreeSet<&str> = app0.keys().map(String::as_str).collect();
    assert_eq!(actual_app_keys, expected_app_keys);
}

#[test]
fn sanitize_daemon_error_collapses_control_chars_and_truncates_at_240_chars() {
    let (code, detail) = sanitize_daemon_error("  xray_exited_early\n ", "line1\r\nline2\tline3");
    assert_eq!(code, "xray_exited_early");
    assert_eq!(detail, "line1 line2 line3");

    let long_cyrillic = "ж".repeat(260);
    let (_, trunc) = sanitize_daemon_error("err", &long_cyrillic);
    assert_eq!(trunc.chars().count(), 243);
    assert!(trunc.ends_with("..."));

    let (empty_c, empty_d) = sanitize_daemon_error("   ", "\r\n\t");
    assert_eq!(empty_c, "");
    assert_eq!(empty_d, "");
}

#[test]
fn mask_url_hides_path_and_query_and_handles_invalid_inputs() {
    assert_eq!(mask_url(""), "");
    assert_eq!(mask_url("   "), "");
    assert_eq!(
        mask_url("https://sub.example.com/secret/token123?format=v2ray"),
        "https://sub.example.com/***"
    );
    assert_eq!(
        mask_url("http://my-host.org:8443/private"),
        "http://my-host.org/***"
    );
    assert_eq!(
        mask_url("https://SUB.Example.COM:8443/secret"),
        "https://sub.example.com/***"
    );
    assert_eq!(
        mask_url("https://user:pass@Sub.Example.COM/a"),
        "https://sub.example.com/***"
    );
    assert_eq!(
        mask_url("https://[2001:DB8::1]:443/sub"),
        "https://[2001:db8::1]/***"
    );
    assert_eq!(
        mask_url("https://example.com:0/sub"),
        "https://example.com/***"
    );
    assert_eq!(
        mask_url("https://example.com:/sub"),
        "https://example.com/***"
    );
    assert_eq!(mask_url("https://example.com:notaport/sub"), "https://***/");
    assert_eq!(mask_url("https://example.com:99999/sub"), "https://***/");
    assert_eq!(mask_url("https://[not-ipv6]:443/sub"), "https://***/");
    assert_eq!(mask_url("not-a-valid-url"), "https://***/");
    // Security: backslash, angle brackets, NUL, and malformed IPv6 zones must never leak path/token segments
    assert_eq!(
        mask_url(r"https://example.com\secret/token"),
        "https://***/"
    );
    assert_eq!(mask_url("https://bad<host>/secret"), "https://***/");
    assert_eq!(mask_url("https://example.com\0/secret"), "https://***/");
    assert_eq!(
        mask_url(r"https://[2001:db8::1%secret\path]:443/sub"),
        "https://***/"
    );
    assert_eq!(
        mask_url("https://[2001:db8::1%251]:443/sub"),
        "https://[2001:db8::1]/***"
    );
}

#[test]
fn atomic_io_writes_utf8_no_bom_maintains_backup_and_leaves_no_tmp_files() {
    let dir = tempdir().unwrap();
    let f = dir.path().join("atomic_test.json");

    write_file_atomic_utf8(&f, r#"{"v":1}"#, true).unwrap();
    let b1 = fs::read(&f).unwrap();
    assert!(!(b1.len() >= 3 && b1[0] == 0xEF && b1[1] == 0xBB && b1[2] == 0xBF));
    assert_eq!(String::from_utf8(b1).unwrap(), r#"{"v":1}"#);

    write_file_atomic_utf8(&f, r#"{"v":2}"#, true).unwrap();
    assert_eq!(fs::read_to_string(&f).unwrap(), r#"{"v":2}"#);
    let bak = dir.path().join("atomic_test.json.bak");
    assert!(bak.exists());
    assert_eq!(fs::read_to_string(&bak).unwrap(), r#"{"v":1}"#);

    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(leftovers.is_empty(), "leftover tmp files: {leftovers:?}");
}

#[test]
fn atomic_io_rejects_empty_path() {
    let res = write_file_atomic_utf8(Path::new(""), "hello", false);
    assert!(res.is_err());
}

#[test]
fn read_with_backup_fallback_recovers_on_corrupted_or_missing_primary_and_strips_bom() {
    let dir = tempdir().unwrap();
    let f = dir.path().join("recover.json");

    write_file_atomic_utf8(&f, r#"{"v":1}"#, true).unwrap();
    write_file_atomic_utf8(&f, r#"{"v":2}"#, true).unwrap();

    // Corrupt primary -> recover .bak
    fs::write(&f, "{corrupted_json").unwrap();
    assert_eq!(
        read_text_with_backup_fallback(&f, true).as_deref(),
        Some(r#"{"v":1}"#)
    );

    // Delete primary -> recover .bak
    fs::remove_file(&f).unwrap();
    assert_eq!(
        read_text_with_backup_fallback(&f, true).as_deref(),
        Some(r#"{"v":1}"#)
    );

    // BOM + NUL bytes trimmed on valid primary
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(br#"{"v":3}"#);
    with_bom.push(0x00);
    fs::write(&f, with_bom).unwrap();
    assert_eq!(
        read_text_with_backup_fallback(&f, true).as_deref(),
        Some(r#"{"v":3}"#)
    );
}

#[test]
fn state_and_subscriptions_roundtrip_and_recover_from_corrupt_primary() {
    let dir = tempdir().unwrap();
    let state_path = dir.path().join("state.json");

    let st1 = DaemonState {
        bypass_ru: false,
        full_vpn: true,
        ..Default::default()
    };
    save_state_file(&state_path, &st1).unwrap();

    let st2 = DaemonState {
        bypass_ru: true,
        full_vpn: false,
        ..Default::default()
    };
    save_state_file(&state_path, &st2).unwrap();

    fs::write(&state_path, "{broken").unwrap();
    let recovered = load_state_file(&state_path).expect("recover state from .bak");
    assert!(!recovered.bypass_ru);
    assert!(recovered.full_vpn);
    assert_eq!(recovered.profile_epoch, 3);

    let subs_path = dir.path().join("subscriptions.json");
    let subs = SubscriptionsFile {
        subscriptions: vec![SubscriptionRecord {
            id: "s1".into(),
            name: "Main".into(),
            url: "https://example.com/sub".into(),
            updated_at: "2026-12-24 16:00".into(),
            excluded_keys: vec!["deadbeef0001".into()],
            raw_uris: vec!["vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls#DE".into()],
        }],
    };
    save_subscriptions_file(&subs_path, &subs).unwrap();
    let loaded_subs = load_subscriptions_file(&subs_path).expect("load subscriptions");
    assert_eq!(loaded_subs, subs);
}

#[test]
fn backup_status_flag_and_schema_mismatch_recovery_work() {
    let dir = tempdir().unwrap();
    let st_path = dir.path().join("state.json");

    let st1 = DaemonState {
        full_vpn: true,
        ..Default::default()
    };
    save_state_file(&st_path, &st1).unwrap();
    assert_eq!(
        read_text_with_backup_status(&st_path, true).map(|(_, bak)| bak),
        Some(false)
    );

    let st2 = DaemonState {
        full_vpn: false,
        ..Default::default()
    };
    save_state_file(&st_path, &st2).unwrap();

    // Syntactically valid JSON, but wrong field type for bypass_ru -> must fall back to .bak!
    fs::write(&st_path, r#"{"bypass_ru":"wrong_type"}"#).unwrap();
    let recovered = load_state_file(&st_path).expect("recover from .bak on schema mismatch");
    assert!(recovered.full_vpn);

    // Corrupted JSON syntax -> read_text_with_backup_status reports recovered_from_backup = true
    fs::write(&st_path, "{broken").unwrap();
    let (_, from_bak) = read_text_with_backup_status(&st_path, true).unwrap();
    assert!(from_bak);

    // Legacy extra keys (e.g., ai_proxy_enabled) deserialize cleanly
    let legacy = r#"{"autostart_vpn":false,"ai_proxy_enabled":true,"apps":[]}"#;
    let parsed: DaemonState = serde_json::from_str(legacy).expect("ignore legacy fields");
    assert!(!parsed.autostart_vpn);
    assert!(parsed.bypass_ru);
    assert_eq!(parsed.preferred_profile, "auto");
    assert_eq!(parsed.profile_epoch, 3);
    assert!(parsed.apps.is_empty());

    // Null fields & PowerShell 5.1 single-element array unwrap deserialize cleanly
    let ps_nulls = r#"{"autostart_vpn":null,"bypass_ru":null,"preferred_profile":"","profile_epoch":null,"apps":null,"ignored_exes":"chrome.exe","custom_direct_domains":null,"custom_proxy_domains":"youtube.com","network_profiles":null}"#;
    let parsed_nulls: DaemonState =
        serde_json::from_str(ps_nulls).expect("deserialize null/single-element state");
    assert!(parsed_nulls.autostart_vpn);
    assert!(parsed_nulls.bypass_ru);
    assert_eq!(parsed_nulls.preferred_profile, "auto");
    assert_eq!(parsed_nulls.profile_epoch, 3);
    assert_eq!(parsed_nulls.apps, default_apps(true));
    assert_eq!(parsed_nulls.ignored_exes, vec!["chrome.exe"]);
    assert_eq!(parsed_nulls.custom_proxy_domains, vec!["youtube.com"]);

    // Missing apps key falls back to default_apps(true)
    let parsed_empty: DaemonState = serde_json::from_str("{}").unwrap();
    assert_eq!(parsed_empty.apps, default_apps(true));

    // AppEntry & SubscriptionsFile tolerate null fields and single-item arrays
    let app_nulls: AppEntry = serde_json::from_str(
        r#"{"id":"a1","name":null,"exe":null,"mode":null,"port":null,"http_port":null,"enabled":null,"builtin":null,"domains":null,"extra_cidrs":null}"#,
    )
    .expect("AppEntry null fields");
    assert_eq!(app_nulls.mode, "proxy_env");
    assert!(app_nulls.enabled);

    // Null entries in apps, blank app ids, and null values in network_profiles are skipped cleanly
    let state_dirty_maps: DaemonState = serde_json::from_str(
        r#"{"apps":[null,{"id":"","name":"bad"},{"id":null,"name":"bad2"},{"id":"spotify","port":10811}],"network_profiles":{"wifi":null,"":"sub_1","eth":"sub_s1_abc","bad":"   "}}"#,
    )
    .expect("skip null/blank apps and network_profiles entries");
    assert_eq!(state_dirty_maps.apps.len(), 1);
    assert_eq!(state_dirty_maps.apps[0].id, "spotify");
    assert_eq!(state_dirty_maps.network_profiles.len(), 1);
    assert_eq!(
        state_dirty_maps
            .network_profiles
            .get("eth")
            .map(String::as_str),
        Some("sub_s1_abc")
    );

    // Whitespace-only paths return None on backup-aware readers
    assert!(read_text_with_backup_status(Path::new("   "), true).is_none());
    assert!(load_state_file_with_status(Path::new("   ")).is_none());

    let subs_nulls: SubscriptionsFile = serde_json::from_str(
        r#"{"subscriptions":{"id":"s1","name":null,"url":"https://a.b","updated_at":null,"excluded_keys":"k1","raw_uris":null}}"#,
    )
    .expect("SubscriptionsFile single-object + null fields");
    assert_eq!(subs_nulls.subscriptions.len(), 1);
    assert_eq!(subs_nulls.subscriptions[0].excluded_keys, vec!["k1"]);

    // Typed backup-status loaders expose recovery flag
    let (rec_st, from_bak_st) = load_state_file_with_status(&st_path).unwrap();
    assert!(from_bak_st);
    assert!(rec_st.full_vpn);

    let subs_path = dir.path().join("subs_status.json");
    save_subscriptions_file(&subs_path, &subs_nulls).unwrap();
    save_subscriptions_file(&subs_path, &SubscriptionsFile::default()).unwrap();
    fs::write(&subs_path, "{broken").unwrap();
    let (rec_subs, from_bak_subs) = load_subscriptions_file_with_status(&subs_path).unwrap();
    assert!(from_bak_subs);
    assert_eq!(rec_subs.subscriptions.len(), 1);
}

#[test]
fn atomic_io_handles_readonly_targets_cyrillic_paths_and_concurrent_writers() {
    let dir = tempdir().unwrap();
    let cyr_dir = dir.path().join("Тест Папка");
    let f = cyr_dir.join("ro.json");

    write_file_atomic_utf8(&f, r#"{"v":1}"#, true).unwrap();
    write_file_atomic_utf8(&f, r#"{"v":2}"#, true).unwrap();

    // Mark both primary and .bak read-only -> atomic write must still succeed on Windows NTFS
    let bak = cyr_dir.join("ro.json.bak");
    for p in [&f, &bak] {
        let mut perms = fs::metadata(p).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(p, perms).unwrap();
    }
    write_file_atomic_utf8(&f, r#"{"v":3}"#, true).expect("overwrite readonly target and .bak");
    assert_eq!(fs::read_to_string(&f).unwrap(), r#"{"v":3}"#);
    assert_eq!(fs::read_to_string(&bak).unwrap(), r#"{"v":2}"#);

    // Concurrent multi-thread writers + readers on NTFS
    let cf = Arc::new(dir.path().join("concurrent.json"));
    write_file_atomic_utf8(&cf, r#"{"t":0,"i":0}"#, true).unwrap();
    let mut handles = Vec::new();
    for t in 0..6 {
        let cf = Arc::clone(&cf);
        handles.push(thread::spawn(move || {
            for i in 0..25 {
                write_file_atomic_utf8(&cf, &format!(r#"{{"t":{t},"i":{i}}}"#), true)
                    .unwrap_or_else(|e| panic!("thread {t} iter {i} failed: {e}"));
            }
        }));
    }
    for r in 0..3 {
        let cf = Arc::clone(&cf);
        handles.push(thread::spawn(move || {
            for i in 0..25 {
                let raw = read_text_with_backup_fallback(&cf, true)
                    .unwrap_or_else(|| panic!("reader {r} iter {i} got None"));
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
                assert!(v.get("t").is_some() && v.get("i").is_some());
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let final_raw =
        read_text_with_backup_fallback(&cf, true).expect("valid JSON after concurrency");
    let parsed: serde_json::Value = serde_json::from_str(&final_raw).unwrap();
    assert!(parsed.get("t").is_some() && parsed.get("i").is_some());

    // Directory at primary path falls back cleanly without panicking
    let dir_target = dir.path().join("actually_a_dir");
    fs::create_dir(&dir_target).unwrap();
    assert!(read_text_with_backup_fallback(&dir_target, false).is_none());
}

#[test]
fn compiled_unitymesh_gui_parses_rust_status_and_subscriptions_json() {
    let gui_exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("payload")
        .join("UnityMeshVPN.exe");
    assert!(
        gui_exe.is_file(),
        "missing compiled GUI at {}",
        gui_exe.display()
    );

    let status = StatusResponse {
        vpn_enabled: true,
        discord_tun_enabled: true,
        autostart_vpn: true,
        bypass_ru: true,
        full_vpn: false,
        xray_running: true,
        xray_mode: "vpn".into(),
        singbox_running: true,
        socks_listening: true,
        tun_up: true,
        tun_metric: 50,
        default_route_iface: "Wi-Fi".into(),
        nrpt_active: true,
        uptime_sec: 123,
        active_profile: "sub_s1_05a1cae9076a".into(),
        active_profile_label: "🇩🇪 Германия #1".into(),
        active_port: 443,
        preferred_profile: "auto".into(),
        latency_ms: -1,
        custom_direct_domains: vec!["example.ru".into()],
        custom_proxy_domains: vec!["youtube.com".into(), "chatgpt.com".into()],
        apps: default_apps(true),
        server_host: "93.184.216.34".into(),
        starting: false,
        subscriptions_count: 1,
        total_nodes: 2,
        last_error_code: "xray_exited_early".into(),
        last_error_detail: "Ошибка запуска ядра".into(),
    };
    let status_json = serde_json::to_string(&status).unwrap();

    let node = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls#🇩🇪%20Германия",
        "s1",
    )
    .unwrap();
    let rec = SubscriptionRecord {
        id: "s1".into(),
        name: "Основная".into(),
        url: "https://SUB.Example.COM/secret?token=abc".into(),
        updated_at: "2026-12-24 16:00".into(),
        excluded_keys: vec!["deadbeef0001".into()],
        raw_uris: vec![node.uri.clone()],
    };
    let subs_resp = SubscriptionsResponse {
        subscriptions: vec![SubscriptionView::from_record(&rec, &[node])],
    };
    let subs_json = serde_json::to_string(&subs_resp).unwrap();

    let status_parsed: StatusResponse =
        serde_json::from_str(&status_json).expect("deserialize StatusResponse");
    assert!(status_parsed.vpn_enabled);
    assert_eq!(status_parsed.uptime_sec, 123);
    assert_eq!(status_parsed.latency_ms, -1);
    assert_eq!(status_parsed.active_profile_label, "🇩🇪 Германия #1");
    assert_eq!(status_parsed.last_error_code, "xray_exited_early");
    assert_eq!(status_parsed.last_error_detail, "Ошибка запуска ядра");
    assert_eq!(status_parsed.apps.len(), 4);
    assert_eq!(status_parsed.custom_proxy_domains.len(), 2);

    let subs_parsed: SubscriptionsResponse =
        serde_json::from_str(&subs_json).expect("deserialize SubscriptionsResponse");
    assert_eq!(subs_parsed.subscriptions.len(), 1);
    assert_eq!(
        subs_parsed.subscriptions[0].url_masked,
        "https://sub.example.com/***"
    );
    assert_eq!(subs_parsed.subscriptions[0].excluded_count, 1);
    assert_eq!(subs_parsed.subscriptions[0].total_count, 2);
    assert_eq!(subs_parsed.subscriptions[0].nodes.len(), 1);
    assert_eq!(subs_parsed.subscriptions[0].nodes[0].country, "DE");

    // Verify deployed native Rust GUI binary responds cleanly to --self-check
    let out = Command::new(&gui_exe)
        .arg("--self-check")
        .output()
        .expect("spawn native UnityMeshVPN.exe --self-check");
    assert!(
        out.status.success(),
        "UnityMeshVPN.exe --self-check failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let sc: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("parse GUI self-check JSON");
    assert_eq!(sc["ok"], true);
}

#[test]
fn domain_type_aliases_match_step4_contract_names() {
    let node: SubNode = parse_subscription_uri(
        "trojan://pass123@example.org:443?sni=example.org#TR1",
        "sub1",
    )
    .expect("SubNode alias");
    let sub: Subscription = Subscription {
        id: "sub1".into(),
        name: "Primary".into(),
        url: "https://example.org/sub".into(),
        updated_at: "2026-12-24 16:00".into(),
        excluded_keys: Vec::new(),
        raw_uris: vec![node.uri.clone()],
    };
    let view = SubscriptionView::from_record(&sub, &[node]);
    assert_eq!(view.nodes.len(), 1);
    assert_eq!(view.url_masked, "https://example.org/***");

    let status: DaemonStatus = StatusResponse {
        vpn_enabled: false,
        discord_tun_enabled: true,
        autostart_vpn: true,
        bypass_ru: true,
        full_vpn: false,
        xray_running: false,
        xray_mode: "stopped".into(),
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
        preferred_profile: "auto".into(),
        latency_ms: -1,
        custom_direct_domains: Vec::new(),
        custom_proxy_domains: Vec::new(),
        apps: default_apps(true),
        server_host: String::new(),
        starting: false,
        subscriptions_count: 1,
        total_nodes: 1,
        last_error_code: String::new(),
        last_error_detail: String::new(),
    };
    let val = serde_json::to_value(&status).expect("serialize DaemonStatus alias");
    assert_eq!(val["preferred_profile"], "auto");
    assert_eq!(val["latency_ms"], -1);
}

#[test]
fn atomic_io_preserves_healthy_backup_when_primary_is_corrupt() {
    use unitymesh_core::atomic_io::write_file_atomic_utf8;
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("state.json");
    let bak = tmp.path().join("state.json.bak");

    write_file_atomic_utf8(&target, r#"{"ok":1}"#, true).unwrap();
    write_file_atomic_utf8(&target, r#"{"ok":2}"#, true).unwrap();
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), r#"{"ok":1}"#);

    // Simulate corrupt primary JSON and verify saving recovered JSON does NOT overwrite healthy .bak
    std::fs::write(&target, b"{TRUNCATED").unwrap();
    write_file_atomic_utf8(&target, r#"{"ok":3}"#, true).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), r#"{"ok":3}"#);
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), r#"{"ok":1}"#);
}
