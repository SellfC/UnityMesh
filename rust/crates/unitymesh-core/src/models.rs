use std::collections::BTreeMap;
use std::net::Ipv6Addr;

use serde::{Deserialize, Deserializer, Serialize};

fn default_true() -> bool {
    true
}

fn default_profile_epoch() -> u32 {
    3
}

fn default_preferred_profile() -> String {
    "auto".to_string()
}

fn default_rtt_ms() -> i32 {
    -1
}

fn default_app_mode() -> String {
    "proxy_env".to_string()
}

fn default_apps_enabled() -> Vec<AppEntry> {
    default_apps(true)
}

fn de_bool_default_true<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(true))
}

fn de_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn de_app_mode<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Option::<String>::deserialize(deserializer)? {
        Some(s) if !s.trim().is_empty() => s,
        _ => default_app_mode(),
    })
}

fn de_preferred_profile<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Option::<String>::deserialize(deserializer)? {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => default_preferred_profile(),
    })
}

fn de_profile_epoch<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<u32>::deserialize(deserializer)?.unwrap_or_else(default_profile_epoch))
}

fn de_apps_or_default<'de, D>(deserializer: D) -> Result<Vec<AppEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        Many(Vec<Option<AppEntry>>),
        One(Box<AppEntry>),
    }
    Ok(match Option::<OneOrMany>::deserialize(deserializer)? {
        Some(OneOrMany::Many(v)) => v
            .into_iter()
            .flatten()
            .filter(|a| !a.id.trim().is_empty())
            .collect(),
        Some(OneOrMany::One(a)) if !a.id.trim().is_empty() => vec![*a],
        Some(OneOrMany::One(_)) => Vec::new(),
        None => default_apps(true),
    })
}

fn de_string_map_lenient<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(
        match Option::<BTreeMap<String, Option<String>>>::deserialize(deserializer)? {
            Some(map) => map
                .into_iter()
                .filter_map(|(k, v)| {
                    let nk = k.trim();
                    let nv = v.as_deref().map(str::trim).unwrap_or("");
                    if nk.is_empty() || nv.is_empty() {
                        None
                    } else {
                        Some((nk.to_string(), nv.to_string()))
                    }
                })
                .collect(),
            None => BTreeMap::new(),
        },
    )
}

fn de_string_vec_lenient<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrManyStr {
        Many(Vec<Option<String>>),
        One(String),
    }
    Ok(match Option::<OneOrManyStr>::deserialize(deserializer)? {
        Some(OneOrManyStr::Many(v)) => v.into_iter().flatten().collect(),
        Some(OneOrManyStr::One(s)) => vec![s],
        None => Vec::new(),
    })
}

fn de_subs_vec_lenient<'de, D>(deserializer: D) -> Result<Vec<SubscriptionRecord>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrManySub {
        Many(Vec<SubscriptionRecord>),
        One(Box<SubscriptionRecord>),
    }
    Ok(match Option::<OneOrManySub>::deserialize(deserializer)? {
        Some(OneOrManySub::Many(v)) => v,
        Some(OneOrManySub::One(s)) => vec![*s],
        None => Vec::new(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppEntry {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub exe: String,
    #[serde(default = "default_app_mode", deserialize_with = "de_app_mode")]
    pub mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub port: u16,
    #[serde(default, deserialize_with = "de_null_default")]
    pub http_port: u16,
    #[serde(default = "default_true", deserialize_with = "de_bool_default_true")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub builtin: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub domains: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub extra_cidrs: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonState {
    #[serde(default = "default_true", deserialize_with = "de_bool_default_true")]
    pub autostart_vpn: bool,
    #[serde(default = "default_true", deserialize_with = "de_bool_default_true")]
    pub discord_tun_enabled: bool,
    #[serde(default = "default_true", deserialize_with = "de_bool_default_true")]
    pub bypass_ru: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub full_vpn: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_profile: String,
    #[serde(
        default = "default_preferred_profile",
        deserialize_with = "de_preferred_profile"
    )]
    pub preferred_profile: String,
    #[serde(
        default = "default_profile_epoch",
        deserialize_with = "de_profile_epoch"
    )]
    pub profile_epoch: u32,
    #[serde(
        default = "default_apps_enabled",
        deserialize_with = "de_apps_or_default"
    )]
    pub apps: Vec<AppEntry>,
    #[serde(default, deserialize_with = "de_string_vec_lenient")]
    pub ignored_exes: Vec<String>,
    #[serde(default, deserialize_with = "de_string_vec_lenient")]
    pub custom_direct_domains: Vec<String>,
    #[serde(default, deserialize_with = "de_string_vec_lenient")]
    pub custom_proxy_domains: Vec<String>,
    #[serde(default, deserialize_with = "de_string_map_lenient")]
    pub network_profiles: BTreeMap<String, String>,
}

