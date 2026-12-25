use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::Read;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};
use unitymesh_core::domains::{
    desired_chromium_proxy_policy, gecko_no_proxies_on, parse_clean_domains, resolve_browser_spec,
    resolve_custom_app_preset, BrowserSpec, CustomAppPreset, DISCORD_DOMAINS,
};
use unitymesh_core::models::{default_apps, AppEntry, DaemonState};
use uuid::Uuid;
use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    BOOL, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HWND,
    LPARAM, NO_ERROR, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, GetIpInterfaceEntry, InitializeIpInterfaceEntry,
    SetInterfaceDnsSettings, SetIpInterfaceEntry, DNS_INTERFACE_SETTINGS,
    DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_IPV6, DNS_SETTING_NAMESERVER, MIB_IPINTERFACE_ROW,
    MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    MIB_TCP_STATE_ESTAB, MIB_TCP_STATE_SYN_SENT, MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID,
    MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, HKEY_USERS,
    KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

use crate::logging::DaemonLogger;
use crate::net_watcher::get_tun_interface_info;
use crate::win_job::{is_pid_alive, snapshot_processes, terminate_pid};

pub const MANAGED_POLICY_SUBKEYS: &[&str] = &[
    r"SOFTWARE\Policies\Microsoft\Edge",
    r"SOFTWARE\Policies\Google\Chrome",
    r"SOFTWARE\Policies\BraveSoftware\Brave",
    r"SOFTWARE\Policies\Vivaldi",
    r"SOFTWARE\Policies\Chromium",
];

const WEBVIEW2_POLICY_SUBKEY: &str =
    r"SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments";
const NRPT_POLICY_SUBKEY: &str =
    r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig";
const NRPT_COMMENT: &str = "UnityMeshDiscord";

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_slice_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            // SAFETY: Valid owned HKEY opened via RegOpenKeyExW/RegCreateKeyExW.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

fn reg_open(root: HKEY, subkey: &str, write: bool) -> Option<RegKeyGuard> {
    let w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    let sam = if write {
        KEY_READ | KEY_WRITE
    } else {
        KEY_READ
    };
    // SAFETY: Standard Win32 registry open.
    let rc = unsafe { RegOpenKeyExW(root, PCWSTR(w.as_ptr()), 0, sam, &mut hkey) };
    if rc == ERROR_SUCCESS {
        Some(RegKeyGuard(hkey))
    } else {
        None
    }
}

fn reg_create(root: HKEY, subkey: &str) -> Option<RegKeyGuard> {
    let w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: Standard Win32 registry create/open.
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if rc == ERROR_SUCCESS {
        Some(RegKeyGuard(hkey))
    } else {
        None
    }
}

fn reg_read_string(hkey: HKEY, name: &str) -> Option<String> {
    let name_w = if name.is_empty() {
        vec![0u16]
    } else {
        to_wide_nul(name)
    };
    let name_ptr = if name.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(name_w.as_ptr())
    };
    let mut ty = REG_VALUE_TYPE(0);
    let mut cb = 0u32;
    // SAFETY: Querying size first.
    let rc = unsafe { RegQueryValueExW(hkey, name_ptr, None, Some(&mut ty), None, Some(&mut cb)) };
    if rc != ERROR_SUCCESS || (ty != REG_SZ && ty != REG_EXPAND_SZ) || cb == 0 || cb > 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; cb as usize];
    let rc2 = unsafe {
        RegQueryValueExW(
            hkey,
            name_ptr,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut cb),
        )
    };
    if rc2 != ERROR_SUCCESS || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        return None;
    }
    let words: Vec<u16> = buf[..(cb as usize)]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    Some(wide_slice_to_string(&words))
}

fn reg_read_multi_sz(hkey: HKEY, name: &str) -> Vec<String> {
    let name_w = to_wide_nul(name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut cb = 0u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS || ty != REG_MULTI_SZ || !(2..=4 * 1024 * 1024).contains(&cb) {
        return Vec::new();
    }
    let mut buf = vec![0u8; cb as usize];
    let rc2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut cb),
        )
    };
    if rc2 != ERROR_SUCCESS || ty != REG_MULTI_SZ {
        return Vec::new();
    }
    let words: Vec<u16> = buf[..(cb as usize)]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let mut out = Vec::new();
    for chunk in words.split(|&w| w == 0) {
        if !chunk.is_empty() {
            out.push(String::from_utf16_lossy(chunk));
        }
    }
    out
}

fn reg_read_binary(hkey: HKEY, name: &str) -> Option<Vec<u8>> {
    let name_w = to_wide_nul(name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut cb = 0u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS || ty != REG_BINARY || cb == 0 || cb > 65536 {
        return None;
    }
    let mut buf = vec![0u8; cb as usize];
    let rc2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut cb),
        )
    };
    if rc2 == ERROR_SUCCESS {
        buf.truncate(cb as usize);
        Some(buf)
    } else {
        None
    }
}

fn reg_write_string(hkey: HKEY, name: &str, value: &str) -> bool {
    let name_w = to_wide_nul(name);
    let val_w = to_wide_nul(value);
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(val_w.as_ptr().cast::<u8>(), val_w.len() * 2) };
    unsafe {
        RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(bytes)) == ERROR_SUCCESS
    }
}

fn reg_write_multi_sz(hkey: HKEY, name: &str, values: &[String]) -> bool {
    let name_w = to_wide_nul(name);
    let mut wide: Vec<u16> = Vec::new();
    for v in values {
        wide.extend(v.encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
    unsafe {
        RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_MULTI_SZ, Some(bytes)) == ERROR_SUCCESS
    }
}

fn reg_write_dword(hkey: HKEY, name: &str, value: u32) -> bool {
    let name_w = to_wide_nul(name);
    let bytes = value.to_le_bytes();
    unsafe {
        RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(&bytes)) == ERROR_SUCCESS
    }
}

fn reg_delete_value(hkey: HKEY, name: &str) {
    let name_w = to_wide_nul(name);
    unsafe {
        let _ = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
    }
}

fn reg_enum_subkeys(hkey: HKEY) -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut buf = vec![0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc == ERROR_SUCCESS {
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        } else {
            break;
        }
        idx += 1;
    }
    out
}

fn reg_enum_value_names(hkey: HKEY) -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut buf = vec![0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc == ERROR_MORE_DATA && buf.len() < 16_384 {
            buf.resize((buf.len() * 2).min(16_384), 0);
            continue;
        }
        if rc == ERROR_SUCCESS {
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        } else {
            break;
        }
        idx += 1;
    }
    out
}

