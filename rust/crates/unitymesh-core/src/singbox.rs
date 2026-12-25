use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde_json::{json, Map, Value};

use crate::domains::{
    is_safe_extra_cidr, parse_clean_domains, parse_domain_list, resolve_custom_app_preset,
    ANTIGRAVITY_CORE_DOMAINS, DISCORD_DOMAINS, DISCORD_VOICE_CIDRS, ROBLOX_CDN_DOMAINS,
    SPOTIFY_DOMAINS, TELEGRAM_CIDRS, TELEGRAM_DOMAINS, TELEGRAM_IPV6_CIDRS,
};
use crate::error::CoreError;
use crate::models::{DaemonState, NodeProtocolDetails, SubscriptionNode, TunPlan};
use crate::uri::is_blocked_node_host;

pub struct SingBoxRuntimeParams<'a> {
    pub plan: &'a TunPlan,
    pub state: &'a DaemonState,
    pub local_dns_ip: &'a str,
    pub cache_db_path: &'a str,
    pub vpn_server_host: Option<&'a str>,
    pub active_profile_host: Option<&'a str>,
    pub resolved_server_ipv4s: &'a [String],
    pub resolved_spotify_cidrs: &'a [String],
}

/// Case-insensitive append deduplication matching PowerShell's `-notcontains` operator.
fn push_unique(vec: &mut Vec<String>, item: String) {
    let exists = if item.is_ascii() {
        vec.iter()
            .any(|existing| existing.eq_ignore_ascii_case(&item))
    } else {
        let item_low = item.to_lowercase();
        vec.iter()
            .any(|existing| existing.to_lowercase() == item_low)
    };
    if !exists {
        vec.push(item);
    }
}

fn is_truthy_param(val: Option<&String>) -> bool {
    val.is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true"))
}

pub fn build_hy2_outbound(node: &SubscriptionNode, tag: &str) -> Result<Value, CoreError> {
    if !node.is_sub || node.network != "hy2_udp" {
        return Err(CoreError::InvalidOutbound(
            "node is not a hysteria2 subscription profile".into(),
        ));
    }
    if node.port == 0 || is_blocked_node_host(&node.host) {
        return Err(CoreError::InvalidOutbound(
            "invalid hysteria2 host or port".into(),
        ));
    }
    let NodeProtocolDetails::Standard { user, query } = &node.details else {
        return Err(CoreError::InvalidOutbound(
            "invalid hysteria2 details".into(),
        ));
    };
    if user.trim().is_empty() {
        return Err(CoreError::InvalidOutbound(
            "empty hysteria2 password".into(),
        ));
    }

    let sni = query
        .get("sni")
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .unwrap_or(&node.host);
    let is_insecure =
        is_truthy_param(query.get("insecure")) || is_truthy_param(query.get("allowinsecure"));

    let mut tls_obj = Map::new();
    tls_obj.insert("enabled".to_string(), json!(true));
    tls_obj.insert("server_name".to_string(), json!(sni));
    tls_obj.insert("alpn".to_string(), json!(["h3"]));
    if is_insecure {
        tls_obj.insert("insecure".to_string(), json!(true));
    }

    let mut ob = Map::new();
    ob.insert("type".to_string(), json!("hysteria2"));
    ob.insert("tag".to_string(), json!(tag));
    ob.insert("server".to_string(), json!(node.host));
    ob.insert("server_port".to_string(), json!(node.port));
    ob.insert("up_mbps".to_string(), json!(100));
    ob.insert("down_mbps".to_string(), json!(200));
    ob.insert("password".to_string(), json!(user));
    ob.insert("tls".to_string(), Value::Object(tls_obj));

    let obfs_type = query
        .get("obfs")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let obfs_pwd = query.get("obfs-password").map(String::as_str).unwrap_or("");
    if obfs_type == "salamander" && !obfs_pwd.trim().is_empty() {
        ob.insert(
            "obfs".to_string(),
            json!({"type": "salamander", "password": obfs_pwd}),
        );
    }

    Ok(Value::Object(ob))
}

