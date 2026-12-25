use std::collections::HashSet;
use std::net::Ipv4Addr;

pub const DISCORD_DOMAINS: &[&str] = &[
    "discord.com",
    "discord.gg",
    "discordapp.com",
    "discordapp.net",
    "discord.media",
    "discord.co",
    "discord.app",
    "discord.design",
    "discord.dev",
    "discord.gift",
    "discord.gifts",
    "discord.new",
    "discord.store",
    "discord.tools",
    "discordcdn.com",
    "discordmerch.com",
    "discordpartygames.com",
    "discordactivities.com",
    "discord-activities.com",
    "discordsays.com",
    "discordsez.com",
    "discordstatus.com",
    "dis.gd",
    "discord-attachments-uploads-prd.storage.googleapis.com",
    "tenor.com",
];

pub const SPOTIFY_DOMAINS: &[&str] = &["spotify.com", "scdn.co", "spotifycdn.com"];
pub const ROBLOX_CDN_DOMAINS: &[&str] = &["rbxcdn.com"];

pub const DISCORD_VOICE_CIDRS: &[&str] = &[
    "104.29.0.0/16",
    "162.159.128.0/17",
    "66.22.192.0/18",
    "138.128.136.0/21",
    "34.0.192.0/18",
    "34.1.192.0/18",
    "34.88.0.0/16",
    "34.90.0.0/15",
    "34.118.0.0/16",
    "34.141.128.0/17",
    "34.159.0.0/16",
    "35.204.0.0/16",
    "35.207.0.0/16",
    "35.213.128.0/18",
    "35.214.0.0/16",
    "35.215.0.0/16",
    "35.217.0.0/16",
    "35.219.0.0/16",
    "35.228.0.0/16",
];

pub const TELEGRAM_DOMAINS: &[&str] = &[
    "telegram.org",
    "t.me",
    "telegra.ph",
    "tdesktop.com",
    "telesco.pe",
    "telegram.me",
    "tg.dev",
];

pub const TELEGRAM_CIDRS: &[&str] = &[
    "91.108.56.0/22",
    "91.108.4.0/22",
    "91.108.8.0/22",
    "91.108.16.0/22",
    "91.108.12.0/22",
    "149.154.160.0/20",
    "91.105.192.0/23",
    "91.108.20.0/22",
    "185.76.151.0/24",
];

pub const TELEGRAM_IPV6_CIDRS: &[&str] =
    &["2001:b28:f230::/44", "2001:67c:4e8::/48", "2a0a:f280::/32"];

pub const ANTIGRAVITY_CORE_DOMAINS: &[&str] = &[
    "daily-cloudcode-pa.googleapis.com",
    "cloudcode-pa.googleapis.com",
    "generativelanguage.googleapis.com",
    "aicode.googleapis.com",
    "antigravity.google",
    "antigravity-unleash.goog",
    "codeassist.google.com",
    "ide-pa.googleapis.com",
    "oauth2.googleapis.com",
    "play.googleapis.com",
];

pub const RU_BYPASS_DOMAINS: &[&str] = &[
    "domain:ru",
    "domain:su",
    "domain:xn--p1ai",
    "domain:moscow",
    "domain:xn--80adxhks",
    "domain:xn--p1acf",
    "domain:tatar",
    "domain:xn--d1acj3b",
    "domain:ozonusercontent.com",
    "domain:ozon.st",
    "domain:ozon.travel",
    "domain:ozon.tech",
    "domain:ozon.com",
    "domain:wbbasket.ru",
    "domain:wbstatic.net",
    "domain:vk.com",
    "domain:vk.me",
    "domain:userapi.com",
    "domain:vkuservideo.net",
    "domain:vkuseraudio.net",
    "domain:vk-cdn.net",
    "domain:vk-portal.net",
    "domain:mycdn.me",
    "domain:yandex.com",
    "domain:yandex.net",
    "domain:yastatic.net",
    "domain:avito.st",
    "domain:sberbank.com",
    "domain:tinkoff.com",
    "domain:alfabank.com",
    "domain:2gis.com",
    "domain:2gis.biz",
    "domain:ok.me",
    "domain:habr.com",
    "domain:ivi.tv",
    "domain:premier.one",
    "domain:smailru.net",
    "domain:pobeda.aero",
    "domain:lenta.com",
    "domain:moex.com",
    "domain:stepik.org",
    "domain:megafon.com",
    "domain:mts.com",
    "domain:beeline.com",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserSpec {
    pub key: String,
    pub name: String,
    pub exe: String,
    pub mode: String,
    pub policy_key: String,
    pub gecko_rel: String,
}

fn is_valid_clean_domain(d: &str) -> bool {
    let mut parts = d.split('.');
    let mut count = 0usize;
    for label in &mut parts {
        if label.is_empty()
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return false;
        }
        count += 1;
    }
    count >= 2
}