impl Default for DaemonState {
    fn default() -> Self {
        Self {
            autostart_vpn: true,
            discord_tun_enabled: true,
            bypass_ru: true,
            full_vpn: false,
            active_profile: String::new(),
            preferred_profile: "auto".to_string(),
            profile_epoch: 3,
            apps: default_apps(true),
            ignored_exes: Vec::new(),
            custom_direct_domains: Vec::new(),
            custom_proxy_domains: Vec::new(),
            network_profiles: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionRecord {
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub url: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub updated_at: String,
    #[serde(default, deserialize_with = "de_string_vec_lenient")]
    pub excluded_keys: Vec<String>,
    #[serde(default, deserialize_with = "de_string_vec_lenient")]
    pub raw_uris: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionsFile {
    #[serde(default, deserialize_with = "de_subs_vec_lenient")]
    pub subscriptions: Vec<SubscriptionRecord>,
}

/// Alias matching the domain subscription record name (`subscriptions.json`).
pub type Subscription = SubscriptionRecord;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubNodeView {
    pub id: String,
    pub key: String,
    pub name: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub country: String,
    pub is_ru: bool,
    #[serde(default = "default_rtt_ms")]
    pub rtt_ms: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionView {
    pub id: String,
    pub name: String,
    pub url_masked: String,
    pub updated_at: String,
    pub excluded_count: usize,
    pub total_count: usize,
    pub nodes: Vec<SubNodeView>,
}

impl SubscriptionView {
    pub fn from_record(rec: &SubscriptionRecord, nodes: &[SubscriptionNode]) -> Self {
        let excluded_count = rec.excluded_keys.len();
        Self {
            id: rec.id.clone(),
            name: rec.name.clone(),
            url_masked: mask_url(&rec.url),
            updated_at: rec.updated_at.clone(),
            excluded_count,
            total_count: nodes.len() + excluded_count,
            nodes: nodes.iter().map(SubscriptionNode::to_view).collect(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionsResponse {
    pub subscriptions: Vec<SubscriptionView>,
}

/// Exact 28-field wire contract for `GET /status` consumed by `UnityMeshVPN.exe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusResponse {
    pub vpn_enabled: bool,
    pub discord_tun_enabled: bool,
    pub autostart_vpn: bool,
    pub bypass_ru: bool,
    pub full_vpn: bool,
    pub xray_running: bool,
    pub xray_mode: String,
    pub singbox_running: bool,
    pub socks_listening: bool,
    pub tun_up: bool,
    pub tun_metric: i32,
    pub default_route_iface: String,
    pub nrpt_active: bool,
    pub uptime_sec: u64,
    pub active_profile: String,
    pub active_profile_label: String,
    pub active_port: u16,
    pub preferred_profile: String,
    pub latency_ms: i32,
    pub custom_direct_domains: Vec<String>,
    pub custom_proxy_domains: Vec<String>,
    pub apps: Vec<AppEntry>,
    pub server_host: String,
    pub starting: bool,
    pub subscriptions_count: usize,
    pub total_nodes: usize,
    pub last_error_code: String,
    pub last_error_detail: String,
}

/// Alias matching `DaemonStatus` in `payload/src/gui/Models.cs` and `Get-StatusJson`.
pub type DaemonStatus = StatusResponse;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmessJsonDetails {
    pub uuid: String,
    pub aid: u16,
    pub scy: String,
    pub net: String,
    pub security: String,
    pub path: String,
    pub host: String,
    pub sni: String,
    pub fp: String,
    pub alpn: String,
    pub service_name: String,
    pub mode: String,
    pub allow_insecure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeProtocolDetails {
    Standard {
        user: String,
        query: BTreeMap<String, String>,
    },
    VmessJson(Box<VmessJsonDetails>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionNode {
    pub id: String,
    pub key: String,
    pub sub_id: String,
    pub name: String,
    pub label: String,
    pub scheme: String,
    pub network: String,
    pub host: String,
    pub port: u16,
    pub country: String,
    pub is_ru: bool,
    pub uri: String,
    pub rtt_ms: i32,
    pub is_sub: bool,
    pub sni: String,
    pub details: NodeProtocolDetails,
}

/// Alias matching the parsed subscription node domain name.
pub type SubNode = SubscriptionNode;

impl SubscriptionNode {
    pub fn to_view(&self) -> SubNodeView {
        SubNodeView {
            id: self.id.clone(),
            key: self.key.clone(),
            name: self.name.clone(),
            scheme: self.scheme.clone(),
            host: self.host.clone(),
            port: self.port,
            country: self.country.clone(),
            is_ru: self.is_ru,
            rtt_ms: self.rtt_ms,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TunPlan {
    pub discord_on: bool,
    pub serein_on: bool,
    pub spotify_on: bool,
    pub telegram_on: bool,
    pub full_vpn: bool,
    pub custom_discord_voice: bool,
    pub custom_telegram_cidrs: bool,
    pub custom_domains: Vec<String>,
    pub cdn_proxy_domains: Vec<String>,
    pub extra_cidrs: Vec<String>,
    pub domains: Vec<String>,
    pub procs: Vec<String>,
    pub need_singbox: bool,
}

pub fn default_apps(discord_enabled: bool) -> Vec<AppEntry> {
    vec![
        AppEntry {
            id: "spotify".to_string(),
            name: "Spotify".to_string(),
            exe: "Spotify.exe".to_string(),
            mode: "spotify".to_string(),
            port: 10811,
            http_port: 0,
            enabled: true,
            builtin: true,
            domains: String::new(),
            extra_cidrs: String::new(),
        },
        AppEntry {
            id: "discord".to_string(),
            name: "Discord".to_string(),
            exe: "Discord.exe".to_string(),
            mode: "discord_tun".to_string(),
            port: 0,
            http_port: 0,
            enabled: discord_enabled,
            builtin: true,
            domains: String::new(),
            extra_cidrs: String::new(),
        },
        AppEntry {
            id: "serein".to_string(),
            name: "Serein".to_string(),
            exe: "serein.exe".to_string(),
            mode: "serein_tun".to_string(),
            port: 10817,
            http_port: 10818,
            enabled: true,
            builtin: true,
            domains: String::new(),
            extra_cidrs: String::new(),
        },
        AppEntry {
            id: "telegram".to_string(),
            name: "Telegram".to_string(),
            exe: "Telegram.exe".to_string(),
            mode: "telegram_tun".to_string(),
            port: 10815,
            http_port: 10816,
            enabled: true,
            builtin: true,
            domains: String::new(),
            extra_cidrs: String::new(),
        },
    ]
}

fn collapse_control_ws(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_ctrl = false;
    for ch in input.chars() {
        if matches!(ch, '\r' | '\n' | '\t') {
            if !in_ctrl {
                out.push(' ');
                in_ctrl = true;
            }
        } else {
            in_ctrl = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

pub fn sanitize_daemon_error(code: &str, detail: &str) -> (String, String) {
    let clean_code = if code.trim().is_empty() {
        String::new()
    } else {
        collapse_control_ws(code)
    };
    let mut clean_detail = if detail.trim().is_empty() {
        String::new()
    } else {
        collapse_control_ws(detail)
    };
    if clean_detail.chars().count() > 240 {
        let mut truncated: String = clean_detail.chars().take(240).collect();
        truncated.push_str("...");
        clean_detail = truncated;
    }
    (clean_code, clean_detail)
}

fn is_valid_optional_uri_port(port_suffix: &str) -> bool {
    if port_suffix.is_empty() {
        return true;
    }
    let Some(p_str) = port_suffix.strip_prefix(':') else {
        return false;
    };
    if p_str.is_empty() {
        return true;
    }
    p_str.bytes().all(|b| b.is_ascii_digit()) && p_str.parse::<u16>().is_ok()
}

fn is_invalid_uri_host_char(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '\\' | '<' | '>' | '"' | '\'' | '{' | '}' | '|' | '^' | '`' | '[' | ']' | '@' | ':'
        )
}

pub fn mask_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return "https://***/".to_string();
    };
    if !scheme
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic())
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return "https://***/".to_string();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host: String = if host_port.starts_with('[') {
        match host_port.find(']') {
            Some(end) if end > 1 => {
                let inner = &host_port[1..end];
                let after = &host_port[end + 1..];
                let (ip_part, zone_ok) = match inner.split_once('%') {
                    Some((a, z)) => {
                        let z_clean = z.strip_prefix("25").unwrap_or(z);
                        let valid_zone = !z_clean.is_empty()
                            && z_clean.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
                            });
                        (a, valid_zone)
                    }
                    None => (inner, true),
                };
                if !zone_ok
                    || ip_part.parse::<Ipv6Addr>().is_err()
                    || !is_valid_optional_uri_port(after)
                {
                    return "https://***/".to_string();
                }
                format!("[{}]", ip_part.to_ascii_lowercase())
            }
            _ => return "https://***/".to_string(),
        }
    } else {
        let h = match host_port.split_once(':') {
            Some((h, p)) => {
                if !p.is_empty()
                    && (!p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err())
                {
                    return "https://***/".to_string();
                }
                h
            }
            None => host_port,
        };
        if h.is_empty() || h.chars().any(is_invalid_uri_host_char) {
            return "https://***/".to_string();
        }
        h.to_ascii_lowercase()
    };
    format!("{}://{}/***", scheme.to_ascii_lowercase(), host)
}