pub fn build_hy2_config(
    node: &SubscriptionNode,
    socks_port: u16,
    http_port: u16,
) -> Result<Value, CoreError> {
    if socks_port == 0 && http_port == 0 {
        return Err(CoreError::InvalidConfig(
            "hy2 config requires at least one inbound port".into(),
        ));
    }
    let mut inbounds = Vec::new();
    if socks_port > 0 {
        inbounds.push(json!({
            "type": "socks",
            "tag": "socks-in",
            "listen": "127.0.0.1",
            "listen_port": socks_port
        }));
    }
    if http_port > 0 {
        inbounds.push(json!({
            "type": "http",
            "tag": "http-in",
            "listen": "127.0.0.1",
            "listen_port": http_port
        }));
    }
    let hy2_ob = build_hy2_outbound(node, "hy2")?;
    Ok(json!({
        "log": {"level": "warn"},
        "inbounds": inbounds,
        "outbounds": [hy2_ob],
        "route": {"final": "hy2"}
    }))
}

pub fn build_active_tun_plan(
    state: &DaemonState,
    external_nrpt: &HashSet<String>,
    antigravity_mcp_domains: &[String],
    vpn_server_host: Option<&str>,
    local_dns: Option<&str>,
) -> TunPlan {
    let app_enabled = |id: &str| {
        state
            .apps
            .iter()
            .any(|a| a.id.eq_ignore_ascii_case(id) && a.enabled)
    };
    let discord_on = app_enabled("discord");
    let serein_on = app_enabled("serein");
    let spotify_on = app_enabled("spotify");
    let telegram_on = app_enabled("telegram");
    let discord_suite_on = discord_on || serein_on;

    let direct_set: HashSet<String> = parse_domain_list(&state.custom_direct_domains)
        .into_iter()
        .collect();
    let ext_set: HashSet<String> = external_nrpt
        .iter()
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut domains = Vec::new();
    let mut procs = Vec::new();
    if discord_suite_on {
        for &d in DISCORD_DOMAINS {
            push_unique(&mut domains, d.to_string());
        }
        if discord_on {
            for &p in &[
                "Discord.exe",
                "discord.exe",
                "DiscordSystemHelper.exe",
                "DiscordPTB.exe",
                "DiscordCanary.exe",
            ] {
                push_unique(&mut procs, p.to_string());
            }
        }
        if serein_on {
            for &p in &["serein.exe", "Serein.exe"] {
                push_unique(&mut procs, p.to_string());
            }
        }
    }
    if spotify_on {
        for &d in SPOTIFY_DOMAINS {
            push_unique(&mut domains, d.to_string());
        }
        for &p in &["Spotify.exe", "spotify.exe"] {
            push_unique(&mut procs, p.to_string());
        }
    }
    if telegram_on {
        for &d in TELEGRAM_DOMAINS {
            push_unique(&mut domains, d.to_string());
        }
        for &p in &[
            "Telegram.exe",
            "telegram.exe",
            "AyuGram.exe",
            "ayugram.exe",
            "Kotatogram.exe",
            "Unigram.exe",
        ] {
            push_unique(&mut procs, p.to_string());
        }
    }

    let mut custom_domains = Vec::new();
    let mut extra_cidrs = Vec::new();
    let mut any_discord_voice = false;
    let mut any_telegram_cidrs = false;

    for a in &state.apps {
        if a.builtin || !a.enabled {
            continue;
        }
        let mut app_discord_voice = false;
        let mut app_telegram_cidrs = false;
        let preset = resolve_custom_app_preset(&a.exe);
        if let Some(ref pr) = preset {
            if pr.is_discord_fork {
                app_discord_voice = true;
                any_discord_voice = true;
            }
            if pr.is_telegram_fork {
                app_telegram_cidrs = true;
                any_telegram_cidrs = true;
            }
        }
        let mode_low = a.mode.trim().to_ascii_lowercase();
        if matches!(mode_low.as_str(), "discord_tun" | "serein_tun") {
            app_discord_voice = true;
            any_discord_voice = true;
        }

        let mut app_doms = parse_clean_domains(&a.domains);
        if app_doms.is_empty() && app_discord_voice {
            app_doms = DISCORD_DOMAINS.iter().map(|s| (*s).to_string()).collect();
        } else if app_doms.is_empty() {
            if let Some(ref pr) = preset {
                app_doms = parse_clean_domains(&pr.domains);
            }
        }

        let clean_exe = a.exe.trim().trim_matches('"');
        let leaf = clean_exe.rsplit(['\\', '/']).next().unwrap_or("");
        let leaf_low = leaf.to_ascii_lowercase();
        if leaf_low == "antigravity.exe" {
            for &ag_proc in &[
                "language_server.exe",
                "language_server_windows_x64.exe",
                "antigravity-tools.exe",
            ] {
                push_unique(&mut procs, ag_proc.to_string());
            }
            for &ag_dom in ANTIGRAVITY_CORE_DOMAINS {
                let low = ag_dom.to_ascii_lowercase();
                if !direct_set.contains(&low) && !ext_set.contains(&low) {
                    push_unique(&mut custom_domains, ag_dom.to_string());
                    push_unique(&mut domains, ag_dom.to_string());
                }
            }
            for mcp_dom in parse_domain_list(antigravity_mcp_domains) {
                let low = mcp_dom.to_ascii_lowercase();
                if !direct_set.contains(&low) && !ext_set.contains(&low) {
                    push_unique(&mut custom_domains, mcp_dom.clone());
                    push_unique(&mut domains, mcp_dom);
                }
            }
        }

        for d in &app_doms {
            let low = d.to_ascii_lowercase();
            if direct_set.contains(&low) || ext_set.contains(&low) {
                continue;
            }
            push_unique(&mut custom_domains, d.clone());
            push_unique(&mut domains, d.clone());
            if low == "discord.com" {
                app_discord_voice = true;
                any_discord_voice = true;
            }
            if low == "telegram.org" {
                app_telegram_cidrs = true;
                any_telegram_cidrs = true;
            }
        }

        let mut app_has_extra_cidrs = false;
        for tok in a
            .extra_cidrs
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        {
            let c = tok.trim();
            if !c.is_empty() && is_safe_extra_cidr(c, vpn_server_host, local_dns) {
                app_has_extra_cidrs = true;
                push_unique(&mut extra_cidrs, c.to_string());
            }
        }

        if !leaf.is_empty()
            && (!app_doms.is_empty()
                || app_has_extra_cidrs
                || app_discord_voice
                || app_telegram_cidrs
                || matches!(
                    mode_low.as_str(),
                    "proxy_env" | "chromium" | "discord_tun" | "serein_tun"
                ))
        {
            push_unique(&mut procs, leaf.to_string());
            push_unique(&mut procs, leaf_low.clone());
            if app_discord_voice && leaf_low.contains("discord") {
                push_unique(&mut procs, "DiscordSystemHelper.exe".to_string());
            }
        }
    }

    for cpd in parse_domain_list(&state.custom_proxy_domains) {
        let low = cpd.to_ascii_lowercase();
        if !direct_set.contains(&low) && !ext_set.contains(&low) {
            push_unique(&mut custom_domains, cpd.clone());
            push_unique(&mut domains, cpd);
        }
    }

    let cdn_proxy_domains: Vec<String> = ROBLOX_CDN_DOMAINS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for cdn in &cdn_proxy_domains {
        push_unique(&mut domains, cdn.clone());
    }

    let need_singbox = state.full_vpn
        || discord_on
        || serein_on
        || telegram_on
        || any_discord_voice
        || any_telegram_cidrs
        || !custom_domains.is_empty()
        || !extra_cidrs.is_empty()
        || !cdn_proxy_domains.is_empty();

    TunPlan {
        discord_on,
        serein_on,
        spotify_on,
        telegram_on,
        full_vpn: state.full_vpn,
        custom_discord_voice: any_discord_voice,
        custom_telegram_cidrs: any_telegram_cidrs,
        custom_domains,
        cdn_proxy_domains,
        extra_cidrs,
        domains,
        procs,
        need_singbox,
    }
}

