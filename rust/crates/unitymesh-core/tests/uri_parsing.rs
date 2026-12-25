use std::collections::HashMap;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use unitymesh_core::models::NodeProtocolDetails;
use unitymesh_core::uri::{
    decode_safe_base64_utf8, decode_subscription_payload, detect_node_country,
    is_blocked_node_host, is_private_host_address, is_ru_node, node_stable_key,
    parse_subscription_uri, parse_uri_query_map, rebuild_subscription_nodes,
};

#[test]
fn safe_base64_strips_bom_whitespace_and_handles_urlsafe_unpadded() {
    let bom_str = "\u{FEFF} aGVs\n bG8 ";
    assert_eq!(decode_safe_base64_utf8(bom_str).as_deref(), Some("hello"));
    assert_eq!(decode_safe_base64_utf8("aGVsbG8").as_deref(), Some("hello"));
    assert_eq!(decode_safe_base64_utf8("").as_deref(), None);
}

#[test]
fn parse_subscription_uri_matches_ps_golden_keys_and_fields() {
    let vless = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Test",
        "sub1",
    )
    .expect("parse vless");
    assert_eq!(vless.key, "05a1cae9076a");
    assert_eq!(vless.id, "sub_sub1_05a1cae9076a");
    assert_eq!(vless.scheme, "vless");
    assert_eq!(vless.network, "sub_xray");
    assert_eq!(vless.host, "93.184.216.34");
    assert_eq!(vless.port, 443);
    assert_eq!(vless.country, "DE");
    assert!(!vless.is_ru);
    assert_eq!(vless.name, "DE Test");

    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let reality_uri = format!(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=reality&pbk={pbk}&sid=a1b2&sni=www.cloudflare.com&fp=firefox&flow=xtls-rprx-vision#FI%20Helsinki"
    );
    let reality = parse_subscription_uri(&reality_uri, "sub1").expect("parse reality");
    assert_eq!(reality.key, "f0b36bc867f8");
    assert_eq!(reality.country, "FI");

    let trojan = parse_subscription_uri(
        "trojan://pass123@example.org:443?sni=example.org#TR1",
        "sub1",
    )
    .expect("parse trojan");
    assert_eq!(trojan.key, "a377b1291557");
    assert_eq!(trojan.scheme, "trojan");

    let vm_json = r#"{"v":"2","ps":"VM6","add":"[2001:db8::1]","port":"443","id":"11111111-2222-3333-4444-555555555555","aid":"0","net":"ws","tls":"tls","path":"/ws","host":"ws.example.com"}"#;
    let vm_uri = format!("vmess://{}", STANDARD.encode(vm_json));
    let vmess = parse_subscription_uri(&vm_uri, "sub1").expect("parse vmess");
    assert_eq!(vmess.key, "05273c7e9d2a");
    assert_eq!(vmess.host, "2001:db8::1");
    assert_eq!(vmess.port, 443);

    let ss_cred = STANDARD.encode("aes-256-gcm:sec@ret");
    let ss_uri = format!("ss://{ss_cred}@example.net:8388/?plugin=obfs-local#SS1");
    let ss = parse_subscription_uri(&ss_uri, "sub1").expect("parse ss");
    assert_eq!(ss.key, "5f250bbfe584");
    assert_eq!(ss.host, "example.net");
    assert_eq!(ss.port, 8388);
    if let NodeProtocolDetails::Standard { user, .. } = &ss.details {
        assert_eq!(user, "aes-256-gcm:sec@ret");
    } else {
        panic!("expected standard SS details");
    }

    let hy2 = parse_subscription_uri(
        "hysteria2://mypw@93.184.216.34:8443/?insecure=1&obfs=salamander&obfs-password=a@b&sni=hy2.example.com#HY1",
        "sub1",
    )
    .expect("parse hy2");
    assert_eq!(hy2.key, "16e39ef65e63");
    assert_eq!(hy2.scheme, "hysteria2");
    assert_eq!(hy2.network, "hy2_udp");
    if let NodeProtocolDetails::Standard { query, .. } = &hy2.details {
        assert_eq!(query.get("insecure").map(String::as_str), Some("1"));
        assert_eq!(query.get("obfs-password").map(String::as_str), Some("a@b"));
    } else {
        panic!("expected standard hy2 details");
    }

    // hy2:// alias normalizes to hysteria2
    let hy2_alias = parse_subscription_uri("hy2://mypw@93.184.216.34:8443#Alias", "sub1")
        .expect("parse hy2 alias");
    assert_eq!(hy2_alias.scheme, "hysteria2");
    assert_eq!(hy2_alias.network, "hy2_udp");
}

