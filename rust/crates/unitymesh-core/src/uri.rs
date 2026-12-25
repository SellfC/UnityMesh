use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use base64::alphabet;
use base64::engine::{GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::models::{NodeProtocolDetails, SubscriptionNode, VmessJsonDetails};

const LENIENT_STANDARD: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

pub fn decode_safe_base64(b64: &str) -> Option<Vec<u8>> {
    let trimmed = b64.trim().trim_start_matches('\u{FEFF}');
    if trimmed.is_empty() {
        return None;
    }
    let mut clean = String::with_capacity(trimmed.len() + 4);
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        match ch {
            '-' => clean.push('+'),
            '_' => clean.push('/'),
            other => clean.push(other),
        }
    }
    if clean.is_empty() {
        return None;
    }
    while clean.len() % 4 != 0 {
        clean.push('=');
    }
    LENIENT_STANDARD.decode(clean.as_bytes()).ok()
}

pub fn decode_safe_base64_utf8(b64: &str) -> Option<String> {
    let bytes = decode_safe_base64(b64)?;
    String::from_utf8(bytes).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_pct_byte(bytes: &[u8], idx: usize) -> Option<u8> {
    if idx + 2 < bytes.len() && bytes[idx] == b'%' {
        let hi = hex_val(bytes[idx + 1])?;
        let lo = hex_val(bytes[idx + 2])?;
        Some((hi << 4) | lo)
    } else {
        None
    }
}

/// Decodes valid UTF-8 percent-encoded sequences while preserving malformed `%`
/// literals and invalid UTF-8 percent-escapes verbatim (matching .NET `Uri.UnescapeDataString`).
fn unescape_data_string(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let Some(ch) = raw[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(b0) = parse_pct_byte(bytes, i) else {
            out.push('%');
            i += 1;
            continue;
        };
        let seq_len = match b0 {
            0x00..=0x7F => 1,
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => 0,
        };
        if seq_len == 1 {
            out.push(b0 as char);
            i += 3;
            continue;
        }
        if seq_len >= 2 {
            let mut buf = [0u8; 4];
            buf[0] = b0;
            let mut ok = true;
            for (k, slot) in buf.iter_mut().enumerate().take(seq_len).skip(1) {
                if let Some(bk) = parse_pct_byte(bytes, i + k * 3) {
                    *slot = bk;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                if let Ok(decoded) = std::str::from_utf8(&buf[..seq_len]) {
                    out.push_str(decoded);
                    i += seq_len * 3;
                    continue;
                }
            }
        }
        out.push_str(&raw[i..i + 3]);
        i += 3;
    }
    out
}

pub fn parse_uri_query_map(q_str: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if q_str.trim().is_empty() {
        return map;
    }
    for pair in q_str.split('&') {
        if pair.trim().is_empty() {
            continue;
        }
        let (k_raw, v_raw) = match pair.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (pair, None),
        };
        let key = unescape_data_string(k_raw).trim().to_ascii_lowercase();
        let val = v_raw.map(unescape_data_string).unwrap_or_default();
        if !key.is_empty() {
            map.insert(key, val);
        }
    }
    map
}

fn parse_ipv4_component(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return u32::from_str_radix(hex, 16).ok();
    }
    if part.len() > 1 && part.starts_with('0') {
        if !part.bytes().all(|b| matches!(b, b'0'..=b'7')) {
            return None;
        }
        return u32::from_str_radix(part, 8).ok();
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok()
}

/// Parses standard IPv4/IPv6, IPv6 with `%zone` suffix, and legacy/POSIX/`.NET IPAddress.TryParse`
/// shorthand/integer/hex/octal IPv4 forms (`127.1`, `2130706433`, `0x7f000001`, `0177.0.0.1`, `0`).
fn parse_ip_relaxed(clean: &str) -> Option<IpAddr> {
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return Some(ip);
    }
    if let Some((addr_part, zone)) = clean.split_once('%') {
        if !zone.is_empty()
            && zone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            if let Ok(v6) = addr_part.parse::<Ipv6Addr>() {
                return Some(IpAddr::V6(v6));
            }
        }
        return None;
    }
    let parts: Vec<&str> = clean.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut vals = [0u32; 4];
    for (idx, p) in parts.iter().enumerate() {
        vals[idx] = parse_ipv4_component(p)?;
    }
    let packed = match parts.len() {
        1 => vals[0],
        2 => {
            if vals[0] > 0xFF || vals[1] > 0x00FF_FFFF {
                return None;
            }
            (vals[0] << 24) | vals[1]
        }
        3 => {
            if vals[0] > 0xFF || vals[1] > 0xFF || vals[2] > 0xFFFF {
                return None;
            }
            (vals[0] << 24) | (vals[1] << 16) | vals[2]
        }
        4 => {
            if vals[0] > 0xFF || vals[1] > 0xFF || vals[2] > 0xFF || vals[3] > 0xFF {
                return None;
            }
            (vals[0] << 24) | (vals[1] << 16) | (vals[2] << 8) | vals[3]
        }
        _ => return None,
    };
    Some(IpAddr::V4(Ipv4Addr::from(packed)))
}

