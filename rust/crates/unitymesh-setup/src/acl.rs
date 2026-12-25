use std::fs;
use std::path::Path;

use unitymesh_core::atomic_io::write_file_atomic_utf8;
use unitymesh_core::client_helpers::sha256_file;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, BOOL, ERROR_SUCCESS, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, ACL, DACL_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::DeleteFileW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Base folder: SYSTEM(OI)(CI)(F), Administrators(OI)(CI)(F), Builtin Users(OI)(CI)(RX).
pub const SDDL_BASE_DIR: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)";
/// Sensitive config files: SYSTEM(F), Administrators(F), inheritance disabled.
pub const SDDL_ADMIN_ONLY_FILE: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)";
/// Sensitive probe directory: SYSTEM(OI)(CI)(F), Administrators(OI)(CI)(F).
pub const SDDL_ADMIN_ONLY_DIR: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// Token / config-shas: SYSTEM(F), Administrators(F), Builtin Users(R).
pub const SDDL_USERS_READ_FILE: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)";
/// User-writable UI/updater files: SYSTEM(F), Administrators(F), Builtin Users(Modify 0x1301bf).
pub const SDDL_USERS_MODIFY_FILE: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x1301bf;;;BU)";

struct SdGuard(PSECURITY_DESCRIPTOR);

impl Drop for SdGuard {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            // SAFETY: Allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe {
                let _ = LocalFree(HLOCAL(self.0 .0));
            }
        }
    }
}

pub fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Returns the SDDL SID string (e.g. `S-1-5-21-...`) of the current process user token.
pub fn current_user_sid_string() -> Result<String, String> {
    let mut tok = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) }
        .map_err(|e| format!("OpenProcessToken: {e}"))?;
    struct TokGuard(HANDLE);
    impl Drop for TokGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0 .0.is_null() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }
    let _guard = TokGuard(tok);

    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(tok, TokenUser, None, 0, &mut needed) };
    if needed == 0 || needed > 4096 {
        return Err(format!("GetTokenInformation(TokenUser) size={needed}"));
    }
    let mut buf = vec![0u8; needed as usize];
    unsafe {
        GetTokenInformation(
            tok,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            needed,
            &mut needed,
        )
    }
    .map_err(|e| format!("GetTokenInformation(TokenUser): {e}"))?;

    let tu = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut sid_pwstr = PWSTR::null();
    unsafe { ConvertSidToStringSidW(tu.User.Sid, &mut sid_pwstr) }
        .map_err(|e| format!("ConvertSidToStringSidW: {e}"))?;
    struct LocalPwstrGuard(PWSTR);
    impl Drop for LocalPwstrGuard {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                unsafe {
                    let _ = LocalFree(HLOCAL(self.0 .0 as *mut core::ffi::c_void));
                }
            }
        }
    }
    let _sid_guard = LocalPwstrGuard(sid_pwstr);
    let sid = unsafe { sid_pwstr.to_string() }.map_err(|e| format!("SID utf16 decode: {e}"))?;
    if !sid.starts_with("S-1-") {
        return Err(format!("Unexpected SID string: {sid}"));
    }
    Ok(sid)
}

/// Builds an SDDL for a cross-UAC `%TEMP%` progress file granting SYSTEM(F),
/// Administrators(F), and explicit Read/Modify/Delete (`0x1301bf`) to the current user SID.
pub fn build_cross_uac_progress_sddl() -> Result<String, String> {
    let sid = current_user_sid_string()?;
    Ok(format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x1301bf;;;{sid})"))
}

/// Validates an SDDL string parses cleanly via Win32 Security API.
pub fn validate_sddl(sddl: &str) -> Result<(), String> {
    let w = to_wide_nul(sddl);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Valid NUL-terminated UTF-16 string and output pointer.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(w.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| format!("Invalid SDDL '{sddl}': {e}"))?;
    }
    let _guard = SdGuard(sd);
    let mut present = BOOL(0);
    let mut defaulted = BOOL(0);
    let mut dacl: *mut ACL = std::ptr::null_mut();
    unsafe {
        GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted)
            .map_err(|e| format!("GetSecurityDescriptorDacl: {e}"))?;
    }
    if present.0 == 0 || dacl.is_null() {
        return Err(format!("SDDL '{sddl}' yielded empty DACL"));
    }
    Ok(())
}