fn policy_subkey_from_ps_path(ps_key: &str) -> &str {
    ps_key
        .strip_prefix(r"HKLM:\")
        .or_else(|| ps_key.strip_prefix(r"HKLM\"))
        .unwrap_or(ps_key)
}

fn is_our_proxy_settings_value(val: &str) -> bool {
    // Matches `127.0.0.1:108\d\d`
    let Some(idx) = val.find("127.0.0.1:108") else {
        return false;
    };
    let rest = &val[idx + "127.0.0.1:108".len()..];
    let bytes = rest.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit()
}

fn is_our_webview_arg(val: &str) -> bool {
    let Some(port_s) = val.strip_prefix("--proxy-server=http://127.0.0.1:") else {
        return false;
    };
    let b = port_s.as_bytes();
    b.len() == 5
        && b[0] == b'1'
        && b[1] == b'0'
        && (b[2] == b'8' || b[2] == b'9')
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit()
}

fn apply_chromium_policy_at(
    root: HKEY,
    subkey: &str,
    spec: &BrowserSpec,
    port: u16,
    logger: &DaemonLogger,
) {
    let Some(desired) = desired_chromium_proxy_policy(port, false) else {
        return;
    };
    let Some(key) = reg_create(root, subkey) else {
        logger.log(&format!(
            "ERROR setting Chromium policy for {}: failed creating {subkey}",
            spec.name
        ));
        return;
    };
    let cur_proxy = reg_read_string(key.0, "ProxySettings").unwrap_or_default();
    if cur_proxy != desired && reg_write_string(key.0, "ProxySettings", &desired) {
        logger.log(&format!(
            "Set Chromium policy ProxySettings ({} -> socks5://127.0.0.1:{port})",
            spec.name
        ));
    }
    let rtc_name = if spec.key == "msedge" {
        "WebRtcLocalhostIpHandling"
    } else {
        "WebRtcIPHandling"
    };
    if reg_read_string(key.0, rtc_name).as_deref() != Some("disable_non_proxied_udp") {
        let _ = reg_write_string(key.0, rtc_name, "disable_non_proxied_udp");
    }
    if reg_read_string(key.0, "DnsOverHttpsMode").as_deref() != Some("off") {
        let _ = reg_write_string(key.0, "DnsOverHttpsMode", "off");
    }
}

pub fn apply_chromium_policy(
    spec: &BrowserSpec,
    port: u16,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) {
    if no_os_hooks || spec.policy_key.is_empty() || port == 0 {
        return;
    }
    let subkey = policy_subkey_from_ps_path(&spec.policy_key);
    apply_chromium_policy_at(HKEY_LOCAL_MACHINE, subkey, spec, port, logger);
}

fn remove_chromium_policy_at(root: HKEY, subkey: &str, label: &str, logger: &DaemonLogger) {
    let Some(key) = reg_open(root, subkey, true) else {
        return;
    };
    let cur_proxy = reg_read_string(key.0, "ProxySettings").unwrap_or_default();
    let cur_rtc = reg_read_string(key.0, "WebRtcIPHandling").unwrap_or_default();
    let cur_edge_rtc = reg_read_string(key.0, "WebRtcLocalhostIpHandling").unwrap_or_default();
    let cur_doh = reg_read_string(key.0, "DnsOverHttpsMode").unwrap_or_default();

    let is_ours_proxy = is_our_proxy_settings_value(&cur_proxy);
    let is_ours_rtc_doh = cur_doh == "off"
        && (cur_rtc == "disable_non_proxied_udp" || cur_edge_rtc == "disable_non_proxied_udp");

    if is_ours_proxy || (cur_proxy.is_empty() && is_ours_rtc_doh) {
        if is_ours_proxy {
            reg_delete_value(key.0, "ProxySettings");
        }
        if cur_rtc == "disable_non_proxied_udp" {
            reg_delete_value(key.0, "WebRtcIPHandling");
        }
        if cur_edge_rtc == "disable_non_proxied_udp" {
            reg_delete_value(key.0, "WebRtcLocalhostIpHandling");
        }
        if cur_doh == "off" {
            reg_delete_value(key.0, "DnsOverHttpsMode");
        }
        logger.log(&format!(
            "Cleaned ProxySettings (+WebRTC/DoH) policy: {label}"
        ));
    }
}

fn remove_chromium_policy_subkey(subkey: &str, label: &str, logger: &DaemonLogger) {
    remove_chromium_policy_at(HKEY_LOCAL_MACHINE, subkey, label, logger);
}

pub fn remove_all_managed_chromium_policies(no_os_hooks: bool, logger: &DaemonLogger) {
    if no_os_hooks {
        return;
    }
    for subkey in MANAGED_POLICY_SUBKEYS {
        remove_chromium_policy_subkey(subkey, subkey, logger);
    }
}

fn sync_webview_proxy_policies_at(
    root: HKEY,
    subkey: &str,
    state: &DaemonState,
    logger: &DaemonLogger,
) {
    let mut wv_map: BTreeMap<String, String> = BTreeMap::new();
    if state.apps.iter().any(|a| a.id == "telegram" && a.enabled) {
        wv_map.insert(
            "Telegram.exe".to_string(),
            "--proxy-server=http://127.0.0.1:10816".to_string(),
        );
        wv_map.insert(
            "AyuGram.exe".to_string(),
            "--proxy-server=http://127.0.0.1:10816".to_string(),
        );
        wv_map.insert(
            "Kotatogram.exe".to_string(),
            "--proxy-server=http://127.0.0.1:10816".to_string(),
        );
    }
    if state.apps.iter().any(|a| a.id == "serein" && a.enabled) {
        wv_map.insert(
            "serein.exe".to_string(),
            "--proxy-server=http://127.0.0.1:10818".to_string(),
        );
    }
    for a in &state.apps {
        if !a.builtin && a.enabled && a.http_port > 0 {
            let leaf = Path::new(a.exe.trim().trim_matches('"'))
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let leaf_low = leaf.to_ascii_lowercase();
            if !leaf.is_empty()
                && (matches!(a.mode.as_str(), "proxy_env" | "chromium" | "serein_tun")
                    || leaf_low.contains("serein"))
            {
                wv_map.insert(
                    leaf,
                    format!("--proxy-server=http://127.0.0.1:{}", a.http_port),
                );
            }
        }
    }

    let key = if wv_map.is_empty() {
        match reg_open(root, subkey, true) {
            Some(k) => k,
            None => return,
        }
    } else {
        match reg_create(root, subkey) {
            Some(k) => k,
            None => return,
        }
    };

    let desired_ci: HashSet<String> = wv_map.keys().map(|k| k.to_ascii_lowercase()).collect();
    let mut updated = false;
    for prop_name in reg_enum_value_names(key.0) {
        if prop_name.trim().is_empty() {
            continue;
        }
        let cur_val = reg_read_string(key.0, &prop_name).unwrap_or_default();
        if is_our_webview_arg(&cur_val) && !desired_ci.contains(&prop_name.to_ascii_lowercase()) {
            reg_delete_value(key.0, &prop_name);
            updated = true;
        }
    }
    for (exe_name, arg_val) in &wv_map {
        let cur_val = reg_read_string(key.0, exe_name).unwrap_or_default();
        // Strictly preserve foreign non-UnityMesh WebView2 arguments; only write if empty or ours.
        if !cur_val.is_empty() && !is_our_webview_arg(&cur_val) {
            continue;
        }
        if cur_val != *arg_val && reg_write_string(key.0, exe_name, arg_val) {
            updated = true;
        }
    }
    if updated {
        logger.log(&format!(
            "Synced Edge WebView2 proxy policies ({} managed app(s))",
            wv_map.len()
        ));
    }
}

pub fn sync_webview_proxy_policies(state: &DaemonState, no_os_hooks: bool, logger: &DaemonLogger) {
    if no_os_hooks {
        return;
    }
    sync_webview_proxy_policies_at(HKEY_LOCAL_MACHINE, WEBVIEW2_POLICY_SUBKEY, state, logger);
}

fn remove_all_managed_webview_proxy_policies_at(root: HKEY, subkey: &str) {
    let Some(key) = reg_open(root, subkey, true) else {
        return;
    };
    for prop_name in reg_enum_value_names(key.0) {
        if prop_name.trim().is_empty() {
            continue;
        }
        let cur_val = reg_read_string(key.0, &prop_name).unwrap_or_default();
        if is_our_webview_arg(&cur_val) {
            reg_delete_value(key.0, &prop_name);
        }
    }
}

pub fn remove_all_managed_webview_proxy_policies(no_os_hooks: bool) {
    if no_os_hooks {
        return;
    }
    remove_all_managed_webview_proxy_policies_at(HKEY_LOCAL_MACHINE, WEBVIEW2_POLICY_SUBKEY);
}

// --- Gecko user.js / prefs.js ---

const GECKO_START_MARKER: &str = "// --- UnityMeshVPN Start ---";
const GECKO_END_MARKER: &str = "// --- UnityMeshVPN End ---";

pub fn clean_gecko_prefs_js(prof_dir: &Path, logger: &DaemonLogger) {
    let prefs_js = prof_dir.join("prefs.js");
    let Ok(raw) = fs::read_to_string(&prefs_js) else {
        return;
    };
    if !raw.contains("\"network.proxy.socks\", \"127.0.0.1\"")
        && !raw.contains("\"network.proxy.socks\",\"127.0.0.1\"")
    {
        return;
    }
    let has_108xx = raw.lines().any(|l| {
        if !l.contains("\"network.proxy.socks_port\"") {
            return false;
        }
        l.split(',')
            .nth(1)
            .and_then(|s| s.trim().trim_end_matches(");").trim().parse::<u16>().ok())
            .is_some_and(|p| (10800..=10899).contains(&p))
    });
    if !has_108xx {
        return;
    }
    let orig_lines: Vec<&str> = raw.lines().collect();
    let kept: Vec<&str> = orig_lines
        .iter()
        .copied()
        .filter(|line| {
            !line.starts_with("user_pref(\"network.proxy.type\"")
                && !line.starts_with("user_pref(\"network.proxy.socks\"")
                && !line.starts_with("user_pref(\"network.proxy.socks_port\"")
                && !line.starts_with("user_pref(\"network.proxy.socks_version\"")
                && !line.starts_with("user_pref(\"network.proxy.socks_remote_dns\"")
                && !line.starts_with("user_pref(\"network.proxy.no_proxies_on\"")
                && !line.starts_with("user_pref(\"media.peerconnection.ice.default_address_only\"")
                && !line.starts_with("user_pref(\"media.peerconnection.ice.no_host\"")
                && !line.starts_with(
                    "user_pref(\"media.peerconnection.ice.proxy_only_if_behind_proxy\"",
                )
                && !line.starts_with("user_pref(\"network.trr.mode\"")
        })
        .collect();
    if kept.len() != orig_lines.len() {
        let mut content = kept.join("\r\n");
        if !content.is_empty() {
            content.push_str("\r\n");
        }
        if fs::write(&prefs_js, content.as_bytes()).is_ok() {
            logger.log(&format!(
                "Cleaned UnityMeshVPN lines from Gecko prefs.js: {}",
                prefs_js.display()
            ));
        }
    }
}

fn strip_gecko_managed_block(existing: &str) -> String {
    let mut cur = existing.to_string();
    while let Some(s) = cur.find(GECKO_START_MARKER) {
        if let Some(rel_e) = cur[s..].find(GECKO_END_MARKER) {
            let mut end = s + rel_e + GECKO_END_MARKER.len();
            if cur[end..].starts_with("\r\n") {
                end += 2;
            } else if cur[end..].starts_with('\n') {
                end += 1;
            }
            let start = if s >= 2 && cur.as_bytes()[s - 2..s] == *b"\r\n" {
                s - 2
            } else if s >= 1 && cur.as_bytes()[s - 1] == b'\n' {
                s - 1
            } else {
                s
            };
            cur.replace_range(start..end, "\r\n");
        } else {
            break;
        }
    }
    cur.trim_matches(|c| c == '\r' || c == '\n').to_string()
}

pub fn update_gecko_profile_dir(prof_dir: &Path, port: u16, enable: bool, logger: &DaemonLogger) {
    let user_js = prof_dir.join("user.js");
    let existing = fs::read_to_string(&user_js).unwrap_or_default();
    let cleaned = strip_gecko_managed_block(&existing);

    if enable && port > 0 {
        let prefix = if cleaned.is_empty() {
            String::new()
        } else {
            format!("{cleaned}\r\n")
        };
        let no_proxies = gecko_no_proxies_on();
        let block = format!(
            "{GECKO_START_MARKER}\r\n\
user_pref(\"network.proxy.type\", 1);\r\n\
user_pref(\"network.proxy.socks\", \"127.0.0.1\");\r\n\
user_pref(\"network.proxy.socks_port\", {port});\r\n\
user_pref(\"network.proxy.socks_version\", 5);\r\n\
user_pref(\"network.proxy.socks_remote_dns\", true);\r\n\
user_pref(\"network.proxy.no_proxies_on\", \"{no_proxies}\");\r\n\
user_pref(\"media.peerconnection.ice.default_address_only\", true);\r\n\
user_pref(\"media.peerconnection.ice.no_host\", true);\r\n\
user_pref(\"media.peerconnection.ice.proxy_only_if_behind_proxy\", true);\r\n\
user_pref(\"network.trr.mode\", 5);\r\n\
{GECKO_END_MARKER}\r\n"
        );
        let target = format!("{prefix}{block}");
        if target != existing && fs::write(&user_js, target.as_bytes()).is_ok() {
            logger.log(&format!(
                "Configured Gecko user.js (port={port}): {}",
                user_js.display()
            ));
        }
    } else {
        clean_gecko_prefs_js(prof_dir, logger);
        if user_js.is_file() {
            if cleaned.trim().is_empty() {
                if fs::remove_file(&user_js).is_ok() {
                    logger.log(&format!(
                        "Removed UnityMeshVPN Gecko user.js: {}",
                        user_js.display()
                    ));
                }
            } else if cleaned != existing.trim_matches(|c| c == '\r' || c == '\n')
                || existing.contains(GECKO_START_MARKER)
            {
                let out = format!("{cleaned}\r\n");
                if fs::write(&user_js, out.as_bytes()).is_ok() {
                    logger.log(&format!(
                        "Cleaned UnityMeshVPN block from Gecko user.js: {}",
                        user_js.display()
                    ));
                }
            }
        }
    }
}

pub fn update_gecko_profiles(
    gecko_rel: &str,
    port: u16,
    enable: bool,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) {
    if no_os_hooks || gecko_rel.trim().is_empty() {
        return;
    }
    for user_dir in enumerate_user_dirs() {
        let prof_root = user_dir.join(r"AppData\Roaming").join(gecko_rel);
        let Ok(entries) = fs::read_dir(&prof_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                update_gecko_profile_dir(&p, port, enable, logger);
            }
        }
    }
}

// --- Spotify prefs ---

pub fn sync_spotify_prefs_file(sp_prefs: &Path, logger: &DaemonLogger) {
    let Some(parent) = sp_prefs.parent() else {
        return;
    };
    if !parent.is_dir() {
        return;
    }
    let raw = fs::read_to_string(sp_prefs).unwrap_or_default();
    let lines: Vec<&str> = raw.lines().collect();
    let has_addr = lines.contains(&r#"network.proxy.addr="127.0.0.1:10811@socks5""#);
    let has_mode = lines.contains(&"network.proxy.mode=4");
    if has_addr && has_mode {
        return;
    }
    let mut kept: Vec<String> = lines
        .into_iter()
        .filter(|l| {
            !l.starts_with("network.proxy.addr=")
                && !l.starts_with("network.proxy.mode=")
                && !l.starts_with("network.proxy.type=")
        })
        .map(String::from)
        .collect();
    kept.push(r#"network.proxy.addr="127.0.0.1:10811@socks5""#.to_string());
    kept.push("network.proxy.mode=4".to_string());
    let content = format!("{}\r\n", kept.join("\r\n"));
    if fs::write(sp_prefs, content.as_bytes()).is_ok() {
        logger.log(&format!(
            "Synced Spotify proxy prefs -> :10811 ({})",
            sp_prefs.display()
        ));
    }
}

pub fn remove_spotify_prefs_file(sp_prefs: &Path, logger: &DaemonLogger) {
    let Ok(raw) = fs::read_to_string(sp_prefs) else {
        return;
    };
    let lines: Vec<&str> = raw.lines().collect();
    if lines.is_empty() {
        return;
    }
    let kept: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| {
            let is_proxy_108 = (l.starts_with("network.proxy.mode=")
                || l.starts_with("network.proxy.addr=")
                || l.starts_with("network.proxy.type="))
                && (l.contains("10808") || l.contains("10811"));
            !is_proxy_108 && *l != "network.proxy.mode=4"
        })
        .collect();
    if kept.len() != lines.len() {
        let mut content = kept.join("\r\n");
        if !content.is_empty() {
            content.push_str("\r\n");
        }
        if fs::write(sp_prefs, content.as_bytes()).is_ok() {
            logger.log(&format!(
                "Cleaned Spotify proxy prefs: {}",
                sp_prefs.display()
            ));
        }
    }
}

fn spotify_prefs_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for u in enumerate_user_dirs() {
        out.push(u.join(r"AppData\Roaming\Spotify\prefs"));
        let pkgs = u.join(r"AppData\Local\Packages");
        if let Ok(entries) = fs::read_dir(&pkgs) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("SpotifyAB.SpotifyMusic_") {
                    out.push(e.path().join(r"LocalState\Spotify\prefs"));
                }
            }
        }
    }
    out
}

pub fn sync_spotify_prefs(no_os_hooks: bool, logger: &DaemonLogger) {
    if no_os_hooks {
        return;
    }
    for p in spotify_prefs_paths() {
        sync_spotify_prefs_file(&p, logger);
    }
}

pub fn remove_spotify_proxy_prefs(no_os_hooks: bool, logger: &DaemonLogger) {
    if no_os_hooks {
        return;
    }
    for p in spotify_prefs_paths() {
        remove_spotify_prefs_file(&p, logger);
    }
}

