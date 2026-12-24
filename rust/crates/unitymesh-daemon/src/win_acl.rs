use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use unitymesh_core::atomic_io::write_file_atomic_utf8;
use unitymesh_core::error::CoreError;
use uuid::Uuid;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{LocalFree, BOOL, ERROR_SUCCESS, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR,
};

/// Admin-only file ACL: SYSTEM (F) + Builtin Administrators (F), inheritance disabled.
const SDDL_ADMIN_ONLY_FILE: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)";
/// Admin-only directory ACL with OI/CI inheritance: SYSTEM (F) + Builtin Administrators (F).
const SDDL_ADMIN_ONLY_DIR: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// `auth.token` ACL: SYSTEM (F) + Builtin Administrators (F) + Builtin Users (R).
const SDDL_AUTH_TOKEN_FILE: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)";

struct SecurityDescriptorGuard(PSECURITY_DESCRIPTOR);

impl Drop for SecurityDescriptorGuard {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            // SAFETY: Allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe {
                let _ = LocalFree(HLOCAL(self.0 .0));
            }
        }
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn apply_sddl_to_path(path: &Path, sddl: &str) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let sddl_w = to_wide_nul(sddl);
    let mut path_w: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Valid NUL-terminated UTF-16 string pointer and output pointer.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| format!("ConvertStringSecurityDescriptorToSecurityDescriptorW: {e}"))?;
    }
    let _guard = SecurityDescriptorGuard(sd);

    let mut dacl_present = BOOL(0);
    let mut dacl_defaulted = BOOL(0);
    let mut p_dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: `sd` is valid and kept alive by `_guard`.
    unsafe {
        GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut p_dacl, &mut dacl_defaulted)
            .map_err(|e| format!("GetSecurityDescriptorDacl: {e}"))?;
    }
    if dacl_present.0 == 0 || p_dacl.is_null() {
        return Err("SDDL produced no DACL".to_string());
    }

    // SAFETY: `path_w` is mutable NUL-terminated UTF-16 buffer, `p_dacl` is valid while `_guard` lives.
    let rc = unsafe {
        SetNamedSecurityInfoW(
            PWSTR(path_w.as_mut_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(p_dacl),
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!("SetNamedSecurityInfoW failed: code={}", rc.0));
    }
    Ok(())
}

pub fn set_admin_only_file_acl(path: &Path, no_os_hooks: bool) {
    if no_os_hooks {
        return;
    }
    let _ = apply_sddl_to_path(path, SDDL_ADMIN_ONLY_FILE);
}

pub fn set_auth_token_acl(path: &Path, no_os_hooks: bool) {
    if no_os_hooks {
        return;
    }
    let _ = apply_sddl_to_path(path, SDDL_AUTH_TOKEN_FILE);
}

pub fn ensure_admin_only_probe_dir(
    probe_dir: &Path,
    fallback_dir: &Path,
    no_os_hooks: bool,
) -> PathBuf {
    if fs::create_dir_all(probe_dir).is_ok() {
        if !no_os_hooks {
            let _ = apply_sddl_to_path(probe_dir, SDDL_ADMIN_ONLY_DIR);
        }
        return probe_dir.to_path_buf();
    }
    let _ = fs::create_dir_all(fallback_dir);
    fallback_dir.to_path_buf()
}

fn write_bytes_with_pre_acl(
    path: &Path,
    bytes: &[u8],
    admin_only_acl: bool,
    no_os_hooks: bool,
) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    // Create empty file first and apply Admin-only ACL BEFORE writing sensitive bytes
    // so there is zero TOCTOU window where Builtin Users can read inherited secrets.
    let mut f = File::create(path)?;
    if admin_only_acl && !no_os_hooks {
        set_admin_only_file_acl(path, false);
    }
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