pub fn apply_sddl(path: &Path, sddl: &str) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let sddl_w = to_wide_nul(sddl);
    let mut path_w = to_wide_nul(&path.to_string_lossy());
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| format!("ConvertStringSecurityDescriptorToSecurityDescriptorW: {e}"))?;
    }
    let _guard = SdGuard(sd);
    let mut present = BOOL(0);
    let mut defaulted = BOOL(0);
    let mut dacl: *mut ACL = std::ptr::null_mut();
    unsafe {
        GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted)
            .map_err(|e| format!("GetSecurityDescriptorDacl: {e}"))?;
    }
    if present.0 == 0 || dacl.is_null() {
        return Err("SDDL has no DACL".to_string());
    }
    let rc = unsafe {
        SetNamedSecurityInfoW(
            PWSTR(path_w.as_mut_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl),
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!(
            "SetNamedSecurityInfoW({}) failed: code={}",
            path.display(),
            rc.0
        ));
    }
    Ok(())
}

/// Removes NTFS Mark-of-the-Web (`:Zone.Identifier` alternate data stream), matching `Unblock-File`.
pub fn unblock_file(path: &Path) {
    let ads = format!("{}:Zone.Identifier", path.display());
    let w = to_wide_nul(&ads);
    // SAFETY: Valid NUL-terminated path; benign if stream doesn't exist.
    unsafe {
        let _ = DeleteFileW(PCWSTR(w.as_ptr()));
    }
}

pub fn unblock_tree(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() {
            unblock_tree(&p);
        } else if p.is_file() {
            unblock_file(&p);
        }
    }
}

/// Generates a 32-byte cryptographic hex `auth.token` if missing or empty, preserving existing token.
pub fn ensure_auth_token(token_path: &Path) -> Result<(String, bool), String> {
    if let Ok(raw) = fs::read_to_string(token_path) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok((trimmed.to_string(), false));
        }
    }
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("getrandom failed: {e}"))?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        hex.push_str(&format!("{b:02x}"));
    }
    write_file_atomic_utf8(token_path, &hex, false)
        .map_err(|e| format!("write auth.token failed: {e}"))?;
    Ok((hex, true))
}

/// Writes `config-shas.json` with SHA-256 hashes for admin-only payload configs so non-admin updater can diff.
pub fn write_config_shas(base_dir: &Path) -> Result<(), String> {
    let mut map = serde_json::Map::new();
    for rel in ["xray-direct.json", "sing-box.json"] {
        let p = base_dir.join(rel);
        if let Ok(sha) = sha256_file(&p) {
            if !sha.is_empty() {
                map.insert(rel.to_string(), serde_json::Value::String(sha));
            }
        }
    }
    let json = serde_json::to_string(&serde_json::Value::Object(map))
        .map_err(|e| format!("serialize config-shas: {e}"))?;
    write_file_atomic_utf8(&base_dir.join("config-shas.json"), &json, false)
        .map_err(|e| format!("write config-shas.json: {e}"))?;
    Ok(())
}

pub(crate) const ADMIN_ONLY_FILES: &[&str] = &[
    "xray-direct.json",
    "xray.runtime.json",
    "xray.rules.json",
    "sing-box.json",
    "sing-box.runtime.json",
    "subscriptions.json",
    "subscriptions.json.bak",
    "hy2-relay.json",
];

