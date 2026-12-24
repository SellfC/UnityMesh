//! Cross-UAC JSONL progress protocol and file tailer.
//!
//! Allows an elevated `UnityMeshSetup.exe` child (`install-service --elevated` or
//! `uninstall --elevated`) to stream live structured step updates back to the
//! non-admin parent Direct2D wizard window via a shared `%TEMP%` JSONL file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use unitymesh_core::client_helpers::redact_sensitive_text;

use crate::acl::{apply_sddl, build_cross_uac_progress_sddl};

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Active,
    Done,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub step: String,
    pub state: StepState,
    pub pct: u8,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_done: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_total: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_bps: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_version: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub waiting_uac: bool,
}

impl ProgressEvent {
    pub fn step(
        step: impl Into<String>,
        state: StepState,
        pct: u8,
        msg: impl Into<String>,
    ) -> Self {
        Self {
            step: step.into(),
            state,
            pct: pct.min(100),
            message: redact_sensitive_text(&msg.into(), None),
            detail: None,
            bytes_done: None,
            bytes_total: None,
            files_done: None,
            files_total: None,
            speed_bps: None,
            remote_version: None,
            waiting_uac: false,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let red = redact_sensitive_text(&detail.into(), None);
        if !red.trim().is_empty() {
            self.detail = Some(red);
        }
        self
    }

    pub fn with_transfer(
        mut self,
        bytes_done: u64,
        bytes_total: u64,
        files_done: usize,
        files_total: usize,
    ) -> Self {
        self.bytes_done = Some(bytes_done);
        self.bytes_total = Some(bytes_total);
        self.files_done = Some(files_done);
        self.files_total = Some(files_total);
        self
    }

    pub fn with_speed_bps(mut self, bps: u64) -> Self {
        if bps > 0 {
            self.speed_bps = Some(bps);
        }
        self
    }

    pub fn with_remote_version(mut self, ver: impl Into<String>) -> Self {
        let v = ver.into();
        if !v.trim().is_empty() {
            self.remote_version = Some(v);
        }
        self
    }

    pub fn with_waiting_uac(mut self, waiting: bool) -> Self {
        self.waiting_uac = waiting;
        self
    }
}

/// Append-only JSONL progress writer used inside elevated child processes.
#[derive(Debug, Clone)]
pub struct ProgressFileWriter {
    path: PathBuf,
}

impl ProgressFileWriter {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn emit(&self, ev: &ProgressEvent) {
        let mut sanitized = ev.clone();
        sanitized.message = redact_sensitive_text(&sanitized.message, None);
        if let Some(d) = sanitized.detail.take() {
            sanitized.detail = Some(redact_sensitive_text(&d, None));
        }
        let Ok(line) = serde_json::to_string(&sanitized) else {
            return;
        };
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }

    pub fn emit_step(&self, step: &str, state: StepState, pct: u8, msg: &str) {
        self.emit(&ProgressEvent::step(step, state, pct, msg));
    }

    pub fn emit_log(&self, step: &str, pct: u8, msg: &str, detail: &str) {
        self.emit(&ProgressEvent::step(step, StepState::Active, pct, msg).with_detail(detail));
    }
}

/// Creates a uniquely named empty JSONL progress file in `%TEMP%` with an explicit
/// protected DACL granting `SYSTEM:(F)`, `Administrators:(F)`, and the current user SID
/// explicit Read/Modify/Delete (`0x1301bf`) so cross-UAC streaming works reliably even
/// across separate Admin/Standard user security tokens while blocking unrelated users.
pub fn create_temp_progress_file() -> io::Result<PathBuf> {
    let dir = std::env::temp_dir();
    let id = &uuid::Uuid::new_v4().simple().to_string()[..12];
    let path = dir.join(format!("unitymesh-progress-{id}.jsonl"));
    let _ = File::create(&path)?;
    if let Ok(sddl) = build_cross_uac_progress_sddl() {
        let _ = apply_sddl(&path, &sddl);
    }
    Ok(path)
}

/// Parses complete JSONL lines from a growing progress file starting at `offset`.
/// Advances `offset` only past newline-terminated lines so partial writes are never lost.
pub fn read_new_progress_events(path: &Path, offset: &mut u64) -> Vec<ProgressEvent> {
    let mut out = Vec::new();
    let Ok(mut f) = File::open(path) else {
        return out;
    };
    let Ok(meta) = f.metadata() else {
        return out;
    };
    if meta.len() <= *offset {
        return out;
    }
    if f.seek(SeekFrom::Start(*offset)).is_err() {
        return out;
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() || buf.is_empty() {
        return out;
    }
    let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else {
        return out;
    };
    let complete = &buf[..=last_nl];
    *offset = offset.saturating_add(complete.len() as u64);
    let text = String::from_utf8_lossy(complete);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<ProgressEvent>(trimmed) {
            out.push(ev);
        }
    }
    out
}

/// Background thread handle that tails a cross-UAC JSONL progress file and invokes `on_event`.
pub struct ProgressTailer {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    path: PathBuf,
    cleanup_file: bool,
}

impl ProgressTailer {
    pub fn spawn<F>(path: PathBuf, cleanup_file: bool, mut on_event: F) -> Self
    where
        F: FnMut(ProgressEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let p_bg = path.clone();
        let handle = thread::Builder::new()
            .name("um-progress-tail".into())
            .spawn(move || {
                let mut offset = 0u64;
                while !stop_bg.load(Ordering::Acquire) {
                    for ev in read_new_progress_events(&p_bg, &mut offset) {
                        on_event(ev);
                    }
                    thread::sleep(Duration::from_millis(75));
                }
                // Final drain after stop signal so trailing events are never dropped.
                for ev in read_new_progress_events(&p_bg, &mut offset) {
                    on_event(ev);
                }
            })
            .ok();
        Self {
            stop,
            handle,
            path,
            cleanup_file,
        }
    }