pub fn parse_clean_domains(raw_domains: &str) -> Vec<String> {
    let mut res = Vec::new();
    let mut seen = HashSet::new();
    if raw_domains.trim().is_empty() {
        return res;
    }
    for tok in raw_domains.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        if tok.is_empty() {
            continue;
        }
        let lower = tok.trim().to_ascii_lowercase();
        let no_scheme = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .unwrap_or(&lower);
        let no_path = no_scheme.split('/').next().unwrap_or("");
        let no_port = match no_path.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => h,
            _ => no_path,
        };
        let d = no_port.trim_start_matches('.').trim();
        if is_valid_clean_domain(d) && seen.insert(d.to_string()) {
            res.push(d.to_string());
        }
    }
    res
}

pub fn parse_domain_list(items: &[String]) -> Vec<String> {
    parse_clean_domains(&items.join(","))
}

fn parse_ipv4_cidr(cidr: &str) -> Option<(u32, u32)> {
    let (net_str, prefix_str) = cidr.trim().split_once('/')?;
    if prefix_str.is_empty()
        || !prefix_str.bytes().all(|b| b.is_ascii_digit())
        || (prefix_str.len() > 1 && prefix_str.starts_with('0'))
    {
        return None;
    }
    let prefix = prefix_str.parse::<u32>().ok()?;
    if prefix > 32 {
        return None;
    }
    let net = net_str.parse::<Ipv4Addr>().ok()?;
    let mask = if prefix == 0 {
        0u32
    } else {
        !0u32 << (32 - prefix)
    };
    let start = u32::from(net) & mask;
    let end = start | !mask;
    Some((start, end))
}

fn cidrs_overlap(a: &str, b: &str) -> bool {
    let (Some((a_start, a_end)), Some((b_start, b_end))) = (parse_ipv4_cidr(a), parse_ipv4_cidr(b))
    else {
        return false;
    };
    a_start <= b_end && b_start <= a_end
}

pub fn ipv4_in_cidr(ip: Ipv4Addr, cidr: &str) -> bool {
    let Some((start, end)) = parse_ipv4_cidr(cidr) else {
        return false;
    };
    let v = u32::from(ip);
    v >= start && v <= end
}

pub fn is_safe_extra_cidr(
    cidr: &str,
    vpn_server_host: Option<&str>,
    local_dns: Option<&str>,
) -> bool {
    let trimmed = cidr.trim();
    let Some((ip_str, prefix_str)) = trimmed.split_once('/') else {
        return false;
    };
    if prefix_str.is_empty()
        || !prefix_str.bytes().all(|b| b.is_ascii_digit())
        || (prefix_str.len() > 1 && prefix_str.starts_with('0'))
    {
        return false;
    }
    let Ok(prefix) = prefix_str.parse::<u32>() else {
        return false;
    };
    if !(20..=32).contains(&prefix) {
        return false;
    }
    if ip_str.parse::<Ipv4Addr>().is_err() {
        return false;
    }

    const BLOCKED_CIDRS: &[&str] = &[
        "0.0.0.0/8",
        "10.0.0.0/8",
        "100.64.0.0/10",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "198.18.0.0/15",
        "224.0.0.0/3",
        "128.116.0.0/17",
        "1.1.1.0/24",
        "1.0.0.0/24",
        "8.8.8.0/24",
        "8.8.4.0/24",
        "9.9.9.0/24",
        "149.112.112.0/24",
        "77.88.8.0/24",
        "208.67.222.0/24",
        "208.67.220.0/24",
    ];
    for blocked in BLOCKED_CIDRS {
        if cidrs_overlap(trimmed, blocked) {
            return false;
        }
    }

    if let Some(vpn_host) = vpn_server_host {
        if let Ok(vpn_ip) = vpn_host.trim().parse::<Ipv4Addr>() {
            if ipv4_in_cidr(vpn_ip, trimmed) {
                return false;
            }
            let [v0, v1, v2, _] = vpn_ip.octets();
            let vpn_slash24 = format!("{v0}.{v1}.{v2}.0/24");
            if cidrs_overlap(trimmed, &vpn_slash24) {
                return false;
            }
        }
    }

    if let Some(dns_host) = local_dns {
        if let Ok(dns_ip) = dns_host.trim().parse::<Ipv4Addr>() {
            if ipv4_in_cidr(dns_ip, trimmed) {
                return false;
            }
        }
    }

    true
}