pub fn tun_plan_signature(plan: &TunPlan) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        plan.full_vpn,
        plan.discord_on,
        plan.serein_on,
        plan.spotify_on,
        plan.telegram_on,
        plan.custom_discord_voice,
        plan.custom_telegram_cidrs,
        plan.custom_domains.join(","),
        plan.domains.join(","),
        plan.procs.join(","),
        plan.extra_cidrs.join(",")
    )
}

fn sanitize_local_dns_for_singbox(local_dns: &str) -> String {
    let trimmed = local_dns.trim();
    if let Ok(ip) = trimmed.parse::<Ipv4Addr>() {
        let [a, b, c, _] = ip.octets();
        if a != 0
            && a != 127
            && a < 224
            && !(a == 169 && b == 254)
            && !(a == 198 && (b == 18 || b == 19))
            && !(a == 172 && b == 20 && c == 0)
        {
            return ip.to_string();
        }
    }
    "1.1.1.1".to_string()
}

fn is_excludable_server_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a != 0 && a != 127 && !(a == 198 && (b == 18 || b == 19)) && !(a == 172 && b == 20 && c == 0)
}

fn is_excludable_server_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return false;
    }
    let b = ip.octets();
    // Already covered by route_exclude_address (fc00::/7, fe80::/10, ff00::/8)
    !((b[0] & 0xFE) == 0xFC || (b[0] == 0xFE && (b[1] & 0xC0) == 0x80) || b[0] == 0xFF)
}