// --- COM IShellLinkW shortcuts (.lnk) ---

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Self {
        // SAFETY: Initializing COM apartment on current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Paired with successful CoInitializeEx on same thread.
            unsafe { CoUninitialize() };
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShortcutInfo {
    pub target: String,
    pub args: String,
}

pub fn read_shortcut_info(lnk_path: &Path) -> Option<ShortcutInfo> {
    let _com = ComGuard::init();
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    let path_w = to_wide_nul(&lnk_path.to_string_lossy());
    unsafe { persist.Load(PCWSTR(path_w.as_ptr()), STGM_READ) }.ok()?;

    let mut target_buf = vec![0u16; 1024];
    unsafe {
        link.GetPath(&mut target_buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
    }
    let mut args_buf = vec![0u16; 2048];
    let _ = unsafe { link.GetArguments(&mut args_buf) };
    Some(ShortcutInfo {
        target: wide_slice_to_string(&target_buf),
        args: wide_slice_to_string(&args_buf),
    })
}

pub fn update_shortcut_file(
    lnk_path: &Path,
    new_target: Option<&str>,
    new_args: &str,
    new_workdir: Option<&str>,
    new_icon: Option<(&str, i32)>,
) -> Result<(), String> {
    let _com = ComGuard::init();
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("CoCreateInstance: {e}"))?;
    let persist: IPersistFile = link.cast().map_err(|e| format!("IPersistFile: {e}"))?;
    let path_w = to_wide_nul(&lnk_path.to_string_lossy());
    if lnk_path.is_file() {
        unsafe { persist.Load(PCWSTR(path_w.as_ptr()), STGM_READWRITE) }
            .map_err(|e| format!("Load: {e}"))?;
    }
    if let Some(t) = new_target {
        let tw = to_wide_nul(t);
        unsafe { link.SetPath(PCWSTR(tw.as_ptr())) }.map_err(|e| format!("SetPath: {e}"))?;
    }
    let aw = to_wide_nul(new_args);
    unsafe { link.SetArguments(PCWSTR(aw.as_ptr())) }.map_err(|e| format!("SetArguments: {e}"))?;
    if let Some(wd) = new_workdir {
        let wdw = to_wide_nul(wd);
        unsafe { link.SetWorkingDirectory(PCWSTR(wdw.as_ptr())) }
            .map_err(|e| format!("SetWorkingDirectory: {e}"))?;
    }
    if let Some((icon_path, idx)) = new_icon {
        let iw = to_wide_nul(icon_path);
        unsafe { link.SetIconLocation(PCWSTR(iw.as_ptr()), idx) }
            .map_err(|e| format!("SetIconLocation: {e}"))?;
    }
    unsafe { persist.Save(PCWSTR(path_w.as_ptr()), true) }.map_err(|e| format!("Save: {e}"))?;
    Ok(())
}

/// Strips managed UnityMesh proxy/PAC/WebRTC CLI flags (including previously truncated `--proxy-bypass-list`).
pub fn clean_browser_shortcut_args(old_args: &str) -> String {
    let mut s = old_args.to_string();
    for prefix in [
        "--proxy-pac-url=\"http://127.0.0.1:10810/pac/",
        "--proxy-server=\"socks5://127.0.0.1:108",
        "--proxy-bypass-list=\"",
    ] {
        while let Some(pos) = s.find(prefix) {
            let after_open = pos + prefix.len();
            let end = if let Some(rel_close) = s[after_open..].find('"') {
                let mut e = after_open + rel_close + 1;
                while e < s.len() && s.as_bytes()[e].is_ascii_whitespace() {
                    e += 1;
                }
                e
            } else {
                // Truncated flag without closing quote -> remove through end of string.
                s.len()
            };
            s.replace_range(pos..end, "");
        }
    }
    while let Some(pos) = s.find("--force-webrtc-ip-handling-policy=") {
        let mut end = pos + "--force-webrtc-ip-handling-policy=".len();
        while end < s.len() && !s.as_bytes()[end].is_ascii_whitespace() {
            end += 1;
        }
        while end < s.len() && s.as_bytes()[end].is_ascii_whitespace() {
            end += 1;
        }
        s.replace_range(pos..end, "");
    }
    s.trim().to_string()
}

fn collect_lnk_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 4 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_lnk_files(&p, out, depth + 1);
        } else if p
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        {
            out.push(p);
        }
    }
}

pub fn shortcut_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from(r"C:\Users\Public\Desktop"),
        PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs"),
    ];
    for u in enumerate_user_dirs() {
        dirs.push(u.join("Desktop"));
        dirs.push(u.join(r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs"));
        dirs.push(
            u.join(r"AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
        );
    }
    dirs
}

pub fn update_browser_shortcuts_in_dirs(
    dirs: &[PathBuf],
    exe_path: &str,
    port: u16,
    enable: bool,
    logger: &DaemonLogger,
) {
    let target_p = Path::new(exe_path.trim().trim_matches('"'));
    let Some(target_dir) = target_p
        .parent()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
    else {
        return;
    };
    if target_dir.is_empty() {
        return;
    }
    let spec_target = resolve_browser_spec(exe_path, None);
    let target_leaf = target_p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let flag_args = format!(
        "--proxy-pac-url=\"http://127.0.0.1:10810/pac/{port}.pac\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp"
    );

    let mut lnks = Vec::new();
    for d in dirs {
        collect_lnk_files(d, &mut lnks, 0);
    }
    for lnk in lnks {
        let Some(info) = read_shortcut_info(&lnk) else {
            continue;
        };
        if info.target.trim().is_empty() {
            continue;
        }
        let sc_p = Path::new(&info.target);
        let sc_dir = sc_p
            .parent()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if sc_dir != target_dir {
            continue;
        }
        if let Some(ref st) = spec_target {
            let sc_spec = resolve_browser_spec(&info.target, None);
            if !sc_spec.is_some_and(|s| s.key == st.key) {
                continue;
            }
        } else {
            let sc_leaf = sc_p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if sc_leaf != target_leaf {
                continue;
            }
        }

        let cleaned = clean_browser_shortcut_args(&info.args);
        let new_args = if enable && port > 0 {
            if cleaned.is_empty() {
                flag_args.clone()
            } else {
                format!("{cleaned} {flag_args}")
            }
        } else {
            cleaned
        };
        if new_args != info.args && update_shortcut_file(&lnk, None, &new_args, None, None).is_ok()
        {
            logger.log(&format!("Updated shortcut ({enable}): {}", lnk.display()));
        }
    }
}

fn parse_wrapped_launch_proxy(args: &str) -> Option<(String, String)> {
    let rest = args.strip_prefix("--launch-proxy")?.trim_start();
    let (p1_s, r1) = rest.split_once(char::is_whitespace)?;
    let _p1: u16 = p1_s.parse().ok()?;
    let r1 = r1.trim_start();
    let (p2_s, r2) = r1.split_once(char::is_whitespace)?;
    let _p2: u16 = p2_s.parse().ok()?;
    let after_ports = r2.trim_start();
    let inner = after_ports.strip_prefix('"')?;
    let end_q = inner.find('"')?;
    let exe = inner[..end_q].trim().to_string();
    let orig_args = inner[end_q + 1..].trim().to_string();
    Some((exe, orig_args))
}

pub fn update_proxy_env_shortcuts_in_dirs(
    dirs: &[PathBuf],
    gui_exe: &Path,
    exe_path: &str,
    port: u16,
    http_port: u16,
    enable: bool,
    logger: &DaemonLogger,
) {
    let clean_exe = exe_path.trim().trim_matches('"');
    if clean_exe.is_empty() || (enable && !gui_exe.is_file()) {
        return;
    }
    let gui_str = gui_exe.to_string_lossy().into_owned();
    let app_dir = Path::new(clean_exe)
        .parent()
        .map(|p| p.to_string_lossy().into_owned());

    let mut lnks = Vec::new();
    for d in dirs {
        collect_lnk_files(d, &mut lnks, 0);
    }
    for lnk in lnks {
        let Some(info) = read_shortcut_info(&lnk) else {
            continue;
        };
        let cur_target = info.target.trim().trim_matches('"');
        if cur_target.is_empty() {
            continue;
        }
        let is_gui = cur_target
            .to_ascii_lowercase()
            .ends_with(r"\unitymeshvpn.exe");

        if enable {
            let is_direct = cur_target.eq_ignore_ascii_case(clean_exe);
            let wrapped = if is_gui {
                parse_wrapped_launch_proxy(&info.args)
                    .filter(|(t, _)| t.eq_ignore_ascii_case(clean_exe))
            } else {
                None
            };
            if !is_direct && wrapped.is_none() {
                continue;
            }
            let orig_args = wrapped
                .map(|(_, a)| a)
                .unwrap_or_else(|| info.args.trim().to_string());
            let desired_args = if orig_args.is_empty() {
                format!("--launch-proxy {port} {http_port} \"{clean_exe}\"")
            } else {
                format!("--launch-proxy {port} {http_port} \"{clean_exe}\" {orig_args}")
            };
            if !cur_target.eq_ignore_ascii_case(&gui_str) || info.args != desired_args {
                let icon = Path::new(clean_exe).is_file().then_some((clean_exe, 0));
                if update_shortcut_file(
                    &lnk,
                    Some(&gui_str),
                    &desired_args,
                    app_dir.as_deref(),
                    icon,
                )
                .is_ok()
                {
                    logger.log(&format!(
                        "Wrapped shortcut with proxy launcher: {}",
                        lnk.display()
                    ));
                }
            }
        } else if is_gui {
            if let Some((wrapped_target, orig_args)) = parse_wrapped_launch_proxy(&info.args) {
                if wrapped_target.eq_ignore_ascii_case(clean_exe) {
                    let wd = Path::new(&wrapped_target)
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned());
                    let icon = Path::new(&wrapped_target)
                        .is_file()
                        .then_some((wrapped_target.as_str(), 0));
                    if update_shortcut_file(
                        &lnk,
                        Some(&wrapped_target),
                        &orig_args,
                        wd.as_deref(),
                        icon,
                    )
                    .is_ok()
                    {
                        logger.log(&format!(
                            "Restored shortcut from proxy launcher: {}",
                            lnk.display()
                        ));
                    }
                }
            }
        }
    }
}

// --- App / Browser Safety & Binary Ecosystem Scanner ---

pub fn test_safe_local_app_exe(exe_path: &str, base_dir: &Path) -> bool {
    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() || clean.starts_with(r"\\") || clean.starts_with("//") {
        return false;
    }
    let bytes = clean.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    if clean.ends_with('\\') {
        return false;
    }
    // Reject path traversal components
    let norm = normalize_win_path(clean);
    let nb = norm.as_bytes();
    if nb.len() < 4 || !nb[0].is_ascii_alphabetic() || nb[1] != b':' || nb[2] != b'\\' {
        return false;
    }
    if norm.ends_with('\\') {
        return false;
    }
    let low = norm.to_ascii_lowercase();
    let win_root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .trim_end_matches('\\')
        .to_ascii_lowercase()
        + r"\";
    let base_root = base_dir
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_ascii_lowercase()
        + r"\";
    !(low.starts_with(&win_root) || low.starts_with(&base_root))
}

fn normalize_win_path(p: &str) -> String {
    let replaced = p.replace('/', "\\");
    let mut stack: Vec<&str> = Vec::new();
    let mut prefix = "";
    let rest = if replaced.len() >= 3 && replaced.as_bytes()[1] == b':' {
        prefix = &replaced[..2];
        &replaced[2..]
    } else {
        &replaced
    };
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                let _ = stack.pop();
            }
            seg => stack.push(seg),
        }
    }
    if stack.is_empty() {
        format!("{prefix}\\")
    } else {
        format!("{prefix}\\{}", stack.join("\\"))
    }
}

pub fn test_is_chromium_app(exe_path: &str, base_dir: &Path) -> bool {
    if !test_safe_local_app_exe(exe_path, base_dir) {
        return false;
    }
    let clean = exe_path.trim().trim_matches('"');
    let Some(dir) = Path::new(clean).parent() else {
        return false;
    };
    if !dir.is_dir() {
        return false;
    }
    [
        "chrome_elf.dll",
        "icudtl.dat",
        "resources.pak",
        "v8_context_snapshot.bin",
        "chrome_100_percent.pak",
    ]
    .iter()
    .any(|marker| dir.join(marker).exists())
}