pub fn chromium_proxy_bypass_list(separator: char) -> &'static str {
    if separator == ';' {
        "localhost;127.0.0.1;127.0.0.0/8;[::1];192.168.*;10.*;172.16.0.0/12;<local>"
    } else {
        "localhost,127.0.0.1,127.0.0.0/8,[::1],192.168.0.0/16,10.0.0.0/8,172.16.0.0/12,<local>"
    }
}

pub fn gecko_no_proxies_on() -> &'static str {
    "localhost, 127.0.0.1, 127.0.0.0/8, 192.168.0.0/16, 10.0.0.0/8, 172.16.0.0/12"
}

pub fn desired_chromium_proxy_policy(port: u16, _full_vpn: bool) -> Option<String> {
    if port == 0 {
        return None;
    }
    let bypass = chromium_proxy_bypass_list(',');
    Some(format!(
        r#"{{"ProxyMode":"fixed_servers","ProxyServer":"socks5://127.0.0.1:{port}","ProxyBypassList":"{bypass}"}}"#
    ))
}

pub fn sanitize_pac_bypass_domains(domains: &[String]) -> Vec<String> {
    let mut clean = Vec::new();
    let mut seen = HashSet::new();
    for raw in domains {
        let d = raw.trim().trim_matches('.').to_ascii_lowercase();
        if d.is_empty() || d.len() > 253 {
            continue;
        }
        let ok = d
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
        if ok && seen.insert(d.clone()) {
            clean.push(d);
        }
    }
    clean
}

pub fn build_pac_script(proxy_port: u16, bypass_domains: &[String]) -> String {
    let doms = sanitize_pac_bypass_domains(bypass_domains);
    let mut sb = String::with_capacity(1024);
    sb.push_str("function FindProxyForURL(url, host) {\n");
    sb.push_str("  var h = (host || \"\").toLowerCase().replace(/\\.$/, \"\");\n");
    sb.push_str("  if (!h) return \"DIRECT\";\n");
    sb.push_str("  var isV6 = (h.indexOf(\":\") !== -1);\n");
    sb.push_str(
        "  var hb = (h.charAt(0) === \"[\" && h.charAt(h.length - 1) === \"]\") ? h.slice(1, -1) : h;\n",
    );
    sb.push_str("  if (isV6) {\n");
    sb.push_str(
        "    if (hb === \"::1\" || /^f[cd][0-9a-f]{0,2}:/.test(hb) || /^fe[89ab][0-9a-f]:/.test(hb) || /^::ffff:(127\\.|10\\.|192\\.168\\.|169\\.254\\.|172\\.(1[6-9]|2\\d|3[01])\\.)/.test(hb)) return \"DIRECT\";\n",
    );
    sb.push_str(&format!("    return \"SOCKS5 127.0.0.1:{proxy_port}\";\n"));
    sb.push_str("  }\n");
    sb.push_str("  if (h.indexOf(\".\") === -1 || h === \"localhost\" || ");
    sb.push_str(
        "/^127\\./.test(h) || /^10\\./.test(h) || /^192\\.168\\./.test(h) || /^169\\.254\\./.test(h) || ",
    );
    sb.push_str("/^172\\.(1[6-9]|2\\d|3[01])\\./.test(h)) return \"DIRECT\";\n");
    sb.push_str("  var d = [");
    for (i, dom) in doms.iter().enumerate() {
        if i > 0 {
            sb.push(',');
        }
        sb.push('"');
        sb.push_str(dom);
        sb.push('"');
    }
    sb.push_str("];\n");
    sb.push_str("  for (var i = 0; i < d.length; i++) {\n");
    sb.push_str("    var x = d[i];\n");
    sb.push_str(
        "    if (h === x || (h.length > x.length && h.slice(-(x.length + 1)) === \".\" + x)) return \"DIRECT\";\n",
    );
    sb.push_str("  }\n");
    sb.push_str(&format!("  return \"SOCKS5 127.0.0.1:{proxy_port}\";\n"));
    sb.push_str("}\n");
    sb
}

pub fn is_valid_pac_port(port: u16) -> bool {
    (10808..=10899).contains(&port)
}

fn path_leaf_lower(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_lowercase()
}