pub fn build_singbox_runtime_config(params: &SingBoxRuntimeParams<'_>) -> Result<Value, CoreError> {
    let dns_ip = sanitize_local_dns_for_singbox(params.local_dns_ip);

    if params.plan.full_vpn {
        let mut exclude_addrs: Vec<String> = [
            "127.0.0.0/8",
            "10.0.0.0/8",
            "172.16.0.0/12",
            "192.168.0.0/16",
            "169.254.0.0/16",
            "224.0.0.0/4",
            "255.255.255.255/32",
            "::1/128",
            "fc00::/7",
            "fe80::/10",
            "ff00::/8",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        if dns_ip != "1.1.1.1" {
            push_unique(&mut exclude_addrs, format!("{dns_ip}/32"));
        }

        let mut srv_hosts = Vec::new();
        for cand in [params.vpn_server_host, params.active_profile_host]
            .into_iter()
            .flatten()
        {
            let ch = cand.trim().trim_matches(|c| c == '[' || c == ']');
            if !ch.is_empty() {
                push_unique(&mut srv_hosts, ch.to_string());
            }
        }

        let mut srv_domains = Vec::new();
        for sh in &srv_hosts {
            if let Ok(ip) = sh.parse::<IpAddr>() {
                match ip {
                    IpAddr::V4(v4) if is_excludable_server_ipv4(v4) => {
                        push_unique(&mut exclude_addrs, format!("{v4}/32"));
                    }
                    IpAddr::V6(v6) => {
                        if let Some(v4) = v6.to_ipv4_mapped() {
                            if is_excludable_server_ipv4(v4) {
                                push_unique(&mut exclude_addrs, format!("{v4}/32"));
                            }
                        } else if is_excludable_server_ipv6(v6) {
                            push_unique(&mut exclude_addrs, format!("{v6}/128"));
                        }
                    }
                    _ => {}
                }
            } else {
                push_unique(&mut srv_domains, sh.clone());
            }
        }
        for rip in params.resolved_server_ipv4s {
            if let Ok(v4) = rip.trim().parse::<Ipv4Addr>() {
                if is_excludable_server_ipv4(v4) {
                    push_unique(&mut exclude_addrs, format!("{v4}/32"));
                }
            }
        }

        let direct_domains_clean = parse_domain_list(&params.state.custom_direct_domains);

        let mut full_route_rules = vec![
            json!({"process_name": ["xray.exe", "sing-box.exe", "UnityMeshService.exe"], "outbound": "direct"}),
            json!({"port": 53, "action": "hijack-dns"}),
            json!({"ip_is_private": true, "outbound": "direct"}),
            json!({"port": [80, 443], "action": "sniff"}),
        ];
        if !direct_domains_clean.is_empty() {
            full_route_rules.push(json!({
                "domain_suffix": direct_domains_clean,
                "outbound": "direct"
            }));
        }

        let mut full_dns_rules = vec![json!({
            "query_type": ["AAAA", "HTTPS", "SVCB"],
            "action": "predefined",
            "rcode": "NOERROR"
        })];
        if !srv_domains.is_empty() {
            full_dns_rules.push(json!({"domain": srv_domains, "server": "dns-local"}));
        }
        if !direct_domains_clean.is_empty() {
            full_dns_rules.push(json!({
                "domain_suffix": direct_domains_clean,
                "server": "dns-local"
            }));
        }
        if params.state.bypass_ru {
            full_dns_rules.push(json!({
                "domain_suffix": [".ru", ".su", ".xn--p1ai"],
                "server": "dns-local"
            }));
        }

        return Ok(json!({
            "log": {"level": "warn", "timestamp": true},
            "experimental": {
                "cache_file": {
                    "enabled": true,
                    "path": params.cache_db_path,
                    "store_fakeip": false
                }
            },
            "dns": {
                "servers": [
                    {"tag": "dns-remote", "type": "https", "server": "1.1.1.1", "server_port": 443, "path": "/dns-query", "detour": "proxy"},
                    {"tag": "dns-local", "type": "udp", "server": dns_ip, "server_port": 53}
                ],
                "rules": full_dns_rules,
                "final": "dns-remote",
                "independent_cache": true
            },
            "inbounds": [{
                "type": "tun",
                "tag": "tun-in",
                "interface_name": "unitymesh-discord",
                "address": ["172.20.0.1/30", "fdfe:dcba:9876::1/126"],
                "mtu": 1400,
                "auto_route": true,
                "strict_route": false,
                "endpoint_independent_nat": true,
                "udp_timeout": "5m",
                "route_address": ["0.0.0.0/1", "128.0.0.0/1", "::/1", "8000::/1"],
                "route_exclude_address": exclude_addrs,
                "stack": "system"
            }],
            "outbounds": [
                {"type": "socks", "tag": "proxy", "server": "127.0.0.1", "server_port": 10812},
                {"type": "direct", "tag": "direct"}
            ],
            "route": {
                "auto_detect_interface": true,
                "default_domain_resolver": "dns-local",
                "final": "proxy",
                "rules": full_route_rules
            }
        }));
    }

    // Split-TUN mode
    let mut route_addrs = vec!["172.20.0.2/32".to_string(), "198.18.0.0/15".to_string()];
    if params.plan.discord_on || params.plan.serein_on || params.plan.custom_discord_voice {
        for &c in DISCORD_VOICE_CIDRS {
            push_unique(&mut route_addrs, c.to_string());
        }
    }
    if params.plan.telegram_on || params.plan.custom_telegram_cidrs {
        for &c in TELEGRAM_CIDRS {
            push_unique(&mut route_addrs, c.to_string());
        }
        for &c6 in TELEGRAM_IPV6_CIDRS {
            push_unique(&mut route_addrs, c6.to_string());
        }
    }
    if params
        .plan
        .domains
        .iter()
        .any(|d| d.eq_ignore_ascii_case("spotify.com"))
    {
        push_unique(&mut route_addrs, "35.186.224.0/24".to_string());
        push_unique(&mut route_addrs, "104.199.64.0/22".to_string());
        for sp_cidr in params.resolved_spotify_cidrs {
            if is_safe_extra_cidr(sp_cidr, params.vpn_server_host, Some(&dns_ip)) {
                push_unique(&mut route_addrs, sp_cidr.clone());
            }
        }
    }
    for ecidr in &params.plan.extra_cidrs {
        if is_safe_extra_cidr(ecidr, params.vpn_server_host, Some(&dns_ip)) {
            push_unique(&mut route_addrs, ecidr.clone());
        }
    }

    let mut route_rules = vec![
        json!({"process_name": ["xray.exe", "sing-box.exe"], "outbound": "direct"}),
        json!({"port": 53, "action": "hijack-dns"}),
        json!({"port": [80, 443], "action": "sniff"}),
    ];
    if !params.plan.cdn_proxy_domains.is_empty() {
        route_rules.push(json!({
            "domain_suffix": params.plan.cdn_proxy_domains,
            "outbound": "proxy"
        }));
    }
    if !params.plan.custom_domains.is_empty() {
        route_rules.push(json!({
            "domain_suffix": params.plan.custom_domains,
            "outbound": "proxy"
        }));
    }
    if !params.plan.procs.is_empty() {
        route_rules.push(json!({
            "process_name": params.plan.procs,
            "outbound": "proxy"
        }));
    }
    if params.plan.discord_on {
        route_rules.push(json!({
            "process_path_regex": [r"(?i)\\Discord(PTB|Canary)?\\Update\.exe$"],
            "outbound": "proxy"
        }));
    }

    let mut dns_rules = Vec::new();
    if !params.plan.domains.is_empty() {
        dns_rules.push(json!({
            "domain_suffix": params.plan.domains,
            "query_type": ["A"],
            "server": "dns-fakeip"
        }));
        dns_rules.push(json!({
            "domain_suffix": params.plan.domains,
            "query_type": ["AAAA", "HTTPS", "SVCB"],
            "action": "predefined",
            "rcode": "NOERROR"
        }));
    }
    if params.state.bypass_ru {
        dns_rules.push(json!({
            "domain_suffix": [".ru", ".su", ".xn--p1ai"],
            "server": "dns-local"
        }));
    }

    Ok(json!({
        "log": {"level": "warn", "timestamp": true},
        "experimental": {
            "cache_file": {
                "enabled": true,
                "path": params.cache_db_path,
                "store_fakeip": true
            }
        },
        "dns": {
            "servers": [
                {"tag": "dns-fakeip", "type": "fakeip", "inet4_range": "198.18.0.0/15"},
                {"tag": "dns-remote", "type": "https", "server": "1.1.1.1", "server_port": 443, "path": "/dns-query", "detour": "proxy"},
                {"tag": "dns-local", "type": "udp", "server": dns_ip, "server_port": 53}
            ],
            "rules": dns_rules,
            "final": "dns-remote",
            "independent_cache": true
        },
        "inbounds": [{
            "type": "tun",
            "tag": "tun-in",
            "interface_name": "unitymesh-discord",
            "address": ["172.20.0.1/30", "fdfe:dcba:9876::1/126"],
            "mtu": 1400,
            "auto_route": true,
            "strict_route": false,
            "endpoint_independent_nat": true,
            "udp_timeout": "5m",
            "route_address": route_addrs,
            "stack": "system"
        }],
        "outbounds": [
            {"type": "socks", "tag": "proxy", "server": "127.0.0.1", "server_port": 10812},
            {"type": "direct", "tag": "direct"}
        ],
        "route": {
            "auto_detect_interface": true,
            "default_domain_resolver": "dns-local",
            "final": "direct",
            "rules": route_rules
        }
    }))
}
