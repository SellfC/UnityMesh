use std::collections::{BTreeMap, HashSet};
use std::net::Ipv4Addr;

use base64::alphabet;
use base64::engine::{GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::domains::{parse_domain_list, RU_BYPASS_DOMAINS};
use crate::error::CoreError;
use crate::models::{AppEntry, DaemonState, NodeProtocolDetails, SubscriptionNode};
use crate::uri::{is_blocked_node_host, is_private_host_address};

const LENIENT_STANDARD: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

#[derive(Debug, Clone, PartialEq)]
pub struct XrayInboundsInfo {
    pub inbounds: Vec<Value>,
    pub proxy_tags: Vec<String>,
    pub direct_tags: Vec<String>,
}

pub struct XrayRuntimeParams<'a> {
    pub vpn_on: bool,
    pub state: &'a DaemonState,
    pub active_profile: Option<&'a SubscriptionNode>,
    pub local_dns_ip: &'a str,
    pub access_log_path: &'a str,
    pub has_geosite: bool,
    pub has_geoip: bool,
}

pub fn is_valid_base64_bytes(val: &str, expected_len: usize, raw_url: bool) -> bool {
    let s = val.trim();
    if s.is_empty() {
        return false;
    }
    let normalized = if raw_url {
        if !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return false;
        }
        let mut out: String = s
            .chars()
            .map(|c| match c {
                '-' => '+',
                '_' => '/',
                other => other,
            })
            .collect();
        while out.len() % 4 != 0 {
            out.push('=');
        }
        out
    } else {
        if s.len() % 4 != 0
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        {
            return false;
        }
        s.to_string()
    };

    LENIENT_STANDARD
        .decode(normalized.as_bytes())
        .is_ok_and(|bytes| bytes.len() == expected_len)
}

fn has_malformed_percent(s: &str) -> bool {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%'
            && (i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit())
        {
            return true;
        }
    }
    false
}

fn is_valid_reality_short_id(sid: &str) -> bool {
    if sid.is_empty() {
        return true;
    }
    let len = sid.len();
    (2..=16).contains(&len) && len % 2 == 0 && sid.bytes().all(|b| b.is_ascii_hexdigit())
}

fn has_ctl_bytes(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7F)
}

fn is_vless_padding_token(tok: &str, is_first: bool) -> bool {
    let mut parts = tok.split('-');
    let (Some(a), Some(b), Some(c), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if ![a, b, c]
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|ch| ch.is_ascii_digit()))
    {
        return false;
    }
    let (Ok(va), Ok(vb), Ok(vc)) = (a.parse::<u32>(), b.parse::<u32>(), c.parse::<u32>()) else {
        return false;
    };
    if va == 0 || vb == 0 || vc == 0 {
        return false;
    }
    if is_first && vb < 35 {
        return false;
    }
    true
}

fn validate_and_normalize_vless_encryption(enc_str: &str) -> Result<String, CoreError> {
    let enc_low = enc_str.to_ascii_lowercase();
    if enc_low == "none" {
        return Ok("none".to_string());
    }
    let parts: Vec<&str> = enc_str.split('.').collect();
    if parts.len() < 4 || !parts[0].eq_ignore_ascii_case("mlkem768x25519plus") {
        return Err(CoreError::InvalidOutbound(format!(
            "unsupported vless encryption: {enc_str}"
        )));
    }
    let mode = parts[1].to_ascii_lowercase();
    let rtt = parts[2].to_ascii_lowercase();
    if !matches!(mode.as_str(), "native" | "xorpub" | "random")
        || !matches!(rtt.as_str(), "0rtt" | "1rtt")
    {
        return Err(CoreError::InvalidOutbound(format!(
            "invalid mlkem768x25519plus mode or rtt: {enc_str}"
        )));
    }
    let mut has_key = false;
    let mut seen_padding = false;
    for &tok in &parts[3..] {
        if tok.contains('-') {
            if is_vless_padding_token(tok, !seen_padding) {
                seen_padding = true;
                continue;
            }
            return Err(CoreError::InvalidOutbound(format!(
                "invalid mlkem768x25519plus padding token: {enc_str}"
            )));
        }
        // X25519 public key (32 bytes = 43 rawurl chars) or ML-KEM-768 encapsulation key
        // (1184 bytes = 1579 rawurl chars). Short keys trigger a Go panic in xray.exe.
        let is_x25519 = tok.len() == 43 && is_valid_base64_bytes(tok, 32, true);
        let is_mlkem768 = tok.len() == 1579 && is_valid_base64_bytes(tok, 1184, true);
        if is_x25519 || is_mlkem768 {
            has_key = true;
        } else {
            return Err(CoreError::InvalidOutbound(format!(
                "invalid mlkem768x25519plus key/padding token: {enc_str}"
            )));
        }
    }
    if !has_key {
        return Err(CoreError::InvalidOutbound(format!(
            "missing mlkem768x25519plus key: {enc_str}"
        )));
    }
    let rest = parts[3..].join(".");
    Ok(format!("mlkem768x25519plus.{mode}.{rtt}.{rest}"))
}