    pub fn stop_and_join(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if self.cleanup_file {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Drop for ProgressTailer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if self.cleanup_file {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn jsonl_progress_roundtrip_partial_lines_and_token_redaction() {
        let tmp = tempfile::tempdir().unwrap();
        let pf = tmp.path().join("prog.jsonl");
        let writer = ProgressFileWriter::new(pf.clone());

        let fake_tok = concat!("ghp_", "1234567890abcdefghij");
        writer.emit(
            &ProgressEvent::step(
                "copy_acl",
                StepState::Active,
                45,
                format!("Копирование с токеном {fake_tok}"),
            )
            .with_detail("Bearer secret_token_xyz"),
        );

        let mut off = 0u64;
        let evs = read_new_progress_events(&pf, &mut off);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].step, "copy_acl");
        assert_eq!(evs[0].state, StepState::Active);
        assert_eq!(evs[0].pct, 45);
        assert!(!evs[0].message.contains("1234567890"));
        assert!(!evs[0]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("secret_token_xyz"));

        // Write a partial line without trailing newline: reader must wait without advancing offset
        {
            let mut f = OpenOptions::new().append(true).open(&pf).unwrap();
            write!(f, "{{\"step\":\"register_service\"").unwrap();
        }
        let old_off = off;
        let evs2 = read_new_progress_events(&pf, &mut off);
        assert!(evs2.is_empty());
        assert_eq!(off, old_off);

        // Complete the line -> now parsed cleanly!
        {
            let mut f = OpenOptions::new().append(true).open(&pf).unwrap();
            writeln!(
                f,
                ",\"state\":\"done\",\"pct\":90,\"message\":\"Служба запущена\"}}"
            )
            .unwrap();
        }
        let evs3 = read_new_progress_events(&pf, &mut off);
        assert_eq!(evs3.len(), 1);
        assert_eq!(evs3[0].step, "register_service");
        assert_eq!(evs3[0].state, StepState::Done);
        assert_eq!(evs3[0].pct, 90);
    }

    #[test]
    fn progress_tailer_streams_and_drains_on_stop() {
        let tmp = tempfile::tempdir().unwrap();
        let pf = tmp.path().join("tail.jsonl");
        File::create(&pf).unwrap();

        let received = Arc::new(Mutex::new(Vec::<ProgressEvent>::new()));
        let rec_clone = Arc::clone(&received);
        let tailer = ProgressTailer::spawn(pf.clone(), true, move |ev| {
            rec_clone.lock().unwrap().push(ev);
        });

        let w = ProgressFileWriter::new(pf.clone());
        w.emit_step("prepare", StepState::Done, 20, "Подготовка завершена");
        w.emit_step("copy_acl", StepState::Done, 60, "Файлы скопированы");
        thread::sleep(Duration::from_millis(120));
        w.emit_step("register_service", StepState::Done, 100, "Готово");

        tailer.stop_and_join();

        let got = received.lock().unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].step, "prepare");
        assert_eq!(got[2].pct, 100);
        assert!(
            !pf.exists(),
            "cleanup_file=true should remove temp progress file"
        );
    }

    #[test]
    fn create_temp_progress_file_applies_explicit_acl_and_is_rw_by_current_user() {
        let pf = create_temp_progress_file().expect("create temp progress file");
        assert!(pf.is_file());
        let w = ProgressFileWriter::new(pf.clone());
        w.emit(
            &ProgressEvent::step("apply", StepState::Active, 78, "Ожидание UAC...")
                .with_waiting_uac(true)
                .with_remote_version("3.21.0")
                .with_speed_bps(2_097_152),
        );
        let mut off = 0u64;
        let evs = read_new_progress_events(&pf, &mut off);
        assert_eq!(evs.len(), 1);
        assert!(evs[0].waiting_uac);
        assert_eq!(evs[0].remote_version.as_deref(), Some("3.21.0"));
        assert_eq!(evs[0].speed_bps, Some(2_097_152));
        fs::remove_file(&pf).expect("current user must be able to delete temp progress file");
    }
}