fn is_blocked_v4(v4: Ipv4Addr) -> bool {
    v4.is_loopback()
        || v4.is_unspecified()
        || v4.octets()[0] == 0
        || v4.is_link_local()
        || v4.is_multicast()
        || v4.is_broadcast()
}

pub fn is_blocked_node_host(host_name: &str) -> bool {
    if host_name.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return true;
    }
    let trimmed = host_name.trim();
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return true;
    }
    let clean = trimmed
        .trim_matches(|c| c == '[' || c == ']')
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty() || clean == "localhost" || clean.ends_with(".localhost") {
        return true;
    }
    if let Some((addr_part, zone)) = clean.split_once('%') {
        if zone.is_empty()
            || !zone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || addr_part.parse::<Ipv6Addr>().is_err()
        {
            return true;
        }
    }
    if let Some(ip) = parse_ip_relaxed(&clean) {
        match ip {
            IpAddr::V4(v4) => {
                if is_blocked_v4(v4) {
                    return true;
                }
            }
            IpAddr::V6(v6) => {
                let b = v6.octets();
                if v6.is_loopback()
                    || v6.is_unspecified()
                    || (b[0] == 0xFE && (b[1] & 0xC0) == 0x80)
                    || b[0] == 0xFF
                {
                    return true;
                }
                let segs = v6.segments();
                let siit_v4 = if segs[0..6] == [0, 0, 0, 0, 0xFFFF, 0] {
                    Some(Ipv4Addr::from([b[12], b[13], b[14], b[15]]))
                } else {
                    None
                };
                let nat64_v4 = if segs[0..6] == [0x0064, 0xFF9B, 0, 0, 0, 0] {
                    Some(Ipv4Addr::from([b[12], b[13], b[14], b[15]]))
                } else {
                    None
                };
                #[allow(deprecated)]
                let embedded_v4 = v6
                    .to_ipv4_mapped()
                    .or_else(|| v6.to_ipv4())
                    .or(siit_v4)
                    .or(nat64_v4);
                if let Some(v4) = embedded_v4 {
                    if is_blocked_v4(v4) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let [a, b, _, _] = v4.octets();
    v4.is_loopback()
        || a == 10
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 169 && b == 254)
}

fn is_private_v6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() {
        return true;
    }
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_private_v4(v4);
    }
    let b = v6.octets();
    (b[0] & 0xFE) == 0xFC || (b[0] == 0xFE && (b[1] & 0xC0) == 0x80)
}

pub fn is_private_host_address(addr: &str) -> bool {
    let clean = addr.trim().trim_matches(|c| c == '[' || c == ']').trim();
    let Some(ip) = parse_ip_relaxed(clean) else {
        return false;
    };
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => is_private_v6(v6),
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = haystack[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_word_char(c));
        if before_ok && after_ok {
            return true;
        }
        let step = haystack[idx..].chars().next().map_or(1, char::len_utf8);
        start = idx + step;
    }
    false
}