fn is_truthy_param(val: Option<&String>) -> bool {
    val.is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true"))
}

pub fn build_sub_xray_stream_settings(
    q_map: &BTreeMap<String, String>,
    default_host: &str,
    scheme: &str,
) -> Result<Value, CoreError> {
    let net_raw = q_map
        .get("type")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "tcp".to_string());
    let net = if net_raw == "raw" {
        "tcp".to_string()
    } else {
        net_raw
    };
    if !matches!(
        net.as_str(),
        "tcp" | "ws" | "grpc" | "xhttp" | "splithttp" | "httpupgrade" | "kcp"
    ) {
        return Err(CoreError::InvalidOutbound(format!(
            "unsupported stream network: {net}"
        )));
    }

    let raw_sec_param = q_map.get("security").map(|s| s.trim().to_ascii_lowercase());
    let mut sec = raw_sec_param
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("none")
        .to_string();
    if scheme == "trojan" && sec == "none" && raw_sec_param.as_deref() != Some("none") {
        sec = "tls".to_string();
    }

    if !matches!(sec.as_str(), "none" | "tls" | "reality") {
        return Err(CoreError::InvalidOutbound(format!(
            "unsupported stream security: {sec}"
        )));
    }
    if has_ctl_bytes(default_host) {
        return Err(CoreError::InvalidOutbound(
            "control character in node host".to_string(),
        ));
    }
    for k in ["path", "host", "sni", "servicename"] {
        if q_map.get(k).is_some_and(|v| has_ctl_bytes(v)) {
            return Err(CoreError::InvalidOutbound(format!(
                "control character in stream param: {k}"
            )));
        }
    }

    const VALID_FPS: &[&str] = &[
        "chrome",
        "firefox",
        "safari",
        "ios",
        "android",
        "edge",
        "360",
        "qq",
        "random",
        "randomized",
        "",
    ];
    let fp_raw = q_map
        .get("fp")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "chrome".to_string());
    let fp_val = if VALID_FPS.contains(&fp_raw.as_str()) {
        if fp_raw.is_empty() {
            "chrome".to_string()
        } else {
            fp_raw
        }
    } else {
        "chrome".to_string()
    };

    let mut ss = Map::new();
    let effective_net = if net == "splithttp" { "xhttp" } else { &net };
    ss.insert("network".to_string(), json!(effective_net));

    match effective_net {
        "ws" => {
            let mut ws = Map::new();
            let path = q_map
                .get("path")
                .filter(|s| !s.is_empty())
                .map(String::as_str)
                .unwrap_or("/");
            ws.insert("path".to_string(), json!(path));
            if let Some(h) = q_map.get("host").filter(|s| !s.is_empty()) {
                ws.insert("host".to_string(), json!(h));
            }
            ss.insert("wsSettings".to_string(), Value::Object(ws));
        }
        "grpc" => {
            let mut grpc = Map::new();
            let sn = q_map.get("servicename").map(String::as_str).unwrap_or("");
            grpc.insert("serviceName".to_string(), json!(sn));
            if q_map
                .get("mode")
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("multi"))
            {
                grpc.insert("multiMode".to_string(), json!(true));
            }
            ss.insert("grpcSettings".to_string(), Value::Object(grpc));
        }
        "xhttp" => {
            let mode_raw = q_map
                .get("mode")
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_else(|| "auto".to_string());
            let mode = if matches!(
                mode_raw.as_str(),
                "auto" | "packet-up" | "stream-up" | "stream-one"
            ) {
                mode_raw
            } else {
                "auto".to_string()
            };
            let path = q_map
                .get("path")
                .filter(|s| !s.is_empty())
                .map(String::as_str)
                .unwrap_or("/");
            let mut xh = Map::new();
            xh.insert("path".to_string(), json!(path));
            xh.insert("mode".to_string(), json!(mode));
            if let Some(h) = q_map.get("host").filter(|s| !s.is_empty()) {
                xh.insert("host".to_string(), json!(h));
            }
            ss.insert("xhttpSettings".to_string(), Value::Object(xh));
        }
        "httpupgrade" => {
            let path = q_map
                .get("path")
                .filter(|s| !s.is_empty())
                .map(String::as_str)
                .unwrap_or("/");
            let mut hu = Map::new();
            hu.insert("path".to_string(), json!(path));
            if let Some(h) = q_map.get("host").filter(|s| !s.is_empty()) {
                hu.insert("host".to_string(), json!(h));
            }
            ss.insert("httpupgradeSettings".to_string(), Value::Object(hu));
        }
        _ => {}
    }

    if sec == "reality" {
        if !matches!(effective_net, "tcp" | "grpc" | "xhttp") {
            return Err(CoreError::InvalidOutbound(format!(
                "reality unsupported on network: {effective_net}"
            )));
        }
        let pbk_val = q_map
            .get("pbk")
            .map(|s| s.trim().trim_end_matches('='))
            .unwrap_or("");
        if pbk_val.len() != 43 || !is_valid_base64_bytes(pbk_val, 32, true) {
            return Err(CoreError::InvalidOutbound(
                "invalid reality publicKey".to_string(),
            ));
        }
        let sid_val = q_map.get("sid").map(|s| s.trim()).unwrap_or("");
        if !is_valid_reality_short_id(sid_val) {
            return Err(CoreError::InvalidOutbound(
                "invalid reality shortId".to_string(),
            ));
        }
        let spx_raw = q_map
            .get("spx")
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .unwrap_or("/");
        let spx_val = if has_malformed_percent(spx_raw)
            || has_ctl_bytes(spx_raw)
            || !spx_raw.starts_with('/')
        {
            "/"
        } else {
            spx_raw
        };
        let sni = q_map
            .get("sni")
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .unwrap_or(default_host);

        ss.insert("security".to_string(), json!("reality"));
        ss.insert(
            "realitySettings".to_string(),
            json!({
                "fingerprint": fp_val,
                "serverName": sni,
                "publicKey": pbk_val,
                "shortId": sid_val,
                "spiderX": spx_val
            }),
        );
    } else if sec == "tls" {
        let sni = q_map
            .get("sni")
            .filter(|s| !s.is_empty())
            .or_else(|| q_map.get("host").filter(|s| !s.is_empty()))
            .map(String::as_str)
            .unwrap_or(default_host);
        let mut tls_set = Map::new();
        tls_set.insert("serverName".to_string(), json!(sni));
        tls_set.insert("fingerprint".to_string(), json!(fp_val));
        if let Some(alpn_raw) = q_map.get("alpn").filter(|s| !s.is_empty()) {
            let alpn_arr: Vec<String> = alpn_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !alpn_arr.is_empty() {
                tls_set.insert("alpn".to_string(), json!(alpn_arr));
            }
        }
        if is_truthy_param(q_map.get("allowinsecure")) || is_truthy_param(q_map.get("insecure")) {
            tls_set.insert("allowInsecure".to_string(), json!(true));
        }
        ss.insert("security".to_string(), json!("tls"));
        ss.insert("tlsSettings".to_string(), Value::Object(tls_set));
    }

    ss.insert(
        "sockopt".to_string(),
        json!({
            "tcpKeepAliveIdle": 15,
            "tcpKeepAliveInterval": 5,
            "tcpNoDelay": true
        }),
    );

    Ok(Value::Object(ss))
}

