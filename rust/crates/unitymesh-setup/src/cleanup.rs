use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use unitymesh_core::atomic_io::write_file_atomic_utf8;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
    RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_WRITE,
    REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};

use crate::acl::to_wide_nul;
use crate::progress::{ProgressFileWriter, StepState};
use crate::service::{
    delete_service_if_exists, flush_windows_dns_cache, is_elevated, remove_legacy_scheduled_task,
    run_elevated_and_wait, snapshot_processes, stop_processes_by_name, stop_processes_under_dir,
    system32_exe, wide_to_string,
};
use crate::shortcuts::{
    read_shortcut, reg_delete_value, write_shortcut, RUN_SUBKEY, RUN_VALUE_NAME,
    STARTUP_APPROVED_RUN_SUBKEY, UNINSTALL_SUBKEY,
};
use crate::{safe_eprintln, safe_println, NRPT_COMMENT, SERVICE_NAME};

pub const CHROMIUM_POLICY_SUBKEYS: &[&str] = &[
    r"SOFTWARE\Policies\Microsoft\Edge",
    r"SOFTWARE\Policies\Google\Chrome",
    r"SOFTWARE\Policies\BraveSoftware\Brave",
    r"SOFTWARE\Policies\Vivaldi",
    r"SOFTWARE\Policies\Chromium",
];

pub const WEBVIEW2_POLICY_SUBKEY: &str =
    r"SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments";
pub const NRPT_POLICY_SUBKEY: &str =
    r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig";

struct RegGuard(HKEY);
impl Drop for RegGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

fn reg_open(root: HKEY, subkey: &str, write: bool) -> Option<RegGuard> {
    let w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    let sam = if write {
        KEY_READ | KEY_WRITE
    } else {
        KEY_READ
    };
    if unsafe { RegOpenKeyExW(root, PCWSTR(w.as_ptr()), 0, sam, &mut hkey) } == ERROR_SUCCESS {
        Some(RegGuard(hkey))
    } else {
        None
    }
}

fn reg_read_sz(hkey: HKEY, name: &str) -> Option<String> {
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
    if rc != ERROR_SUCCESS || (ty != REG_SZ && ty != REG_EXPAND_SZ) || cb == 0 || cb > 1024 * 1024 {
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
    if rc2 != ERROR_SUCCESS {
        return None;
    }
    let words: Vec<u16> = buf[..(cb as usize)]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    Some(wide_to_string(&words))
}

fn reg_enum_subkeys(hkey: HKEY) -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut buf = vec![0u16; 256];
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
        }
        idx += 1;
        if idx > 8192 {
            break;
        }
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
        if rc == ERROR_SUCCESS {
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        idx += 1;
        if idx > 8192 {
            break;
        }
    }
    out
}

fn contains_local_port_108xx(val: &str) -> bool {
    let bytes = val.as_bytes();
    let needle = b"127.0.0.1:108";
    bytes.windows(needle.len() + 2).any(|w| {
        w.starts_with(needle)
            && w[needle.len()].is_ascii_digit()
            && w[needle.len() + 1].is_ascii_digit()
    })
}

fn contains_local_port_108_or_109xx(val: &str) -> bool {
    let bytes = val.as_bytes();
    let needle = b"127.0.0.1:10";
    bytes.windows(needle.len() + 3).any(|w| {
        w.starts_with(needle)
            && matches!(w[needle.len()], b'8' | b'9')
            && w[needle.len() + 1].is_ascii_digit()
            && w[needle.len() + 2].is_ascii_digit()
    })
}

/// Removes only NRPT subkeys whose `Comment` equals `UnityMeshDiscord`.
pub fn remove_nrpt_rules_in_root(root: HKEY, policy_subkey: &str) -> usize {
    let Some(parent) = reg_open(root, policy_subkey, true) else {
        return 0;
    };
    let mut removed = 0usize;
    for sub in reg_enum_subkeys(parent.0) {
        let is_ours = reg_open(parent.0, &sub, false)
            .and_then(|k| reg_read_sz(k.0, "Comment"))
            .is_some_and(|c| c == NRPT_COMMENT);
        if is_ours {
            let sub_w = to_wide_nul(&sub);
            if unsafe { RegDeleteTreeW(parent.0, PCWSTR(sub_w.as_ptr())) } == ERROR_SUCCESS {
                removed += 1;
            }
        }
    }
    removed
}

/// Surgically cleans ONLY UnityMeshVPN Chromium policy values, leaving foreign policies intact.
pub fn clean_chromium_policies_in_root(root: HKEY, subkeys: &[String]) -> usize {
    let mut cleaned = 0usize;
    for sk in subkeys {
        let Some(k) = reg_open(root, sk, true) else {
            continue;
        };
        let p_val = reg_read_sz(k.0, "ProxySettings");
        let r1_val = reg_read_sz(k.0, "WebRtcIPHandling");
        let r2_val = reg_read_sz(k.0, "WebRtcLocalhostIpHandling");
        let d_val = reg_read_sz(k.0, "DnsOverHttpsMode");

        let is_ours_p = p_val.as_deref().is_some_and(contains_local_port_108xx);
        let is_ours_r = d_val.as_deref() == Some("off")
            && (r1_val.as_deref() == Some("disable_non_proxied_udp")
                || r2_val.as_deref() == Some("disable_non_proxied_udp"));

        if is_ours_p || is_ours_r {
            if is_ours_p {
                let w = to_wide_nul("ProxySettings");
                let _ = unsafe { RegDeleteValueW(k.0, PCWSTR(w.as_ptr())) };
            }
            for n in [
                "WebRtcIPHandling",
                "WebRtcLocalhostIpHandling",
                "DnsOverHttpsMode",
            ] {
                let w = to_wide_nul(n);
                let _ = unsafe { RegDeleteValueW(k.0, PCWSTR(w.as_ptr())) };
            }
            cleaned += 1;
        }
    }
    cleaned
}

/// Surgically removes ONLY WebView2 `AdditionalBrowserArguments` referencing `127.0.0.1:108xx/109xx`.
pub fn clean_webview2_policies_in_root(root: HKEY, subkey: &str) -> usize {
    let Some(k) = reg_open(root, subkey, true) else {
        return 0;
    };
    let mut cleaned = 0usize;
    for val_name in reg_enum_value_names(k.0) {
        if val_name.trim().is_empty() {
            continue;
        }
        if let Some(val) = reg_read_sz(k.0, &val_name) {
            if contains_local_port_108_or_109xx(&val) {
                let w = to_wide_nul(&val_name);
                if unsafe { RegDeleteValueW(k.0, PCWSTR(w.as_ptr())) } == ERROR_SUCCESS {
                    cleaned += 1;
                }
            }
        }
    }
    cleaned
}