pub fn is_ru_node(name: &str, host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.ends_with(".ru") || h.ends_with(".su") {
        return true;
    }
    if name.contains("\u{1F1F7}\u{1F1FA}") {
        return true;
    }
    let lower = name.to_lowercase();
    const SUBSTRINGS: &[&str] = &[
        "москва",
        "moscow",
        "питер",
        "санкт-петербург",
        "spb",
        "россия",
        "russia",
        "beeline",
        "билайн",
        "мегафон",
        "megafon",
        "теле2",
        "yota",
    ];
    if SUBSTRINGS.iter().any(|s| lower.contains(s)) {
        return true;
    }
    const WORDS: &[&str] = &["рф", "ртк", "мтс", "mts", "ru"];
    WORDS.iter().any(|w| contains_word(&lower, w))
}

pub fn detect_node_country(name: &str, is_ru: bool) -> String {
    if is_ru {
        return "RU".to_string();
    }
    let chars: Vec<char> = name.chars().collect();
    for pair in chars.windows(2) {
        let (a, b) = (pair[0] as u32, pair[1] as u32);
        if (0x1F1E6..=0x1F1FF).contains(&a) && (0x1F1E6..=0x1F1FF).contains(&b) {
            let c1 = (b'A' + (a - 0x1F1E6) as u8) as char;
            let c2 = (b'A' + (b - 0x1F1E6) as u8) as char;
            return format!("{c1}{c2}");
        }
    }

    let lower = name.to_lowercase();
    const KEYWORDS: &[(&[&str], &str)] = &[
        (&["нидерланд", "netherland", "amsterdam"], "NL"),
        (&["герман", "german", "frankfurt"], "DE"),
        (&["польш", "poland", "warsaw"], "PL"),
        (&["финлянд", "finland", "helsinki"], "FI"),
        (&["швец", "sweden", "stockholm"], "SE"),
        (&["инди", "india", "bangalore", "mumbai"], "IN"),
        (&["франц", "france", "paris"], "FR"),
        (&["великобр", "london", "britain", "england"], "GB"),
        (&["сша", "usa", "united states"], "US"),
        (&["сингапур", "singapore"], "SG"),
        (&["турц", "turkey", "istanbul"], "TR"),
        (&["казах", "kazakh", "almaty"], "KZ"),
        (&["украин", "ukraine"], "UA"),
        (&["швейцар", "switzerland", "zurich"], "CH"),
        (&["австр", "austria", "vienna"], "AT"),
        (&["эстон", "estonia", "tallinn"], "EE"),
        (&["латв", "latvia", "riga"], "LV"),
        (&["литв", "lithuania", "vilnius"], "LT"),
        (&["чех", "czech", "prague"], "CZ"),
        (&["евро", "euro"], "EU"),
    ];
    for (pats, cc) in KEYWORDS {
        if pats.iter().any(|p| lower.contains(p)) {
            return (*cc).to_string();
        }
    }

    // Case-sensitive word-bounded 2-letter code match (matching PS `(?-i)\b(...)\b`)
    const ISO_CODES: &[&str] = &[
        "NL", "DE", "PL", "FI", "SE", "IN", "FR", "UK", "GB", "US", "SG", "TR", "KZ", "UA", "CH",
        "AT", "EE", "LV", "LT", "CZ", "EU",
    ];
    let mut best_pos: Option<(usize, &str)> = None;
    for &code in ISO_CODES {
        let mut start = 0;
        while let Some(rel) = name[start..].find(code) {
            let idx = start + rel;
            let end = idx + code.len();
            let before_ok = name[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !is_word_char(c));
            let after_ok = name[end..].chars().next().is_none_or(|c| !is_word_char(c));
            if before_ok && after_ok {
                if best_pos.is_none_or(|(bp, _)| idx < bp) {
                    best_pos = Some((idx, code));
                }
                break;
            }
            start = idx + 1;
        }
    }
    if let Some((_, cc)) = best_pos {
        return if cc == "UK" {
            "GB".to_string()
        } else {
            cc.to_string()
        };
    }
    "WW".to_string()
}

