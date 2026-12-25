use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sha2::Sha256;

fn default_true() -> bool {
    true
}

/// Persistent GUI preferences stored in `ui-settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSettings {
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub hotkey_enabled: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            minimize_to_tray: true,
            hotkey_enabled: true,
        }
    }
}

/// Response payload from `POST /apps/diagnose`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDiagResult {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub pids: usize,
    #[serde(default)]
    pub via_proxy: usize,
    #[serde(default)]
    pub via_tun: usize,
    #[serde(default)]
    pub direct: usize,
    #[serde(default)]
    pub udp: usize,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub sample_direct: Vec<String>,
}

/// Response payload from `POST /apps/autofix`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppAutoFixResult {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub relaunch: bool,
    #[serde(default)]
    pub full_vpn: bool,
    #[serde(default)]
    pub exe: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub http_port: u16,
    #[serde(default)]
    pub killed: usize,
    #[serde(default)]
    pub message: String,
}

/// Response payload from `POST /diag/leaks`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakCheckResult {
    #[serde(default)]
    pub vpn_enabled: bool,
    #[serde(default)]
    pub full_vpn: bool,
    #[serde(default)]
    pub vpn_ip: String,
    #[serde(default)]
    pub vpn_loc: String,
    #[serde(default)]
    pub direct_ip: String,
    #[serde(default)]
    pub split_ok: bool,
    #[serde(default)]
    pub doh_ok: bool,
    #[serde(default)]
    pub ipv6_state: String,
    #[serde(default)]
    pub ipv6_note: String,
    #[serde(default)]
    pub geosite_date: String,
    #[serde(default)]
    pub geoip_date: String,
    #[serde(default)]
    pub geodata_updating: bool,
    #[serde(default)]
    pub geodata_result: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedDomainRow {
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub count: usize,
}

/// Response payload from `GET /domains/capture`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureStatusResult {
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub remaining_sec: i64,
    #[serde(default)]
    pub items: Vec<CapturedDomainRow>,
}

/// Response payload from `POST /geodata/update`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeodataUpdateResult {
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub message: String,
}

/// Exact `NO_PROXY` environment value for `proxy_env` apps. Never bypasses AI services (I7 / T11).
pub fn build_no_proxy_env_value() -> &'static str {
    "localhost,127.0.0.1,127.0.0.0/8,::1,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12"
}

/// Matches `MainWindow.DetectAppMode` for automatic proxy mode classification.
pub fn detect_app_mode(exe_path: &str) -> &'static str {
    let trimmed = exe_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return "proxy_env";
    }
    let leaf = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let low = trimmed.to_ascii_lowercase();

    if leaf == "serein.exe" || leaf.contains("serein") {
        return "serein_tun";
    }
    if matches!(
        leaf.as_str(),
        "discord.exe" | "discordptb.exe" | "discordcanary.exe"
    ) {
        return "discord_tun";
    }
    if matches!(
        leaf.as_str(),
        "firefox.exe" | "librewolf.exe" | "waterfox.exe" | "floorp.exe" | "zen.exe"
    ) {
        return "gecko";
    }
    if matches!(
        leaf.as_str(),
        "msedge.exe" | "brave.exe" | "vivaldi.exe" | "chromium.exe" | "thorium.exe"
    ) || (leaf == "chrome.exe" && !low.contains("centbrowser"))
    {
        return "chromium_policy";
    }
    if leaf == "opera.exe"
        || (leaf == "launcher.exe" && low.contains("opera"))
        || (leaf == "browser.exe" && low.contains("yandex"))
        || leaf == "arc.exe"
    {
        return "chromium_lnk";
    }
    if matches!(
        leaf.as_str(),
        "chrome.exe"
            | "code.exe"
            | "cursor.exe"
            | "obsidian.exe"
            | "notion.exe"
            | "slack.exe"
            | "element.exe"
            | "chatgpt.exe"
    ) {
        return "chromium";
    }
    if let Some(dir) = Path::new(trimmed).parent() {
        if dir.is_dir()
            && (dir.join("chrome_elf.dll").is_file()
                || dir.join("chrome_100_percent.pak").is_file()
                || dir.join("icudtl.dat").is_file())
        {
            return "chromium";
        }
    }
    "proxy_env"
}

/// Only true browsers are gracefully closed in Session 1 before daemon AutoFix.
pub fn should_graceful_close_before_autofix(mode: &str) -> bool {
    matches!(mode, "chromium_policy" | "gecko" | "chromium_lnk")
}