#[test]
fn ssrf_guard_blocks_loopback_unspecified_localhost_and_allows_public_hosts() {
    for blocked in [
        "",
        "   ",
        "127.0.0.1",
        "127.65.71.1",
        "::1",
        "[::1]",
        "::ffff:127.0.0.1",
        "0.0.0.0",
        "0",
        "0.1.2.3",
        "::",
        "::%1",
        "::1%1",
        "::1%251",
        "[::1%lo]",
        "::ffff:0.0.0.0",
        "::ffff:127.0.0.1%1",
        "::127.0.0.1",
        "[::127.0.0.1]",
        "::0.1.2.3",
        "[ 127.0.0.1 ]",
        "[ ::1 ]",
        "127.1",
        "127.0.1",
        "2130706433",
        "0x7f000001",
        "0177.0.0.1",
        "localhost",
        "LOCALHOST.",
        "api.localhost",
        "169.254.169.254",
        "224.0.0.1",
        "255.255.255.255",
        "fe80::1",
        "ff02::1",
        "::ffff:0:127.0.0.1",
        "64:ff9b::127.0.0.1",
        "64:ff9b::169.254.169.254",
        "example.com\r\n",
        "evil host",
        "fe80::1%eth0;bad",
    ] {
        assert!(is_blocked_node_host(blocked), "should block {blocked}");
    }
    for allowed in [
        "93.184.216.34",
        "example.com",
        "2001:db8::1",
        "192.168.1.5",
        "127.example.com",
    ] {
        assert!(!is_blocked_node_host(allowed), "should allow {allowed}");
    }

    // URI with loopback or invalid port must be rejected
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@127.0.0.1:443?security=tls#Loop",
        "sub1"
    )
    .is_none());
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:0?security=tls#ZeroPort",
        "sub1"
    )
    .is_none());
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:70000?security=tls#BigPort",
        "sub1"
    )
    .is_none());
    // Info arrow remark dropped
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=tls#⬇️%20Traffic",
        "sub1"
    )
    .is_none());
}

#[test]
fn private_host_detection_covers_rfc1918_link_local_ula_and_mapped_ipv6() {
    for priv_ip in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "172.31.255.254",
        "192.168.1.1",
        "169.254.1.1",
        "::1",
        "fc00::1",
        "fd12::1",
        "fe80::1",
        "fe80::1%5",
        "::ffff:10.0.0.5",
        "10.1",
        "[192.168.0.10]",
    ] {
        assert!(
            is_private_host_address(priv_ip),
            "expected private: {priv_ip}"
        );
    }
    for pub_host in [
        "93.184.216.34",
        "172.32.0.1",
        "2606:4700:4700::1111",
        "example.com",
    ] {
        assert!(
            !is_private_host_address(pub_host),
            "expected non-private: {pub_host}"
        );
    }
}