pub fn node_stable_key(scheme: &str, host: &str, port: u16, clean_name: &str) -> String {
    let raw = format!(
        "{}|{}|{}|{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase(),
        port,
        clean_name
    );
    let digest = Sha256::digest(raw.as_bytes());
    let mut out = String::with_capacity(12);
    for b in &digest[..6] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn json_str(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn json_u16(v: &Value, key: &str) -> Option<u16> {
    match v.get(key) {
        Some(Value::Number(n)) => {
            if let Some(u) = n.as_u64() {
                u16::try_from(u).ok()
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() && f >= 0.0 && f <= f64::from(u16::MAX) && f.fract() == 0.0 {
                    Some(f as u16)
                } else {
                    None
                }
            } else {
                None
            }
        }
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                trimmed.parse::<u16>().ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

fn json_truthy(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        _ => false,
    }
}

fn parse_vmess_json_uri(
    line: &str,
    body: &str,
    remark: &str,
    sub_id: &str,
) -> Option<SubscriptionNode> {
    let raw_json = decode_safe_base64_utf8(body)?;
    if raw_json.trim().is_empty() {
        return None;
    }
    let vm: Value = serde_json::from_str(&raw_json).ok()?;
    let vm_host = json_str(&vm, "add")
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .trim()
        .to_string();
    let vm_port = json_u16(&vm, "port")?;
    let vm_host_valid = !vm_host.is_empty()
        && !vm_host.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '\\' | '[' | ']' | '<' | '>' | '"' | '\'' | '/' | '?' | '#'
                )
        });
    if vm_port == 0 || !vm_host_valid || is_blocked_node_host(&vm_host) {
        return None;
    }

    let ps = json_str(&vm, "ps");
    let name = if !ps.trim().is_empty() {
        ps
    } else if !remark.trim().is_empty() {
        remark.to_string()
    } else {
        format!("{vm_host}:{vm_port}")
    };

    let is_ru = is_ru_node(&name, &vm_host);
    let country = detect_node_country(&name, is_ru);
    let key = node_stable_key("vmess", &vm_host, vm_port, &name);

    let net_raw = json_str(&vm, "net");
    let vm_net = if net_raw.is_empty() {
        "tcp".to_string()
    } else {
        net_raw.to_ascii_lowercase()
    };

    let vm_tls = match vm.get("tls") {
        Some(Value::Bool(b)) => {
            if *b {
                "tls".to_string()
            } else {
                "none".to_string()
            }
        }
        Some(Value::Null) | None => "none".to_string(),
        Some(_) => {
            let s = json_str(&vm, "tls").trim().to_ascii_lowercase();
            if s == "true" || s == "1" {
                "tls".to_string()
            } else if s.is_empty() {
                "none".to_string()
            } else {
                s
            }
        }
    };

    let allow_insecure = json_truthy(&vm, "allowInsecure") || json_truthy(&vm, "skip-cert-verify");
    let host_hdr = json_str(&vm, "host");
    let sni_raw = json_str(&vm, "sni");
    let sni = if !sni_raw.is_empty() {
        sni_raw
    } else {
        host_hdr.clone()
    };
    let scy_raw = json_str(&vm, "scy");
    let scy = if scy_raw.is_empty() {
        "auto".to_string()
    } else {
        scy_raw
    };
    let path = json_str(&vm, "path");
    let service_name = if vm_net == "grpc" {
        path.clone()
    } else {
        String::new()
    };
    let mode = if vm_net == "grpc" {
        json_str(&vm, "type")
    } else {
        String::new()
    };

    Some(SubscriptionNode {
        id: format!("sub_{sub_id}_{key}"),
        key,
        sub_id: sub_id.to_string(),
        name: name.clone(),
        label: name,
        scheme: "vmess".to_string(),
        network: "sub_xray".to_string(),
        host: vm_host.clone(),
        port: vm_port,
        country,
        is_ru,
        uri: line.to_string(),
        rtt_ms: -1,
        is_sub: true,
        sni: if sni.is_empty() { vm_host } else { sni.clone() },
        details: NodeProtocolDetails::VmessJson(Box::new(VmessJsonDetails {
            uuid: json_str(&vm, "id"),
            aid: json_u16(&vm, "aid").unwrap_or(0),
            scy,
            net: vm_net,
            security: vm_tls,
            path,
            host: host_hdr,
            sni,
            fp: json_str(&vm, "fp"),
            alpn: json_str(&vm, "alpn"),
            service_name,
            mode,
            allow_insecure,
        })),
    })
}