/// Removes fenced `// --- UnityMeshVPN Start --- ... // --- UnityMeshVPN End ---` blocks from Gecko `user.js`.
/// Deletes `user.js` if nothing non-whitespace remains.
pub fn clean_gecko_user_js(path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let start_marker = "// --- UnityMeshVPN Start ---";
    let end_marker = "// --- UnityMeshVPN End ---";

    let cleaned = if raw.contains(start_marker) {
        let mut s = raw.clone();
        while let Some(st_idx) = s.find(start_marker) {
            let Some(rel_end) = s[st_idx..].find(end_marker) else {
                break;
            };
            let end_idx = st_idx + rel_end + end_marker.len();
            let has_prev_nl = st_idx >= 1 && s.as_bytes()[st_idx - 1] == b'\n';
            let cut_start = if has_prev_nl {
                if st_idx >= 2 && s.as_bytes()[st_idx - 2] == b'\r' {
                    st_idx - 2
                } else {
                    st_idx - 1
                }
            } else {
                st_idx
            };
            let mut cut_end = end_idx;
            let mut has_next_nl = false;
            if s[cut_end..].starts_with("\r\n") {
                cut_end += 2;
                has_next_nl = true;
            } else if s[cut_end..].starts_with('\n') {
                cut_end += 1;
                has_next_nl = true;
            }
            let sep = if (has_prev_nl && has_next_nl)
                || (!has_prev_nl && has_next_nl && cut_start > 0 && cut_end < s.len())
            {
                "\r\n"
            } else {
                ""
            };
            let mut next = String::with_capacity(s.len());
            next.push_str(&s[..cut_start]);
            next.push_str(sep);
            next.push_str(&s[cut_end..]);
            s = next;
        }
        s
    } else if raw.contains("UnityMeshVPN")
        || (raw.contains("network.proxy.socks_port") && raw.contains("10808"))
    {
        raw.lines()
            .filter(|l| {
                !l.starts_with("// UnityMeshVPN:") && !l.starts_with(r#"user_pref("network.proxy."#)
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    } else {
        return false;
    };

    if cleaned.trim().is_empty() {
        let _ = fs::remove_file(path);
    } else {
        let _ = write_file_atomic_utf8(path, &cleaned, false);
    }
    true
}

/// Cleans UnityMeshVPN proxy/WebRTC/DoH lines from Gecko `prefs.js` ONLY if `127.0.0.1` + `108xx` is present.
pub fn clean_gecko_prefs_js(path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let has_loopback_socks = raw.contains(r#"network.proxy.socks", "127.0.0.1""#)
        || raw.contains(r#"network.proxy.socks","127.0.0.1""#);
    let has_our_port = raw.contains(r#"network.proxy.socks_port", 108"#)
        || raw.contains(r#"network.proxy.socks_port",108"#);
    if !has_loopback_socks || !has_our_port {
        return false;
    }

    const STRIP_PREFIXES: &[&str] = &[
        r#"user_pref("network.proxy.type""#,
        r#"user_pref("network.proxy.socks""#,
        r#"user_pref("network.proxy.socks_port""#,
        r#"user_pref("network.proxy.socks_version""#,
        r#"user_pref("network.proxy.socks_remote_dns""#,
        r#"user_pref("network.proxy.no_proxies_on""#,
        r#"user_pref("media.peerconnection.ice.default_address_only""#,
        r#"user_pref("media.peerconnection.ice.no_host""#,
        r#"user_pref("media.peerconnection.ice.proxy_only_if_behind_proxy""#,
        r#"user_pref("network.trr.mode""#,
    ];

    let lines: Vec<&str> = raw.lines().collect();
    let kept: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| !STRIP_PREFIXES.iter().any(|p| l.starts_with(p)))
        .collect();
    if kept.len() == lines.len() {
        return false;
    }
    let out = format!("{}\r\n", kept.join("\r\n"));
    write_file_atomic_utf8(path, &out, false).is_ok()
}

/// Cleans only UnityMeshVPN proxy lines (`10808`/`10811` or `mode=4`) from Spotify `prefs`.
pub fn clean_spotify_prefs(path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let lines: Vec<&str> = raw.lines().collect();
    let kept: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| {
            let t = l.trim();
            let is_our_addr = (t.starts_with("network.proxy.addr=")
                || t.starts_with("network.proxy.type=")
                || t.starts_with("network.proxy.mode="))
                && (t.contains("10808") || t.contains("10811"));
            let is_mode4 = t == "network.proxy.mode=4";
            !is_our_addr && !is_mode4
        })
        .collect();
    if kept.len() == lines.len() {
        return false;
    }
    let out = if kept.is_empty() {
        String::new()
    } else {
        format!("{}\r\n", kept.join("\r\n"))
    };
    write_file_atomic_utf8(path, &out, false).is_ok()
}

/// Strips UnityMeshVPN proxy flags (`--proxy-pac-url`, `--proxy-server`, `--proxy-bypass-list`,
/// `--force-webrtc-ip-handling-policy`) from shortcut arguments.
pub fn strip_proxy_flags_from_args(args: &str) -> String {
    let mut s = args.to_string();
    for prefix in [
        "--proxy-pac-url=\"http://127.0.0.1:10810/pac/",
        "--proxy-server=\"socks5://127.0.0.1:108",
        "--proxy-bypass-list=\"",
    ] {
        while let Some(pos) = s.find(prefix) {
            let after_open = pos + prefix.len();
            let end = match s[after_open..].find('"') {
                Some(q) => after_open + q + 1,
                None => s.len(),
            };
            let mut end_ws = end;
            while end_ws < s.len() && s.as_bytes()[end_ws].is_ascii_whitespace() {
                end_ws += 1;
            }
            s.replace_range(pos..end_ws, "");
        }
    }
    let webrtc_prefix = "--force-webrtc-ip-handling-policy=";
    while let Some(pos) = s.find(webrtc_prefix) {
        let mut end = pos + webrtc_prefix.len();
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

/// Parses `--launch-proxy <sp> <hp> "<origExe>" [origArgs]` wrapper arguments.
pub fn parse_launch_proxy_args(args: &str) -> Option<(String, String)> {
    let rest = args.trim().strip_prefix("--launch-proxy")?.trim_start();
    let mut parts = rest.splitn(3, char::is_whitespace);
    let sp = parts.next()?;
    let hp = parts.next()?;
    if !sp.bytes().all(|b| b.is_ascii_digit()) || !hp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let tail = parts.next()?.trim_start();
    let after_q = tail.strip_prefix('"')?;
    let end_q = after_q.find('"')?;
    let orig_exe = after_q[..end_q].trim().to_string();
    let orig_args = after_q[end_q + 1..].trim().to_string();
    if orig_exe.is_empty() {
        None
    } else {
        Some((orig_exe, orig_args))
    }
}

/// Restores or strips UnityMeshVPN hooks from all `.lnk` files recursively inside `dir`.
pub fn clean_shortcuts_in_dir(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let mut fixed = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            let ft = ent.file_type().ok();
            if ft.is_some_and(|t| t.is_dir() && !t.is_symlink()) {
                stack.push(p);
                continue;
            }
            if ft.is_some_and(|t| t.is_symlink()) {
                continue;
            }
            if !p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                continue;
            }
            let Ok(mut info) = read_shortcut(&p) else {
                continue;
            };
            let tp_low = info.target_path.to_ascii_lowercase();
            if tp_low.ends_with(r"\unitymeshvpn.exe") {
                if let Some((orig_exe, orig_args)) = parse_launch_proxy_args(&info.arguments) {
                    info.target_path = orig_exe.clone();
                    info.arguments = orig_args;
                    if let Some(wd) = Path::new(&orig_exe).parent() {
                        info.working_dir = wd.to_string_lossy().to_string();
                    }
                    if Path::new(&orig_exe).is_file() {
                        info.icon_location = format!("{orig_exe},0");
                    }
                    if write_shortcut(&p, &info).is_ok() {
                        fixed += 1;
                    }
                    continue;
                }
            }
            if info
                .arguments
                .contains("--proxy-pac-url=\"http://127.0.0.1:10810/pac/")
                || info
                    .arguments
                    .contains("--proxy-server=\"socks5://127.0.0.1:108")
            {
                let cleaned = strip_proxy_flags_from_args(&info.arguments);
                if cleaned != info.arguments {
                    info.arguments = cleaned;
                    if write_shortcut(&p, &info).is_ok() {
                        fixed += 1;
                    }
                }
            }
        }
    }
    fixed
}

fn collect_all_desktop_dirs() -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push_dir = |p: PathBuf| {
        if p.is_dir() && seen.insert(p.to_string_lossy().to_ascii_lowercase()) {
            out.push(p);
        }
    };

    if let Ok(users) = fs::read_dir(r"C:\Users") {
        for ent in users.flatten() {
            let u = ent.path();
            if !ent
                .file_type()
                .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            {
                continue;
            }
            push_dir(u.join("Desktop"));
            push_dir(u.join(r"OneDrive\Desktop"));
            if let Ok(sub) = fs::read_dir(&u) {
                for se in sub.flatten() {
                    if se
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("onedrive - ")
                    {
                        push_dir(se.path().join("Desktop"));
                    }
                }
            }
        }
    }

    if let Some(hku) = reg_open(HKEY_USERS, "", false) {
        for sid in reg_enum_subkeys(hku.0) {
            if !sid.starts_with("S-1-5-21-") || sid.ends_with("_Classes") {
                continue;
            }
            let usf = format!(
                r"{sid}\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders"
            );
            let Some(usf_key) = reg_open(HKEY_USERS, &usf, false) else {
                continue;
            };
            let Some(mut raw_desk) = reg_read_sz(usf_key.0, "Desktop") else {
                continue;
            };
            if raw_desk.to_ascii_lowercase().contains("%userprofile%") {
                let prof = reg_open(HKEY_USERS, &format!(r"{sid}\Volatile Environment"), false)
                    .and_then(|k| reg_read_sz(k.0, "USERPROFILE"))
                    .or_else(|| {
                        reg_open(
                            HKEY_LOCAL_MACHINE,
                            &format!(
                                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}"
                            ),
                            false,
                        )
                        .and_then(|k| reg_read_sz(k.0, "ProfileImagePath"))
                    });
                if let Some(p) = prof {
                    raw_desk = raw_desk
                        .replace("%USERPROFILE%", &p)
                        .replace("%userprofile%", &p);
                }
            }
            push_dir(PathBuf::from(raw_desk));
        }
    }

    out
}

#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_tree(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        let ft = match ent.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_symlink() {
            continue;
        }
        let p = ent.path();
        if let Ok(meta) = fs::symlink_metadata(&p) {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&p, perms);
            }
        }
        if ft.is_dir() {
            clear_readonly_tree(&p);
        }
    }
}