pub fn build_sub_xray_outbound(node: &SubscriptionNode, tag: &str) -> Result<Value, CoreError> {
    if !node.is_sub || node.network == "hy2_udp" {
        return Err(CoreError::InvalidOutbound(
            "node is not an xray subscription profile".to_string(),
        ));
    }
    if node.port == 0 || is_blocked_node_host(&node.host) {
        return Err(CoreError::InvalidOutbound(
            "node host or port is blocked/invalid".to_string(),
        ));
    }

    let scheme_low = node.scheme.to_ascii_lowercase();
    match scheme_low.as_str() {
        "vless" => {
            let NodeProtocolDetails::Standard { user, query } = &node.details else {
                return Err(CoreError::InvalidOutbound("invalid vless details".into()));
            };
            let vless_id = user.trim();
            if vless_id.is_empty() || has_ctl_bytes(vless_id) {
                return Err(CoreError::InvalidOutbound(
                    "empty or invalid vless id".into(),
                ));
            }
            let ss_obj = build_sub_xray_stream_settings(query, &node.host, "vless")?;
            let enc_str = query
                .get("encryption")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("none");
            let enc_out = validate_and_normalize_vless_encryption(enc_str)?;
            let sec_kind = ss_obj
                .get("security")
                .and_then(Value::as_str)
                .unwrap_or("none");
            if sec_kind == "none" && enc_out == "none" && !is_private_host_address(&node.host) {
                return Err(CoreError::InvalidOutbound(
                    "unencrypted public vless rejected".into(),
                ));
            }
            let mut user_obj = Map::new();
            user_obj.insert("id".to_string(), json!(vless_id));
            user_obj.insert("encryption".to_string(), json!(enc_out));
            if let Some(flow_val) = query
                .get("flow")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                let flow_low = flow_val.to_ascii_lowercase();
                let net_kind = ss_obj.get("network").and_then(Value::as_str).unwrap_or("");
                if matches!(
                    flow_low.as_str(),
                    "xtls-rprx-vision" | "xtls-rprx-vision-udp443"
                ) && net_kind == "tcp"
                    && matches!(sec_kind, "tls" | "reality")
                {
                    user_obj.insert("flow".to_string(), json!(flow_low));
                }
            }
            Ok(json!({
                "tag": tag,
                "protocol": "vless",
                "settings": {
                    "vnext": [{
                        "address": node.host,
                        "port": node.port,
                        "users": [Value::Object(user_obj)]
                    }]
                },
                "streamSettings": ss_obj
            }))
        }
        "trojan" => {
            let NodeProtocolDetails::Standard { user, query } = &node.details else {
                return Err(CoreError::InvalidOutbound("invalid trojan details".into()));
            };
            if user.trim().is_empty() {
                return Err(CoreError::InvalidOutbound("empty trojan password".into()));
            }
            let ss_obj = build_sub_xray_stream_settings(query, &node.host, "trojan")?;
            let sec_kind = ss_obj
                .get("security")
                .and_then(Value::as_str)
                .unwrap_or("none");
            if sec_kind == "none" && !is_private_host_address(&node.host) {
                return Err(CoreError::InvalidOutbound(
                    "unencrypted public trojan rejected".into(),
                ));
            }
            Ok(json!({
                "tag": tag,
                "protocol": "trojan",
                "settings": {
                    "servers": [{
                        "address": node.host,
                        "port": node.port,
                        "password": user
                    }]
                },
                "streamSettings": ss_obj
            }))
        }
        "vmess" => {
            let (q_map, vm_id, vm_aid, vm_scy) = match &node.details {
                NodeProtocolDetails::VmessJson(vm) => {
                    let mut m = BTreeMap::new();
                    m.insert("type".to_string(), vm.net.clone());
                    m.insert("security".to_string(), vm.security.clone());
                    m.insert("path".to_string(), vm.path.clone());
                    m.insert("host".to_string(), vm.host.clone());
                    m.insert("sni".to_string(), vm.sni.clone());
                    m.insert("fp".to_string(), vm.fp.clone());
                    m.insert("alpn".to_string(), vm.alpn.clone());
                    m.insert("servicename".to_string(), vm.service_name.clone());
                    m.insert("mode".to_string(), vm.mode.clone());
                    if vm.allow_insecure {
                        m.insert("allowinsecure".to_string(), "1".to_string());
                    }
                    let scy_val = if vm.scy.is_empty() {
                        "auto".to_string()
                    } else {
                        vm.scy.clone()
                    };
                    (m, vm.uuid.trim().to_string(), vm.aid, scy_val)
                }
                NodeProtocolDetails::Standard { user, query } => {
                    let aid = query
                        .get("aid")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                        .unwrap_or(0);
                    let scy = query
                        .get("scy")
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .unwrap_or_else(|| "auto".to_string());
                    (query.clone(), user.trim().to_string(), aid, scy)
                }
            };
            if vm_id.is_empty() || Uuid::parse_str(&vm_id).is_err() {
                return Err(CoreError::InvalidOutbound("invalid vmess uuid".into()));
            }
            let ss_obj = build_sub_xray_stream_settings(&q_map, &node.host, "vmess")?;
            Ok(json!({
                "tag": tag,
                "protocol": "vmess",
                "settings": {
                    "vnext": [{
                        "address": node.host,
                        "port": node.port,
                        "users": [{
                            "id": vm_id,
                            "alterId": vm_aid,
                            "security": vm_scy
                        }]
                    }]
                },
                "streamSettings": ss_obj
            }))
        }
        "ss" => {
            let NodeProtocolDetails::Standard { user, .. } = &node.details else {
                return Err(CoreError::InvalidOutbound("invalid ss details".into()));
            };
            let Some((method_raw, pass)) = user.split_once(':') else {
                return Err(CoreError::InvalidOutbound(
                    "missing method:password in ss userinfo".into(),
                ));
            };
            let method = method_raw.trim().to_ascii_lowercase();
            const VALID_SS_METHODS: &[&str] = &[
                "2022-blake3-aes-128-gcm",
                "2022-blake3-aes-256-gcm",
                "2022-blake3-chacha20-poly1305",
                "aes-256-gcm",
                "aes-128-gcm",
                "chacha20-poly1305",
                "chacha20-ietf-poly1305",
                "xchacha20-poly1305",
                "xchacha20-ietf-poly1305",
            ];
            if pass.trim().is_empty() || !VALID_SS_METHODS.contains(&method.as_str()) {
                return Err(CoreError::InvalidOutbound(format!(
                    "invalid ss cipher or empty password: {method}"
                )));
            }
            if method.starts_with("2022-blake3-") {
                let req_len = if method == "2022-blake3-aes-128-gcm" {
                    16
                } else {
                    32
                };
                for pk in pass.split(':') {
                    if !is_valid_base64_bytes(pk, req_len, false) {
                        return Err(CoreError::InvalidOutbound(
                            "invalid ss-2022 base64 psk length".into(),
                        ));
                    }
                }
            }
            Ok(json!({
                "tag": tag,
                "protocol": "shadowsocks",
                "settings": {
                    "servers": [{
                        "address": node.host,
                        "port": node.port,
                        "method": method,
                        "password": pass
                    }]
                }
            }))
        }
        other => Err(CoreError::InvalidOutbound(format!(
            "unsupported xray scheme: {other}"
        ))),
    }
}

