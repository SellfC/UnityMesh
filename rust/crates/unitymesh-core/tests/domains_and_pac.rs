use std::net::Ipv4Addr;

use sha2::{Digest, Sha256};
use unitymesh_core::domains::{
    build_pac_script, chromium_proxy_bypass_list, desired_chromium_proxy_policy,
    gecko_no_proxies_on, ipv4_in_cidr, is_safe_extra_cidr, is_valid_pac_port, parse_clean_domains,
    resolve_browser_spec, resolve_custom_app_preset, sanitize_pac_bypass_domains,
};

#[test]
fn pac_script_matches_ps_golden_sha256_and_never_uses_dns_resolve_or_ai_bypass() {
    let domains = vec![
        "custom-direct.example".to_string(),
        "example.org".to_string(),
        "CUSTOM-DIRECT.EXAMPLE.".to_string(),
        "bad domain!".to_string(),
    ];
    let pac = build_pac_script(10821, &domains);
    assert_eq!(pac.len(), 938);

    let digest = Sha256::digest(pac.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "ee2b1af5b2d1943d5772f3b0dbd0f83389b10e7910b14901161d4e3ea9f6c25c"
    );
    assert!(!pac.contains("dnsResolve"));
    assert!(!pac.contains("gemini.google.com"));
    assert!(!pac.contains("chatgpt.com"));
    assert!(!pac.contains("claude.ai"));
    assert!(is_valid_pac_port(10808));
    assert!(is_valid_pac_port(10899));
    assert!(!is_valid_pac_port(80));
    assert!(!is_valid_pac_port(10807));
    assert!(!is_valid_pac_port(10900));
}

#[test]
fn browser_proxy_policies_match_ps_golden_and_never_bypass_ai_hosts() {
    assert_eq!(
        chromium_proxy_bypass_list(','),
        "localhost,127.0.0.1,127.0.0.0/8,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12,<local>"
    );
    assert_eq!(
        chromium_proxy_bypass_list(';'),
        "localhost;127.0.0.1;127.0.0.0/8;[::1];192.168.*;10.*;172.16.0.0/12;<local>"
    );
    assert_eq!(
        gecko_no_proxies_on(),
        "localhost, 127.0.0.1, 127.0.0.0/8, 192.168.0.0/16, 10.0.0.0/8, 172.16.0.0/12"
    );
    assert_eq!(
        desired_chromium_proxy_policy(10820, false).as_deref(),
        Some(
            r#"{"ProxyMode":"fixed_servers","ProxyServer":"socks5://127.0.0.1:10820","ProxyBypassList":"localhost,127.0.0.1,127.0.0.0/8,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12,<local>"}"#
        )
    );
    assert_eq!(desired_chromium_proxy_policy(0, false), None);

    for ai in [
        "chatgpt.com",
        "gemini.google.com",
        "claude.ai",
        "labs.google",
    ] {
        assert!(!chromium_proxy_bypass_list(',').contains(ai));
        assert!(!gecko_no_proxies_on().contains(ai));
    }
}

#[test]
fn parse_clean_domains_normalizes_urls_ports_dedupes_and_rejects_invalid() {
    let parsed = parse_clean_domains(
        "https://YouTube.COM:443/watch?v=1, .chatgpt.com; invalid localhost foo..bar 1.2.3.4 youtube.com",
    );
    assert_eq!(parsed, vec!["youtube.com", "chatgpt.com", "1.2.3.4"]);
    assert_eq!(
        sanitize_pac_bypass_domains(&[
            " .Example.COM. ".into(),
            "bad/path".into(),
            "example.com".into()
        ]),
        vec!["example.com"]
    );
}

