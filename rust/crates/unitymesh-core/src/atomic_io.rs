use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use uuid::Uuid;

use crate::error::CoreError;
use crate::models::{DaemonState, SubscriptionsFile};

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

fn write_and_sync(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn is_transient_win_lock(err: &std::io::Error) -> bool {
    err.kind() == ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

fn clear_readonly_if_present(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

fn read_bytes_resilient(path: &Path) -> Result<Vec<u8>, std::io::Error> {
    let delays_ms = [5u64, 10, 20, 30, 40];
    let mut last_err = None;
    for attempt in 0..=delays_ms.len() {
        match fs::read(path) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if is_transient_win_lock(&e) && attempt < delays_ms.len() => {
                last_err = Some(e);
                thread::sleep(Duration::from_millis(delays_ms[attempt]));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::from(ErrorKind::PermissionDenied)))
}

fn rename_replace_resilient(from: &Path, to: &Path) -> Result<(), CoreError> {
    let delays_ms = [5u64, 10, 20, 30, 40];
    let mut last_err = None;
    for attempt in 0..=delays_ms.len() {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if is_transient_win_lock(&e) && attempt < delays_ms.len() => {
                clear_readonly_if_present(to);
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

fn is_backup_worthy(target_path: &Path, old_bytes: &[u8]) -> bool {
    if old_bytes.is_empty() {
        return false;
    }
    let Ok(text) = std::str::from_utf8(old_bytes) else {
        return false;
    };
    let trimmed = text.trim_matches(|c| c == '\u{FEFF}' || c == '\0');
    if trimmed.trim().is_empty() {
        return false;
    }
    let is_json = target_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    !is_json || serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
}

pub fn write_file_atomic_utf8(
    target_path: &Path,
    content: &str,
    keep_backup: bool,
) -> Result<(), CoreError> {
    if target_path.as_os_str().is_empty() || target_path.to_string_lossy().trim().is_empty() {
        return Err(CoreError::InvalidPath(
            "write_file_atomic_utf8: target_path is empty".to_string(),
        ));
    }

    if let Some(parent) = target_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let suffix = format!(".tmp.{}", &Uuid::new_v4().simple().to_string()[..8]);
    let tmp_path = append_suffix(target_path, &suffix);
    let mut tmp_guard = TempFileGuard::new(tmp_path.clone());

    write_and_sync(&tmp_path, content.as_bytes())?;

    if keep_backup {
        match read_bytes_resilient(target_path) {
            Ok(old_bytes) => {
                if is_backup_worthy(target_path, &old_bytes) {
                    let bak_path = append_suffix(target_path, ".bak");
                    let bak_tmp = append_suffix(
                        target_path,
                        &format!(".bak.tmp.{}", &Uuid::new_v4().simple().to_string()[..8]),
                    );
                    let mut bak_guard = TempFileGuard::new(bak_tmp.clone());
                    write_and_sync(&bak_tmp, &old_bytes)?;
                    rename_replace_resilient(&bak_tmp, &bak_path)?;
                    bak_guard.disarm();
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }

    rename_replace_resilient(&tmp_path, target_path)?;
    tmp_guard.disarm();
    Ok(())
}

fn is_blank_path(path: &Path) -> bool {
    path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty()
}

fn read_string_resilient(path: &Path) -> Result<String, std::io::Error> {
    let bytes = read_bytes_resilient(path)?;
    String::from_utf8(bytes).map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))
}

/// Reads `primary_path`, falling back to `<primary_path>.bak` if missing, empty, or invalid JSON.
/// Returns `Some((text, recovered_from_backup))` so callers can log backup recoveries explicitly.
pub fn read_text_with_backup_status(
    primary_path: &Path,
    validate_json: bool,
) -> Option<(String, bool)> {
    if is_blank_path(primary_path) {
        return None;
    }
    let bak_path = append_suffix(primary_path, ".bak");
    for (idx, cand) in [primary_path, bak_path.as_path()].into_iter().enumerate() {
        let Ok(raw) = read_string_resilient(cand) else {
            continue;
        };
        let trimmed = raw.trim_matches(|c| c == '\u{FEFF}' || c == '\0');
        if trimmed.trim().is_empty() {
            continue;
        }
        if validate_json && serde_json::from_str::<serde_json::Value>(trimmed).is_err() {
            continue;
        }
        return Some((trimmed.to_string(), idx == 1));
    }
    None
}

pub fn read_text_with_backup_fallback(primary_path: &Path, validate_json: bool) -> Option<String> {
    read_text_with_backup_status(primary_path, validate_json).map(|(text, _)| text)
}

pub fn save_state_file(path: &Path, state: &DaemonState) -> Result<(), CoreError> {
    let json = serde_json::to_string(state)?;
    write_file_atomic_utf8(path, &json, true)
}

fn read_json_with_backup_status<T: serde::de::DeserializeOwned>(
    primary_path: &Path,
) -> Option<(T, bool)> {
    if is_blank_path(primary_path) {
        return None;
    }
    let bak_path = append_suffix(primary_path, ".bak");
    for (idx, cand) in [primary_path, bak_path.as_path()].into_iter().enumerate() {
        let Ok(raw) = read_string_resilient(cand) else {
            continue;
        };
        let trimmed = raw.trim_matches(|c| c == '\u{FEFF}' || c == '\0');
        if trimmed.trim().is_empty() {
            continue;
        }
        if let Ok(parsed) = serde_json::from_str::<T>(trimmed) {
            return Some((parsed, idx == 1));
        }
    }
    None
}

pub fn load_state_file_with_status(path: &Path) -> Option<(DaemonState, bool)> {
    read_json_with_backup_status(path)
}

pub fn load_state_file(path: &Path) -> Option<DaemonState> {
    load_state_file_with_status(path).map(|(st, _)| st)
}

pub fn save_subscriptions_file(path: &Path, subs: &SubscriptionsFile) -> Result<(), CoreError> {
    let json = serde_json::to_string(subs)?;
    write_file_atomic_utf8(path, &json, true)
}

pub fn load_subscriptions_file_with_status(path: &Path) -> Option<(SubscriptionsFile, bool)> {
    read_json_with_backup_status(path)
}

pub fn load_subscriptions_file(path: &Path) -> Option<SubscriptionsFile> {
    load_subscriptions_file_with_status(path).map(|(subs, _)| subs)
}