fn normalize_win_path_lower(p: &Path) -> String {
    let resolved = if let Ok(canon) = fs::canonicalize(p) {
        canon
    } else if p.is_relative() {
        std::env::current_dir()
            .map(|cwd| cwd.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    } else {
        p.to_path_buf()
    };
    let raw = resolved.to_string_lossy().replace('/', "\\");
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

/// Returns true if `path` equals `dir` or is nested inside `dir` (case-insensitive, safe against sibling prefixes).
pub fn is_path_inside_dir(path: &Path, dir: &Path) -> bool {
    let d = normalize_win_path_lower(dir);
    if d.is_empty() {
        return false;
    }
    let p = normalize_win_path_lower(path);
    p == d || p.starts_with(&format!("{d}\\"))
}

/// Marks a file for deletion on next Windows reboot via `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)`.
pub fn schedule_delete_on_reboot(path: &Path) -> bool {
    let w = to_wide_nul(&path.to_string_lossy());
    // SAFETY: Valid NUL-terminated UTF-16 path; null destination requests deletion on reboot.
    unsafe {
        MoveFileExW(
            PCWSTR(w.as_ptr()),
            PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
        .is_ok()
    }
}

/// Schedules all remaining files and subdirectories inside `dir` in post-order (files before
/// their parent directory) so `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)` deletes the
/// entire tree cleanly at reboot instead of failing on a non-empty directory.
pub fn schedule_delete_tree_on_reboot(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            let is_real_dir = ent
                .file_type()
                .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink());
            if is_real_dir {
                schedule_delete_tree_on_reboot(&p);
            } else {
                let _ = schedule_delete_on_reboot(&p);
            }
        }
    }
    let _ = schedule_delete_on_reboot(dir);
}