pub fn is_jetbrains_ide(exe_path: &str) -> bool {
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

#[derive(Default)]
pub struct ExeScanCache {
    map: Mutex<HashMap<String, Option<CustomAppPreset>>>,
}

impl ExeScanCache {
    pub fn new() -> Self {
        Self::default()
    }
}

fn find_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack.windows(needle_lower.len()).any(|w| {
        w.iter()
            .zip(needle_lower)
            .all(|(&a, &b)| a.to_ascii_lowercase() == b)
    })
}

pub fn scan_exe_for_ecosystem_domains(
    exe_path: &str,
    base_dir: &Path,
    cache: &ExeScanCache,
) -> Option<CustomAppPreset> {
    if !test_safe_local_app_exe(exe_path, base_dir) {
        return None;
    }
    let clean = exe_path.trim().trim_matches('"');
    let p = Path::new(clean);
    let meta = fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 157_286_400 {
        return None;
    }
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let cache_key = format!("{}|{}|{mtime_ns}", clean.to_ascii_lowercase(), meta.len());

    if let Ok(guard) = cache.map.lock() {
        if let Some(hit) = guard.get(&cache_key) {
            return hit.clone();
        }
    }

    let mut file = File::open(p).ok()?;
    const CHUNK_SIZE: usize = 65_536;
    const OVERLAP: usize = 256;
    const MAX_SCAN: usize = 33_554_432;
    let mut buf = vec![0u8; CHUNK_SIZE + OVERLAP];
    let mut tail_len = 0usize;
    let mut total_read = 0usize;
    let mut hit: Option<CustomAppPreset> = None;

    while total_read < MAX_SCAN {
        let Ok(n) = file.read(&mut buf[tail_len..tail_len + CHUNK_SIZE]) else {
            break;
        };
        if n == 0 {
            break;
        }
        let total_len = tail_len + n;
        total_read += n;
        let slice = &buf[..total_len];

        if find_ascii_ci(slice, b"api.spotify.com")
            || find_ascii_ci(slice, b"apresolve.spotify.com")
            || find_ascii_ci(slice, b"i.scdn.co")
        {
            hit = Some(CustomAppPreset {
                domains: "spotify.com, scdn.co, spotifycdn.com, audio-ak-spotify-com.akamaized.net, lrclib.net".to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"gateway.discord.gg") || find_ascii_ci(slice, b"discordapp.com") {
            hit = Some(CustomAppPreset {
                domains: DISCORD_DOMAINS.join(", "),
                is_discord_fork: true,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"api.openai.com") || find_ascii_ci(slice, b"chatgpt.com") {
            hit = Some(CustomAppPreset {
                domains: "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, auth0.com"
                    .to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"api.anthropic.com") || find_ascii_ci(slice, b"claude.ai") {
            hit = Some(CustomAppPreset {
                domains: "claude.ai, anthropic.com".to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"api.twitch.tv") || find_ascii_ci(slice, b"jtvnw.net") {
            hit = Some(CustomAppPreset {
                domains: "twitch.tv, ttvnw.net, jtvnw.net, twitchcdn.net".to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"api.tidal.com") {
            hit = Some(CustomAppPreset {
                domains: "tidal.com, tidalhifi.com".to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"api.soundcloud.com") {
            hit = Some(CustomAppPreset {
                domains: "soundcloud.com, sndcdn.com".to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }
        if find_ascii_ci(slice, b"api.deezer.com") {
            hit = Some(CustomAppPreset {
                domains: "deezer.com, dzcdn.net".to_string(),
                is_discord_fork: false,
                is_telegram_fork: false,
            });
            break;
        }

        if total_len >= OVERLAP {
            buf.copy_within(total_len - OVERLAP..total_len, 0);
            tail_len = OVERLAP;
        } else {
            tail_len = total_len;
        }
    }

    if let Ok(mut guard) = cache.map.lock() {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(cache_key, hit.clone());
    }
    hit
}

/// Resolves preset for a non-browser app, falling back to cached binary scan (N4: never scans browsers).
pub fn resolve_custom_app_preset_with_scan(
    exe_path: &str,
    base_dir: &Path,
    cache: &ExeScanCache,
) -> Option<CustomAppPreset> {
    if exe_path.trim().is_empty() || resolve_browser_spec(exe_path, None).is_some() {
        return None;
    }
    if let Some(p) = resolve_custom_app_preset(exe_path) {
        return Some(p);
    }
    scan_exe_for_ecosystem_domains(exe_path, base_dir, cache)
}

pub fn apply_browser_auto_config(
    app: &AppEntry,
    base_dir: &Path,
    gui_exe: &Path,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) {
    if no_os_hooks || app.port == 0 {
        return;
    }
    if let Some(spec) = resolve_browser_spec(&app.exe, None) {
        match spec.mode.as_str() {
            "chromium_policy" => apply_chromium_policy(&spec, app.port, no_os_hooks, logger),
            "gecko" => update_gecko_profiles(&spec.gecko_rel, app.port, true, no_os_hooks, logger),
            "chromium_lnk" => update_browser_shortcuts_in_dirs(
                &shortcut_dirs(),
                &spec.exe,
                app.port,
                true,
                logger,
            ),
            _ => {}
        }
        return;
    }

    if !app.builtin {
        if app.mode == "chromium" || test_is_chromium_app(&app.exe, base_dir) {
            update_browser_shortcuts_in_dirs(&shortcut_dirs(), &app.exe, app.port, true, logger);
        } else if app.mode == "proxy_env" && app.port > 0 && app.http_port > 0 {
            if is_jetbrains_ide(&app.exe) {
                update_proxy_env_shortcuts_in_dirs(
                    &shortcut_dirs(),
                    gui_exe,
                    &app.exe,
                    0,
                    0,
                    false,
                    logger,
                );
            } else {
                update_proxy_env_shortcuts_in_dirs(
                    &shortcut_dirs(),
                    gui_exe,
                    &app.exe,
                    app.port,
                    app.http_port,
                    true,
                    logger,
                );
            }
        }
    }
}

pub fn remove_browser_auto_config(
    app: &AppEntry,
    base_dir: &Path,
    gui_exe: &Path,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) {
    if no_os_hooks {
        return;
    }
    if let Some(spec) = resolve_browser_spec(&app.exe, None) {
        match spec.mode.as_str() {
            "chromium_policy" if !spec.policy_key.is_empty() => {
                let subkey = policy_subkey_from_ps_path(&spec.policy_key);
                remove_chromium_policy_subkey(subkey, &spec.name, logger);
            }
            "gecko" => update_gecko_profiles(&spec.gecko_rel, 0, false, no_os_hooks, logger),
            "chromium_lnk" => {
                update_browser_shortcuts_in_dirs(&shortcut_dirs(), &spec.exe, 0, false, logger)
            }
            _ => {}
        }
        return;
    }

    if !app.builtin {
        if app.mode == "chromium" || test_is_chromium_app(&app.exe, base_dir) {
            update_browser_shortcuts_in_dirs(&shortcut_dirs(), &app.exe, 0, false, logger);
        } else if app.mode == "proxy_env" {
            update_proxy_env_shortcuts_in_dirs(
                &shortcut_dirs(),
                gui_exe,
                &app.exe,
                0,
                0,
                false,
                logger,
            );
        }
    }
}

pub fn suspend_all_proxy_hooks(
    state: &DaemonState,
    base_dir: &Path,
    gui_exe: &Path,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) {
    if no_os_hooks {
        return;
    }
    remove_all_managed_chromium_policies(no_os_hooks, logger);
    remove_all_managed_webview_proxy_policies(no_os_hooks);
    remove_spotify_proxy_prefs(no_os_hooks, logger);
    for app in &state.apps {
        remove_browser_auto_config(app, base_dir, gui_exe, no_os_hooks, logger);
    }
}

pub fn apply_all_enabled_proxy_hooks(
    state: &DaemonState,
    base_dir: &Path,
    gui_exe: &Path,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) {
    if no_os_hooks {
        return;
    }
    for app in &state.apps {
        if app.enabled {
            apply_browser_auto_config(app, base_dir, gui_exe, no_os_hooks, logger);
        } else {
            remove_browser_auto_config(app, base_dir, gui_exe, no_os_hooks, logger);
        }
    }
    if state.apps.iter().any(|a| a.id == "spotify" && a.enabled) {
        sync_spotify_prefs(no_os_hooks, logger);
    } else {
        remove_spotify_proxy_prefs(no_os_hooks, logger);
    }
    sync_webview_proxy_policies(state, no_os_hooks, logger);
}

// --- Discovery (Users, Browsers, Builtins, StartupApproved, Antigravity MCP) ---

fn enumerate_user_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(r"C:\Users") else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.push(p);
        }
    }
    out
}

fn enumerate_hku_user_sids() -> Vec<String> {
    let mut sids = Vec::new();
    for name in reg_enum_subkeys(HKEY_USERS) {
        if name.starts_with("S-1-5-21-") && !name.ends_with("_Classes") {
            sids.push(name);
        }
    }
    sids
}

pub fn is_startup_approved_disabled(no_os_hooks: bool) -> bool {
    if no_os_hooks {
        return false;
    }
    for sid in enumerate_hku_user_sids() {
        let sub = format!(
            r"{sid}\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
        );
        if let Some(k) = reg_open(HKEY_USERS, &sub, false) {
            if let Some(bytes) = reg_read_binary(k.0, "UnityMeshVPN") {
                if !bytes.is_empty() && (bytes[0] % 2) == 1 {
                    return true;
                }
            }
        }
    }
    false
}

fn extract_exe_from_command(cmd: &str) -> String {
    let t = cmd.trim();
    if let Some(rest) = t.strip_prefix('"') {
        if let Some(end_q) = rest.find('"') {
            let cand = &rest[..end_q];
            if cand.to_ascii_lowercase().ends_with(".exe") {
                return cand.to_string();
            }
        }
    }
    if let Some(tok) = t.split_whitespace().next() {
        let cleaned = tok.trim_matches('"');
        if cleaned.to_ascii_lowercase().ends_with(".exe") {
            return cleaned.to_string();
        }
    }
    String::new()
}

pub fn discover_installed_browsers(no_os_hooks: bool) -> Vec<BrowserSpec> {
    if no_os_hooks {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut seen_keys = HashSet::new();

    let mut roots: Vec<(HKEY, String)> = vec![
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Clients\StartMenuInternet".to_string(),
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Clients\StartMenuInternet".to_string(),
        ),
    ];
    for sid in enumerate_hku_user_sids() {
        roots.push((
            HKEY_USERS,
            format!(r"{sid}\Software\Clients\StartMenuInternet"),
        ));
    }

    for (hive, root_sub) in roots {
        let Some(root_k) = reg_open(hive, &root_sub, false) else {
            continue;
        };
        for child in reg_enum_subkeys(root_k.0) {
            let disp = reg_open(hive, &format!(r"{root_sub}\{child}"), false)
                .and_then(|k| reg_read_string(k.0, ""))
                .unwrap_or_default();
            let cmd_sub = format!(r"{root_sub}\{child}\shell\open\command");
            let Some(cmd_k) = reg_open(hive, &cmd_sub, false) else {
                continue;
            };
            let raw_cmd = reg_read_string(cmd_k.0, "").unwrap_or_default();
            let exe = extract_exe_from_command(&raw_cmd);
            if !exe.is_empty() && Path::new(&exe).is_file() {
                if let Some(spec) = resolve_browser_spec(&exe, Some(&disp)) {
                    if seen_keys.insert(spec.key.clone()) {
                        found.push(spec);
                    }
                }
            }
        }
    }

    const CAND_REL: &[&str] = &[
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        r"Vivaldi\Application\vivaldi.exe",
        r"Chromium\Application\chrome.exe",
        r"Thorium\Application\thorium.exe",
        r"Mozilla Firefox\firefox.exe",
        r"LibreWolf\librewolf.exe",
        r"Waterfox\waterfox.exe",
        r"Ablaze Floorp\floorp.exe",
        r"Zen Browser\zen.exe",
        r"Programs\Opera GX\launcher.exe",
        r"Programs\Opera GX\opera.exe",
        r"Programs\Opera\launcher.exe",
        r"Programs\Opera\opera.exe",
        r"Opera GX\launcher.exe",
        r"Opera\launcher.exe",
        r"Yandex\YandexBrowser\Application\browser.exe",
        r"Programs\Vivaldi\Application\vivaldi.exe",
    ];
    let mut base_roots: Vec<PathBuf> = Vec::new();
    if let Ok(pf) = std::env::var("ProgramFiles") {
        base_roots.push(PathBuf::from(pf));
    }
    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        base_roots.push(PathBuf::from(pf86));
    }
    for u in enumerate_user_dirs() {
        base_roots.push(u.join(r"AppData\Local"));
        base_roots.push(u.join(r"AppData\Roaming"));
    }
    for r in base_roots {
        for rel in CAND_REL {
            let cand = r.join(rel);
            if cand.is_file() {
                let s = cand.to_string_lossy().into_owned();
                if let Some(spec) = resolve_browser_spec(&s, None) {
                    if seen_keys.insert(spec.key.clone()) {
                        found.push(spec);
                    }
                }
            }
        }
    }
    found
}

pub fn get_installed_builtin_apps(
    disc_flag: bool,
    existing: &[AppEntry],
    no_os_hooks: bool,
) -> Vec<AppEntry> {
    if no_os_hooks {
        let mut defs = default_apps(disc_flag);
        for d in &mut defs {
            if let Some(m) = existing.iter().find(|e| e.id == d.id) {
                d.enabled = m.enabled;
                if !m.exe.is_empty() {
                    d.exe = m.exe.clone();
                }
            }
        }
        return defs;
    }

    let procs = snapshot_processes();
    let user_dirs = enumerate_user_dirs();
    let pf = std::env::var("ProgramFiles").unwrap_or_default();
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_default();

    let mut res = Vec::new();
    for mut def in default_apps(disc_flag) {
        let matched = existing.iter().find(|e| e.id == def.id);
        let explicit_exists = matched.is_some_and(|m| {
            (m.exe.contains('\\') || m.exe.contains('/')) && Path::new(&m.exe).is_file()
        });
        let installed = explicit_exists
            || match def.id.as_str() {
                "spotify" => {
                    procs
                        .iter()
                        .any(|p| p.exe_name.eq_ignore_ascii_case("Spotify.exe"))
                        || user_dirs.iter().any(|u| {
                            u.join(r"AppData\Roaming\Spotify\Spotify.exe").is_file()
                                || u.join(r"AppData\Local\Microsoft\WindowsApps\Spotify.exe")
                                    .is_file()
                        })
                }
                "discord" => {
                    procs.iter().any(|p| {
                        p.exe_name.eq_ignore_ascii_case("Discord.exe")
                            || p.exe_name.eq_ignore_ascii_case("DiscordPTB.exe")
                            || p.exe_name.eq_ignore_ascii_case("DiscordCanary.exe")
                    }) || user_dirs.iter().any(|u| {
                        ["Discord", "DiscordPTB", "DiscordCanary"]
                            .iter()
                            .any(|sub| {
                                let dir = u.join(r"AppData\Local").join(sub);
                                dir.is_dir() && !dir.join(".dead").exists()
                            })
                    })
                }
                "serein" => {
                    procs
                        .iter()
                        .any(|p| p.exe_name.eq_ignore_ascii_case("serein.exe"))
                        || user_dirs.iter().any(|u| {
                            u.join(r"AppData\Local\Programs\Serein\serein.exe")
                                .is_file()
                        })
                        || (!pf.is_empty() && Path::new(&pf).join(r"Serein\serein.exe").is_file())
                        || (!pf86.is_empty()
                            && Path::new(&pf86).join(r"Serein\serein.exe").is_file())
                }
                "telegram" => {
                    procs.iter().any(|p| {
                        p.exe_name.eq_ignore_ascii_case("Telegram.exe")
                            || p.exe_name.eq_ignore_ascii_case("AyuGram.exe")
                            || p.exe_name.eq_ignore_ascii_case("Kotatogram.exe")
                            || p.exe_name.eq_ignore_ascii_case("Unigram.exe")
                    }) || user_dirs.iter().any(|u| {
                        u.join(r"AppData\Roaming\Telegram Desktop\Telegram.exe")
                            .is_file()
                            || u.join(r"AppData\Local\Programs\Telegram Desktop\Telegram.exe")
                                .is_file()
                            || u.join(r"AppData\Local\Microsoft\WindowsApps\Telegram.exe")
                                .is_file()
                    }) || (!pf.is_empty()
                        && Path::new(&pf)
                            .join(r"Telegram Desktop\Telegram.exe")
                            .is_file())
                }
                _ => true,
            };

        if installed {
            if let Some(m) = matched {
                def.enabled = m.enabled;
                if explicit_exists {
                    def.exe = m.exe.clone();
                }
            }
            res.push(def);
        }
    }
    res
}

pub fn extract_mcp_domains_from_text(raw: &str) -> Vec<String> {
    let blocked: HashSet<&str> = [
        "localhost",
        "cloudcode-pa.googleapis.com",
        "daily-cloudcode-pa.googleapis.com",
        "aicode.googleapis.com",
        "googleapis.com",
        "google.com",
    ]
    .into_iter()
    .collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = raw;
    loop {
        let next_pos = match (cursor.find("http://"), cursor.find("https://")) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(idx) = next_pos else {
            break;
        };
        let after = if cursor[idx..].starts_with("https://") {
            &cursor[idx + 8..]
        } else {
            &cursor[idx + 7..]
        };
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
            .unwrap_or(after.len());
        let cand = &after[..end];
        for d in parse_clean_domains(cand) {
            if blocked.contains(d.as_str()) {
                continue;
            }
            if d.parse::<Ipv4Addr>().is_ok() {
                continue;
            }
            if seen.insert(d.clone()) {
                out.push(d);
            }
        }
        cursor = &after[end..];
    }
    out
}

pub fn get_antigravity_mcp_domains(no_os_hooks: bool) -> Vec<String> {
    if no_os_hooks {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for u in enumerate_user_dirs() {
        let mcp = u.join(r".gemini\config\mcp_config.json");
        let Ok(raw) = fs::read_to_string(&mcp) else {
            continue;
        };
        for d in extract_mcp_domains_from_text(&raw) {
            if seen.insert(d.clone()) {
                out.push(d);
            }
        }
    }
    out
}

// --- Native Registry NRPT (`UnityMeshDiscord`) ---

fn read_external_nrpt_namespaces_at(root_hive: HKEY, base_subkey: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(root) = reg_open(root_hive, base_subkey, false) else {
        return out;
    };
    for sub in reg_enum_subkeys(root.0) {
        let Some(k) = reg_open(root.0, &sub, false) else {
            continue;
        };
        let comment = reg_read_string(k.0, "Comment").unwrap_or_default();
        if comment == NRPT_COMMENT {
            continue;
        }
        for ns in reg_read_multi_sz(k.0, "Name") {
            let clean = ns.trim().trim_start_matches('.').to_ascii_lowercase();
            if !clean.is_empty() {
                out.insert(clean);
            }
        }
    }
    out
}

pub fn read_external_nrpt_namespaces(no_os_hooks: bool) -> HashSet<String> {
    if no_os_hooks {
        return HashSet::new();
    }
    read_external_nrpt_namespaces_at(HKEY_LOCAL_MACHINE, NRPT_POLICY_SUBKEY)
}

fn has_unitymesh_nrpt_rule_at(root_hive: HKEY, base_subkey: &str) -> bool {
    let Some(root) = reg_open(root_hive, base_subkey, false) else {
        return false;
    };
    for sub in reg_enum_subkeys(root.0) {
        if let Some(k) = reg_open(root.0, &sub, false) {
            if reg_read_string(k.0, "Comment").as_deref() == Some(NRPT_COMMENT) {
                return true;
            }
        }
    }
    false
}

pub fn has_unitymesh_nrpt_rule(no_os_hooks: bool) -> bool {
    if no_os_hooks {
        return false;
    }
    has_unitymesh_nrpt_rule_at(HKEY_LOCAL_MACHINE, NRPT_POLICY_SUBKEY)
}

fn remove_discord_nrpt_at(
    root_hive: HKEY,
    base_subkey: &str,
    logger: Option<&DaemonLogger>,
) -> usize {
    let Some(root) = reg_open(root_hive, base_subkey, true) else {
        return 0;
    };
    let mut removed = 0usize;
    for sub in reg_enum_subkeys(root.0) {
        let is_ours = reg_open(root.0, &sub, false)
            .and_then(|k| reg_read_string(k.0, "Comment"))
            .is_some_and(|c| c == NRPT_COMMENT);
        if is_ours {
            let sub_w = to_wide_nul(&sub);
            // SAFETY: Deleting only subkeys matching `Comment == "UnityMeshDiscord"`.
            let rc = unsafe { RegDeleteTreeW(root.0, PCWSTR(sub_w.as_ptr())) };
            if rc == ERROR_SUCCESS {
                removed += 1;
            }
        }
    }
    if removed > 0 {
        if let Some(l) = logger {
            l.log("NRPT rules removed.");
        }
    }
    removed
}

pub fn remove_discord_nrpt(no_os_hooks: bool, logger: Option<&DaemonLogger>) -> usize {
    if no_os_hooks {
        return 0;
    }
    remove_discord_nrpt_at(HKEY_LOCAL_MACHINE, NRPT_POLICY_SUBKEY, logger)
}

fn add_discord_nrpt_at(
    root_hive: HKEY,
    base_subkey: &str,
    domains: &[String],
    global_root: bool,
    logger: &DaemonLogger,
) -> bool {
    let _ = remove_discord_nrpt_at(root_hive, base_subkey, None);
    let (namespaces, display_name) = if global_root {
        (vec![".".to_string()], "UnityMeshFullVpn")
    } else {
        let mut ns = Vec::new();
        for d in domains {
            let clean = d.trim().trim_start_matches('.');
            if !clean.is_empty() {
                ns.push(clean.to_string());
                ns.push(format!(".{clean}"));
            }
        }
        if ns.is_empty() {
            return false;
        }
        (ns, NRPT_COMMENT)
    };

    let guid_name = format!("{{{}}}", Uuid::new_v4().to_string().to_ascii_uppercase());
    let full_subkey = format!(r"{base_subkey}\{guid_name}");
    let Some(key) = reg_create(root_hive, &full_subkey) else {
        logger.log("ERROR adding NRPT rules: failed creating DnsPolicyConfig subkey");
        return false;
    };

    let ok = reg_write_string(key.0, "Comment", NRPT_COMMENT)
        && reg_write_string(key.0, "DisplayName", display_name)
        && reg_write_string(key.0, "IPSECCARestriction", "")
        && reg_write_multi_sz(key.0, "Name", &namespaces)
        && reg_write_string(key.0, "GenericDNSServers", "172.20.0.2")
        && reg_write_dword(key.0, "ConfigOptions", 8)
        && reg_write_dword(key.0, "Version", 2);

    if ok {
        if global_root {
            logger.log("NRPT root rule enabled ('.' -> 172.20.0.2)");
        } else {
            logger.log(&format!(
                "NRPT rules enabled ({} namespaces -> 172.20.0.2)",
                namespaces.len()
            ));
        }
    } else {
        // Roll back any partial NRPT subkey so a failed write never leaves broken DNS rules behind.
        drop(key);
        if let Some(root) = reg_open(root_hive, base_subkey, true) {
            let sub_w = to_wide_nul(&guid_name);
            // SAFETY: Deleting only the just-created partial GUID subkey on write failure.
            unsafe {
                let _ = RegDeleteTreeW(root.0, PCWSTR(sub_w.as_ptr()));
            }
        }
        logger.log("ERROR adding NRPT rules: RegSetValueExW failed (partial subkey rolled back)");
    }
    ok
}

pub fn add_discord_nrpt(
    domains: &[String],
    global_root: bool,
    no_os_hooks: bool,
    logger: &DaemonLogger,
) -> bool {
    if no_os_hooks {
        return false;
    }
    add_discord_nrpt_at(
        HKEY_LOCAL_MACHINE,
        NRPT_POLICY_SUBKEY,
        domains,
        global_root,
        logger,
    )
}

// --- Native Win32 TUN Interface Metric & DNS (`unitymesh-discord`) ---

fn parse_guid_string(s: &str) -> Option<GUID> {
    let clean = s.trim().trim_start_matches('{').trim_end_matches('}');
    let u = Uuid::parse_str(clean).ok()?;
    let (d1, d2, d3, d4) = u.as_fields();
    Some(GUID::from_values(d1, d2, d3, *d4))
}

fn set_ip_interface_metric(
    luid_value: u64,
    family: windows::Win32::Networking::WinSock::ADDRESS_FAMILY,
    metric: u32,
) {
    unsafe {
        let mut row: MIB_IPINTERFACE_ROW = zeroed();
        InitializeIpInterfaceEntry(&mut row);
        row.Family = family;
        row.InterfaceLuid.Value = luid_value;
        if GetIpInterfaceEntry(&mut row) != NO_ERROR {
            return;
        }
        if row.Metric == metric && !bool::from(row.UseAutomaticMetric) {
            return;
        }
        row.UseAutomaticMetric = false.into();
        row.Metric = metric;
        if family == AF_INET {
            row.SitePrefixLength = 0;
        }
        let _ = SetIpInterfaceEntry(&mut row);
    }
}

fn set_interface_dns(guid_str: &str, dns: Option<&str>, ipv6: bool) {
    let Some(guid) = parse_guid_string(guid_str) else {
        return;
    };
    let mut dns_w: Vec<u16> = match dns {
        Some(s) if !s.is_empty() => to_wide_nul(s),
        _ => vec![0u16],
    };
    let mut settings: DNS_INTERFACE_SETTINGS = unsafe { zeroed() };
    settings.Version = DNS_INTERFACE_SETTINGS_VERSION1;
    settings.Flags = if ipv6 {
        (DNS_SETTING_IPV6 | DNS_SETTING_NAMESERVER) as u64
    } else {
        DNS_SETTING_NAMESERVER as u64
    };
    settings.NameServer = PWSTR(dns_w.as_mut_ptr());
    // SAFETY: Valid GUID and DNS_INTERFACE_SETTINGS pointing to live `dns_w`.
    unsafe {
        let _ = SetInterfaceDnsSettings(guid, &settings);
    }
}

pub fn enforce_discord_tun_clean(full_vpn: bool, no_os_hooks: bool) -> bool {
    if no_os_hooks {
        return false;
    }
    let info = get_tun_interface_info("unitymesh-discord");
    if !info.exists {
        return false;
    }
    let target_metric: u32 = if full_vpn { 5 } else { 500 };
    set_ip_interface_metric(info.luid_value, AF_INET, target_metric);
    set_ip_interface_metric(info.luid_value, AF_INET6, target_metric);

    if full_vpn {
        let has_exact_dns = info.dns_v4.len() == 1 && info.dns_v4[0] == "172.20.0.2";
        if !has_exact_dns {
            set_interface_dns(&info.guid, Some("172.20.0.2"), false);
        }
    } else if !info.dns_v4.is_empty() {
        set_interface_dns(&info.guid, None, false);
    }
    // Always reset IPv6 DNS on TUN adapter (matching `Enforce-DiscordTunClean` in prober.ps1).
    if !info.dns_v6.is_empty() {
        set_interface_dns(&info.guid, None, true);
    }
    true
}

// --- Native Win32 TCP/UDP Table Diagnostics & Graceful Process Kill ---

#[derive(Debug, Clone)]
pub struct PidTcpConnection {
    pub pid: u32,
    pub state: u32,
    pub local_ip: IpAddr,
    pub remote_ip: IpAddr,
    pub remote_port: u16,
}

fn port_from_dw(dw: u32) -> u16 {
    u16::from_be((dw & 0xFFFF) as u16)
}

pub fn query_tcp_connections_for_pids(pids: &HashSet<u32>) -> Vec<PidTcpConnection> {
    let mut out = Vec::new();
    if pids.is_empty() {
        return out;
    }

    // IPv4 table
    let mut size = 0u32;
    let rc = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            false,
            AF_INET.0 as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if (rc == ERROR_INSUFFICIENT_BUFFER.0 || rc == NO_ERROR.0)
        && (4..=16 * 1024 * 1024).contains(&size)
    {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let mut rc2 = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast::<c_void>()),
                &mut size,
                false,
                AF_INET.0 as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if rc2 == ERROR_INSUFFICIENT_BUFFER.0 && (4..=16 * 1024 * 1024).contains(&size) {
            buf.resize((size as usize).div_ceil(8), 0);
            rc2 = unsafe {
                GetExtendedTcpTable(
                    Some(buf.as_mut_ptr().cast::<c_void>()),
                    &mut size,
                    false,
                    AF_INET.0 as u32,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
        }
        let valid_bytes = (size as usize).min(buf.len() * 8);
        if rc2 == NO_ERROR.0 && valid_bytes >= 4 {
            unsafe {
                let base = buf.as_ptr().cast::<u8>();
                let num_entries =
                    u32::from_ne_bytes(std::ptr::read_unaligned(base.cast::<[u8; 4]>())) as usize;
                let table_off = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
                let row_sz = size_of::<MIB_TCPROW_OWNER_PID>();
                let max_rows = valid_bytes.saturating_sub(table_off) / row_sz;
                let cnt = num_entries.min(max_rows);
                for i in 0..cnt {
                    let r = std::ptr::read_unaligned(
                        base.add(table_off + i * row_sz)
                            .cast::<MIB_TCPROW_OWNER_PID>(),
                    );
                    if !pids.contains(&r.dwOwningPid) {
                        continue;
                    }
                    out.push(PidTcpConnection {
                        pid: r.dwOwningPid,
                        state: r.dwState,
                        local_ip: IpAddr::V4(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())),
                        remote_ip: IpAddr::V4(Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes())),
                        remote_port: port_from_dw(r.dwRemotePort),
                    });
                }
            }
        }
    }

    // IPv6 table
    let mut size6 = 0u32;
    let rc6 = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size6,
            false,
            AF_INET6.0 as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if (rc6 == ERROR_INSUFFICIENT_BUFFER.0 || rc6 == NO_ERROR.0)
        && (4..=16 * 1024 * 1024).contains(&size6)
    {
        let mut buf6 = vec![0u64; (size6 as usize).div_ceil(8)];
        let mut rc6_2 = unsafe {
            GetExtendedTcpTable(
                Some(buf6.as_mut_ptr().cast::<c_void>()),
                &mut size6,
                false,
                AF_INET6.0 as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if rc6_2 == ERROR_INSUFFICIENT_BUFFER.0 && (4..=16 * 1024 * 1024).contains(&size6) {
            buf6.resize((size6 as usize).div_ceil(8), 0);
            rc6_2 = unsafe {
                GetExtendedTcpTable(
                    Some(buf6.as_mut_ptr().cast::<c_void>()),
                    &mut size6,
                    false,
                    AF_INET6.0 as u32,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
        }
        let valid_bytes = (size6 as usize).min(buf6.len() * 8);
        if rc6_2 == NO_ERROR.0 && valid_bytes >= 4 {
            unsafe {
                let base = buf6.as_ptr().cast::<u8>();
                let num_entries =
                    u32::from_ne_bytes(std::ptr::read_unaligned(base.cast::<[u8; 4]>())) as usize;
                let table_off = std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
                let row_sz = size_of::<MIB_TCP6ROW_OWNER_PID>();
                let max_rows = valid_bytes.saturating_sub(table_off) / row_sz;
                let cnt = num_entries.min(max_rows);
                for i in 0..cnt {
                    let r = std::ptr::read_unaligned(
                        base.add(table_off + i * row_sz)
                            .cast::<MIB_TCP6ROW_OWNER_PID>(),
                    );
                    if !pids.contains(&r.dwOwningPid) {
                        continue;
                    }
                    out.push(PidTcpConnection {
                        pid: r.dwOwningPid,
                        state: r.dwState,
                        local_ip: IpAddr::V6(Ipv6Addr::from(r.ucLocalAddr)),
                        remote_ip: IpAddr::V6(Ipv6Addr::from(r.ucRemoteAddr)),
                        remote_port: port_from_dw(r.dwRemotePort),
                    });
                }
            }
        }
    }

    out
}

pub fn count_udp_endpoints_for_pids(pids: &HashSet<u32>) -> usize {
    if pids.is_empty() {
        return 0;
    }
    let mut total = 0usize;
    let mut size = 0u32;
    let rc = unsafe {
        GetExtendedUdpTable(
            None,
            &mut size,
            false,
            AF_INET.0 as u32,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    if (rc == ERROR_INSUFFICIENT_BUFFER.0 || rc == NO_ERROR.0)
        && (4..=16 * 1024 * 1024).contains(&size)
    {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let mut rc2 = unsafe {
            GetExtendedUdpTable(
                Some(buf.as_mut_ptr().cast::<c_void>()),
                &mut size,
                false,
                AF_INET.0 as u32,
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        if rc2 == ERROR_INSUFFICIENT_BUFFER.0 && (4..=16 * 1024 * 1024).contains(&size) {
            buf.resize((size as usize).div_ceil(8), 0);
            rc2 = unsafe {
                GetExtendedUdpTable(
                    Some(buf.as_mut_ptr().cast::<c_void>()),
                    &mut size,
                    false,
                    AF_INET.0 as u32,
                    UDP_TABLE_OWNER_PID,
                    0,
                )
            };
        }
        let valid_bytes = (size as usize).min(buf.len() * 8);
        if rc2 == NO_ERROR.0 && valid_bytes >= 4 {
            unsafe {
                let base = buf.as_ptr().cast::<u8>();
                let num_entries =
                    u32::from_ne_bytes(std::ptr::read_unaligned(base.cast::<[u8; 4]>())) as usize;
                let table_off = std::mem::offset_of!(MIB_UDPTABLE_OWNER_PID, table);
                let row_sz = size_of::<MIB_UDPROW_OWNER_PID>();
                let max_rows = valid_bytes.saturating_sub(table_off) / row_sz;
                let cnt = num_entries.min(max_rows);
                for i in 0..cnt {
                    let r = std::ptr::read_unaligned(
                        base.add(table_off + i * row_sz)
                            .cast::<MIB_UDPROW_OWNER_PID>(),
                    );
                    if pids.contains(&r.dwOwningPid) {
                        total += 1;
                    }
                }
            }
        }
    }

    let mut size6 = 0u32;
    let rc6 = unsafe {
        GetExtendedUdpTable(
            None,
            &mut size6,
            false,
            AF_INET6.0 as u32,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    if (rc6 == ERROR_INSUFFICIENT_BUFFER.0 || rc6 == NO_ERROR.0)
        && (4..=16 * 1024 * 1024).contains(&size6)
    {
        let mut buf6 = vec![0u64; (size6 as usize).div_ceil(8)];
        let mut rc6_2 = unsafe {
            GetExtendedUdpTable(
                Some(buf6.as_mut_ptr().cast::<c_void>()),
                &mut size6,
                false,
                AF_INET6.0 as u32,
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        if rc6_2 == ERROR_INSUFFICIENT_BUFFER.0 && (4..=16 * 1024 * 1024).contains(&size6) {
            buf6.resize((size6 as usize).div_ceil(8), 0);
            rc6_2 = unsafe {
                GetExtendedUdpTable(
                    Some(buf6.as_mut_ptr().cast::<c_void>()),
                    &mut size6,
                    false,
                    AF_INET6.0 as u32,
                    UDP_TABLE_OWNER_PID,
                    0,
                )
            };
        }
        let valid_bytes = (size6 as usize).min(buf6.len() * 8);
        if rc6_2 == NO_ERROR.0 && valid_bytes >= 4 {
            unsafe {
                let base = buf6.as_ptr().cast::<u8>();
                let num_entries =
                    u32::from_ne_bytes(std::ptr::read_unaligned(base.cast::<[u8; 4]>())) as usize;
                let table_off = std::mem::offset_of!(MIB_UDP6TABLE_OWNER_PID, table);
                let row_sz = size_of::<MIB_UDP6ROW_OWNER_PID>();
                let max_rows = valid_bytes.saturating_sub(table_off) / row_sz;
                let cnt = num_entries.min(max_rows);
                for i in 0..cnt {
                    let r = std::ptr::read_unaligned(
                        base.add(table_off + i * row_sz)
                            .cast::<MIB_UDP6ROW_OWNER_PID>(),
                    );
                    if pids.contains(&r.dwOwningPid) {
                        total += 1;
                    }
                }
            }
        }
    }
    total
}

fn is_loopback_or_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            v4.is_loopback()
                || v4.is_unspecified()
                || a == 10
                || (a == 192 && b == 168)
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
        }
        IpAddr::V6(v6) => {
            let b = v6.octets();
            v6.is_loopback()
                || v6.is_unspecified()
                || (b[0] == 0xFE && (b[1] & 0xC0) == 0x80)
                || (b[0] & 0xFE) == 0xFC
        }
    }
}

pub fn find_app_pids(app: &AppEntry, base_dir: &Path, safe_only: bool) -> (Vec<u32>, String) {
    let exe_clean = app.exe.trim().trim_matches('"');
    let exe_leaf = Path::new(exe_clean)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if exe_leaf.is_empty() {
        return (Vec::new(), String::new());
    }
    let self_pid = std::process::id();
    let procs = snapshot_processes();
    let mut matched = Vec::new();
    for p in procs {
        if p.pid <= 4 || p.pid == self_pid {
            continue;
        }
        if !p.exe_name.eq_ignore_ascii_case(&exe_leaf) {
            continue;
        }
        if safe_only {
            if p.session_id.unwrap_or(0) == 0 {
                continue;
            }
            if let Some(ref fp) = p.full_path {
                if !test_safe_local_app_exe(fp, base_dir) {
                    continue;
                }
                if !app.builtin && !exe_clean.is_empty() && !fp.eq_ignore_ascii_case(exe_clean) {
                    continue;
                }
            } else if !app.builtin {
                continue;
            }
        }
        matched.push(p);
    }

    if !safe_only && matched.len() > 1 && !exe_clean.is_empty() {
        let exact: Vec<_> = matched
            .iter()
            .filter(|p| {
                p.full_path
                    .as_deref()
                    .is_some_and(|fp| fp.eq_ignore_ascii_case(exe_clean))
            })
            .cloned()
            .collect();
        if !exact.is_empty() {
            matched = exact;
        }
    }

    let resolved_exe = matched
        .iter()
        .find_map(|p| {
            p.full_path
                .as_ref()
                .filter(|fp| Path::new(fp.as_str()).is_file())
                .cloned()
        })
        .unwrap_or_default();
    let pids = matched.into_iter().map(|p| p.pid).collect();
    (pids, resolved_exe)
}

pub fn diagnose_app_traffic(app: &AppEntry, vpn_enabled: bool, base_dir: &Path) -> Value {
    let (pids_vec, _) = find_app_pids(app, base_dir, false);
    if !vpn_enabled {
        return json!({
            "ok": true, "status": "off", "app_name": app.name, "mode": app.mode,
            "port": app.port, "pids": pids_vec.len(), "via_proxy": 0, "via_tun": 0,
            "direct": 0, "udp": 0,
            "summary": "VPN сейчас выключен — весь трафик идёт напрямую.",
            "hint": "Включите главный тумблер VPN на вкладке «Главная» и повторите проверку.",
            "sample_direct": []
        });
    }
    if !app.enabled {
        return json!({
            "ok": true, "status": "off", "app_name": app.name, "mode": app.mode,
            "port": app.port, "pids": pids_vec.len(), "via_proxy": 0, "via_tun": 0,
            "direct": 0, "udp": 0,
            "summary": "Для этой программы VPN отключён в списке.",
            "hint": "Включите переключатель рядом с программой и перезапустите её.",
            "sample_direct": []
        });
    }
    if pids_vec.is_empty() {
        return json!({
            "ok": true, "status": "idle", "app_name": app.name, "mode": app.mode,
            "port": app.port, "pids": 0, "via_proxy": 0, "via_tun": 0,
            "direct": 0, "udp": 0,
            "summary": "Процесс не запущен.",
            "hint": "Откройте программу (или нажмите ▶ рядом с ней) и нажмите «Повторить».",
            "sample_direct": []
        });
    }

    let pid_set: HashSet<u32> = pids_vec.iter().copied().collect();
    let conns = query_tcp_connections_for_pids(&pid_set);
    let udp_count = count_udp_endpoints_for_pids(&pid_set);

    let mut via_proxy = 0usize;
    let mut via_tun = 0usize;
    let mut direct = 0usize;
    let mut sample_direct: Vec<String> = Vec::new();
    let tun_v4 = IpAddr::V4(Ipv4Addr::new(172, 20, 0, 1));
    let tun_v6 = "fdfe:dcba:9876::1".parse::<IpAddr>().ok();

    for c in conns {
        if c.state != MIB_TCP_STATE_ESTAB.0 as u32 && c.state != MIB_TCP_STATE_SYN_SENT.0 as u32 {
            continue;
        }
        let is_proxy_target = c.remote_ip.is_loopback()
            && ((10808..=10899).contains(&c.remote_port)
                || (app.port > 0 && c.remote_port == app.port)
                || (app.http_port > 0 && c.remote_port == app.http_port));
        let is_fakeip = match c.remote_ip {
            IpAddr::V4(v4) => {
                let [a, b, _, _] = v4.octets();
                a == 198 && (b == 18 || b == 19)
            }
            IpAddr::V6(_) => false,
        };
        if is_proxy_target {
            via_proxy += 1;
        } else if c.local_ip == tun_v4 || tun_v6.is_some_and(|v6| c.local_ip == v6) || is_fakeip {
            via_tun += 1;
        } else if is_loopback_or_lan(c.remote_ip) {
            continue;
        } else {
            direct += 1;
            let ep = format!("{}:{}", c.remote_ip, c.remote_port);
            if sample_direct.len() < 5 && !sample_direct.contains(&ep) {
                sample_direct.push(ep);
            }
        }
    }

    let is_tun_app = matches!(
        app.mode.as_str(),
        "discord_tun" | "serein_tun" | "telegram_tun"
    );
    let (status, summary, hint) = if via_proxy > 0 || via_tun > 0 {
        if direct > 0 && !is_tun_app {
            (
                "warn",
                format!("Часть идёт через VPN (прокси: {via_proxy}, Mini-TUN: {via_tun}), но ещё {direct} напрямую."),
                "Старые сокеты остались в обход VPN до обновления маршрутов. Нажмите «Починить» ниже.".to_string(),
            )
        } else {
            (
                "ok",
                format!(
                    "Трафик программы идёт через VPN (прокси: {via_proxy}, Mini-TUN: {via_tun})."
                ),
                "Соединения маршрутизируются корректно.".to_string(),
            )
        }
    } else if direct > 0 {
        let h = match app.mode.as_str() {
            "chromium_policy" | "gecko" => "Нажмите «Починить» — мы закроем фоновые процессы браузера, обновим политики/DNS и перезапустим его.",
            "chromium" | "chromium_lnk" => "Нажмите «Починить» — мы перезапустим программу с прокси-флагами --proxy-server и очистим DNS.",
            _ if is_tun_app => "Проверьте Mini-TUN и NRPT или нажмите «Починить» для перезапуска клиента через туннель.",
            _ => "Нажмите «Починить» — мы добавим маршруты для прямых IP в Mini-TUN и перезапустим программу с прокси.",
        };
        (
            "warn",
            format!("Все {direct} активных соединений идут НАПРЯМУЮ в обход VPN!"),
            h.to_string(),
        )
    } else {
        (
            "idle",
            format!(
                "Активных внешних TCP-соединений сейчас нет (процессов: {}).",
                pids_vec.len()
            ),
            "Откройте страницу или запустите загрузку внутри программы и нажмите «Повторить»."
                .to_string(),
        )
    };

    json!({
        "ok": true,
        "status": status,
        "app_name": app.name,
        "mode": app.mode,
        "port": app.port,
        "pids": pids_vec.len(),
        "via_proxy": via_proxy,
        "via_tun": via_tun,
        "direct": direct,
        "udp": udp_count,
        "summary": summary,
        "hint": hint,
        "sample_direct": sample_direct
    })
}

unsafe extern "system" fn enum_close_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let pids = &*(lparam.0 as *const HashSet<u32>);
    let mut wpid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut wpid));
    if pids.contains(&wpid) {
        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    BOOL(1)
}

pub async fn terminate_app_processes_for_autofix(
    pids: &[u32],
    is_browser: bool,
    no_os_hooks: bool,
) -> usize {
    if no_os_hooks || pids.is_empty() {
        return 0;
    }
    let pid_set: HashSet<u32> = pids.iter().copied().collect();
    if is_browser {
        // Ask top-level browser windows to close cleanly first (2.5s grace).
        unsafe {
            let _ = EnumWindows(
                Some(enum_close_windows_cb),
                LPARAM((&raw const pid_set) as isize),
            );
        }
        let deadline = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < deadline {
            if !pids.iter().any(|&pid| is_pid_alive(pid)) {
                return pids.len();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    let mut killed = 0usize;
    for &pid in pids {
        if is_pid_alive(pid) && terminate_pid(pid) {
            killed += 1;
        }
    }
    let deadline = Instant::now() + Duration::from_millis(3000);
    while Instant::now() < deadline {
        if !pids.iter().any(|&pid| is_pid_alive(pid)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    killed
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn gecko_user_js_and_prefs_roundtrip() {
        let dir = tempdir().unwrap();
        let log = DaemonLogger::new(dir.path().join("daemon.log"), String::new());
        let prof = dir.path().join("prof1");
        fs::create_dir_all(&prof).unwrap();
        fs::write(
            prof.join("user.js"),
            "user_pref(\"custom.flag\", true);\r\n",
        )
        .unwrap();

        update_gecko_profile_dir(&prof, 10820, true, &log);
        let content = fs::read_to_string(prof.join("user.js")).unwrap();
        assert!(content.contains("custom.flag"));
        assert!(content.contains("user_pref(\"network.proxy.socks_port\", 10820);"));
        assert!(content.contains("network.trr.mode"));

        // Write a prefs.js containing UnityMesh lines + user pref
        fs::write(
            prof.join("prefs.js"),
            "user_pref(\"browser.startup.page\", 3);\r\nuser_pref(\"network.proxy.socks\", \"127.0.0.1\");\r\nuser_pref(\"network.proxy.socks_port\", 10820);\r\n",
        )
        .unwrap();

        update_gecko_profile_dir(&prof, 0, false, &log);
        let cleaned_user = fs::read_to_string(prof.join("user.js")).unwrap();
        assert!(cleaned_user.contains("custom.flag"));
        assert!(!cleaned_user.contains("UnityMeshVPN Start"));

        let cleaned_prefs = fs::read_to_string(prof.join("prefs.js")).unwrap();
        assert!(cleaned_prefs.contains("browser.startup.page"));
        assert!(!cleaned_prefs.contains("network.proxy.socks_port"));
    }

    #[test]
    fn spotify_prefs_sync_and_remove() {
        let dir = tempdir().unwrap();
        let log = DaemonLogger::new(dir.path().join("daemon.log"), String::new());
        let sp = dir.path().join("prefs");
        fs::write(&sp, "audio.bitrate=320000\r\n").unwrap();

        sync_spotify_prefs_file(&sp, &log);
        let on = fs::read_to_string(&sp).unwrap();
        assert!(on.contains(r#"network.proxy.addr="127.0.0.1:10811@socks5""#));
        assert!(on.contains("network.proxy.mode=4"));
        assert!(on.contains("audio.bitrate=320000"));

        remove_spotify_prefs_file(&sp, &log);
        let off = fs::read_to_string(&sp).unwrap();
        assert!(off.contains("audio.bitrate=320000"));
        assert!(!off.contains("10811"));
        assert!(!off.contains("network.proxy.mode=4"));
    }

    #[test]
    fn com_shortcut_pac_injection_and_truncated_cleanup() {
        let dir = tempdir().unwrap();
        let log = DaemonLogger::new(dir.path().join("daemon.log"), String::new());
        let opera_dir = dir.path().join("Opera");
        let sc_dir = dir.path().join("Shortcuts");
        fs::create_dir_all(&opera_dir).unwrap();
        fs::create_dir_all(&sc_dir).unwrap();
        let exe = opera_dir.join("opera.exe");
        fs::write(&exe, b"MZ_OPERA").unwrap();
        let lnk = sc_dir.join("Opera.lnk");

        update_shortcut_file(
            &lnk,
            Some(&exe.to_string_lossy()),
            "--user-flag=1",
            None,
            None,
        )
        .unwrap();

        update_browser_shortcuts_in_dirs(
            std::slice::from_ref(&sc_dir),
            &exe.to_string_lossy(),
            10821,
            true,
            &log,
        );
        let info1 = read_shortcut_info(&lnk).unwrap();
        assert!(info1.args.len() < 512);
        assert!(info1
            .args
            .contains("--proxy-pac-url=\"http://127.0.0.1:10810/pac/10821.pac\""));
        assert!(info1
            .args
            .contains("--force-webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert!(info1.args.contains("--user-flag=1"));

        // Truncated legacy --proxy-bypass-list without closing quote must be cleaned cleanly
        update_shortcut_file(
            &lnk,
            None,
            "--user-flag=1 --proxy-server=\"socks5://127.0.0.1:10821\" --proxy-bypass-list=\"localhost;trunc",
            None,
            None,
        )
        .unwrap();
        update_browser_shortcuts_in_dirs(&[sc_dir], &exe.to_string_lossy(), 0, false, &log);
        let info2 = read_shortcut_info(&lnk).unwrap();
        assert_eq!(info2.args, "--user-flag=1");
    }

    #[test]
    fn binary_scanner_never_scans_browsers_and_scans_custom_apps() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base");
        let chrome_dir = dir.path().join(r"Google\Chrome\Application");
        fs::create_dir_all(&chrome_dir).unwrap();
        let fake_chrome = chrome_dir.join("chrome.exe");
        fs::write(&fake_chrome, b"MZ_FAKE_api.openai.com_STRING").unwrap();

        let cache = ExeScanCache::new();
        assert!(
            resolve_custom_app_preset_with_scan(&fake_chrome.to_string_lossy(), &base, &cache)
                .is_none()
        );

        let custom = dir.path().join("myclient.exe");
        fs::write(&custom, b"MZ_CUSTOM_api.twitch.tv_BIN").unwrap();
        let found =
            resolve_custom_app_preset_with_scan(&custom.to_string_lossy(), &base, &cache).unwrap();
        assert!(found.domains.contains("twitch.tv"));
    }

    #[test]
    fn extract_mcp_domains_captures_https_before_http_and_ignores_blocked() {
        let json = r#"{
            "mcpServers": {
                "a": {"url": "https://first-api.example.org/mcp"},
                "b": {"url": "https://cloudcode-pa.googleapis.com/v1"},
                "c": {"url": "http://second-local.example.net:8080/sse"},
                "d": {"url": "https://third.example.io/rpc"}
            }
        }"#;
        let doms = extract_mcp_domains_from_text(json);
        assert_eq!(
            doms,
            vec![
                "first-api.example.org".to_string(),
                "second-local.example.net".to_string(),
                "third.example.io".to_string()
            ]
        );
    }

    #[test]
    fn parse_wrapped_launch_proxy_handles_multiple_spaces() {
        let parsed = parse_wrapped_launch_proxy(
            "--launch-proxy   10820   10920   \"C:\\Apps\\Foo.exe\" --flag=1",
        );
        assert_eq!(
            parsed,
            Some(("C:\\Apps\\Foo.exe".to_string(), "--flag=1".to_string()))
        );
    }

    struct HkcuTestKeyGuard(String);
    impl Drop for HkcuTestKeyGuard {
        fn drop(&mut self) {
            use windows::Win32::System::Registry::HKEY_CURRENT_USER;
            let w = to_wide_nul(&self.0);
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
            }
        }
    }

    #[test]
    fn real_win32_registry_chromium_webview_and_nrpt_preserve_foreign_and_rollback() {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;

        let dir = tempdir().unwrap();
        let log = DaemonLogger::new(dir.path().join("daemon.log"), String::new());
        let root_sub = format!(r"Software\UnityMeshDaemonTest_{}", Uuid::new_v4().simple());
        let _cleanup = HkcuTestKeyGuard(root_sub.clone());

        // 1. Chromium policy apply + foreign sibling preservation + rollback
        let chrome_sub = format!(r"{root_sub}\Chrome");
        {
            let k = reg_create(HKEY_CURRENT_USER, &chrome_sub).unwrap();
            assert!(reg_write_string(
                k.0,
                "HomepageLocation",
                "https://corp.local"
            ));
            assert!(reg_write_dword(k.0, "SomeNumericPolicy", 42));
            // Reading DWORD via reg_read_string must return None (type guard)
            assert!(reg_read_string(k.0, "SomeNumericPolicy").is_none());
        }
        let chrome_spec = resolve_browser_spec(
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            None,
        )
        .unwrap();
        apply_chromium_policy_at(HKEY_CURRENT_USER, &chrome_sub, &chrome_spec, 10820, &log);
        {
            let k = reg_open(HKEY_CURRENT_USER, &chrome_sub, false).unwrap();
            let ps = reg_read_string(k.0, "ProxySettings").unwrap();
            assert!(ps.contains("socks5://127.0.0.1:10820"));
            assert_eq!(
                reg_read_string(k.0, "WebRtcIPHandling").as_deref(),
                Some("disable_non_proxied_udp")
            );
            assert_eq!(
                reg_read_string(k.0, "DnsOverHttpsMode").as_deref(),
                Some("off")
            );
            assert_eq!(
                reg_read_string(k.0, "HomepageLocation").as_deref(),
                Some("https://corp.local")
            );
        }
        remove_chromium_policy_at(HKEY_CURRENT_USER, &chrome_sub, "test-chrome", &log);
        {
            let k = reg_open(HKEY_CURRENT_USER, &chrome_sub, false).unwrap();
            assert!(reg_read_string(k.0, "ProxySettings").is_none());
            assert!(reg_read_string(k.0, "WebRtcIPHandling").is_none());
            assert!(reg_read_string(k.0, "DnsOverHttpsMode").is_none());
            assert_eq!(
                reg_read_string(k.0, "HomepageLocation").as_deref(),
                Some("https://corp.local")
            );
        }

        // Foreign ProxySettings + foreign DoH must NOT be touched by cleanup
        {
            let k = reg_open(HKEY_CURRENT_USER, &chrome_sub, true).unwrap();
            assert!(reg_write_string(
                k.0,
                "ProxySettings",
                r#"{"ProxyMode":"pac_script","ProxyPacUrl":"http://corp.local/p.pac"}"#
            ));
            assert!(reg_write_string(
                k.0,
                "WebRtcIPHandling",
                "disable_non_proxied_udp"
            ));
            assert!(reg_write_string(k.0, "DnsOverHttpsMode", "off"));
        }
        remove_chromium_policy_at(HKEY_CURRENT_USER, &chrome_sub, "foreign-chrome", &log);
        {
            let k = reg_open(HKEY_CURRENT_USER, &chrome_sub, false).unwrap();
            assert!(reg_read_string(k.0, "ProxySettings")
                .unwrap()
                .contains("corp.local"));
            assert_eq!(
                reg_read_string(k.0, "DnsOverHttpsMode").as_deref(),
                Some("off")
            );
        }

        // 2. WebView2 policy sync + case-insensitive matching + foreign entry preservation
        let wv_sub = format!(r"{root_sub}\WebView2");
        {
            let k = reg_create(HKEY_CURRENT_USER, &wv_sub).unwrap();
            assert!(reg_write_string(
                k.0,
                "CorpApp.exe",
                "--enable-features=Corp"
            ));
            assert!(reg_write_string(k.0, "Telegram.exe", "--custom-user-arg"));
            assert!(reg_write_string(
                k.0,
                "stale_app.exe",
                "--proxy-server=http://127.0.0.1:10955"
            ));
        }
        let st = DaemonState {
            apps: default_apps(true),
            ..Default::default()
        };
        sync_webview_proxy_policies_at(HKEY_CURRENT_USER, &wv_sub, &st, &log);
        {
            let k = reg_open(HKEY_CURRENT_USER, &wv_sub, false).unwrap();
            // Foreign CorpApp.exe and foreign Telegram.exe value MUST survive untouched
            assert_eq!(
                reg_read_string(k.0, "CorpApp.exe").as_deref(),
                Some("--enable-features=Corp")
            );
            assert_eq!(
                reg_read_string(k.0, "Telegram.exe").as_deref(),
                Some("--custom-user-arg")
            );
            // Our managed entries added; stale UnityMesh entry pruned
            assert_eq!(
                reg_read_string(k.0, "AyuGram.exe").as_deref(),
                Some("--proxy-server=http://127.0.0.1:10816")
            );
            assert_eq!(
                reg_read_string(k.0, "serein.exe").as_deref(),
                Some("--proxy-server=http://127.0.0.1:10818")
            );
            assert!(reg_read_string(k.0, "stale_app.exe").is_none());
        }
        remove_all_managed_webview_proxy_policies_at(HKEY_CURRENT_USER, &wv_sub);
        {
            let k = reg_open(HKEY_CURRENT_USER, &wv_sub, false).unwrap();
            assert!(reg_read_string(k.0, "AyuGram.exe").is_none());
            assert!(reg_read_string(k.0, "serein.exe").is_none());
            assert_eq!(
                reg_read_string(k.0, "CorpApp.exe").as_deref(),
                Some("--enable-features=Corp")
            );
            assert_eq!(
                reg_read_string(k.0, "Telegram.exe").as_deref(),
                Some("--custom-user-arg")
            );
        }

        // 3. NRPT rule add, external namespace read, and clean removal preserving foreign rules
        let nrpt_sub = format!(r"{root_sub}\DnsPolicyConfig");
        {
            let fk = reg_create(
                HKEY_CURRENT_USER,
                &format!(r"{nrpt_sub}\{{FOREIGN-RULE-1}}"),
            )
            .unwrap();
            assert!(reg_write_string(fk.0, "Comment", "CorpVPN"));
            assert!(reg_write_multi_sz(
                fk.0,
                "Name",
                &[".corp.internal".to_string()]
            ));
        }
        assert!(!has_unitymesh_nrpt_rule_at(HKEY_CURRENT_USER, &nrpt_sub));
        assert!(add_discord_nrpt_at(
            HKEY_CURRENT_USER,
            &nrpt_sub,
            &["discord.com".to_string(), "discord.gg".to_string()],
            false,
            &log,
        ));
        assert!(has_unitymesh_nrpt_rule_at(HKEY_CURRENT_USER, &nrpt_sub));
        let ext = read_external_nrpt_namespaces_at(HKEY_CURRENT_USER, &nrpt_sub);
        assert!(ext.contains("corp.internal"));
        assert!(!ext.contains("discord.com"));

        // Global root rule replaces previous UnityMesh rule without touching foreign rule
        assert!(add_discord_nrpt_at(
            HKEY_CURRENT_USER,
            &nrpt_sub,
            &[],
            true,
            &log,
        ));
        let removed = remove_discord_nrpt_at(HKEY_CURRENT_USER, &nrpt_sub, Some(&log));
        assert_eq!(removed, 1);
        assert!(!has_unitymesh_nrpt_rule_at(HKEY_CURRENT_USER, &nrpt_sub));
        let ext_after = read_external_nrpt_namespaces_at(HKEY_CURRENT_USER, &nrpt_sub);
        assert!(ext_after.contains("corp.internal"));
    }

    #[test]
    fn strip_gecko_managed_block_handles_cyrillic_before_marker() {
        let existing = "// Комментарий кириллицей\r\n// --- UnityMeshVPN Start ---\r\nuser_pref(\"network.proxy.type\", 1);\r\n// --- UnityMeshVPN End ---\r\n// Хвост\r\n";
        let cleaned = strip_gecko_managed_block(existing);
        assert!(cleaned.contains("Комментарий кириллицей"));
        assert!(cleaned.contains("Хвост"));
        assert!(!cleaned.contains("UnityMeshVPN Start"));

        // Multibyte UTF-8 char immediately before marker without newline (no byte-index panic)
        let adjacent = format!("ф{GECKO_START_MARKER}\nuser_pref(\"a\", 1);\n{GECKO_END_MARKER}");
        assert_eq!(strip_gecko_managed_block(&adjacent), "ф");
    }

    #[test]
    fn ip_helper_aligned_tcp_and_udp_queries_succeed_without_ub() {
        let pids: HashSet<u32> = [std::process::id()].into_iter().collect();
        let _ = query_tcp_connections_for_pids(&pids);
        let _ = count_udp_endpoints_for_pids(&pids);
    }
}