#[test]
fn cidr_matching_and_safe_extra_cidr_filters_private_dns_roblox_and_vpn_server() {
    assert!(ipv4_in_cidr(
        Ipv4Addr::new(128, 116, 5, 1),
        "128.116.0.0/17"
    ));
    assert!(!ipv4_in_cidr(
        Ipv4Addr::new(128, 116, 128, 1),
        "128.116.0.0/17"
    ));
    assert!(ipv4_in_cidr(Ipv4Addr::new(1, 2, 3, 4), "0.0.0.0/0"));

    // Safe public /24 and /32
    assert!(is_safe_extra_cidr(
        "93.184.216.0/24",
        Some("45.10.20.30"),
        Some("192.168.1.1")
    ));
    assert!(is_safe_extra_cidr(
        "93.184.216.34/32",
        Some("45.10.20.30"),
        Some("192.168.1.1")
    ));

    // Blocked ranges
    for bad in [
        "93.184.0.0/16",    // prefix < 20
        "127.0.0.1/32",     // loopback
        "10.0.0.0/24",      // RFC1918
        "192.168.1.0/24",   // RFC1918
        "172.16.5.0/24",    // RFC1918
        "100.64.1.0/24",    // CGNAT
        "198.18.0.0/24",    // FakeIP
        "224.0.0.0/24",     // multicast
        "128.116.10.0/24",  // Roblox
        "1.1.1.0/24",       // Cloudflare DNS
        "8.8.8.8/32",       // Google DNS
        "77.88.8.8/32",     // Yandex DNS
        "45.10.20.99/32",   // same /24 as VPN server
        "203.0.113.5/32",   // matches local DNS below
        "1.1.0.0/20",       // /20 overlapping Cloudflare DNS 1.1.1.0/24
        "45.10.16.0/20",    // /20 overlapping VPN server 45.10.20.30/32
        "93.184.216.0/+24", // leading '+' crashes sing-box netip.ParsePrefix
        "93.184.216.0/-24",
    ] {
        assert!(
            !is_safe_extra_cidr(bad, Some("45.10.20.30"), Some("203.0.113.5")),
            "expected unsafe cidr: {bad}"
        );
    }
}

#[test]
fn resolve_browser_spec_classifies_known_browsers_and_excludes_tor_ie_webview2() {
    let chrome = resolve_browser_spec(
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        None,
    )
    .expect("chrome");
    assert_eq!(chrome.key, "chrome");
    assert_eq!(chrome.mode, "chromium_policy");
    assert_eq!(chrome.policy_key, r"HKLM:\SOFTWARE\Policies\Google\Chrome");

    let edge = resolve_browser_spec(
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        None,
    )
    .expect("edge");
    assert_eq!(edge.key, "msedge");
    assert_eq!(edge.mode, "chromium_policy");

    let zen = resolve_browser_spec(r"C:\Program Files\Zen Browser\zen.exe", None).expect("zen");
    assert_eq!(zen.key, "zen");
    assert_eq!(zen.mode, "gecko");
    assert_eq!(zen.gecko_rel, r"zen\Profiles");

    let opera_gx = resolve_browser_spec(
        r"C:\Users\u\AppData\Local\Programs\Opera GX\opera.exe",
        None,
    )
    .expect("operagx");
    assert_eq!(opera_gx.key, "operagx");
    assert_eq!(opera_gx.mode, "chromium_lnk");

    assert!(resolve_browser_spec(r"C:\Tor Browser\Browser\firefox.exe", None).is_none());
    assert!(resolve_browser_spec("C:/Tor Browser/Browser/firefox.exe", None).is_none());
    assert_eq!(
        resolve_browser_spec(
            "C:/Program Files/Google/Chrome/Application/chrome.exe",
            None
        )
        .unwrap()
        .key,
        "chrome"
    );
    assert!(resolve_browser_spec(r"C:\Windows\System32\msedgewebview2.exe", None).is_none());
    assert!(
        resolve_browser_spec(r"C:\Program Files\Internet Explorer\iexplore.exe", None).is_none()
    );
    assert!(resolve_browser_spec(r"C:\Apps\custom.exe", None).is_none());
    let cyr_fb = resolve_browser_spec(r"C:\Программы\Browser\my.exe", Some("My Browser"))
        .expect("cyrillic fallback browser");
    assert_eq!(cyr_fb.key, r"c:\программы\browser\my.exe");
}

#[test]
fn custom_app_presets_skip_known_browsers_and_resolve_known_apps() {
    assert!(
        resolve_custom_app_preset(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
            .is_none()
    );
    assert!(resolve_custom_app_preset(
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
    )
    .is_none());

    let cursor = resolve_custom_app_preset(r"C:\Users\u\AppData\Local\Programs\cursor\Cursor.exe")
        .expect("cursor preset");
    assert!(cursor.domains.contains("cursor.com"));
    assert!(!cursor.is_discord_fork);

    let vesktop = resolve_custom_app_preset(r"C:\Apps\Vesktop\vesktop.exe").expect("vesktop");
    assert!(vesktop.is_discord_fork);
    assert!(vesktop.domains.contains("discord.com"));

    let ayu = resolve_custom_app_preset(r"C:\Apps\AyuGram\AyuGram.exe").expect("ayugram");
    assert!(ayu.is_telegram_fork);
    assert!(ayu.domains.contains("telegram.org"));

    let pac_empty = build_pac_script(10808, &[]);
    assert!(pac_empty.contains("var d = [];"));
    assert!(pac_empty.contains("SOCKS5 127.0.0.1:10808"));
}