/// Best-effort same-volume rename of still-locked files inside `dir` to `temp_dir`
/// (marked for deletion on reboot) so `fs::remove_dir_all(dir)` can delete `dir` immediately.
fn relocate_locked_files_to_temp(dir: &Path, temp_dir: &Path, seq: &mut u32) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = ent.path();
        if ft.is_dir() {
            relocate_locked_files_to_temp(&p, temp_dir, seq);
        } else {
            *seq = seq.saturating_add(1);
            let dst = temp_dir.join(format!(
                "UnityMeshSetup-uninstall-locked-{}-{}.tmp",
                std::process::id(),
                *seq
            ));
            if !dst.exists() && fs::rename(&p, &dst).is_ok() {
                let _ = schedule_delete_on_reboot(&dst);
            }
        }
    }
}

/// Copies `cur_exe` to `%TEMP%\UnityMeshSetup-uninstall-<pid>.exe` so `base_dir` has no locked files.
pub fn stage_temp_uninstaller(cur_exe: &Path, temp_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(temp_dir).map_err(|e| {
        format!(
            "Не удалось создать временную папку {}: {e}",
            temp_dir.display()
        )
    })?;
    let primary = temp_dir.join(format!(
        "UnityMeshSetup-uninstall-{}.exe",
        std::process::id()
    ));
    match fs::copy(cur_exe, &primary) {
        Ok(_) => Ok(primary),
        Err(_) => {
            let fallback = temp_dir.join(format!(
                "UnityMeshSetup-uninstall-{}-{}.exe",
                std::process::id(),
                &uuid::Uuid::new_v4().simple().to_string()[..6]
            ));
            fs::copy(cur_exe, &fallback)
                .map_err(|e| format!("Не удалось скопировать деинсталлятор в TEMP: {e}"))?;
            Ok(fallback)
        }
    }
}

/// Best-effort cleanup of stale `UnityMeshSetup-uninstall-*.exe` binaries left in `temp_dir`.
pub fn cleanup_stale_temp_uninstallers(temp_dir: &Path) {
    let cur_low = std::env::current_exe()
        .ok()
        .map(|p| normalize_win_path_lower(&p))
        .unwrap_or_default();
    let Ok(entries) = fs::read_dir(temp_dir) else {
        return;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("unitymeshsetup-uninstall-")
            && name.ends_with(".exe")
            && normalize_win_path_lower(&p) != cur_low
        {
            let _ = fs::remove_file(&p);
        }
    }
}

/// If the running `UnityMeshSetup.exe` resides inside `base_dir`, copies itself to
/// `%TEMP%\UnityMeshSetup-uninstall-<pid>.exe`, launches that copy with `current_dir(%TEMP%)`
/// and `--relocated-temp --cleanup-temp-exe <tmp>`, and returns `Ok(true)`.
pub fn relocate_to_temp_and_relaunch(
    base_dir: &Path,
    extra_args: &[String],
) -> Result<bool, String> {
    let cur_exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь запускаемого файла: {e}"))?;
    if !is_path_inside_dir(&cur_exe, base_dir) {
        return Ok(false);
    }
    let temp_dir = std::env::temp_dir();
    cleanup_stale_temp_uninstallers(&temp_dir);
    let tmp_exe = stage_temp_uninstaller(&cur_exe, &temp_dir)?;
    let _ = schedule_delete_on_reboot(&tmp_exe);

    let mut cmd = Command::new(&tmp_exe);
    cmd.args(extra_args)
        .arg("--relocated-temp")
        .arg("--cleanup-temp-exe")
        .arg(&tmp_exe)
        .current_dir(&temp_dir);
    cmd.spawn()
        .map_err(|e| format!("Не удалось перезапустить деинсталлятор из TEMP: {e}"))?;
    Ok(true)
}

/// Entrypoint for `UnityMeshSetup.exe uninstall`.
/// Self-relocates to `%TEMP%` and elevates via UAC when not already elevated so `base_dir` can be deleted cleanly.
pub fn run_uninstall(base_dir: &Path, silent: bool, dry_run: bool, elevated_flag: bool) -> i32 {
    run_uninstall_with_progress(base_dir, silent, dry_run, elevated_flag, None, None)
}