/// Writes an ephemeral sensitive file (e.g. probe config) applying Admin-only ACL before content.
pub fn write_admin_only_file(
    path: &Path,
    bytes: &[u8],
    no_os_hooks: bool,
) -> Result<(), CoreError> {
    write_bytes_with_pre_acl(path, bytes, true, no_os_hooks)
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn rename_replace_resilient(from: &Path, to: &Path) -> Result<(), CoreError> {
    let delays_ms = [5u64, 10, 20, 30, 40];
    let mut last_err = None;
    for attempt in 0..=delays_ms.len() {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e)
                if (e.kind() == ErrorKind::PermissionDenied
                    || matches!(e.raw_os_error(), Some(5 | 32 | 33)))
                    && attempt < delays_ms.len() =>
            {
                if let Ok(meta) = fs::metadata(to) {
                    let mut perms = meta.permissions();
                    if perms.readonly() {
                        #[allow(clippy::permissions_set_readonly_false)]
                        perms.set_readonly(false);
                        let _ = fs::set_permissions(to, perms);
                    }
                }
                last_err = Some(e);
                thread::sleep(Duration::from_millis(delays_ms[attempt]));
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(last_err
        .unwrap_or_else(|| std::io::Error::from(ErrorKind::PermissionDenied))
        .into())
}

struct TempGuard(Option<PathBuf>);
impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn write_file_atomic_with_acl(
    path: &Path,
    content: &str,
    keep_backup: bool,
    admin_only_acl: bool,
    no_os_hooks: bool,
) -> Result<(), CoreError> {
    if !admin_only_acl || no_os_hooks {
        return write_file_atomic_utf8(path, content, keep_backup);
    }
    if path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty() {
        return Err(CoreError::InvalidPath(
            "write_file_atomic_with_acl: target_path is empty".to_string(),
        ));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let tmp_path = append_suffix(
        path,
        &format!(".tmp.{}", &Uuid::new_v4().simple().to_string()[..8]),
    );
    let mut tmp_guard = TempGuard(Some(tmp_path.clone()));
    write_bytes_with_pre_acl(&tmp_path, content.as_bytes(), true, false)?;

    if keep_backup {
        match fs::read(path) {
            Ok(old_bytes) => {
                let bak_path = append_suffix(path, ".bak");
                let bak_tmp = append_suffix(
                    path,
                    &format!(".bak.tmp.{}", &Uuid::new_v4().simple().to_string()[..8]),
                );
                let mut bak_guard = TempGuard(Some(bak_tmp.clone()));
                write_bytes_with_pre_acl(&bak_tmp, &old_bytes, true, false)?;
                rename_replace_resilient(&bak_tmp, &bak_path)?;
                bak_guard.0 = None;
                set_admin_only_file_acl(&bak_path, false);
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }

    rename_replace_resilient(&tmp_path, path)?;
    tmp_guard.0 = None;
    set_admin_only_file_acl(path, false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn windows_parses_all_sddl_descriptors_into_valid_dacls() {
        for sddl in [
            SDDL_ADMIN_ONLY_FILE,
            SDDL_ADMIN_ONLY_DIR,
            SDDL_AUTH_TOKEN_FILE,
        ] {
            let sddl_w = to_wide_nul(sddl);
            let mut sd = PSECURITY_DESCRIPTOR::default();
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    PCWSTR(sddl_w.as_ptr()),
                    SDDL_REVISION_1,
                    &mut sd,
                    None,
                )
                .unwrap_or_else(|e| panic!("SDDL parse failed for {sddl}: {e}"));
            }
            let _guard = SecurityDescriptorGuard(sd);
            let mut present = BOOL(0);
            let mut defaulted = BOOL(0);
            let mut dacl: *mut ACL = std::ptr::null_mut();
            unsafe {
                GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted).unwrap();
            }
            assert_ne!(present.0, 0, "DACL missing for {sddl}");
            assert!(!dacl.is_null(), "DACL pointer null for {sddl}");
        }
    }

    #[test]
    fn write_file_atomic_with_acl_preserves_backup_and_leaves_no_tmp() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("subscriptions.json");
        write_file_atomic_with_acl(&target, r#"{"v":1}"#, true, true, true).unwrap();
        write_file_atomic_with_acl(&target, r#"{"v":2}"#, true, true, true).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), r#"{"v":2}"#);
        let bak = append_suffix(&target, ".bak");
        assert_eq!(fs::read_to_string(&bak).unwrap(), r#"{"v":1}"#);
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
    }
}