#[test]
fn ru_and_country_detection_cover_flags_cyrillic_and_iso_codes() {
    assert!(is_ru_node("Any", "vpn.example.ru"));
    assert!(is_ru_node("🇷🇺 Сервер", "1.2.3.4"));
    assert!(is_ru_node("Москва Быстрый", "1.2.3.4"));
    assert!(is_ru_node("МТС Канал", "1.2.3.4"));
    assert!(!is_ru_node("Trusty Node", "1.2.3.4"));

    assert_eq!(detect_node_country("Москва", true), "RU");
    assert_eq!(detect_node_country("🇳🇱 Amsterdam #1", false), "NL");
    assert_eq!(detect_node_country("Финляндия 01", false), "FI");
    assert_eq!(detect_node_country("Fast UK Server", false), "GB");
    assert_eq!(detect_node_country("Frankfurt 2", false), "DE");
    assert_eq!(detect_node_country("Mystery Node", false), "WW");
}

#[test]
fn stable_key_query_map_payload_decoding_and_rebuild_preserve_rtt_and_exclusions() {
    assert_eq!(
        node_stable_key("VLESS", "93.184.216.34", 443, "DE Test"),
        "05a1cae9076a"
    );

    let qm = parse_uri_query_map("Type=xhttp&SNI=example.com&bad=%ZZ&empty=");
    assert_eq!(qm.get("type").map(String::as_str), Some("xhttp"));
    assert_eq!(qm.get("sni").map(String::as_str), Some("example.com"));
    assert_eq!(qm.get("bad").map(String::as_str), Some("%ZZ"));

    let u1 = "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls#DE%20Test";
    let u2 = "trojan://pass123@example.org:443?sni=example.org#TR1";
    let payload_plain = format!("\u{FEFF}{u1}\r\n{u1}\n{u2}\n#comment\n");
    let payload_b64 = STANDARD.encode(&payload_plain);
    assert_eq!(decode_subscription_payload(&payload_plain).len(), 3);
    assert_eq!(decode_subscription_payload(&payload_b64).len(), 3);

    let raw_uris = vec![u1.to_string(), u1.to_string(), u2.to_string()];
    let excluded = vec!["a377b1291557".to_string()];
    let mut old_rtt = HashMap::new();
    old_rtt.insert("05a1cae9076a".to_string(), 77);
    let nodes = rebuild_subscription_nodes("sub1", &raw_uris, &excluded, &old_rtt);
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].key, "05a1cae9076a");
    assert_eq!(nodes[0].rtt_ms, 77);
}