/// Requires both a true browser mode AND a rooted existing on-disk path (never leaf-only paths).
pub fn should_graceful_close_target(mode: &str, exe_path: &str) -> bool {
    if !should_graceful_close_before_autofix(mode) {
        return false;
    }
    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() {
        return false;
    }
    let p = Path::new(clean);
    p.is_absolute() && p.is_file()
}

pub fn is_jetbrains_ide_exe(exe_path: &str) -> bool {
    let leaf = Path::new(exe_path.trim().trim_matches('"'))
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        leaf.as_str(),
        "studio64.exe"
            | "studio.exe"
            | "idea64.exe"
            | "idea.exe"
            | "pycharm64.exe"
            | "pycharm.exe"
            | "webstorm64.exe"
            | "webstorm.exe"
            | "rider64.exe"
            | "rider.exe"
            | "clion64.exe"
            | "clion.exe"
            | "goland64.exe"
            | "goland.exe"
            | "phpstorm64.exe"
            | "phpstorm.exe"
            | "datagrip64.exe"
            | "datagrip.exe"
            | "rubymine64.exe"
            | "rubymine.exe"
    )
}

pub fn is_vpn_interface(iface: &str) -> bool {
    let low = iface.to_ascii_lowercase();
    low.contains("unitymesh")
        || low.contains("happ")
        || low.contains("wintun")
        || low.contains("wireguard")
        || low.contains("utun")
        || low.contains("tun")
        || low.contains("tap")
}