pub fn run_uninstall_with_progress(
    base_dir: &Path,
    silent: bool,
    dry_run: bool,
    elevated_flag: bool,
    progress_file: Option<&Path>,
    cleanup_temp_exe: Option<&Path>,
) -> i32 {
    if dry_run {
        safe_println!(
            "DRY_RUN uninstall base_dir={} elevated={}",
            base_dir.display(),
            is_elevated()
        );
        return 0;
    }

    if !is_elevated() && !elevated_flag {
        safe_println!("=== UnityMesh VPN: Full Uninstall ===");
        safe_println!("Запрос прав администратора (UAC) для полного удаления...");
        // Do NOT kill UnityMeshVPN.exe or delete HKCU\Run before UAC succeeds:
        // if the user cancels UAC, the running VPN client and autostart stay untouched.
        let cur_exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                safe_eprintln!("ERROR current_exe: {e}");
                return 1;
            }
        };
        let temp_dir = std::env::temp_dir();
        cleanup_stale_temp_uninstallers(&temp_dir);
        let tmp_exe = match stage_temp_uninstaller(&cur_exe, &temp_dir) {
            Ok(p) => p,
            Err(e) => {
                safe_eprintln!("ERROR staging uninstaller in TEMP: {e}");
                return 1;
            }
        };

        let mut args = vec![
            "uninstall".to_string(),
            "--elevated".to_string(),
            "--base-dir".to_string(),
            base_dir.to_string_lossy().to_string(),
            "--cleanup-temp-exe".to_string(),
            tmp_exe.to_string_lossy().to_string(),
        ];
        if silent {
            args.push("--silent".to_string());
        }
        if let Some(pf) = progress_file {
            args.push("--progress-file".to_string());
            args.push(pf.to_string_lossy().to_string());
        }

        if std::env::current_dir().is_ok_and(|cwd| is_path_inside_dir(&cwd, base_dir)) {
            let _ = std::env::set_current_dir(&temp_dir);
        }
        let rc = match run_elevated_and_wait(&tmp_exe, &args, Some(&temp_dir), true) {
            Ok(c) => c,
            Err(e) => {
                safe_eprintln!("ERROR UAC: {e}");
                let _ = fs::remove_file(&tmp_exe);
                return 1;
            }
        };
        let _ = fs::remove_file(&tmp_exe);
        return rc;
    }

    // Even when already elevated (headless `uninstall --silent`), relocate out of `base_dir`
    // before deleting so `base_dir` has zero locked handles and never needs a shell fallback.
    if is_elevated() && !elevated_flag {
        if let Ok(cur_exe) = std::env::current_exe() {
            if is_path_inside_dir(&cur_exe, base_dir) {
                let temp_dir = std::env::temp_dir();
                cleanup_stale_temp_uninstallers(&temp_dir);
                if let Ok(tmp_exe) = stage_temp_uninstaller(&cur_exe, &temp_dir) {
                    let mut cmd = Command::new(&tmp_exe);
                    cmd.args(["uninstall", "--elevated", "--base-dir"])
                        .arg(base_dir)
                        .arg("--cleanup-temp-exe")
                        .arg(&tmp_exe)
                        .current_dir(&temp_dir);
                    if silent {
                        cmd.arg("--silent");
                    }
                    if let Some(pf) = progress_file {
                        cmd.arg("--progress-file").arg(pf);
                    }
                    if std::env::current_dir().is_ok_and(|cwd| is_path_inside_dir(&cwd, base_dir)) {
                        let _ = std::env::set_current_dir(&temp_dir);
                    }
                    if let Ok(status) = cmd.status() {
                        let _ = fs::remove_file(&tmp_exe);
                        return status.code().unwrap_or(1);
                    }
                    let _ = fs::remove_file(&tmp_exe);
                }
            }
        }
    }

    if !is_elevated() {
        safe_eprintln!("ERROR: uninstall must run as Administrator.");
        return 1;
    }

    let reporter = progress_file.map(|p| ProgressFileWriter::new(p.to_path_buf()));
    let emit_step = |step: &str, st: StepState, pct: u8, msg: &str| {
        if let Some(r) = &reporter {
            r.emit_step(step, st, pct, msg);
        }
    };
    let emit_log = |step: &str, pct: u8, msg: &str, detail: &str| {
        if let Some(r) = &reporter {
            r.emit_log(step, pct, msg, detail);
        }
    };

    // 1. Stop GUI, service, legacy task, xray, sing-box
    emit_step(
        "cleanup_svc",
        StepState::Active,
        14,
        "Остановка клиента и службы UnityMeshVPN...",
    );
    let _ = stop_processes_by_name(&["unitymeshvpn.exe"]);
    if let Ok(true) = delete_service_if_exists(SERVICE_NAME) {
        let m = format!("Removed Windows Service {SERVICE_NAME}.");
        safe_println!("{m}");
        emit_log("cleanup_svc", 22, "Служба Windows удалена...", &m);
    }
    remove_legacy_scheduled_task(SERVICE_NAME);
    let _ = stop_processes_under_dir(
        base_dir,
        &["unitymeshservice.exe", "xray.exe", "sing-box.exe"],
    );

    let dl = Instant::now() + Duration::from_secs(5);
    let base_low = normalize_win_path_lower(base_dir);
    while Instant::now() < dl {
        let alive = snapshot_processes().iter().any(|p| {
            let n = p.name.to_ascii_lowercase();
            let ep = p.exe_path.to_ascii_lowercase();
            n == "unitymeshvpn.exe"
                || (ep.starts_with(&format!("{base_low}\\"))
                    && matches!(
                        n.as_str(),
                        "unitymeshservice.exe" | "xray.exe" | "sing-box.exe"
                    ))
        });
        if !alive {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    emit_step(
        "cleanup_svc",
        StepState::Done,
        28,
        "Клиент, служба и ядра остановлены",
    );

    // 2. NRPT rules & Wintun
    emit_step(
        "cleanup_net",
        StepState::Active,
        36,
        "Удаление правил DNS NRPT и сетевых маршрутов...",
    );
    let nrpt_cnt = remove_nrpt_rules_in_root(HKEY_LOCAL_MACHINE, NRPT_POLICY_SUBKEY);
    if nrpt_cnt > 0 {
        let m = format!("Removed {nrpt_cnt} {NRPT_COMMENT} NRPT rule(s).");
        safe_println!("{m}");
        emit_log("cleanup_net", 44, "Правила NRPT очищены...", &m);
    }
    emit_step(
        "cleanup_net",
        StepState::Done,
        48,
        "Сетевые правила NRPT и Wintun очищены",
    );

    // 3. Chromium & WebView2 policies, shortcuts, Spotify, Gecko, Registry
    emit_step(
        "cleanup_apps",
        StepState::Active,
        54,
        "Очистка политик браузеров, Spotify и ярлыков...",
    );
    let ch_keys: Vec<String> = CHROMIUM_POLICY_SUBKEYS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let ch_cnt = clean_chromium_policies_in_root(HKEY_LOCAL_MACHINE, &ch_keys);
    if ch_cnt > 0 {
        let m = format!("Cleaned {ch_cnt} Chromium browser policy key(s).");
        safe_println!("{m}");
        emit_log("cleanup_apps", 60, "Очищены политики Chromium...", &m);
    }
    let wv_cnt = clean_webview2_policies_in_root(HKEY_LOCAL_MACHINE, WEBVIEW2_POLICY_SUBKEY);
    if wv_cnt > 0 {
        let m = format!("Cleaned {wv_cnt} WebView2 policy value(s).");
        safe_println!("{m}");
        emit_log("cleanup_apps", 64, "Очищены политики WebView2...", &m);
    }

    // 4. Shortcuts across Desktop, OneDrive Desktop, Start Menu, TaskBar
    let desktops = collect_all_desktop_dirs();
    let mut sc_dirs = vec![
        PathBuf::from(r"C:\Users\Public\Desktop"),
        PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs"),
    ];
    sc_dirs.extend(desktops.iter().cloned());
    if let Ok(users) = fs::read_dir(r"C:\Users") {
        for ent in users.flatten() {
            let u = ent.path();
            if !ent
                .file_type()
                .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            {
                continue;
            }
            sc_dirs.push(u.join(r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs"));
            sc_dirs.push(u.join(
                r"AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar",
            ));
        }
    }
    let mut lnk_fixed = 0usize;
    for sd in &sc_dirs {
        lnk_fixed += clean_shortcuts_in_dir(sd);
    }
    if lnk_fixed > 0 {
        safe_println!("Restored/cleaned {lnk_fixed} browser/app shortcut(s).");
    }

    // 5. Spotify prefs, Gecko user.js / prefs.js, UnityMesh shortcuts, per-user updater/setup dirs
    if let Ok(users) = fs::read_dir(r"C:\Users") {
        for ent in users.flatten() {
            let u = ent.path();
            if !ent
                .file_type()
                .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            {
                continue;
            }
            let mut sp_paths = vec![u.join(r"AppData\Roaming\Spotify\prefs")];
            if let Ok(pkgs) = fs::read_dir(u.join(r"AppData\Local\Packages")) {
                for pe in pkgs.flatten() {
                    if pe
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("spotifyab.spotifymusic_")
                    {
                        sp_paths.push(pe.path().join(r"LocalState\Spotify\prefs"));
                    }
                }
            }
            for sp in sp_paths {
                if clean_spotify_prefs(&sp) {
                    safe_println!("Cleaned Spotify prefs: {}", sp.display());
                }
            }

            for g_rel in [
                r"AppData\Roaming\zen\Profiles",
                r"AppData\Roaming\Mozilla\Firefox\Profiles",
                r"AppData\Roaming\librewolf\Profiles",
                r"AppData\Roaming\Waterfox\Profiles",
                r"AppData\Roaming\Floorp\Profiles",
            ] {
                let g_root = u.join(g_rel);
                if let Ok(profs) = fs::read_dir(&g_root) {
                    for pe in profs.flatten() {
                        let p = pe.path();
                        if !p.is_dir() {
                            continue;
                        }
                        if clean_gecko_user_js(&p.join("user.js")) {
                            safe_println!("Cleaned Gecko user.js in {}", p.display());
                        }
                        if clean_gecko_prefs_js(&p.join("prefs.js")) {
                            safe_println!("Cleaned Gecko prefs.js in {}", p.display());
                        }
                    }
                }
            }

            for lnk_rel in [
                r"Desktop\UnityMesh VPN.lnk",
                r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\UnityMesh VPN.lnk",
                r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Обновить UnityMesh VPN.lnk",
                r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Удалить UnityMesh VPN.lnk",
            ] {
                let p = u.join(lnk_rel);
                if p.is_file() {
                    let _ = fs::remove_file(&p);
                }
            }
            let tb_dir = u.join(
                r"AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar",
            );
            if let Ok(ents) = fs::read_dir(&tb_dir) {
                for te in ents.flatten() {
                    let n = te.file_name().to_string_lossy().to_ascii_lowercase();
                    if n.starts_with("unitymesh vpn") && n.ends_with(".lnk") {
                        let _ = fs::remove_file(te.path());
                    }
                }
            }
            for ud_rel in [
                r"AppData\Local\UnityMeshVPN-Updater",
                r"AppData\Local\UnityMeshVPN-Setup",
            ] {
                let ud = u.join(ud_rel);
                if ud.is_dir() {
                    let _ = fs::remove_dir_all(&ud);
                }
            }
        }
    }
    for dd in &desktops {
        let p = dd.join("UnityMesh VPN.lnk");
        if p.is_file() {
            let _ = fs::remove_file(&p);
        }
    }

    // 6. Uninstall key + Run / StartupApproved across HKCU & HKEY_USERS
    let uninst_w = to_wide_nul(UNINSTALL_SUBKEY);
    let _ = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(uninst_w.as_ptr())) };
    reg_delete_value(HKEY_CURRENT_USER, RUN_SUBKEY, RUN_VALUE_NAME);
    reg_delete_value(
        HKEY_CURRENT_USER,
        STARTUP_APPROVED_RUN_SUBKEY,
        RUN_VALUE_NAME,
    );
    if let Some(hku) = reg_open(HKEY_USERS, "", false) {
        for sid in reg_enum_subkeys(hku.0) {
            if sid.starts_with("S-1-5-21-") && !sid.ends_with("_Classes") {
                reg_delete_value(HKEY_USERS, &format!(r"{sid}\{RUN_SUBKEY}"), RUN_VALUE_NAME);
                reg_delete_value(
                    HKEY_USERS,
                    &format!(r"{sid}\{STARTUP_APPROVED_RUN_SUBKEY}"),
                    RUN_VALUE_NAME,
                );
            }
        }
    }

    emit_step(
        "cleanup_apps",
        StepState::Done,
        80,
        "Политики браузеров, Spotify, ярлыки и реестр очищены",
    );

    // 7. Remove base_dir
    emit_step(
        "cleanup_files",
        StepState::Active,
        86,
        "Удаление папки установки и сброс кэша DNS...",
    );
    if base_dir.is_dir() {
        clear_readonly_tree(base_dir);
        let cur_exe_path = std::env::current_exe().unwrap_or_default();
        let running_inside_base = is_path_inside_dir(&cur_exe_path, base_dir);
        if running_inside_base {
            use std::os::windows::process::CommandExt;
            let _ = std::env::set_current_dir(std::env::temp_dir());
            let cmd = system32_exe("cmd.exe");
            let base_str = base_dir.to_string_lossy();
            if !base_str.contains(['"', '&', '|', '\r', '\n', '%', '^']) {
                let raw_cmd =
                    format!("/c \"ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{base_str}\"\"");
                let _ = Command::new(&cmd)
                    .raw_arg(&raw_cmd)
                    .current_dir(std::env::temp_dir())
                    .creation_flags(0x0800_0000)
                    .spawn();
                let m = format!(
                    "Scheduled delayed removal of install directory: {}",
                    base_dir.display()
                );
                safe_println!("{m}");
                emit_log("cleanup_files", 94, "Запланировано удаление папки...", &m);
            } else {
                safe_println!(
                    "WARNING: Could not schedule delayed removal for path with shell metacharacters: {}",
                    base_dir.display()
                );
            }
        } else {
            for _ in 0..8 {
                if fs::remove_dir_all(base_dir).is_ok() || !base_dir.exists() {
                    break;
                }
                clear_readonly_tree(base_dir);
                thread::sleep(Duration::from_millis(300));
            }
            if base_dir.exists() {
                let temp_dir = std::env::temp_dir();
                let mut seq = 0u32;
                relocate_locked_files_to_temp(base_dir, &temp_dir, &mut seq);
                let _ = fs::remove_dir_all(base_dir);
            }
            if !base_dir.exists() {
                let m = format!("Removed install directory: {}", base_dir.display());
                safe_println!("{m}");
                emit_log("cleanup_files", 95, "Папка установки полностью удалена", &m);
            } else {
                // Schedule any remaining locked files in post-order (files before parent dirs)
                schedule_delete_tree_on_reboot(base_dir);
                let m = format!(
                    "WARNING: Could not completely remove {} immediately; scheduled for reboot.",
                    base_dir.display()
                );
                safe_println!("{m}");
                emit_log(
                    "cleanup_files",
                    95,
                    "Остаточные файлы помечены на удаление",
                    &m,
                );
            }
        }
    }

    if let Some(tmp_exe) = cleanup_temp_exe {
        if tmp_exe.is_file() {
            let _ = schedule_delete_on_reboot(tmp_exe);
        }
    }
    if let Ok(cur_exe) = std::env::current_exe() {
        let name = cur_exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.starts_with("unitymeshsetup-uninstall-") && name.ends_with(".exe") {
            let _ = schedule_delete_on_reboot(&cur_exe);
        }
    }

    let _ = flush_windows_dns_cache();
    emit_step(
        "cleanup_files",
        StepState::Done,
        100,
        "UnityMesh VPN полностью удалён",
    );
    safe_println!("UnityMeshVPN completely uninstalled.");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::reg_set_sz;

    #[test]
    fn gecko_spotify_and_shortcut_cleanup_preserve_user_settings_and_cyrillic_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let space_dir = tmp.path().join("Папка с пробелами");
        fs::create_dir_all(&space_dir).unwrap();

        // 1. Gecko user.js preserves non-UnityMesh prefs and deletes empty files
        let ujs = space_dir.join("user.js");
        fs::write(
            &ujs,
            "user_pref(\"user.custom\", true);\r\n// --- UnityMeshVPN Start ---\r\nuser_pref(\"network.proxy.socks_port\", 10808);\r\n// --- UnityMeshVPN End ---\r\nuser_pref(\"after.pref\", 1);\r\n",
        )
        .unwrap();
        assert!(clean_gecko_user_js(&ujs));
        let kept = fs::read_to_string(&ujs).unwrap();
        assert!(kept.contains("user.custom"));
        assert!(kept.contains("after.pref"));
        assert!(!kept.contains("UnityMeshVPN"));

        let ujs_only = space_dir.join("user_only.js");
        fs::write(
            &ujs_only,
            "// --- UnityMeshVPN Start ---\r\nuser_pref(\"network.proxy.type\", 1);\r\n// --- UnityMeshVPN End ---\r\n",
        )
        .unwrap();
        assert!(clean_gecko_user_js(&ujs_only));
        assert!(!ujs_only.exists());

        // 2. Gecko prefs.js removes only our proxy/WebRTC/DoH lines
        let pjs = space_dir.join("prefs.js");
        fs::write(
            &pjs,
            "user_pref(\"browser.startup.page\", 3);\r\nuser_pref(\"network.proxy.socks\", \"127.0.0.1\");\r\nuser_pref(\"network.proxy.socks_port\", 10808);\r\nuser_pref(\"network.trr.mode\", 5);\r\n",
        )
        .unwrap();
        assert!(clean_gecko_prefs_js(&pjs));
        let pkept = fs::read_to_string(&pjs).unwrap();
        assert!(pkept.contains("browser.startup.page"));
        assert!(!pkept.contains("network.proxy.socks"));
        assert!(!pkept.contains("network.trr.mode"));

        // 3. Spotify prefs removes only our 10811/mode=4 lines
        let sp = space_dir.join("prefs");
        fs::write(
            &sp,
            "language=\"ru\"\r\nnetwork.proxy.addr=\"127.0.0.1:10811@socks5\"\r\nnetwork.proxy.mode=4\r\n",
        )
        .unwrap();
        assert!(clean_spotify_prefs(&sp));
        let sp_kept = fs::read_to_string(&sp).unwrap();
        assert!(sp_kept.contains("language=\"ru\""));
        assert!(!sp_kept.contains("10811"));
        assert!(!sp_kept.contains("mode=4"));

        // 4. Shortcut arg stripping & --launch-proxy restore on real COM .lnk in Cyrillic/spaces dir
        let stripped = strip_proxy_flags_from_args(
            "--profile-directory=\"Default\" --proxy-pac-url=\"http://127.0.0.1:10810/pac/10821.pac\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp --new-window",
        );
        assert_eq!(stripped, "--profile-directory=\"Default\" --new-window");

        let fake_orig = space_dir.join("MyApp.exe");
        fs::write(&fake_orig, b"MZ").unwrap();
        let lnk = space_dir.join("Тест Ярлык.lnk");
        write_shortcut(
            &lnk,
            &crate::shortcuts::ShortcutInfo {
                target_path: r"C:\Users\Public\Documents\UnityMeshVPN\UnityMeshVPN.exe".to_string(),
                arguments: format!(
                    "--launch-proxy 10825 10925 \"{}\" --flag1",
                    fake_orig.display()
                ),
                working_dir: space_dir.to_string_lossy().to_string(),
                icon_location: String::new(),
                description: "test".to_string(),
            },
        )
        .unwrap();
        let lnk2 = space_dir.join("Opera Браузер.lnk");
        write_shortcut(
            &lnk2,
            &crate::shortcuts::ShortcutInfo {
                target_path: fake_orig.to_string_lossy().to_string(),
                arguments: "--proxy-pac-url=\"http://127.0.0.1:10810/pac/10821.pac\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp --lang=ru".to_string(),
                working_dir: space_dir.to_string_lossy().to_string(),
                icon_location: String::new(),
                description: "opera".to_string(),
            },
        )
        .unwrap();
        assert_eq!(clean_shortcuts_in_dir(&space_dir), 2);
        let r1 = read_shortcut(&lnk).unwrap();
        assert_eq!(
            r1.target_path.to_ascii_lowercase(),
            fake_orig.to_string_lossy().to_ascii_lowercase()
        );
        assert_eq!(r1.arguments, "--flag1");
        let r2 = read_shortcut(&lnk2).unwrap();
        assert_eq!(r2.arguments, "--lang=ru");
    }

    #[test]
    fn hkcu_sandbox_registry_cleanup_preserves_foreign_policies() {
        let id = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let root_sub = format!(r"Software\UnityMeshSetupTest_{id}");
        let chrome_sub = format!(r"{root_sub}\Chrome");
        let foreign_sub = format!(r"{root_sub}\Foreign");
        let wv_sub = format!(r"{root_sub}\WebView2");
        let nrpt_sub = format!(r"{root_sub}\NRPT");
        let nrpt_ours = format!(r"{nrpt_sub}\{{11111111-2222-3333-4444-555555555555}}");
        let nrpt_other = format!(r"{nrpt_sub}\{{99999999-2222-3333-4444-555555555555}}");

        reg_set_sz(
            HKEY_CURRENT_USER,
            &chrome_sub,
            "ProxySettings",
            r#"{"ProxyMode":"fixed_servers","ProxyServer":"socks5://127.0.0.1:10820"}"#,
        )
        .unwrap();
        reg_set_sz(
            HKEY_CURRENT_USER,
            &chrome_sub,
            "WebRtcIPHandling",
            "disable_non_proxied_udp",
        )
        .unwrap();
        reg_set_sz(HKEY_CURRENT_USER, &chrome_sub, "DnsOverHttpsMode", "off").unwrap();
        reg_set_sz(HKEY_CURRENT_USER, &chrome_sub, "ForeignPolicy", "keep-me").unwrap();

        reg_set_sz(
            HKEY_CURRENT_USER,
            &foreign_sub,
            "ProxySettings",
            r#"{"ProxyMode":"fixed_servers","ProxyServer":"http://corp.proxy:8080"}"#,
        )
        .unwrap();

        reg_set_sz(
            HKEY_CURRENT_USER,
            &wv_sub,
            "serein.exe",
            "--proxy-server=\"http://127.0.0.1:10818\"",
        )
        .unwrap();
        reg_set_sz(HKEY_CURRENT_USER, &wv_sub, "other.exe", "--disable-gpu").unwrap();

        reg_set_sz(HKEY_CURRENT_USER, &nrpt_ours, "Comment", NRPT_COMMENT).unwrap();
        reg_set_sz(HKEY_CURRENT_USER, &nrpt_other, "Comment", "CorpVPN").unwrap();

        let cleaned_ch = clean_chromium_policies_in_root(
            HKEY_CURRENT_USER,
            &[chrome_sub.clone(), foreign_sub.clone()],
        );
        assert_eq!(cleaned_ch, 1);

        let cleaned_wv = clean_webview2_policies_in_root(HKEY_CURRENT_USER, &wv_sub);
        assert_eq!(cleaned_wv, 1);

        let cleaned_nrpt = remove_nrpt_rules_in_root(HKEY_CURRENT_USER, &nrpt_sub);
        assert_eq!(cleaned_nrpt, 1);

        // Verify foreign entries survived!
        let k_ch = reg_open(HKEY_CURRENT_USER, &chrome_sub, false).unwrap();
        assert!(reg_read_sz(k_ch.0, "ProxySettings").is_none());
        assert_eq!(
            reg_read_sz(k_ch.0, "ForeignPolicy").as_deref(),
            Some("keep-me")
        );

        let k_for = reg_open(HKEY_CURRENT_USER, &foreign_sub, false).unwrap();
        assert!(reg_read_sz(k_for.0, "ProxySettings").is_some());

        let k_wv = reg_open(HKEY_CURRENT_USER, &wv_sub, false).unwrap();
        assert!(reg_read_sz(k_wv.0, "serein.exe").is_none());
        assert_eq!(
            reg_read_sz(k_wv.0, "other.exe").as_deref(),
            Some("--disable-gpu")
        );

        assert!(reg_open(HKEY_CURRENT_USER, &nrpt_ours, false).is_none());
        assert!(reg_open(HKEY_CURRENT_USER, &nrpt_other, false).is_some());

        // Cleanup HKCU test tree
        let w = to_wide_nul(&root_sub);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
        }
    }

    #[test]
    fn self_delete_path_containment_and_temp_staging() {
        let base = Path::new(r"C:\Users\Public\Documents\UnityMeshVPN");
        assert!(is_path_inside_dir(
            Path::new(r"C:\Users\Public\Documents\UnityMeshVPN\UnityMeshSetup.exe"),
            base
        ));
        assert!(is_path_inside_dir(
            Path::new(r"\\?\c:\users\public\documents\unitymeshvpn\UnityMeshSetup.exe"),
            base
        ));
        // Sibling directory sharing a prefix MUST NOT match!
        assert!(!is_path_inside_dir(
            Path::new(r"C:\Users\Public\Documents\UnityMeshVPN2\UnityMeshSetup.exe"),
            base
        ));

        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("Папка (Тест) с пробелами");
        let dst_temp = tmp.path().join("temp_stage");
        fs::create_dir_all(&src_dir).unwrap();
        let fake_exe = src_dir.join("UnityMeshSetup.exe");
        fs::write(&fake_exe, b"MZ_FAKE_SETUP_BINARY").unwrap();

        assert!(is_path_inside_dir(&fake_exe, &src_dir));
        let staged = stage_temp_uninstaller(&fake_exe, &dst_temp).unwrap();
        assert!(staged.is_file());
        assert!(is_path_inside_dir(&staged, &dst_temp));
        assert!(!is_path_inside_dir(&staged, &src_dir));
        assert_eq!(fs::read(&staged).unwrap(), b"MZ_FAKE_SETUP_BINARY");
    }

    #[test]
    #[allow(clippy::permissions_set_readonly_false)]
    fn recursive_cleanup_skips_directory_junctions() {
        let tmp = tempfile::tempdir().unwrap();
        let target_dir = tmp.path().join("outside_target");
        let scan_dir = tmp.path().join("scan_root");
        fs::create_dir_all(&target_dir).unwrap();
        fs::create_dir_all(&scan_dir).unwrap();

        let outside_file = target_dir.join("keep_readonly.txt");
        fs::write(&outside_file, b"keep").unwrap();
        let mut perms = fs::metadata(&outside_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&outside_file, perms).unwrap();

        let junction = scan_dir.join("junc");
        let mk = Command::new(system32_exe("cmd.exe"))
            .args([
                "/c",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &target_dir.to_string_lossy(),
            ])
            .output()
            .expect("run mklink /J");
        assert!(
            mk.status.success(),
            "mklink /J failed: {}",
            String::from_utf8_lossy(&mk.stderr)
        );

        // Must NOT traverse into the junction and clear readonly on outside_file
        clear_readonly_tree(&scan_dir);
        assert!(
            fs::metadata(&outside_file)
                .unwrap()
                .permissions()
                .readonly(),
            "clear_readonly_tree must NOT follow directory junctions"
        );
        assert_eq!(clean_shortcuts_in_dir(&scan_dir), 0);

        // Remove junction link safely before dropping tempdir
        let _ = fs::remove_dir(&junction);
        let mut p = fs::metadata(&outside_file).unwrap().permissions();
        p.set_readonly(false);
        let _ = fs::set_permissions(&outside_file, p);
    }
}