pub fn build_xray_inbounds(apps: &[AppEntry]) -> XrayInboundsInfo {
    let mut inbounds = vec![
        json!({
            "tag": "in-singbox",
            "listen": "127.0.0.1",
            "port": 20812,
            "protocol": "socks",
            "settings": {"auth": "noauth", "udp": true, "ip": "127.0.0.1"},
            "sniffing": {"enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": true}
        }),
        json!({
            "tag": "in-diag-http",
            "listen": "127.0.0.1",
            "port": 10894,
            "protocol": "http"
        }),
    ];

    let mut seen_ports: HashSet<u16> = [20812, 10894, 10819, 10814].into_iter().collect();
    let mut seen_tags: HashSet<String> = [
        "in-singbox".to_string(),
        "in-diag-http".to_string(),
        "api-in".to_string(),
    ]
    .into_iter()
    .collect();
    let mut proxy_tags = vec!["in-singbox".to_string(), "in-diag-http".to_string()];
    let mut direct_tags = Vec::new();

    let has_10808 = apps.iter().any(|a| {
        let id = a.id.trim();
        a.port == 10808 && !id.is_empty() && !seen_tags.contains(&format!("in-{id}"))
    });
    if !has_10808 {
        seen_ports.insert(20808);
        seen_tags.insert("in-socks-default".to_string());
        inbounds.push(json!({
            "tag": "in-socks-default",
            "listen": "127.0.0.1",
            "port": 20808,
            "protocol": "socks",
            "settings": {"auth": "noauth", "udp": true, "ip": "127.0.0.1"},
            "sniffing": {"enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": true}
        }));
        proxy_tags.push("in-socks-default".to_string());
    }

    for app in apps {
        let app_id = app.id.trim();
        if app.port == 0 || app_id.is_empty() {
            continue;
        }
        if let Some(s_port) = app.port.checked_add(10000) {
            let tag_socks = format!("in-{app_id}");
            if !seen_ports.contains(&s_port) && !seen_tags.contains(&tag_socks) {
                seen_ports.insert(s_port);
                seen_tags.insert(tag_socks.clone());
                inbounds.push(json!({
                    "tag": tag_socks,
                    "listen": "127.0.0.1",
                    "port": s_port,
                    "protocol": "socks",
                    "settings": {"auth": "noauth", "udp": true, "ip": "127.0.0.1"},
                    "sniffing": {"enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": true}
                }));
                if app.enabled || app.port == 10808 {
                    proxy_tags.push(tag_socks);
                } else {
                    direct_tags.push(tag_socks);
                }
            }
        }
        if app.http_port > 0 {
            if let Some(h_port) = app.http_port.checked_add(10000) {
                let tag_http = format!("in-{app_id}-http");
                if !seen_ports.contains(&h_port) && !seen_tags.contains(&tag_http) {
                    seen_ports.insert(h_port);
                    seen_tags.insert(tag_http.clone());
                    inbounds.push(json!({
                        "tag": tag_http,
                        "listen": "127.0.0.1",
                        "port": h_port,
                        "protocol": "http",
                        "sniffing": {"enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": true}
                    }));
                    if app.enabled {
                        proxy_tags.push(tag_http);
                    } else {
                        direct_tags.push(tag_http);
                    }
                }
            }
        }
    }

    XrayInboundsInfo {
        inbounds,
        proxy_tags,
        direct_tags,
    }
}