pub fn format_daemon_error_message(code: &str, detail: &str) -> String {
    let prefix = match code {
        "no_subscription_nodes" => "Нет серверов подписки".to_string(),
        "hy2_start_failed" => "Ошибка запуска Hysteria2".to_string(),
        "xray_config_failed" | "xray_launch_failed" | "xray_exited_early" | "xray_start_failed" => {
            "Ошибка ядра Xray".to_string()
        }
        "singbox_config_failed" | "singbox_launch_failed" | "singbox_tun_failed" => {
            "Ошибка TUN (Sing-Box)".to_string()
        }
        other => format!("Ошибка ({other})"),
    };
    if detail.trim().is_empty() {
        prefix
    } else {
        format!("{prefix}: {detail}")
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    let bps = if bytes_per_sec.is_finite() && bytes_per_sec > 0.0 {
        bytes_per_sec
    } else {
        0.0
    };
    let kbps = (bps * 8.0) / 1000.0;
    if kbps >= 1000.0 {
        format!("{:.1} Мбит/с", kbps / 1000.0)
    } else {
        format!("{:.0} Кбит/с", kbps)
    }
}

pub fn format_bytes(total_bytes: i64) -> String {
    if total_bytes <= 0 {
        return "0 МБ".to_string();
    }
    if total_bytes < 1_048_576 {
        let kb = ((total_bytes as f64) / 1024.0).max(1.0);
        return format!("{kb:.0} КБ");
    }
    if total_bytes < 1_073_741_824 {
        return format!("{:.1} МБ", (total_bytes as f64) / 1_048_576.0);
    }
    format!("{:.2} ГБ", (total_bytes as f64) / 1_073_741_824.0)
}

pub fn format_uptime(total_sec: u64) -> String {
    let h = total_sec / 3600;
    let m = (total_sec % 3600) / 60;
    let s = total_sec % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// Win32 CommandLineToArgvW-compatible argument quoting.
pub fn quote_win32_arg(arg: &str) -> String {
    if !arg.is_empty()
        && !arg
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0B' | '"'))
    {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut bs = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            bs += 1;
        } else if ch == '"' {
            for _ in 0..(bs * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            bs = 0;
        } else {
            for _ in 0..bs {
                out.push('\\');
            }
            bs = 0;
            out.push(ch);
        }
    }
    for _ in 0..(bs * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Preset domains for the Add App dialog. Never binary-scans known browsers (N4).
pub fn resolve_gui_preset_domains(exe_path: &str, allow_binary_scan: bool) -> &'static str {
    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() {
        return "";
    }
    let leaf = Path::new(clean)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        leaf.as_str(),
        "vesktop.exe" | "equibop.exe" | "legcord.exe" | "armcord.exe" | "dorion.exe" | "serein.exe"
    ) || leaf.contains("serein")
        || leaf.contains("discord")
    {
        return "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com, tenor.com";
    }
    if leaf == "spotube.exe" {
        return "spotify.com, scdn.co, spotifycdn.com, youtube.com, googlevideo.com, ytimg.com, music.youtube.com";
    }
    if leaf.contains("spoti") {
        return "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, spotifast.rocks, lrclib.net";
    }
    if leaf == "youtubemusic.exe" || leaf == "youtube music.exe" || leaf.starts_with("ytmdesktop") {
        return "youtube.com, music.youtube.com, googlevideo.com, ytimg.com, googleusercontent.com, googleapis.com";
    }
    if matches!(leaf.as_str(), "cider.exe" | "applemusic.exe") {
        return "apple.com, mzstatic.com";
    }
    if leaf == "tidal.exe" {
        return "tidal.com, tidalhifi.com";
    }
    if leaf == "deezer.exe" {
        return "deezer.com, dzcdn.net";
    }
    if leaf == "soundcloud.exe" {
        return "soundcloud.com, sndcdn.com";
    }
    if leaf == "nuclear.exe" {
        return "youtube.com, googlevideo.com, ytimg.com, soundcloud.com, bandcamp.com";
    }
    if matches!(
        leaf.as_str(),
        "ayugram.exe" | "kotatogram.exe" | "unigram.exe" | "64gram.exe" | "materialgram.exe"
    ) {
        return "telegram.org, t.me, telegra.ph, tdesktop.com, telesco.pe, telegram.me, tg.dev";
    }
    if leaf == "chatgpt.exe" {
        return "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com";
    }
    if leaf == "claude.exe" {
        return "claude.ai, anthropic.com";
    }
    if leaf == "notion.exe" {
        return "notion.so, notion.site, notion-static.com";
    }
    if leaf == "twitch.exe" {
        return "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net";
    }
    if leaf == "slack.exe" {
        return "slack.com, slack-edge.com, slack-imgs.com";
    }
    if leaf == "whatsapp.exe" {
        return "whatsapp.com, whatsapp.net";
    }
    if leaf == "cursor.exe" {
        return "cursor.sh, cursor.com, openai.com, anthropic.com, googleapis.com";
    }
    let det_mode = detect_app_mode(clean);
    if matches!(det_mode, "chromium_policy" | "chromium_lnk" | "gecko") {
        return "";
    }
    if allow_binary_scan {
        scan_exe_for_ecosystem_domains(Path::new(clean))
    } else {
        ""
    }
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack.windows(needle_lower.len()).any(|w| {
        w.iter()
            .zip(needle_lower)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

pub fn scan_exe_for_ecosystem_domains(exe_path: &Path) -> &'static str {
    let s = exe_path.to_string_lossy();
    if s.starts_with(r"\\") || s.starts_with("//") {
        return "";
    }
    let Ok(meta) = std::fs::metadata(exe_path) else {
        return "";
    };
    if !meta.is_file() || meta.len() == 0 || meta.len() > 150 * 1024 * 1024 {
        return "";
    }
    let Ok(mut f) = File::open(exe_path) else {
        return "";
    };

    const CHUNK: usize = 65536;
    const OVERLAP: usize = 256;
    const MAX_SCAN: u64 = 32 * 1024 * 1024;
    let mut buf = vec![0u8; CHUNK + OVERLAP];
    let mut tail_len = 0usize;
    let mut total_read = 0u64;

    while total_read < MAX_SCAN {
        let Ok(n) = f.read(&mut buf[tail_len..tail_len + CHUNK]) else {
            break;
        };
        if n == 0 {
            break;
        }
        let total_len = tail_len + n;
        total_read += n as u64;
        let slice = &buf[..total_len];

        if contains_ascii_ci(slice, b"api.spotify.com")
            || contains_ascii_ci(slice, b"apresolve.spotify.com")
            || contains_ascii_ci(slice, b"i.scdn.co")
        {
            return "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, lrclib.net";
        }
        if contains_ascii_ci(slice, b"gateway.discord.gg")
            || contains_ascii_ci(slice, b"discordapp.com")
        {
            return "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com, tenor.com";
        }
        if contains_ascii_ci(slice, b"api.openai.com") || contains_ascii_ci(slice, b"chatgpt.com") {
            return "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com";
        }
        if contains_ascii_ci(slice, b"api.anthropic.com") || contains_ascii_ci(slice, b"claude.ai")
        {
            return "claude.ai, anthropic.com";
        }
        if contains_ascii_ci(slice, b"api.twitch.tv") || contains_ascii_ci(slice, b"jtvnw.net") {
            return "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net";
        }
        if contains_ascii_ci(slice, b"api.tidal.com") {
            return "tidal.com, tidalhifi.com";
        }
        if contains_ascii_ci(slice, b"api.soundcloud.com") {
            return "soundcloud.com, sndcdn.com";
        }
        if contains_ascii_ci(slice, b"api.deezer.com") {
            return "deezer.com, dzcdn.net";
        }

        if total_len >= OVERLAP {
            buf.copy_within(total_len - OVERLAP..total_len, 0);
            tail_len = OVERLAP;
        } else {
            tail_len = total_len;
        }
    }
    ""
}

fn is_hex_byte(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_bearer_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
}

fn redact_prefix_run(
    input: &str,
    prefix: &str,
    min_tail: usize,
    pred: fn(u8) -> bool,
    replacement: &str,
) -> String {
    let bytes = input.as_bytes();
    let pb = prefix.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + pb.len() <= bytes.len() && &bytes[i..i + pb.len()] == pb {
            let mut j = i + pb.len();
            while j < bytes.len() && pred(bytes[j]) {
                j += 1;
            }
            if j - (i + pb.len()) >= min_tail {
                out.push_str(replacement);
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_proxy_uris(input: &str) -> String {
    const SCHEMES: &[&str] = &[
        "vless://",
        "trojan://",
        "vmess://",
        "ss://",
        "hysteria2://",
        "hy2://",
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary {
            for &sch in SCHEMES {
                if i + sch.len() <= bytes.len()
                    && bytes[i..i + sch.len()].eq_ignore_ascii_case(sch.as_bytes())
                {
                    let mut j = i + sch.len();
                    while j < bytes.len()
                        && !bytes[j].is_ascii_whitespace()
                        && !matches!(bytes[j], b'"' | b'\'' | b'<' | b'>')
                    {
                        j += 1;
                    }
                    if j > i + sch.len() {
                        out.push_str("<REDACTED_PROXY_URI>");
                        i = j;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_header_value_ci(input: &str, header_prefix: &str, value_pred: fn(u8) -> bool) -> String {
    let bytes = input.as_bytes();
    let pb = header_prefix.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + pb.len() <= bytes.len() && bytes[i..i + pb.len()].eq_ignore_ascii_case(pb) {
            out.push_str(&input[i..i + pb.len()]);
            let mut j = i + pb.len();
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                out.push(bytes[j] as char);
                j += 1;
            }
            let val_start = j;
            while j < bytes.len() && value_pred(bytes[j]) {
                j += 1;
            }
            if j > val_start {
                out.push_str("<REDACTED>");
                i = j;
                continue;
            }
            i = j;
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_url_userinfo(input: &str) -> String {
    const SCHEMES: &[&str] = &["http://", "https://", "socks5://", "socks5h://"];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary {
            for &sch in SCHEMES {
                if i + sch.len() <= bytes.len()
                    && bytes[i..i + sch.len()].eq_ignore_ascii_case(sch.as_bytes())
                {
                    let auth_start = i + sch.len();
                    let mut j = auth_start;
                    let mut at_pos: Option<usize> = None;
                    while j < bytes.len()
                        && !bytes[j].is_ascii_whitespace()
                        && !matches!(bytes[j], b'/' | b'?' | b'#' | b'"' | b'\'' | b'<' | b'>')
                    {
                        if bytes[j] == b'@' {
                            at_pos = Some(j);
                        }
                        j += 1;
                    }
                    if let Some(at) = at_pos {
                        out.push_str(&input[i..auth_start]);
                        out.push_str("<REDACTED>@");
                        i = at + 1;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_query_params_ci(input: &str) -> String {
    const KEYS: &[&str] = &[
        "obfs-password=",
        "password=",
        "pbk=",
        "sid=",
        "token=",
        "key=",
        "auth=",
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary {
            for &k in KEYS {
                if i + k.len() <= bytes.len()
                    && bytes[i..i + k.len()].eq_ignore_ascii_case(k.as_bytes())
                {
                    let mut j = i + k.len();
                    while j < bytes.len()
                        && !bytes[j].is_ascii_whitespace()
                        && !matches!(bytes[j], b'&' | b'"' | b'\'' | b'#')
                    {
                        j += 1;
                    }
                    if j > i + k.len() {
                        out.push_str(&input[i..i + k.len()]);
                        out.push_str("<REDACTED>");
                        i = j;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_json_secret_fields_ci(input: &str) -> String {
    const KEYS: &[&str] = &[
        "\"password\"",
        "\"pass\"",
        "\"publicKey\"",
        "\"shortId\"",
        "\"token\"",
        "\"id\"",
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        for &k in KEYS {
            if i + k.len() <= bytes.len()
                && bytes[i..i + k.len()].eq_ignore_ascii_case(k.as_bytes())
            {
                let mut j = i + k.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b':' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && bytes[j] == b'"' {
                        let open_quote = j;
                        j += 1;
                        while j < bytes.len() {
                            if bytes[j] == b'\\' && j + 1 < bytes.len() {
                                j += 2;
                                continue;
                            }
                            if bytes[j] == b'"' {
                                break;
                            }
                            j += 1;
                        }
                        if j < bytes.len() && bytes[j] == b'"' {
                            out.push_str(&input[i..=open_quote]);
                            out.push_str("<REDACTED>\"");
                            i = j + 1;
                            matched = true;
                            break;
                        }
                    }
                }
            }
        }
        if !matched {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_uuids(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let right_ok = i + 36 == bytes.len()
            || (i + 36 < bytes.len() && !bytes[i + 36].is_ascii_alphanumeric());
        if left_ok && i + 36 <= bytes.len() && right_ok {
            let s = &bytes[i..i + 36];
            let is_uuid = s[8] == b'-'
                && s[13] == b'-'
                && s[18] == b'-'
                && s[23] == b'-'
                && s[0..8].iter().all(|&b| is_hex_byte(b))
                && s[9..13].iter().all(|&b| is_hex_byte(b))
                && s[14..18].iter().all(|&b| is_hex_byte(b))
                && s[19..23].iter().all(|&b| is_hex_byte(b))
                && s[24..36].iter().all(|&b| is_hex_byte(b));
            if is_uuid {
                out.push_str("<REDACTED_UUID>");
                i += 36;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_windows_user_paths(input: &str) -> String {
    const PREFIXES: &[(&[u8], &str)] = &[
        (b"C:\\\\Users\\\\", r"C:\\Users\\<USER>\\"),
        (b"C:\\Users\\", r"C:\Users\<USER>\"),
        (b"C:/Users/", "C:/Users/<USER>/"),
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        for &(prefix, replacement) in PREFIXES {
            if i + prefix.len() <= bytes.len()
                && bytes[i..i + prefix.len()].eq_ignore_ascii_case(prefix)
            {
                let mut j = i + prefix.len();
                while j < bytes.len() && !matches!(bytes[j], b'\\' | b'/' | b'\r' | b'\n' | b'"') {
                    j += 1;
                }
                if j > i + prefix.len() {
                    if prefix == b"C:\\\\Users\\\\"
                        && j + 1 < bytes.len()
                        && bytes[j] == b'\\'
                        && bytes[j + 1] == b'\\'
                    {
                        out.push_str(replacement);
                        i = j + 2;
                        matched = true;
                        break;
                    } else if prefix != b"C:\\\\Users\\\\"
                        && j < bytes.len()
                        && matches!(bytes[j], b'\\' | b'/')
                    {
                        out.push_str(replacement);
                        i = j + 1;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Strips auth tokens, GitHub tokens, proxy URIs, credentials, UUIDs, and Windows usernames.
pub fn redact_sensitive_text(input: &str, current_token: Option<&str>) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut s = input.to_string();
    if let Some(tok) = current_token {
        let t = tok.trim_start_matches('\u{feff}').trim();
        if !t.is_empty() {
            s = s.replace(t, "<REDACTED_TOKEN>");
        }
    }
    for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        s = redact_prefix_run(&s, prefix, 10, is_token_char, "<REDACTED_GH_TOKEN>");
    }
    s = redact_prefix_run(&s, "github_pat_", 10, is_token_char, "<REDACTED_GH_PAT>");
    s = redact_header_value_ci(&s, "Bearer ", is_bearer_char);
    s = redact_header_value_ci(&s, "Basic ", is_bearer_char);
    s = redact_header_value_ci(&s, "X-UnityMesh-Token:", |b| {
        !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b',' | b'}' | b']')
    });
    s = redact_proxy_uris(&s);
    s = redact_url_userinfo(&s);
    s = redact_query_params_ci(&s);
    s = redact_json_secret_fields_ci(&s);
    s = redact_uuids(&s);
    s = redact_windows_user_paths(&s);
    s
}

/// Computes standard Git blob SHA-1 (`"blob <len>\0" + bytes`) as 40 lowercase hex chars.
pub fn git_blob_sha1_bytes(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", data.len()).as_bytes());
    hasher.update(data);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

pub fn git_blob_sha1_file(path: &Path) -> std::io::Result<String> {
    let meta = std::fs::metadata(path)?;
    let mut f = File::open(path)?;
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", meta.len()).as_bytes());
    let mut buf = vec![0u8; 262_144];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

/// Computes lowercase 64-char hex SHA-256 of an in-memory byte slice.
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

/// Computes lowercase 64-char hex SHA-256 of a file using streaming 64 KiB reads.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 65_536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

pub fn normalize_version(raw: &str) -> String {
    let trimmed = raw
        .trim_start_matches('\u{feff}')
        .trim()
        .trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() == 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return format!("{trimmed}.0");
    }
    trimmed.to_string()
}

pub fn parse_version_tuple(raw: &str) -> Option<(u64, u64, u64, u64)> {
    let norm = normalize_version(raw);
    let parts: Vec<&str> = norm.split('.').collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let a = parts[0].parse::<u64>().ok()?;
    let b = parts[1].parse::<u64>().ok()?;
    let c = parts[2].parse::<u64>().ok()?;
    let d = if parts.len() == 4 {
        parts[3].parse::<u64>().ok()?
    } else {
        0
    };
    Some((a, b, c, d))
}

pub fn is_remote_version_newer(local_ver: &str, remote_ver: &str) -> bool {
    let ln = normalize_version(local_ver);
    let rn = normalize_version(remote_ver);
    match (parse_version_tuple(&ln), parse_version_tuple(&rn)) {
        (Some(lv), Some(rv)) => rv > lv,
        _ => false,
    }
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let sl = bytes.get(off..end)?;
    Some(u16::from_le_bytes([sl[0], sl[1]]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let sl = bytes.get(off..end)?;
    Some(u32::from_le_bytes([sl[0], sl[1], sl[2], sl[3]]))
}

/// Validates a 64-bit Windows PE (`IMAGE_FILE_MACHINE_AMD64` + PE32+) and returns all imported DLL names.
pub fn validate_pe64_and_imports(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() < 64 || &bytes[0..2] != b"MZ" {
        return Err("Missing PE MZ header".to_string());
    }
    let pe_off = read_u32_le(bytes, 60).ok_or("Missing e_lfanew")? as usize;
    let pe_sig_end = pe_off.checked_add(4).ok_or("Invalid PE offset overflow")?;
    if bytes.get(pe_off..pe_sig_end) != Some(b"PE\0\0") {
        return Err("Invalid PE signature".to_string());
    }
    let coff_off = pe_sig_end;
    let machine = read_u16_le(bytes, coff_off).ok_or("Truncated COFF header")?;
    if machine != 0x8664 {
        return Err(format!(
            "Expected AMD64 machine 0x8664, got 0x{machine:04x}"
        ));
    }
    let num_sections = read_u16_le(bytes, coff_off + 2).ok_or("Missing section count")? as usize;
    let opt_size =
        read_u16_le(bytes, coff_off + 16).ok_or("Missing optional header size")? as usize;
    if opt_size < 112 {
        return Err(format!("PE32+ optional header too small: {opt_size}"));
    }
    let opt_off = coff_off
        .checked_add(20)
        .ok_or("Optional header offset overflow")?;
    let magic = read_u16_le(bytes, opt_off).ok_or("Missing optional magic")?;
    if magic != 0x20b {
        return Err(format!("Expected PE32+ magic 0x20b, got 0x{magic:04x}"));
    }
    let num_rva_sizes = read_u32_le(bytes, opt_off.checked_add(108).ok_or("Offset overflow")?)
        .ok_or("Missing NumberOfRvaAndSizes")?;
    let mut sections = Vec::with_capacity(num_sections.min(128));
    let sec_base = opt_off
        .checked_add(opt_size)
        .ok_or("Section table offset overflow")?;
    for idx in 0..num_sections {
        let s_delta = idx.checked_mul(40).ok_or("Section offset overflow")?;
        let s_off = sec_base
            .checked_add(s_delta)
            .ok_or("Section offset overflow")?;
        let v_size = read_u32_le(bytes, s_off + 8).ok_or("Truncated section header")?;
        let v_addr = read_u32_le(bytes, s_off + 12).ok_or("Truncated section header")?;
        let raw_size = read_u32_le(bytes, s_off + 16).ok_or("Truncated section header")?;
        let raw_ptr = read_u32_le(bytes, s_off + 20).ok_or("Truncated section header")?;
        sections.push((v_addr, v_size.max(raw_size), raw_ptr, raw_size));
    }
    let rva_to_off = |rva: u32| -> Option<usize> {
        for &(va, span, raw_ptr, raw_size) in &sections {
            if rva >= va && rva < va.saturating_add(span) {
                let delta = rva - va;
                if delta < raw_size {
                    return raw_ptr.checked_add(delta).map(|v| v as usize);
                }
            }
        }
        None
    };

    let mut dlls = Vec::new();
    if num_rva_sizes >= 2 && opt_size >= 128 {
        // DataDirectory[1] = Import Table (offset 112 + 8 = 120 in PE32+ optional header)
        let imp_rva = read_u32_le(bytes, opt_off + 120).unwrap_or(0);
        if imp_rva != 0 {
            if let Some(mut desc_off) = rva_to_off(imp_rva) {
                for _ in 0..512 {
                    let Some(name_off) = desc_off.checked_add(12) else {
                        break;
                    };
                    let Some(name_rva) = read_u32_le(bytes, name_off) else {
                        break;
                    };
                    let orig_first = read_u32_le(bytes, desc_off).unwrap_or(0);
                    let first_thunk = desc_off
                        .checked_add(16)
                        .and_then(|o| read_u32_le(bytes, o))
                        .unwrap_or(0);
                    if orig_first == 0 && name_rva == 0 && first_thunk == 0 {
                        break;
                    }
                    if let Some(n_off) = rva_to_off(name_rva) {
                        if let Some(tail) = bytes.get(n_off..) {
                            let end = tail
                                .iter()
                                .position(|&b| b == 0)
                                .unwrap_or(tail.len().min(256));
                            let name = String::from_utf8_lossy(&tail[..end]).to_ascii_lowercase();
                            if !name.is_empty() && !dlls.contains(&name) {
                                dlls.push(name);
                            }
                        }
                    }
                    let Some(next_off) = desc_off.checked_add(20) else {
                        break;
                    };
                    desc_off = next_off;
                }
            }
        }
    }
    Ok(dlls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_proxy_never_bypasses_ai_services() {
        let np = build_no_proxy_env_value();
        assert!(np.contains("127.0.0.0/8"));
        assert!(np.contains("[::1]"));
        for ai in [
            "chatgpt.com",
            "gemini.google.com",
            "claude.ai",
            "openai.com",
        ] {
            assert!(!np.contains(ai), "NO_PROXY must not bypass {ai}");
        }
    }

    #[test]
    fn detect_app_mode_and_graceful_close_rules() {
        assert_eq!(
            detect_app_mode(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            "chromium_policy"
        );
        assert_eq!(
            detect_app_mode(r"C:\Apps\Opera GX\opera.exe"),
            "chromium_lnk"
        );
        assert_eq!(detect_app_mode(r"C:\Apps\Zen\zen.exe"), "gecko");
        assert_eq!(
            detect_app_mode(r"C:\Apps\Discord\Discord.exe"),
            "discord_tun"
        );
        assert_eq!(detect_app_mode(r"C:\Apps\Serein\serein.exe"), "serein_tun");
        assert_eq!(detect_app_mode(r"C:\Apps\VSCode\Code.exe"), "chromium");
        assert_eq!(detect_app_mode(r"C:\Apps\Custom\tool.exe"), "proxy_env");

        for m in ["chromium_policy", "gecko", "chromium_lnk"] {
            assert!(should_graceful_close_before_autofix(m));
        }
        for m in [
            "chromium",
            "proxy_env",
            "discord_tun",
            "serein_tun",
            "telegram_tun",
            "",
        ] {
            assert!(!should_graceful_close_before_autofix(m));
        }
        assert!(!should_graceful_close_target(
            "chromium_policy",
            "chrome.exe"
        ));

        let tmp = tempfile::tempdir().unwrap();
        let fake_chrome = tmp.path().join("chrome.exe");
        std::fs::write(&fake_chrome, b"MZ_api.openai.com_test").unwrap();
        assert!(should_graceful_close_target(
            "chromium_policy",
            &fake_chrome.to_string_lossy()
        ));
        assert!(!should_graceful_close_target(
            "chromium",
            &fake_chrome.to_string_lossy()
        ));
        // N4: never binary-scan known browser executable
        assert_eq!(
            resolve_gui_preset_domains(&fake_chrome.to_string_lossy(), true),
            ""
        );

        let fake_twitch = tmp.path().join("custom-stream.exe");
        std::fs::write(&fake_twitch, b"MZ_xxx_api.twitch.tv_yyy").unwrap();
        assert!(
            resolve_gui_preset_domains(&fake_twitch.to_string_lossy(), true).contains("twitch.tv")
        );
    }

    #[test]
    fn redact_sensitive_text_masks_all_secrets() {
        let sample = concat!(
            "tok=abc123token ",
            "ghp_1234567890abcdef ",
            "github_pat_1234567890abcdef ",
            "Authorization: Bearer eyJhbGciOi.abc ",
            "X-UnityMesh-Token: secretval ",
            "vless://11111111-2222-3333-4444-555555555555@example.com:443?pbk=abc123&sid=deadbeef#x ",
            "{\"password\":\"hunter2\",\"publicKey\":\"k1\"} ",
            "11111111-2222-3333-4444-555555555555 ",
            "C:\\Users\\Alice\\Desktop\\file.txt"
        );
        let red = redact_sensitive_text(sample, Some("abc123token"));
        assert!(!red.contains("abc123token"));
        assert!(!red.contains("ghp_1234567890"));
        assert!(!red.contains("github_pat_1234567890"));
        assert!(!red.contains("eyJhbGciOi"));
        assert!(!red.contains("secretval"));
        assert!(!red.contains("vless://"));
        assert!(!red.contains("hunter2"));
        assert!(!red.contains("11111111-2222-3333-4444-555555555555"));
        assert!(!red.contains("Alice"));
        assert!(red.contains(r"C:\Users\<USER>\Desktop\file.txt"));
    }

    #[test]
    fn git_blob_sha1_matches_git_hash_object() {
        // `printf 'hello\n' | git hash-object --stdin` == ce013625030ba8dba906f756967f9e9ca394464a
        assert_eq!(
            git_blob_sha1_bytes(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        // Empty blob SHA-1 in Git is always e69de29bb2d1d6434b8b29ae775ad8c2e48c5391
        assert_eq!(
            git_blob_sha1_bytes(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
    }

    #[test]
    fn sha256_bytes_and_file_roundtrip() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let payload = b"unitymesh-release-asset-sha256-test".repeat(3000);
        let expected = sha256_bytes(&payload);
        let tmp = tempfile::tempdir().unwrap();
        let file_path = tmp.path().join("asset.bin");
        std::fs::write(&file_path, &payload).unwrap();
        assert_eq!(sha256_file(&file_path).unwrap(), expected);
    }

    #[test]
    fn version_comparison_and_formatting() {
        assert!(is_remote_version_newer("3.20.2", "3.21.0"));
        assert!(is_remote_version_newer("3.20.2", "v3.20.10"));
        assert!(!is_remote_version_newer("3.20.2", "3.20.2"));
        assert!(!is_remote_version_newer("3.21.0", "3.20.9"));
        assert_eq!(format_bytes(0), "0 МБ");
        assert_eq!(format_bytes(512), "1 КБ");
        assert_eq!(format_bytes(10 * 1_048_576), "10.0 МБ");
        assert_eq!(format_uptime(3661), "01:01:01");
        assert_eq!(format_speed(250_000.0), "2.0 Мбит/с");
        assert_eq!(quote_win32_arg("plain"), "plain");
        assert_eq!(quote_win32_arg(r#"a b "c""#), r#""a b \"c\"""#);
    }

    #[test]
    fn audit_c1_redactor_pe_and_version_hardening() {
        // Escaped quote inside JSON secret field must not expose trailing secret or break JSON
        let j = r#"{"password":"ab\"cd_secret","other":"ok"}"#;
        let rj = redact_sensitive_text(j, None);
        assert!(rj.contains(r#""password":"<REDACTED>""#), "got {rj}");
        assert!(!rj.contains("cd_secret"), "got {rj}");
        assert!(rj.contains(r#""other":"ok""#), "got {rj}");

        // HTTP/SOCKS proxy userinfo, Basic header, query tokens, BOM token, JSON-escaped user path
        let raw = r#"http://user:pw123@proxy.example:8080/sub?token=sek1&key=sek2 Basic dXNlcjpwYXNz X-UnityMesh-Token:mytok,"C:\\Users\\Alice\\state.json""#;
        let rr = redact_sensitive_text(raw, Some("\u{feff}mytok"));
        for leaked in [
            "user:pw123",
            "sek1",
            "sek2",
            "dXNlcjpwYXNz",
            "mytok",
            "Alice",
        ] {
            assert!(!rr.contains(leaked), "leaked {leaked} in {rr}");
        }
        assert!(rr.contains(r"C:\\Users\\<USER>\\state.json"), "got {rr}");
        assert!(
            rr.contains("\",") || rr.contains(",\""),
            "delims lost in {rr}"
        );

        // BOM before whitespace in normalize_version; non-semver remote returns false
        assert_eq!(normalize_version("\u{feff}  v3.20.4  "), "3.20.4");
        assert!(!is_remote_version_newer("3.20.4", "not-a-version"));
        assert!(!is_remote_version_newer("3.20.4", "latest"));

        // Crafted PE with huge e_lfanew overflow must return Err instead of panicking
        let mut fake = vec![0u8; 64];
        fake[0] = b'M';
        fake[1] = b'Z';
        fake[60..64].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert!(validate_pe64_and_imports(&fake).is_err());

        // Short optional header (<112 bytes) must return Err
        let mut small_opt = vec![0u8; 256];
        small_opt[0] = b'M';
        small_opt[1] = b'Z';
        small_opt[60..64].copy_from_slice(&64u32.to_le_bytes());
        small_opt[64..68].copy_from_slice(b"PE\0\0");
        small_opt[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        small_opt[84..86].copy_from_slice(&40u16.to_le_bytes());
        assert!(validate_pe64_and_imports(&small_opt).is_err());
    }
}