fn is_invalid_unbracketed_host_char(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '\\' | '[' | ']' | ':' | '@' | '/' | '?' | '#' | '<' | '>' | '"' | '\''
        )
}

fn parse_host_port_candidate(hp: &str) -> Option<(String, u16, bool, bool)> {
    if hp.is_empty() || hp.contains('@') {
        return None;
    }
    if let Some(rest) = hp.strip_prefix('[') {
        let close = rest.find(']')?;
        let ipv6_clean = rest[..close].trim();
        let after = &rest[close + 1..];
        if !matches!(parse_ip_relaxed(ipv6_clean), Some(IpAddr::V6(_))) {
            return None;
        }
        let (port, has_port) = if after.is_empty() {
            (443, false)
        } else {
            let p_str = after.strip_prefix(':')?;
            if p_str.is_empty() || !p_str.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (p_str.parse::<u16>().ok()?, true)
        };
        if port == 0 {
            return None;
        }
        return Some((ipv6_clean.to_string(), port, has_port, true));
    }

    let (host, port, has_port) = match hp.split_once(':') {
        Some((h, p_str)) => {
            if h.is_empty() || p_str.is_empty() || !p_str.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let port = p_str.parse::<u16>().ok()?;
            (h, port, true)
        }
        None => (hp, 443, false),
    };
    if host.is_empty() || port == 0 || host.chars().any(is_invalid_unbracketed_host_char) {
        return None;
    }
    Some((host.to_string(), port, has_port, false))
}

fn parse_authority_before_query(before_query: &str) -> Option<(&str, String, u16)> {
    // Evaluate every '@' split so passwords containing both '@' and '/' (e.g.
    // `trojan://p@ss/word@example.org:443`) resolve cleanly while paths containing '@'
    // after a real `host:port` (e.g. `/foo@bar`) cannot hijack the authority.
    let mut best: Option<(u8, &str, String, u16)> = None;
    for (at_idx, _) in before_query.match_indices('@') {
        let user_raw = &before_query[..at_idx];
        if user_raw.is_empty() {
            continue;
        }
        let after = &before_query[at_idx + 1..];
        let hp = match after.find('/') {
            Some(slash) => &after[..slash],
            None => after,
        };
        let Some((host, port, has_port, is_v6)) = parse_host_port_candidate(hp) else {
            continue;
        };
        let has_path = after.len() > hp.len();
        let looks_like_host = is_v6 || host.contains('.');
        let rank: u8 = match (has_port, looks_like_host, !has_path) {
            (true, _, _) => 4,
            (false, true, true) => 3,
            (false, true, false) => 2,
            (false, false, true) => 1,
            (false, false, false) => 0,
        };
        if best
            .as_ref()
            .is_none_or(|(best_rank, ..)| rank > *best_rank)
        {
            best = Some((rank, user_raw, host, port));
        }
    }
    best.map(|(_, user_raw, host, port)| (user_raw, host, port))
}