/// Applies the full hardened ACL policy to an installation directory (matches `install-admin.ps1`).
pub fn harden_install_acls(base_dir: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut try_apply = |p: &Path, sddl: &str| {
        if p.exists() {
            if let Err(e) = apply_sddl(p, sddl) {
                warnings.push(e);
            }
        }
    };

    try_apply(base_dir, SDDL_BASE_DIR);
    for sub in ["bin", "logs"] {
        try_apply(&base_dir.join(sub), SDDL_BASE_DIR);
    }

    for stale in [
        "xray.json",
        "xray-ai.runtime.json",
        r"logs\xray-ai.log",
        r"logs\xray-ai.err.log",
        "run-vpn.ps1",
        "install-admin.ps1",
        "uninstall-admin.ps1",
        "update-from-github.ps1",
        "install-admin.cmd",
        "Uninstall-UnityMeshVPN.cmd",
    ] {
        let sp = base_dir.join(stale);
        if sp.is_file() {
            let _ = fs::remove_file(&sp);
        }
    }
    let old_lib = base_dir.join("lib");
    if old_lib.is_dir() {
        let _ = fs::remove_dir_all(&old_lib);
    }
    let old_src = base_dir.join("src");
    if old_src.is_dir() {
        let _ = fs::remove_dir_all(&old_src);
    }

    for sec in ADMIN_ONLY_FILES {
        try_apply(&base_dir.join(sec), SDDL_ADMIN_ONLY_FILE);
    }
    try_apply(&base_dir.join("probe"), SDDL_ADMIN_ONLY_DIR);

    for ro in ["auth.token", "config-shas.json", "UnityMeshService.exe"] {
        try_apply(&base_dir.join(ro), SDDL_USERS_READ_FILE);
    }

    // Pre-create ui-settings.json so standard Users can modify it under SDDL_USERS_MODIFY_FILE
    // even when base_dir itself restricts new file creation to SYSTEM/Administrators.
    let ui_cfg = base_dir.join("ui-settings.json");
    if !ui_cfg.exists() {
        let _ = write_file_atomic_utf8(
            &ui_cfg,
            "{\r\n  \"minimize_to_tray\": true,\r\n  \"hotkey_enabled\": true\r\n}\r\n",
            false,
        );
    }

    for rw in [
        "state.json",
        "ui-settings.json",
        "UnityMeshVPN.exe",
        "UnityMeshSetup.exe",
        "version.txt",
        "app.ico",
    ] {
        try_apply(&base_dir.join(rw), SDDL_USERS_MODIFY_FILE);
    }

    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sddl_strings_parse_via_win32() {
        for sddl in [
            SDDL_BASE_DIR,
            SDDL_ADMIN_ONLY_FILE,
            SDDL_ADMIN_ONLY_DIR,
            SDDL_USERS_READ_FILE,
            SDDL_USERS_MODIFY_FILE,
        ] {
            validate_sddl(sddl).expect("SDDL should be valid");
        }
        let sid = current_user_sid_string().expect("resolve current user SID");
        assert!(sid.starts_with("S-1-"), "unexpected SID: {sid}");
        let cross_uac = build_cross_uac_progress_sddl().expect("build cross-UAC SDDL");
        assert!(cross_uac.contains(&sid));
        validate_sddl(&cross_uac).expect("cross-UAC SDDL must parse cleanly via Win32");
    }

    #[test]
    fn auth_token_generation_and_preservation() {
        let tmp = tempfile::tempdir().unwrap();
        let tp = tmp.path().join("auth.token");
        let (tok1, created1) = ensure_auth_token(&tp).unwrap();
        assert!(created1);
        assert_eq!(tok1.len(), 64);
        assert!(tok1.bytes().all(|b| b.is_ascii_hexdigit()));

        let (tok2, created2) = ensure_auth_token(&tp).unwrap();
        assert!(!created2);
        assert_eq!(tok1, tok2);
    }

    #[test]
    fn admin_only_acl_list_covers_subscriptions_backup() {
        assert!(
            ADMIN_ONLY_FILES.contains(&"subscriptions.json.bak"),
            "ADMIN_ONLY_FILES must protect subscriptions.json.bak"
        );
    }
}
