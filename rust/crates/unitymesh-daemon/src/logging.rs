use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Local;

const DAEMON_LOG_MAX_BYTES: u64 = 1_048_576;
const SERVICE_LOG_MAX_BYTES: u64 = 524_288;
const ROTATE_TAIL_LINES: usize = 1500;

struct LoggerInner {
    path: PathBuf,
    max_bytes: u64,
    write_count: u64,
    secret_token: String,
}

#[derive(Clone)]
pub struct DaemonLogger {
    inner: Arc<Mutex<LoggerInner>>,
}

impl DaemonLogger {
    pub fn new(path: PathBuf, secret_token: String) -> Self {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        rotate_log_file(&path, DAEMON_LOG_MAX_BYTES, true);
        let _ = fs::write(&path, b"");
        Self {
            inner: Arc::new(Mutex::new(LoggerInner {
                path,
                max_bytes: DAEMON_LOG_MAX_BYTES,
                write_count: 0,
                secret_token,
            })),
        }
    }

    pub fn update_secret_token(&self, token: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.secret_token = token.trim().to_string();
        }
    }

    pub fn log(&self, msg: &str) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let sanitized = redact_secrets(msg, &guard.secret_token);
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
        let line = format!("[{ts}] {sanitized}\r\n");
        if let Some(parent) = guard.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&guard.path)
        {
            let _ = f.write_all(line.as_bytes());
        }
        guard.write_count = guard.write_count.wrapping_add(1);
        if guard.write_count % 500 == 0 {
            rotate_log_file(&guard.path, guard.max_bytes, false);
        }
    }

    pub fn rotate_now(&self) {
        if let Ok(guard) = self.inner.lock() {
            rotate_log_file(&guard.path, guard.max_bytes, false);
        }
    }
}

/// Redacts the daemon auth token and any inline `X-UnityMesh-Token` header values
/// so credentials can never leak into `daemon.log` or `service.log`.
pub fn redact_secrets(msg: &str, token: &str) -> String {
    let mut out = if !token.is_empty() && msg.contains(token) {
        msg.replace(token, "[REDACTED]")
    } else {
        msg.to_string()
    };

    // Case-insensitive scrub for ALL `x-unitymesh-token: <value>` fragments.
    let mut search_from = 0usize;
    while search_from < out.len() {
        let lower = out[search_from..].to_ascii_lowercase();
        let Some(rel_idx) = lower.find("x-unitymesh-token") else {
            break;
        };
        let idx = search_from + rel_idx;
        let rest = &out[idx..];
        let Some(colon) = rest.find(':') else {
            search_from = idx + "x-unitymesh-token".len();
            continue;
        };
        let after_colon_idx = idx + colon + 1;
        let after_colon = &out[after_colon_idx..];
        let trimmed_ws = after_colon.trim_start();
        let ws_len = after_colon.len() - trimmed_ws.len();
        let val_start = after_colon_idx + ws_len;
        let val_len = trimmed_ws
            .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '"' | '\'' | '}'))
            .unwrap_or(trimmed_ws.len());
        let val_end = val_start + val_len;
        out.replace_range(val_start..val_end, "[REDACTED]");
        search_from = val_start + "[REDACTED]".len();
    }

    out
}

pub fn rotate_log_file(path: &Path, max_bytes: u64, force_rotate: bool) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    let len = meta.len();
    if len == 0 || (!force_rotate && len <= max_bytes) {
        return;
    }
    let mut prev_os = path.as_os_str().to_os_string();
    prev_os.push(".prev");
    let prev = PathBuf::from(prev_os);

    if len > max_bytes {
        if let Ok(raw) = fs::read_to_string(path) {
            let lines: Vec<&str> = raw.lines().collect();
            let start = lines.len().saturating_sub(ROTATE_TAIL_LINES);
            let mut tail = lines[start..].join("\r\n");
            if !tail.is_empty() {
                tail.push_str("\r\n");
            }
            let _ = fs::write(&prev, tail.as_bytes());
        }
        let _ = fs::write(path, b"");
    } else {
        let _ = fs::remove_file(&prev);
        let _ = fs::rename(path, &prev);
    }
}

pub fn write_service_log(path: &Path, msg: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_log_file(path, SERVICE_LOG_MAX_BYTES, false);
    let sanitized = redact_secrets(msg, "");
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
    let line = format!("[{ts}] {sanitized}\r\n");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_auth_token_and_header_value() {
        let tok = "deadbeef0123456789abcdef";
        let s = format!(
            "auth failed for {tok} header X-UnityMesh-Token: othersecret123 retry x-unitymesh-token: secondsecret456 done"
        );
        let clean = redact_secrets(&s, tok);
        assert!(!clean.contains(tok));
        assert!(!clean.contains("othersecret123"));
        assert!(!clean.contains("secondsecret456"));
        assert_eq!(clean.matches("[REDACTED]").count(), 3);
    }
}