pub fn parse_subscription_uri(uri_line: &str, sub_id: &str) -> Option<SubscriptionNode> {
    let line = uri_line.trim();
    if line.is_empty() {
        return None;
    }
    let (scheme_raw, rest) = line.split_once("://")?;
    if scheme_raw.is_empty()
        || !scheme_raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
    {
        return None;
    }
    let mut scheme = scheme_raw.to_ascii_lowercase();
    if scheme == "hy2" {
        scheme = "hysteria2".to_string();
    }
    if !matches!(
        scheme.as_str(),
        "vless" | "trojan" | "hysteria2" | "vmess" | "ss"
    ) {
        return None;
    }

    let (body_no_hash, remark) = match rest.split_once('#') {
        Some((b, r)) => (b, unescape_data_string(r).trim().to_string()),
        None => (rest, String::new()),
    };

    if remark.contains('\u{2B07}') || remark.contains('↓') {
        return None;
    }

    if scheme == "vmess" && !body_no_hash.contains('@') {
        return parse_vmess_json_uri(line, body_no_hash, &remark, sub_id);
    }

    let mut owned_body = body_no_hash.to_string();
    if scheme == "ss" {
        let (head, tail) = match owned_body.split_once('?') {
            Some((h, t)) => (h, Some(t)),
            None => (owned_body.as_str(), None),
        };
        if !head.contains('@') {
            let ss_main = head.trim_end_matches('/');
            if let Some(decoded) = decode_safe_base64_utf8(ss_main) {
                if !decoded.is_empty() {
                    owned_body = match tail {
                        Some(t) if !t.is_empty() => format!("{decoded}?{t}"),
                        _ => decoded,
                    };
                }
            }
        }
    }

    let (before_query, q_str) = match owned_body.split_once('?') {
        Some((bq, q)) => (bq, q),
        None => (owned_body.as_str(), ""),
    };

    let (user_raw, host_str, port_val) = parse_authority_before_query(before_query)?;
    if is_blocked_node_host(&host_str) {
        return None;
    }

    let mut user_decoded = unescape_data_string(user_raw);
    let q_map = parse_uri_query_map(q_str);

    if scheme == "ss" && !user_decoded.contains(':') {
        if let Some(ss_auth) = decode_safe_base64_utf8(&user_decoded) {
            if ss_auth.contains(':') {
                user_decoded = ss_auth;
            }
        }
    }

    let name = if !remark.is_empty() {
        remark
    } else {
        format!("{host_str}:{port_val}")
    };
    let is_ru = is_ru_node(&name, &host_str);
    let country = detect_node_country(&name, is_ru);
    let key = node_stable_key(&scheme, &host_str, port_val, &name);
    let network = if scheme == "hysteria2" {
        "hy2_udp".to_string()
    } else {
        "sub_xray".to_string()
    };
    let sni = q_map
        .get("sni")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| host_str.clone());

    Some(SubscriptionNode {
        id: format!("sub_{sub_id}_{key}"),
        key,
        sub_id: sub_id.to_string(),
        name: name.clone(),
        label: name,
        scheme,
        network,
        host: host_str,
        port: port_val,
        country,
        is_ru,
        uri: line.to_string(),
        rtt_ms: -1,
        is_sub: true,
        sni,
        details: NodeProtocolDetails::Standard {
            user: user_decoded,
            query: q_map,
        },
    })
}

fn starts_with_supported_scheme(line: &str) -> bool {
    let Some((scheme, _)) = line.split_once("://") else {
        return false;
    };
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "vless" | "trojan" | "hysteria2" | "hy2" | "vmess" | "ss"
    )
}

pub fn decode_subscription_payload(raw_body: &str) -> Vec<String> {
    let trimmed = raw_body.trim().trim_start_matches('\u{FEFF}');
    if trimmed.is_empty() {
        return Vec::new();
    }
    let decoded_storage;
    let text_content = if starts_with_supported_scheme(trimmed) {
        trimmed
    } else if let Some(decoded) = decode_safe_base64_utf8(trimmed) {
        if !decoded.trim().is_empty() {
            decoded_storage = decoded;
            decoded_storage.trim_start_matches('\u{FEFF}')
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    let mut uris = Vec::new();
    for line in text_content.lines() {
        let t = line.trim().trim_start_matches('\u{FEFF}');
        if starts_with_supported_scheme(t) {
            uris.push(t.to_string());
        }
    }
    uris
}

pub fn rebuild_subscription_nodes(
    sub_id: &str,
    raw_uris: &[String],
    excluded_keys: &[String],
    old_rtt_by_key: &HashMap<String, i32>,
) -> Vec<SubscriptionNode> {
    let excl_set: HashSet<&str> = excluded_keys
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    let mut seen_keys = HashSet::new();
    let mut nodes = Vec::new();

    for u in raw_uris {
        let Some(mut parsed) = parse_subscription_uri(u, sub_id) else {
            continue;
        };
        if !seen_keys.insert(parsed.key.clone()) {
            continue;
        }
        if excl_set.contains(parsed.key.as_str()) {
            continue;
        }
        if let Some(&rtt) = old_rtt_by_key.get(&parsed.key) {
            parsed.rtt_ms = rtt;
        }
        nodes.push(parsed);
    }

    nodes
}