pub fn build_xray_routing(
    state: &DaemonState,
    proxy_tags: &[String],
    direct_tags: &[String],
    include_api_rule: bool,
    has_geosite: bool,
    has_geoip: bool,
) -> Value {
    let mut rules = Vec::new();
    if include_api_rule {
        rules.push(json!({
            "ruleTag": "api-rule",
            "type": "field",
            "inboundTag": ["api-in"],
            "outboundTag": "api"
        }));
    }
    rules.push(json!({
        "type": "field",
        "ip": [
            "127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16",
            "169.254.0.0/16", "100.64.0.0/10", "::1/128", "fe80::/10", "fc00::/7"
        ],
        "outboundTag": "direct"
    }));
    if !direct_tags.is_empty() {
        rules.push(json!({
            "type": "field",
            "inboundTag": direct_tags,
            "outboundTag": "direct"
        }));
    }

    let cust_direct: Vec<String> = parse_domain_list(&state.custom_direct_domains)
        .into_iter()
        .map(|s| format!("domain:{s}"))
        .collect();
    if !cust_direct.is_empty() {
        rules.push(json!({
            "type": "field",
            "domain": cust_direct,
            "outboundTag": "direct"
        }));
    }

    if !proxy_tags.is_empty() {
        let cust_proxy: Vec<String> = parse_domain_list(&state.custom_proxy_domains)
            .into_iter()
            .map(|s| format!("domain:{s}"))
            .collect();
        if !cust_proxy.is_empty() {
            rules.push(json!({
                "type": "field",
                "inboundTag": proxy_tags,
                "domain": cust_proxy,
                "outboundTag": "proxy"
            }));
        }
    }

    if !state.full_vpn {
        rules.push(json!({
            "type": "field",
            "ip": ["128.116.0.0/17"],
            "outboundTag": "direct"
        }));
        rules.push(json!({
            "type": "field",
            "domain": ["domain:roblox.com", "domain:robloxlabs.com", "domain:rblx.co"],
            "outboundTag": "direct"
        }));
    }

    if state.bypass_ru {
        let mut ru_domains: Vec<&str> = RU_BYPASS_DOMAINS.to_vec();
        if has_geosite {
            ru_domains.push("geosite:category-ru");
            ru_domains.push("geosite:category-gov-ru");
        }
        rules.push(json!({
            "type": "field",
            "domain": ru_domains,
            "outboundTag": "direct"
        }));
        if has_geoip {
            rules.push(json!({
                "type": "field",
                "ip": ["geoip:ru"],
                "outboundTag": "direct"
            }));
        }
    }

    if !proxy_tags.is_empty() {
        rules.push(json!({
            "type": "field",
            "inboundTag": proxy_tags,
            "outboundTag": "proxy"
        }));
    }

    json!({
        "domainStrategy": "AsIs",
        "rules": rules
    })
}