pub fn resolve_browser_spec(exe_path: &str, fallback_name: Option<&str>) -> Option<BrowserSpec> {
    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() {
        return None;
    }
    let low = clean.replace('/', "\\").to_lowercase();
    let leaf = path_leaf_lower(clean);
    if low.contains(r"\tor browser\") || leaf == "iexplore.exe" || leaf == "msedgewebview2.exe" {
        return None;
    }

    let make = |key: &str, name: &str, mode: &str, policy_key: &str, gecko_rel: &str| BrowserSpec {
        key: key.to_string(),
        name: name.to_string(),
        exe: clean.to_string(),
        mode: mode.to_string(),
        policy_key: policy_key.to_string(),
        gecko_rel: gecko_rel.to_string(),
    };

    if leaf == "zen.exe" {
        return Some(make("zen", "Zen Browser", "gecko", "", r"zen\Profiles"));
    }
    if leaf == "msedge.exe" {
        return Some(make(
            "msedge",
            "Microsoft Edge",
            "chromium_policy",
            r"HKLM:\SOFTWARE\Policies\Microsoft\Edge",
            "",
        ));
    }
    if leaf == "chrome.exe" && (low.contains(r"\google\chrome") || low == "chrome.exe") {
        return Some(make(
            "chrome",
            "Google Chrome",
            "chromium_policy",
            r"HKLM:\SOFTWARE\Policies\Google\Chrome",
            "",
        ));
    }
    if leaf == "brave.exe" {
        return Some(make(
            "brave",
            "Brave Browser",
            "chromium_policy",
            r"HKLM:\SOFTWARE\Policies\BraveSoftware\Brave",
            "",
        ));
    }
    if leaf == "vivaldi.exe" {
        return Some(make(
            "vivaldi",
            "Vivaldi",
            "chromium_policy",
            r"HKLM:\SOFTWARE\Policies\Vivaldi",
            "",
        ));
    }
    if leaf == "chromium.exe"
        || leaf == "thorium.exe"
        || (leaf == "chrome.exe" && low.contains(r"\chromium"))
    {
        let disp = if leaf == "thorium.exe" {
            "Thorium"
        } else {
            "Chromium"
        };
        return Some(make(
            "chromium",
            disp,
            "chromium_policy",
            r"HKLM:\SOFTWARE\Policies\Chromium",
            "",
        ));
    }
    if leaf == "firefox.exe" {
        return Some(make(
            "firefox",
            "Mozilla Firefox",
            "gecko",
            "",
            r"Mozilla\Firefox\Profiles",
        ));
    }
    if leaf == "librewolf.exe" {
        return Some(make(
            "librewolf",
            "LibreWolf",
            "gecko",
            "",
            r"librewolf\Profiles",
        ));
    }
    if leaf == "waterfox.exe" {
        return Some(make(
            "waterfox",
            "Waterfox",
            "gecko",
            "",
            r"Waterfox\Profiles",
        ));
    }
    if leaf == "floorp.exe" {
        return Some(make("floorp", "Floorp", "gecko", "", r"Floorp\Profiles"));
    }
    if (leaf == "opera.exe" || leaf == "launcher.exe") && low.contains(r"\opera gx") {
        return Some(make("operagx", "Opera GX", "chromium_lnk", "", ""));
    }
    if (leaf == "opera.exe" || leaf == "launcher.exe") && low.contains(r"\opera") {
        return Some(make("opera", "Opera", "chromium_lnk", "", ""));
    }
    if leaf == "browser.exe" && low.contains(r"\yandexbrowser") {
        return Some(make("yandex", "Yandex Browser", "chromium_lnk", "", ""));
    }
    if leaf == "arc.exe" {
        return Some(make("arc", "Arc", "chromium_lnk", "", ""));
    }
    if let Some(fb) = fallback_name.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(BrowserSpec {
            key: low,
            name: fb.to_string(),
            exe: clean.to_string(),
            mode: "chromium_lnk".to_string(),
            policy_key: String::new(),
            gecko_rel: String::new(),
        });
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomAppPreset {
    pub domains: String,
    pub is_discord_fork: bool,
    pub is_telegram_fork: bool,
}

/// Pure filename-based custom app preset resolver (matching `Resolve-CustomAppPreset` in `hooks-tun.ps1`,
/// without touching the filesystem). Known browsers ALWAYS return `None`.
pub fn resolve_custom_app_preset(exe_path: &str) -> Option<CustomAppPreset> {
    if exe_path.trim().is_empty() || resolve_browser_spec(exe_path, None).is_some() {
        return None;
    }
    let leaf = path_leaf_lower(exe_path.trim().trim_matches('"'));
    let preset = |domains: &str, is_discord_fork: bool, is_telegram_fork: bool| CustomAppPreset {
        domains: domains.to_string(),
        is_discord_fork,
        is_telegram_fork,
    };

    if matches!(leaf.as_str(), "studio64.exe" | "studio.exe") {
        return Some(preset(
            "dl.google.com, dl-ssl.google.com, android.com, developer.android.com, services.gradle.org, plugins.gradle.org, repo.maven.apache.org, repo1.maven.apache.org, jcenter.bintray.com, jitpack.io, jetbrains.com, jb.gg, jetbrains.ai, generativelanguage.googleapis.com, firebaseml.googleapis.com, androidstudio-pa.googleapis.com",
            false,
            false,
        ));
    }
    if matches!(
        leaf.as_str(),
        "idea64.exe"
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
    ) {
        return Some(preset(
            "jetbrains.com, jb.gg, jetbrains.ai, api.jetbrains.ai, repo.maven.apache.org, services.gradle.org, plugins.gradle.org, github.com, api.github.com, raw.githubusercontent.com",
            false,
            false,
        ));
    }
    if matches!(
        leaf.as_str(),
        "vesktop.exe" | "equibop.exe" | "legcord.exe" | "armcord.exe" | "dorion.exe"
    ) || leaf.contains("discord")
        || leaf.contains("serein")
    {
        return Some(preset(&DISCORD_DOMAINS.join(", "), true, false));
    }
    if leaf == "spotube.exe" {
        return Some(preset(
            "spotify.com, scdn.co, spotifycdn.com, youtube.com, googlevideo.com, ytimg.com, music.youtube.com, googleapis.com",
            false,
            false,
        ));
    }
    if leaf.contains("spoti") {
        return Some(preset(
            "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, spotifast.rocks, lrclib.net",
            false,
            false,
        ));
    }
    if matches!(leaf.as_str(), "youtubemusic.exe" | "youtube music.exe")
        || (leaf.starts_with("ytmdesktop") && leaf.ends_with(".exe"))
    {
        return Some(preset(
            "youtube.com, music.youtube.com, googlevideo.com, ytimg.com, googleusercontent.com, googleapis.com, ggpht.com",
            false,
            false,
        ));
    }
    if matches!(leaf.as_str(), "cider.exe" | "applemusic.exe") {
        return Some(preset("apple.com, mzstatic.com", false, false));
    }
    if leaf == "tidal.exe" {
        return Some(preset("tidal.com, tidalhifi.com", false, false));
    }
    if leaf == "deezer.exe" {
        return Some(preset("deezer.com, dzcdn.net", false, false));
    }
    if leaf == "soundcloud.exe" {
        return Some(preset("soundcloud.com, sndcdn.com", false, false));
    }
    if leaf == "nuclear.exe" {
        return Some(preset(
            "youtube.com, googlevideo.com, ytimg.com, soundcloud.com, bandcamp.com, last.fm",
            false,
            false,
        ));
    }
    if matches!(
        leaf.as_str(),
        "ayugram.exe" | "kotatogram.exe" | "unigram.exe" | "64gram.exe" | "materialgram.exe"
    ) {
        return Some(preset(&TELEGRAM_DOMAINS.join(", "), false, true));
    }
    if leaf == "chatgpt.exe" {
        return Some(preset(
            "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com",
            false,
            false,
        ));
    }
    if leaf == "claude.exe" {
        return Some(preset("claude.ai, anthropic.com", false, false));
    }
    if leaf == "notion.exe" {
        return Some(preset(
            "notion.so, notion.site, notion-static.com",
            false,
            false,
        ));
    }
    if leaf == "twitch.exe" {
        return Some(preset(
            "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net",
            false,
            false,
        ));
    }
    if leaf == "slack.exe" {
        return Some(preset(
            "slack.com, slack-edge.com, slack-imgs.com",
            false,
            false,
        ));
    }
    if leaf == "whatsapp.exe" {
        return Some(preset("whatsapp.com, whatsapp.net", false, false));
    }
    if leaf == "cursor.exe" {
        return Some(preset(
            "cursor.sh, cursor.com, openai.com, anthropic.com, googleapis.com",
            false,
            false,
        ));
    }
    if leaf == "antigravity.exe" {
        return Some(preset(&ANTIGRAVITY_CORE_DOMAINS.join(", "), false, false));
    }
    None
}