#[test]
fn rejects_whitespace_host_and_handles_full_base64_ss_and_standard_vmess() {
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34 :443?security=tls#BadHost",
        "s1"
    )
    .is_none());

    let full_ss_body = STANDARD.encode("aes-128-gcm:pass123@93.184.216.34:8388");
    let ss =
        parse_subscription_uri(&format!("ss://{full_ss_body}#FullSS"), "s1").expect("full b64 ss");
    assert_eq!(ss.host, "93.184.216.34");
    assert_eq!(ss.port, 8388);
    if let NodeProtocolDetails::Standard { user, .. } = &ss.details {
        assert_eq!(user, "aes-128-gcm:pass123");
    } else {
        panic!("expected standard ss");
    }

    let vm_std = parse_subscription_uri(
        "vmess://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=ws&security=tls&aid=0#StdVM",
        "s1",
    )
    .expect("std vmess");
    assert_eq!(vm_std.scheme, "vmess");
    assert_eq!(vm_std.host, "93.184.216.34");

    // Partial percent-encoding alongside literal '%' and invalid UTF-8 bytes matches .NET UnescapeDataString
    let partial = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?security=tls&spx=%2Fpath%20100%#%F0%9F%87%A9%F0%9F%87%AA%20100% Fast",
        "s1",
    )
    .expect("partial percent remark");
    assert_eq!(partial.name, "🇩🇪 100% Fast");
    assert_eq!(partial.country, "DE");
    let qm_edge = parse_uri_query_map("a=%20%FF%20&b=%C3%28&c=abc%2&d=%2520");
    assert_eq!(qm_edge.get("a").map(String::as_str), Some(" %FF "));
    assert_eq!(qm_edge.get("b").map(String::as_str), Some("%C3("));
    assert_eq!(qm_edge.get("c").map(String::as_str), Some("abc%2"));
    assert_eq!(qm_edge.get("d").map(String::as_str), Some("%20"));

    // '@' in path does not hijack authority, while base64 SS userinfo with '/' still parses
    let at_path = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443/foo@bar?security=tls#AtPath",
        "s1",
    )
    .expect("@ in path");
    assert_eq!(at_path.host, "93.184.216.34");
    assert_eq!(at_path.port, 443);

    let ss_slash_cred = STANDARD.encode("aes-256-gcm:???");
    assert!(ss_slash_cred.contains('/'));
    let ss_slash = parse_subscription_uri(
        &format!("ss://{ss_slash_cred}@93.184.216.34:8388/foo@bar#SSSlash"),
        "s1",
    )
    .expect("base64 SS userinfo containing /");
    assert_eq!(ss_slash.host, "93.184.216.34");
    assert_eq!(ss_slash.port, 8388);
    if let NodeProtocolDetails::Standard { user, .. } = &ss_slash.details {
        assert_eq!(user, "aes-256-gcm:???");
    } else {
        panic!("expected standard ss details");
    }

    // VMess JSON rejects whitespace in host and accepts integer-valued float port/aid
    let bad_vm = STANDARD.encode(
        r#"{"v":"2","ps":"Bad","add":"93.184.216.34 evil","port":443,"id":"11111111-2222-3333-4444-555555555555","aid":"0","net":"tcp","tls":"tls"}"#,
    );
    assert!(parse_subscription_uri(&format!("vmess://{bad_vm}"), "s1").is_none());

    let flt_vm = STANDARD.encode(
        r#"{"v":"2","ps":"Flt","add":"93.184.216.34","port":443.0,"id":"11111111-2222-3333-4444-555555555555","aid":0.0,"net":"tcp","tls":"tls"}"#,
    );
    let flt_parsed = parse_subscription_uri(&format!("vmess://{flt_vm}"), "s1").unwrap();
    assert_eq!(flt_parsed.port, 443);

    let frac_vm = STANDARD.encode(
        r#"{"v":"2","ps":"Frac","add":"93.184.216.34","port":443.5,"id":"11111111-2222-3333-4444-555555555555","aid":0,"net":"tcp","tls":"tls"}"#,
    );
    assert!(parse_subscription_uri(&format!("vmess://{frac_vm}"), "s1").is_none());

    // Trojan/Hy2 password containing BOTH '@' and '/' parses cleanly (matching PS Parse-SubscriptionUri)
    let tr_at_slash =
        parse_subscription_uri("trojan://p@ss/word@example.org:443#TR", "s1").expect("p@ss/word");
    assert_eq!(tr_at_slash.host, "example.org");
    assert_eq!(tr_at_slash.port, 443);
    assert_eq!(tr_at_slash.key, "f7fb1f19a18f");
    if let NodeProtocolDetails::Standard { user, .. } = &tr_at_slash.details {
        assert_eq!(user, "p@ss/word");
    } else {
        panic!("expected standard trojan details");
    }

    // Invalid bracketed IPv6, backslashes in host, and SSRF localhost before path '@public:443' are rejected
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@[not-ipv6:::]:443?security=tls#Bad6",
        "s1"
    )
    .is_none());
    assert!(parse_subscription_uri(
        r"vless://11111111-2222-3333-4444-555555555555@bad\host:443?security=tls#BadSlash",
        "s1"
    )
    .is_none());
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@localhost:443/foo@93.184.216.34:443?security=tls#SsrfPath",
        "s1"
    )
    .is_none());
    assert!(parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@[::127.0.0.1]:443?security=tls#CompatLoop",
        "s1"
    )
    .is_none());
}