fn sanitize_local_dns_for_xray(local_dns: &str) -> String {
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
    "77.88.8.8".to_string()
}

pub fn build_xray_runtime_config(params: &XrayRuntimeParams<'_>) -> Result<Value, CoreError> {
    let info = build_xray_inbounds(&params.state.apps);
    let mut inbounds = info.inbounds;

    if !params.vpn_on {
        return Ok(json!({
            "log": {"loglevel": "warning", "access": "none"},
            "inbounds": inbounds,
            "outbounds": [{"tag": "direct", "protocol": "freedom"}]
        }));
    }

    let prof = params.active_profile.ok_or(CoreError::NoActiveProfile)?;
    if !prof.is_sub {
        return Err(CoreError::NoActiveProfile);
    }

    inbounds.push(json!({
        "tag": "api-in",
        "listen": "127.0.0.1",
        "port": 10819,
        "protocol": "dokodemo-door",
        "settings": {"address": "127.0.0.1"}
    }));

    let proxy_outbound = if prof.network == "hy2_udp" {
        json!({
            "tag": "proxy",
            "protocol": "socks",
            "settings": {"servers": [{"address": "127.0.0.1", "port": 10895}]}
        })
    } else {
        build_sub_xray_outbound(prof, "proxy")?
    };

    let outbounds = vec![
        proxy_outbound,
        json!({"tag": "direct", "protocol": "freedom"}),
    ];

    let routing = build_xray_routing(
        params.state,
        &info.proxy_tags,
        &info.direct_tags,
        true,
        params.has_geosite,
        params.has_geoip,
    );

    let mut dns_servers = vec![
        json!({"address": "https://1.1.1.1/dns-query", "skipFallback": false}),
        json!({"address": "https://8.8.8.8/dns-query", "skipFallback": false}),
    ];
    if params.state.bypass_ru {
        let ru_dns = sanitize_local_dns_for_xray(params.local_dns_ip);
        let mut ru_dns_domains = vec!["domain:ru", "domain:su", "domain:xn--p1ai"];
        if params.has_geosite {
            ru_dns_domains.push("geosite:category-ru");
            ru_dns_domains.push("geosite:category-gov-ru");
        }
        dns_servers.push(json!({
            "address": ru_dns,
            "domains": ru_dns_domains,
            "skipFallback": true
        }));
    }

    Ok(json!({
        "log": {"loglevel": "warning", "access": params.access_log_path},
        "dns": {"queryStrategy": "UseIPv4", "servers": dns_servers},
        "stats": {},
        "metrics": {"tag": "metrics_out", "listen": "127.0.0.1:10814"},
        "api": {"tag": "api", "services": ["RoutingService"]},
        "policy": {
            "system": {"statsOutboundUplink": true, "statsOutboundDownlink": true},
            "levels": {"0": {"handshake": 15, "connIdle": 300, "uplinkOnly": 8, "downlinkOnly": 15, "bufferSize": 512}}
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": routing
    }))
}

pub fn build_xray_rules_payload(state: &DaemonState, has_geosite: bool, has_geoip: bool) -> Value {
    let info = build_xray_inbounds(&state.apps);
    let routing = build_xray_routing(
        state,
        &info.proxy_tags,
        &info.direct_tags,
        true,
        has_geosite,
        has_geoip,
    );
    json!({ "routing": routing })
}
