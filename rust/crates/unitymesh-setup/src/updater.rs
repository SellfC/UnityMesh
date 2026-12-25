use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CACHE_CONTROL, RANGE, USER_AGENT};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use unitymesh_core::client_helpers::{
    is_remote_version_newer, normalize_version, parse_version_tuple, redact_sensitive_text,
    sha256_bytes, sha256_file,
};

use crate::acl::{unblock_file, unblock_tree};
use crate::cli::SetupArgs;
use crate::progress::{create_temp_progress_file, ProgressEvent, ProgressTailer, StepState};
use crate::service::{
    cleanup_stale_old_files, copy_with_self_replace, is_elevated, is_uac_cancelled_error,
    run_elevated_and_wait, run_install_service_with_progress, snapshot_processes,
    stop_processes_by_name, test_local_port,
};
use crate::shortcuts::{
    run_install_user_with_options, sync_versioned_shortcut_icons, InstallUserOptions,
};
use crate::{safe_eprintln, safe_println};

pub type ProgressCallback = Arc<dyn Fn(ProgressEvent) + Send + Sync>;

const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ZIP_BYTES: usize = 256 * 1024 * 1024;
const CHUNK_SIZE: u64 = 4 * 1024 * 1024;

/// Files safe to overwrite in-place by a standard non-admin user under `SDDL_USERS_MODIFY_FILE`
/// without UAC. `UnityMeshSetup.exe` is intentionally excluded because it is the running binary
/// (cannot be overwritten in-place and `SDDL_BASE_DIR` denies `.old` file creation to Users).
const HOT_UI_FILES: &[&str] = &["UnityMeshVPN.exe", "version.txt", "app.ico"];

fn default_manifest_schema() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseManifest {
    #[serde(default = "default_manifest_schema")]
    pub schema: u32,
    pub version: String,
    #[serde(default)]
    pub tag: Option<String>,
    pub files: Vec<ReleaseFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseFileEntry {
    /// Relative path inside install dir using forward slashes, e.g. "UnityMeshVPN.exe" or "bin/xray.exe".
    pub path: String,
    /// Flat filename uploaded as a GitHub Release asset, e.g. "UnityMeshVPN.exe" or "xray.exe".
    pub asset: String,
    /// Lowercase 64-char hex SHA-256.
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Forward-slash relative path from manifest, e.g. "bin/xray.exe".
    pub manifest_path: String,
    /// Windows backslash relative path inside `base_dir`, e.g. "bin\\xray.exe".
    pub rel_path: String,
    /// Flat GitHub Release asset filename, e.g. "xray.exe".
    pub asset: String,
    /// Lowercase 64-char hex SHA-256.
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalPlan {
    pub changed: Vec<ChangedFile>,
    pub needs_admin: bool,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct InstallOutcome {
    pub exit_code: i32,
    pub version: String,
    pub uac_cancelled: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateOutcome {
    pub exit_code: i32,
    pub version: String,
    pub up_to_date: bool,
    pub hot_ui: bool,
    pub uac_cancelled: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FetchErr {
    NotFound,
    InvalidManifest(String),
    Network(String),
}

impl FetchErr {
    fn user_message(&self, action: &str) -> String {
        match self {
            FetchErr::NotFound => format!(
                "Не удалось {action}: файл manifest.json не найден в публичном релизе GitHub (HTTP 404). Убедитесь, что репозиторий публичный и релиз опубликован с ассетами."
            ),
            FetchErr::InvalidManifest(reason) => {
                format!("Не удалось {action}: некорректный manifest.json ({reason}).")
            }
            FetchErr::Network(_) => {
                format!("Не удалось {action}: ошибка сети при загрузке с GitHub Releases.")
            }
        }
    }
}

fn emit_cb(cb: Option<&ProgressCallback>, ev: ProgressEvent) {
    if let Some(f) = cb {
        f(ev);
    }
}

pub fn emit_progress(silent: bool, pct: u8, msg: &str) {
    if !silent {
        return;
    }
    let clean = msg.replace(['\r', '\n', '|'], " ");
    safe_println!("UM_PROGRESS|{pct}|{clean}");
}

pub fn emit_done(silent: bool, ver: &str) {
    if !silent {
        return;
    }
    safe_println!("UM_DONE|{}", ver.trim());
}

pub fn emit_error(silent: bool, msg: &str) {
    if !silent {
        return;
    }
    let clean = msg.replace(['\r', '\n', '|'], " ");
    safe_println!("UM_ERROR|{clean}");
}

pub fn read_local_version(base_dir: &Path) -> String {
    let ver_path = base_dir.join("version.txt");
    if let Ok(raw) = fs::read_to_string(&ver_path) {
        let norm = normalize_version(&raw);
        if parse_version_tuple(&norm).is_some() {
            return norm;
        }
    }
    "0.0.0".to_string()
}

pub fn updater_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("UnityMeshVPN-Updater"))
        .or_else(|| Some(std::env::temp_dir().join("UnityMeshVPN-Updater")))
}

fn is_complete_payload_dir(dir: &Path) -> bool {
    dir.join("UnityMeshVPN.exe").is_file()
        && dir.join("UnityMeshService.exe").is_file()
        && dir.join("bin").is_dir()
}

/// Checks whether a complete local offline payload sits alongside the executable
/// (either directly in `exe_dir` or in `exe_dir/payload` or via explicit `stage_dir`).
pub fn detect_local_payload_dir(explicit_stage: Option<&Path>) -> Option<PathBuf> {
    if let Some(st) = explicit_stage {
        let p = st.join("payload");
        if is_complete_payload_dir(&p) {
            return Some(p);
        }
        if is_complete_payload_dir(st) {
            return Some(st.to_path_buf());
        }
    }
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    if is_complete_payload_dir(exe_dir) {
        return Some(exe_dir.to_path_buf());
    }
    let sub = exe_dir.join("payload");
    if is_complete_payload_dir(&sub) {
        return Some(sub);
    }
    None
}

pub fn load_cached_config_shas(base_dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let p = base_dir.join("config-shas.json");
    if let Ok(raw) = fs::read_to_string(&p) {
        if let Ok(serde_json::Value::Object(obj)) = serde_json::from_str(&raw) {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    map.insert(k, s.to_string());
                }
            }
        }
    }
    map
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_valid_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag != "."
        && tag != ".."
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

pub fn is_deployable_rel_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    if norm.is_empty()
        || norm.starts_with('/')
        || norm.contains(':')
        || norm.bytes().any(|b| b < 0x20 || b == 0x7F)
    {
        return false;
    }
    for seg in norm.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return false;
        }
    }
    let low = norm.to_ascii_lowercase();
    !(low.starts_with("src/")
        || low.starts_with("lib/")
        || low.ends_with(".ps1")
        || low.ends_with(".bat")
        || low.ends_with(".cmd"))
}

fn is_valid_flat_asset_name(asset: &str) -> bool {
    !asset.is_empty()
        && asset != "."
        && asset != ".."
        && !asset.contains(['/', '\\', '?', '#', ':'])
        && !asset.contains("..")
        && asset.bytes().all(|b| b > 0x20 && b < 0x7F)
}

fn validate_manifest_entry(entry: &ReleaseFileEntry) -> Result<ReleaseFileEntry, String> {
    let norm_path = entry.path.replace('\\', "/");
    if !is_deployable_rel_path(&norm_path) {
        return Err(format!("invalid deploy path '{}'", entry.path));
    }
    if !is_valid_flat_asset_name(&entry.asset) {
        return Err(format!("invalid asset name '{}'", entry.asset));
    }
    if !is_valid_sha256_hex(&entry.sha256) {
        return Err(format!("invalid sha256 for '{}'", norm_path));
    }
    if entry.size == 0 || entry.size > MAX_ASSET_BYTES {
        return Err(format!("invalid size {} for '{}'", entry.size, norm_path));
    }
    Ok(ReleaseFileEntry {
        path: norm_path,
        asset: entry.asset.clone(),
        sha256: entry.sha256.to_ascii_lowercase(),
        size: entry.size,
    })
}

fn validate_and_normalize_manifest(raw: ReleaseManifest) -> Result<ReleaseManifest, String> {
    let ver = normalize_version(&raw.version);
    if parse_version_tuple(&ver).is_none() {
        return Err(format!("invalid version '{}'", raw.version));
    }
    if raw.files.is_empty() {
        return Err("empty files list".to_string());
    }
    let tag = match raw.tag {
        Some(t) => {
            let trimmed = t.trim();
            if trimmed.is_empty() {
                None
            } else if is_valid_release_tag(trimmed) {
                Some(trimmed.to_string())
            } else {
                return Err(format!("invalid release tag '{trimmed}'"));
            }
        }
        None => None,
    };
    let mut seen_paths = HashSet::new();
    let mut files = Vec::with_capacity(raw.files.len());
    for entry in &raw.files {
        let clean = validate_manifest_entry(entry)?;
        if !seen_paths.insert(clean.path.to_ascii_lowercase()) {
            return Err(format!("duplicate path '{}' in manifest", clean.path));
        }
        files.push(clean);
    }
    Ok(ReleaseManifest {
        schema: raw.schema,
        version: ver,
        tag,
        files,
    })
}

pub fn release_download_base_url(
    repo: &str,
    tag: Option<&str>,
    override_url: Option<&str>,
) -> String {
    if let Some(u) = override_url {
        let trimmed = u.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(t) = tag.map(str::trim).filter(|t| is_valid_release_tag(t)) {
        format!("https://github.com/{repo}/releases/download/{t}")
    } else {
        format!("https://github.com/{repo}/releases/latest/download")
    }
}

fn asset_download_base_url(args: &SetupArgs, manifest: &ReleaseManifest) -> String {
    if let Some(u) = args.release_base_url.as_deref() {
        let trimmed = u.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let pin_tag = manifest
        .tag
        .as_deref()
        .or(args.tag.as_deref())
        .filter(|t| is_valid_release_tag(t));
    release_download_base_url(&args.repo, pin_tag, None)
}

/// Computes which manifest files differ from the local installation by SHA-256 and whether UAC is required.
pub fn plan_manifest_diff(
    base_dir: &Path,
    files: &[ReleaseFileEntry],
    cached_shas: &HashMap<String, String>,
    full_override: bool,
) -> IncrementalPlan {
    let geo_checked = base_dir.join("geodata-lastcheck.txt").is_file();
    let mut changed = Vec::new();
    let mut total_bytes = 0u64;

    for entry in files {
        let norm_path = entry.path.replace('\\', "/");
        if !is_deployable_rel_path(&norm_path) {
            continue;
        }
        let rel = norm_path.replace('/', "\\");
        let local_path = base_dir.join(&rel);

        if !full_override
            && (norm_path == "bin/geosite.dat" || norm_path == "bin/geoip.dat")
            && geo_checked
            && fs::metadata(&local_path)
                .map(|m| m.is_file() && m.len() > 500_000)
                .unwrap_or(false)
        {
            continue;
        }

        let mut local_sha = sha256_file(&local_path).unwrap_or_default();
        if local_sha.is_empty() && local_path.is_file() {
            let legacy_key = format!("payload/{norm_path}");
            if let Some(cached) = cached_shas
                .get(&norm_path)
                .or_else(|| cached_shas.get(&legacy_key))
            {
                if is_valid_sha256_hex(cached) {
                    local_sha = cached.clone();
                }
            }
        }
        if !local_sha.eq_ignore_ascii_case(&entry.sha256) {
            total_bytes = total_bytes.saturating_add(entry.size);
            changed.push(ChangedFile {
                manifest_path: norm_path,
                rel_path: rel,
                asset: entry.asset.clone(),
                sha256: entry.sha256.to_ascii_lowercase(),
                size: entry.size,
            });
        }
    }

    let needs_admin = changed
        .iter()
        .any(|c| !HOT_UI_FILES.contains(&c.manifest_path.as_str()));

    IncrementalPlan {
        changed,
        needs_admin,
        total_bytes,
    }
}

fn default_headers(accept: &str) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static("UnityMeshVPN-Updater"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_str(accept).map_err(|_| "invalid accept header".to_string())?,
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(headers)
}

fn build_http_clients(
    prefer_proxy_first: bool,
    no_redirect: bool,
) -> Vec<(String, reqwest::Client)> {
    let mut out = Vec::new();
    let proxy_up = test_local_port(10813, 150);

    let make_client = |proxy_url: Option<&str>| -> Option<reqwest::Client> {
        let mut b = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(120))
            .user_agent("UnityMeshVPN-Updater");
        if no_redirect {
            b = b.redirect(reqwest::redirect::Policy::none());
        }
        if let Some(pu) = proxy_url {
            let p = reqwest::Proxy::all(pu).ok()?;
            b = b.proxy(p);
        } else {
            b = b.no_proxy();
        }
        b.build().ok()
    };

    if prefer_proxy_first && proxy_up {
        if let Some(c) = make_client(Some("http://127.0.0.1:10813")) {
            out.push(("VPN-прокси 127.0.0.1:10813".to_string(), c));
        }
    }
    if let Some(c) = make_client(None) {
        out.push(("напрямую".to_string(), c));
    }
    if !prefer_proxy_first && proxy_up {
        if let Some(c) = make_client(Some("http://127.0.0.1:10813")) {
            out.push(("VPN-прокси 127.0.0.1:10813".to_string(), c));
        }
    }
    out
}

async fn read_body_capped(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            return Err(format!("response exceeds {max_bytes} bytes"));
        }
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("read response chunk: {e}"))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeds {max_bytes} bytes"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

async fn fetch_release_manifest(
    clients: &[(String, reqwest::Client)],
    base_url: &str,
) -> Result<ReleaseManifest, FetchErr> {
    let url = format!("{}/manifest.json", base_url.trim_end_matches('/'));
    let headers = default_headers("application/json, */*").map_err(FetchErr::InvalidManifest)?;
    let mut saw_404 = false;
    let mut last_err: Option<FetchErr> = None;

    for (_, client) in clients {
        match client
            .get(&url)
            .headers(headers.clone())
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    let bytes = match read_body_capped(resp, MAX_MANIFEST_BYTES).await {
                        Ok(b) => b,
                        Err(e) => {
                            last_err = Some(FetchErr::InvalidManifest(e));
                            continue;
                        }
                    };
                    let txt = String::from_utf8_lossy(&bytes);
                    let cleaned = txt.trim_start_matches('\u{FEFF}');
                    let parsed = match serde_json::from_str::<ReleaseManifest>(cleaned) {
                        Ok(m) => m,
                        Err(e) => {
                            return Err(FetchErr::InvalidManifest(format!(
                                "JSON parse error: {e}"
                            )));
                        }
                    };
                    return validate_and_normalize_manifest(parsed)
                        .map_err(FetchErr::InvalidManifest);
                } else if status.as_u16() == 404 {
                    saw_404 = true;
                } else {
                    last_err = Some(FetchErr::Network(format!("HTTP {}", status.as_u16())));
                }
            }
            Err(e) => {
                last_err = Some(FetchErr::Network(e.to_string()));
            }
        }
    }

    if saw_404 {
        Err(FetchErr::NotFound)
    } else {
        Err(last_err.unwrap_or_else(|| FetchErr::Network("connection failed".to_string())))
    }
}

pub fn parse_version_from_release_location(location: &str) -> Option<String> {
    let (_, after) = location.split_once("/releases/tag/")?;
    let seg = after.split(['/', '?', '#']).next()?;
    let norm = normalize_version(seg);
    if parse_version_tuple(&norm).is_some() {
        Some(norm)
    } else {
        None
    }
}

/// Fallback version probe for `--check-only` when a public release exists without `manifest.json`.
/// Uses `HEAD`/`GET https://github.com/<repo>/releases/latest` without following redirects (zero API).
async fn fetch_latest_tag_version_no_api(
    clients_no_redirect: &[(String, reqwest::Client)],
    repo: &str,
) -> Result<String, FetchErr> {
    let url = format!("https://github.com/{repo}/releases/latest");
    let headers = default_headers("*/*").map_err(FetchErr::Network)?;
    let mut saw_404 = false;
    let mut last_err = None;

    for (_, client) in clients_no_redirect {
        for use_head in [true, false] {
            let req = if use_head {
                client.head(&url)
            } else {
                client.get(&url)
            };
            match req
                .headers(headers.clone())
                .timeout(Duration::from_secs(12))
                .send()
                .await
            {
                Ok(resp) => {
                    if resp.status().is_redirection() {
                        if let Some(loc) = resp
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                        {
                            if let Some(ver) = parse_version_from_release_location(loc) {
                                return Ok(ver);
                            }
                        }
                    } else if resp.status().as_u16() == 404 {
                        saw_404 = true;
                        break;
                    } else {
                        last_err = Some(format!("HTTP {}", resp.status().as_u16()));
                    }
                }
                Err(e) => {
                    last_err = Some(e.to_string());
                    break;
                }
            }
        }
    }

    if saw_404 && last_err.is_none() {
        Err(FetchErr::NotFound)
    } else {
        Err(FetchErr::Network(
            last_err.unwrap_or_else(|| "redirect location missing".to_string()),
        ))
    }
}

async fn download_single_verified(
    clients: &[(String, reqwest::Client)],
    asset_base_url: &str,
    item: &ChangedFile,
    dest_path: &Path,
    downloaded_counter: Arc<AtomicU64>,
) -> Result<(), String> {
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let asset_url = format!("{}/{}", asset_base_url.trim_end_matches('/'), item.asset);

    for (_, client) in clients {
        // Large files (>4 MiB): parallel Range chunks strictly requiring HTTP 206 Partial Content.
        if item.size > CHUNK_SIZE {
            let mut ranges = Vec::new();
            let mut off = 0u64;
            while off < item.size {
                let end = (off + CHUNK_SIZE - 1).min(item.size - 1);
                ranges.push((off, end));
                off = end + 1;
            }
            let headers = match default_headers("*/*") {
                Ok(h) => h,
                Err(_) => continue,
            };
            let attempt_bytes = Arc::new(AtomicU64::new(0));
            let mut join_set = tokio::task::JoinSet::new();
            for (start, end) in ranges {
                let c = client.clone();
                let u = asset_url.clone();
                let mut h = headers.clone();
                if let Ok(rv) = HeaderValue::from_str(&format!("bytes={start}-{end}")) {
                    h.insert(RANGE, rv);
                }
                let ctr = downloaded_counter.clone();
                let actr = attempt_bytes.clone();
                join_set.spawn(async move {
                    let resp = c.get(&u).headers(h).send().await.ok()?;
                    if resp.status().as_u16() != 206 {
                        return None;
                    }
                    let expected = (end - start + 1) as usize;
                    let bytes = read_body_capped(resp, expected).await.ok()?;
                    if bytes.len() != expected {
                        return None;
                    }
                    let len = bytes.len() as u64;
                    ctr.fetch_add(len, Ordering::Relaxed);
                    actr.fetch_add(len, Ordering::Relaxed);
                    Some((start, bytes))
                });
            }
            let mut assembled = vec![0u8; item.size as usize];
            let mut chunks_ok = true;
            while let Some(joined) = join_set.join_next().await {
                match joined {
                    Ok(Some((start, data))) => {
                        let s = start as usize;
                        assembled[s..s + data.len()].copy_from_slice(&data);
                    }
                    _ => {
                        chunks_ok = false;
                        // Ensure all sibling chunk tasks have fully stopped before reading rollback.
                        join_set.shutdown().await;
                        break;
                    }
                }
            }
            if chunks_ok && sha256_bytes(&assembled).eq_ignore_ascii_case(&item.sha256) {
                fs::write(dest_path, &assembled)
                    .map_err(|e| format!("write {}: {e}", dest_path.display()))?;
                return Ok(());
            }
            // Roll back partial chunk bytes before falling back so progress never double-counts.
            let rollback = attempt_bytes.load(Ordering::Relaxed);
            if rollback > 0 {
                let _ =
                    downloaded_counter.try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                        Some(cur.saturating_sub(rollback))
                    });
            }
        }

        // Standard single-stream download with strict SHA-256 verification.
        if let Ok(headers) = default_headers("*/*") {
            if let Ok(resp) = client.get(&asset_url).headers(headers).send().await {
                if resp.status().is_success() {
                    let cap = item.size.min(MAX_ASSET_BYTES) as usize;
                    if let Ok(bytes) = read_body_capped(resp, cap).await {
                        if sha256_bytes(&bytes).eq_ignore_ascii_case(&item.sha256) {
                            downloaded_counter.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                            fs::write(dest_path, &bytes)
                                .map_err(|e| format!("write {}: {e}", dest_path.display()))?;
                            return Ok(());
                        }
                    }
                }
            }
        }
    }
    Err(format!(
        "Failed to download & verify SHA-256 for {} ({})",
        item.manifest_path, item.asset
    ))
}

#[allow(clippy::too_many_arguments)]
async fn download_files_parallel(
    clients: &[(String, reqwest::Client)],
    asset_base_url: &str,
    items: &[ChangedFile],
    stage_payload: &Path,
    silent: bool,
    total_bytes: u64,
    step_id: &str,
    pct_start: u8,
    pct_span: u8,
    cb: Option<&ProgressCallback>,
) -> Result<(), String> {
    let sem = Arc::new(Semaphore::new(8));
    let counter = Arc::new(AtomicU64::new(0));
    let files_counter = Arc::new(AtomicUsize::new(0));
    let total_files = items.len();
    let mut handles = Vec::with_capacity(items.len());

    let prog_counter = counter.clone();
    let prog_files = files_counter.clone();
    let prog_done = Arc::new(tokio::sync::Notify::new());
    let prog_done_rx = prog_done.clone();
    let cb_bg = cb.cloned();
    let step_bg = step_id.to_string();
    let started_at = Instant::now();
    let prog_task = tokio::spawn(async move {
        let mut last_pct = 0u8;
        let mut last_bytes = 0u64;
        loop {
            tokio::select! {
                _ = prog_done_rx.notified() => break,
                _ = tokio::time::sleep(Duration::from_millis(120)) => {
                    let cur = prog_counter.load(Ordering::Relaxed).min(total_bytes);
                    let fdone = prog_files.load(Ordering::Relaxed).min(total_files);
                    let frac = if total_bytes > 0 {
                        (cur as f64 / total_bytes as f64).clamp(0.0, 1.0)
                    } else if total_files > 0 {
                        (fdone as f64 / total_files as f64).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let pct = pct_start.saturating_add((frac * pct_span as f64).round() as u8).min(99);
                    if pct > last_pct || cur != last_bytes {
                        last_pct = pct;
                        last_bytes = cur;
                        let elapsed = started_at.elapsed().as_secs_f64().max(0.15);
                        let speed_bps = (cur as f64 / elapsed).round() as u64;
                        let speed_mbs = (cur as f64 / elapsed) / 1_048_576.0;
                        let size_text = if total_bytes >= 1_048_576 {
                            format!(
                                "{:.1} / {:.1} МБ",
                                cur as f64 / 1_048_576.0,
                                total_bytes as f64 / 1_048_576.0
                            )
                        } else {
                            let cur_kb = cur / 1024;
                            let tot_kb = total_bytes.div_ceil(1024).max(1);
                            format!("{cur_kb} / {tot_kb} КБ")
                        };
                        let speed_text = if speed_mbs >= 0.1 {
                            format!(" · {speed_mbs:.1} МБ/с")
                        } else {
                            String::new()
                        };
                        let msg = format!(
                            "Загрузка: {fdone} из {total_files} файлов ({size_text}{speed_text})"
                        );
                        emit_progress(silent, pct, &msg);
                        emit_cb(
                            cb_bg.as_ref(),
                            ProgressEvent::step(&step_bg, StepState::Active, pct, msg)
                                .with_transfer(cur, total_bytes, fdone, total_files)
                                .with_speed_bps(speed_bps),
                        );
                    }
                }
            }
        }
    });

    for item in items.iter().cloned() {
        let permit = sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| format!("semaphore: {e}"))?;
        let cls = clients.to_vec();
        let base_u = asset_base_url.to_string();
        let dst = stage_payload.join(&item.rel_path);
        let ctr = counter.clone();
        let fctr = files_counter.clone();
        handles.push(tokio::spawn(async move {
            let _p = permit;
            let res = download_single_verified(&cls, &base_u, &item, &dst, ctr).await;
            if res.is_ok() {
                fctr.fetch_add(1, Ordering::Relaxed);
            }
            res
        }));
    }

    let mut first_err = None;
    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("task join: {e}"));
                }
            }
        }
    }
    prog_done.notify_one();
    let _ = prog_task.await;

    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Safely extracts a release zip archive into `dest_dir`, preventing Zip Slip path traversal.
pub fn extract_zip_safe(zip_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    let f = File::open(zip_path).map_err(|e| format!("open zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| format!("read zip: {e}"))?;
    let mut payload_parent: Option<PathBuf> = None;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {i}: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        if enclosed.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            continue;
        }
        let out_path = dest_dir.join(&enclosed);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("mkdir zip dir: {e}"))?;
        } else {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p).map_err(|e| format!("mkdir zip parent: {e}"))?;
            }
            let mut out_file =
                File::create(&out_path).map_err(|e| format!("create zip file: {e}"))?;
            io::copy(&mut entry, &mut out_file).map_err(|e| format!("extract zip file: {e}"))?;
            if out_path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("UnityMeshVPN.exe"))
            {
                if let Some(payload_dir) = out_path.parent() {
                    if payload_dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("payload"))
                    {
                        if let Some(root) = payload_dir.parent() {
                            payload_parent = Some(root.to_path_buf());
                        }
                    }
                }
            }
        }
    }

    payload_parent.ok_or_else(|| "Zip archive did not contain payload/UnityMeshVPN.exe".to_string())
}

async fn download_release_zip_fallback(
    clients: &[(String, reqwest::Client)],
    base_url: &str,
    work_dir: &Path,
) -> Result<PathBuf, String> {
    let zip_url = format!("{}/UnityMeshVPN.zip", base_url.trim_end_matches('/'));
    let headers = default_headers("*/*")?;
    let zip_path = work_dir.join("release.zip");
    let src_dir = work_dir.join("src");
    let _ = fs::remove_dir_all(&src_dir);
    fs::create_dir_all(&src_dir).map_err(|e| format!("mkdir src: {e}"))?;

    for (label, client) in clients {
        safe_println!("Загрузка архива релиза UnityMeshVPN.zip ({label})...");
        if let Ok(resp) = client
            .get(&zip_url)
            .headers(headers.clone())
            .timeout(Duration::from_secs(180))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(bytes) = read_body_capped(resp, MAX_ZIP_BYTES).await {
                    if fs::write(&zip_path, &bytes).is_ok() {
                        let root = extract_zip_safe(&zip_path, &src_dir)?;
                        let _ = fs::remove_file(&zip_path);
                        return Ok(root);
                    }
                }
            }
        }
    }
    Err("Не удалось скачать UnityMeshVPN.zip из публичного релиза GitHub".to_string())
}

fn apply_hot_ui_files(
    stage_payload: &Path,
    base_dir: &Path,
    changed: &[ChangedFile],
    silent: bool,
    no_launch: bool,
    cb: Option<&ProgressCallback>,
) -> Result<(), String> {
    emit_progress(silent, 90, "Применение обновления и перезапуск...");
    emit_cb(
        cb,
        ProgressEvent::step(
            "apply",
            StepState::Active,
            88,
            "Быстрое применение интерфейса без разрыва VPN...",
        ),
    );
    if !silent {
        safe_println!("[2/2] Быстрое применение без перезапуска VPN...");
    }
    thread::sleep(Duration::from_millis(250));

    cleanup_stale_old_files(base_dir);
    let _ = stop_processes_by_name(&["unitymeshvpn.exe"]);
    let dl = Instant::now() + Duration::from_secs(3);
    while Instant::now() < dl {
        if !snapshot_processes()
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case("unitymeshvpn.exe"))
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    let mut ordered: Vec<&ChangedFile> = changed
        .iter()
        .filter(|c| c.manifest_path != "version.txt")
        .collect();
    ordered.extend(changed.iter().filter(|c| c.manifest_path == "version.txt"));

    for c in ordered {
        let src = stage_payload.join(&c.rel_path);
        let dst = base_dir.join(&c.rel_path);
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut last_err = None;
        for attempt in 0..3 {
            match copy_with_self_replace(&src, &dst) {
                Ok(()) => {
                    unblock_file(&dst);
                    last_err = None;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 2 {
                        thread::sleep(Duration::from_millis(300));
                    }
                }
            }
        }
        if let Some(e) = last_err {
            return Err(format!("copy {}: {e}", dst.display()));
        }
    }

    sync_versioned_shortcut_icons(base_dir);
    if !no_launch {
        let gui_exe = base_dir.join("UnityMeshVPN.exe");
        if gui_exe.is_file() {
            let _ = Command::new(&gui_exe).current_dir(base_dir).spawn();
        }
    }
    emit_cb(
        cb,
        ProgressEvent::step(
            "apply",
            StepState::Done,
            100,
            "Обновление интерфейса завершено (VPN не прерывался)",
        ),
    );
    Ok(())
}

fn normalize_child_apply_event(ev: &mut ProgressEvent) {
    ev.step = "apply".to_string();
    ev.pct = 78 + ((ev.pct as f32 / 100.0) * 18.0).round() as u8;
    // Keep the parent "apply" step Active until shortcuts and client restart finish too.
    if ev.state == StepState::Done {
        ev.state = StepState::Active;
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_elevated_stage(
    stage_root: &Path,
    base_dir: &Path,
    silent: bool,
    user_opts: &InstallUserOptions,
    cb: Option<&ProgressCallback>,
    map_to_update_step: bool,
) -> (i32, bool, Option<String>) {
    emit_progress(silent, 70, "Подтвердите окно UAC для обновления службы...");
    let waiting_uac = !is_elevated();
    if map_to_update_step {
        emit_cb(
            cb,
            ProgressEvent::step(
                "apply",
                StepState::Active,
                78,
                if waiting_uac {
                    "Подтвердите запрос прав администратора (UAC)..."
                } else {
                    "Применение обновлений службы Windows..."
                },
            )
            .with_waiting_uac(waiting_uac),
        );
    } else {
        emit_cb(
            cb,
            ProgressEvent::step(
                "stop_services",
                StepState::Active,
                22,
                if waiting_uac {
                    "Подтвердите запрос прав администратора (UAC)..."
                } else {
                    "Остановка конфликтующих служб..."
                },
            )
            .with_waiting_uac(waiting_uac),
        );
    }
    if !silent {
        safe_println!("Применение изменений службы (подтвердите UAC)...");
    }

    let setup_exe = {
        let staged = stage_root.join("payload").join("UnityMeshSetup.exe");
        if staged.is_file() {
            staged
        } else {
            std::env::current_exe().unwrap_or_else(|_| base_dir.join("UnityMeshSetup.exe"))
        }
    };

    let prog_file = cb.and_then(|_| create_temp_progress_file().ok());
    let tailer = prog_file.as_ref().zip(cb).map(|(pf, cb_arc)| {
        let cb_clone = Arc::clone(cb_arc);
        ProgressTailer::spawn(pf.clone(), true, move |mut ev| {
            if map_to_update_step {
                normalize_child_apply_event(&mut ev);
            }
            cb_clone(ev);
        })
    });

    let adm_res = if is_elevated() {
        Ok(run_install_service_with_progress(
            Some(stage_root),
            base_dir,
            true,
            prog_file.as_deref(),
        ))
    } else {
        let mut args = vec![
            "install-service".to_string(),
            "--elevated".to_string(),
            "--stage-dir".to_string(),
            stage_root.to_string_lossy().to_string(),
            "--base-dir".to_string(),
            base_dir.to_string_lossy().to_string(),
        ];
        if let Some(pf) = &prog_file {
            args.push("--progress-file".to_string());
            args.push(pf.to_string_lossy().to_string());
        }
        run_elevated_and_wait(&setup_exe, &args, Some(stage_root), true)
    };

    if let Some(t) = tailer {
        t.stop_and_join();
    }

    let adm_exit = match adm_res {
        Ok(c) => c,
        Err(e) => {
            let cancelled = is_uac_cancelled_error(&e);
            emit_error(silent, &e);
            safe_eprintln!("[ОШИБКА] {e}");
            return (if cancelled { 1223 } else { 1 }, cancelled, Some(e));
        }
    };

    if adm_exit != 0 && !(adm_exit == 2 && base_dir.join("UnityMeshVPN.exe").is_file()) {
        let msg = format!("Установка службы не завершилась (код {adm_exit})");
        emit_error(silent, &msg);
        safe_eprintln!("[ОШИБКА] {msg}");
        return (1, false, Some(msg));
    }

    emit_progress(silent, 92, "Обновление ярлыков и запуск UnityMesh VPN...");
    if map_to_update_step {
        emit_cb(
            cb,
            ProgressEvent::step("apply", StepState::Active, 95, "Обновление ярлыков..."),
        );
    } else {
        emit_cb(
            cb,
            ProgressEvent::step(
                "shortcuts",
                StepState::Active,
                94,
                "Создание ярлыков и настройка автозапуска...",
            ),
        );
    }
    let usr_exit = run_install_user_with_options(base_dir, user_opts);
    if usr_exit != 0 {
        let msg = "Не удалось обновить ярлыки или настроить автозапуск".to_string();
        emit_error(silent, &msg);
        return (1, false, Some(msg));
    }
    if map_to_update_step {
        emit_cb(
            cb,
            ProgressEvent::step("apply", StepState::Done, 100, "Служба и клиент обновлены"),
        );
    } else {
        emit_cb(
            cb,
            ProgressEvent::step("shortcuts", StepState::Done, 100, "Ярлыки и запуск готовы"),
        );
    }
    (0, false, None)
}

fn collect_payload_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let path = entry.path();
        let meta = fs::metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        if meta.is_dir() {
            collect_payload_files(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| format!("strip_prefix failed for {}", path.display()))?;
            let rel_norm = rel.to_string_lossy().replace('\\', "/");
            if is_deployable_rel_path(&rel_norm) {
                out.push((rel_norm, path));
            }
        }
    }
    Ok(())
}

/// Builds a flat uploadable GitHub Release asset folder and `manifest.json` with SHA-256 hashes.
pub fn pack_release_assets(stage_root: &Path, out_dir: &Path) -> Result<ReleaseManifest, String> {
    let payload_dir = {
        let sub = stage_root.join("payload");
        if sub.is_dir() {
            sub
        } else {
            stage_root.to_path_buf()
        }
    };
    if !payload_dir.is_dir() {
        return Err(format!(
            "Не найдена папка payload в {}",
            stage_root.display()
        ));
    }
    let ver = read_local_version(&payload_dir);
    if parse_version_tuple(&ver).is_none() || ver == "0.0.0" {
        return Err(format!(
            "Некорректная или отсутствующая версия в {}",
            payload_dir.join("version.txt").display()
        ));
    }

    let mut discovered = Vec::new();
    collect_payload_files(&payload_dir, &payload_dir, &mut discovered)?;
    discovered.sort_by(|a, b| a.0.cmp(&b.0));

    if discovered.is_empty() {
        return Err(format!(
            "В {} не найдено файлов для публикации",
            payload_dir.display()
        ));
    }

    let mut seen_assets = HashSet::new();
    let mut entries = Vec::with_capacity(discovered.len());
    for (rel_norm, src_path) in &discovered {
        let asset_name = src_path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("Invalid UTF-8 filename: {}", src_path.display()))?
            .to_string();
        if !is_valid_flat_asset_name(&asset_name) {
            return Err(format!("Недопустимое имя ассета релиза: '{asset_name}'"));
        }
        if !seen_assets.insert(asset_name.to_ascii_lowercase()) {
            return Err(format!(
                "Коллизия плоского имени ассета '{asset_name}' (файл '{rel_norm}')"
            ));
        }
        let meta =
            fs::metadata(src_path).map_err(|e| format!("stat {}: {e}", src_path.display()))?;
        if meta.len() == 0 || meta.len() > MAX_ASSET_BYTES {
            return Err(format!(
                "Недопустимый размер файла '{rel_norm}': {} байт",
                meta.len()
            ));
        }
        entries.push((rel_norm.clone(), asset_name, src_path.clone(), meta.len()));
    }

    fs::create_dir_all(out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;

    let mut files = Vec::with_capacity(entries.len());
    for (rel_norm, asset_name, src_path, size) in entries {
        let sha256 =
            sha256_file(&src_path).map_err(|e| format!("sha256 {}: {e}", src_path.display()))?;
        let dst = out_dir.join(&asset_name);
        fs::copy(&src_path, &dst)
            .map_err(|e| format!("copy {} -> {}: {e}", src_path.display(), dst.display()))?;
        files.push(ReleaseFileEntry {
            path: rel_norm,
            asset: asset_name,
            sha256,
            size,
        });
    }

    let manifest = ReleaseManifest {
        schema: 1,
        version: ver.clone(),
        tag: Some(format!("v{ver}")),
        files,
    };
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("serialize manifest.json: {e}"))?;
    let manifest_path = out_dir.join("manifest.json");
    fs::write(&manifest_path, json.as_bytes())
        .map_err(|e| format!("write {}: {e}", manifest_path.display()))?;
    Ok(manifest)
}

pub fn run_pack_release(args: &SetupArgs) -> i32 {
    let stage_root = match &args.stage_dir {
        Some(p) => p.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    let out_dir = args
        .out_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from("release-assets"));

    match pack_release_assets(&stage_root, &out_dir) {
        Ok(manifest) => {
            let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();
            safe_println!(
                "PACK_RELEASE_OK version={} tag={} files={} total_mb={:.2} out={}",
                manifest.version,
                manifest.tag.as_deref().unwrap_or(""),
                manifest.files.len(),
                total_bytes as f64 / 1_048_576.0,
                out_dir.display()
            );
            0
        }
        Err(e) => {
            safe_eprintln!("[ОШИБКА] {e}");
            1
        }
    }
}

pub async fn run_update(args: &SetupArgs) -> i32 {
    run_update_with_progress(args, None, args.no_launch)
        .await
        .exit_code
}

pub async fn run_update_with_progress(
    args: &SetupArgs,
    cb: Option<ProgressCallback>,
    no_launch: bool,
) -> UpdateOutcome {
    let cb_ref = cb.as_ref();
    let local_ver = read_local_version(&args.base_dir);
    let manifest_base = release_download_base_url(
        &args.repo,
        args.tag.as_deref(),
        args.release_base_url.as_deref(),
    );

    let clients = build_http_clients(true, false);
    if clients.is_empty() {
        if args.check_only {
            safe_println!("ERROR|{local_ver}|http_init_failed");
        } else {
            emit_error(args.silent, "Не удалось инициализировать HTTP-клиент");
        }
        return UpdateOutcome {
            exit_code: 1,
            version: local_ver,
            error: Some("Не удалось инициализировать HTTP-клиент".to_string()),
            ..Default::default()
        };
    }

    if !args.check_only {
        emit_progress(args.silent, 10, "Проверка релиза на GitHub...");
        emit_cb(
            cb_ref,
            ProgressEvent::step(
                "check_ver",
                StepState::Active,
                10,
                format!("Проверка релиза на GitHub ({})...", args.repo),
            ),
        );
        if !args.silent {
            safe_println!("Текущая версия: v{local_ver}");
            safe_println!("Проверка последнего релиза на GitHub ({})...", args.repo);
        }
    }

    let manifest_res = fetch_release_manifest(&clients, &manifest_base).await;
    let manifest = match manifest_res {
        Ok(m) => m,
        Err(FetchErr::NotFound) if args.check_only && args.release_base_url.is_none() => {
            let no_redir = build_http_clients(true, true);
            match fetch_latest_tag_version_no_api(&no_redir, &args.repo).await {
                Ok(remote_ver) => {
                    if is_remote_version_newer(&local_ver, &remote_ver) {
                        safe_println!("UPDATE_AVAILABLE|{local_ver}|{remote_ver}");
                        return UpdateOutcome {
                            exit_code: 10,
                            version: remote_ver,
                            ..Default::default()
                        };
                    }
                    safe_println!("UP_TO_DATE|{local_ver}|{remote_ver}");
                    return UpdateOutcome {
                        exit_code: 0,
                        version: local_ver,
                        up_to_date: true,
                        ..Default::default()
                    };
                }
                Err(e) => {
                    let tag = match e {
                        FetchErr::NotFound => "not_found",
                        FetchErr::InvalidManifest(_) => "invalid_manifest",
                        FetchErr::Network(_) => "fetch_failed",
                    };
                    safe_println!("ERROR|{local_ver}|{tag}");
                    return UpdateOutcome {
                        exit_code: 1,
                        version: local_ver,
                        error: Some(e.user_message("проверить релиз")),
                        ..Default::default()
                    };
                }
            }
        }
        Err(FetchErr::NotFound) if !args.check_only => {
            let work_dir = updater_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("work");
            let _ = fs::remove_dir_all(&work_dir);
            let _ = fs::create_dir_all(&work_dir);
            emit_cb(
                cb_ref,
                ProgressEvent::step(
                    "check_ver",
                    StepState::Done,
                    22,
                    "manifest.json не найден — загрузка UnityMeshVPN.zip",
                ),
            );
            emit_progress(args.silent, 35, "Загрузка архива UnityMeshVPN.zip...");
            emit_cb(
                cb_ref,
                ProgressEvent::step(
                    "download",
                    StepState::Active,
                    38,
                    "Загрузка архива UnityMeshVPN.zip с GitHub Releases...",
                ),
            );
            let user_opts = InstallUserOptions {
                is_update: true,
                create_desktop_shortcut: !args.no_desktop_shortcut,
                enable_autostart: !args.no_autostart,
                no_launch,
            };
            return match download_release_zip_fallback(&clients, &manifest_base, &work_dir).await {
                Ok(extracted_root) => {
                    emit_cb(
                        cb_ref,
                        ProgressEvent::step(
                            "download",
                            StepState::Done,
                            76,
                            "Архив загружен и распакован",
                        ),
                    );
                    unblock_tree(&extracted_root);
                    let (rc, uac_cancelled, err) = apply_elevated_stage(
                        &extracted_root,
                        &args.base_dir,
                        args.silent,
                        &user_opts,
                        cb_ref,
                        true,
                    );
                    let _ = fs::remove_dir_all(&work_dir);
                    if rc == 0 {
                        let ver = read_local_version(&args.base_dir);
                        emit_progress(args.silent, 100, &format!("Обновлено до v{ver}"));
                        emit_done(args.silent, &ver);
                        return UpdateOutcome {
                            exit_code: 0,
                            version: ver,
                            ..Default::default()
                        };
                    }
                    UpdateOutcome {
                        exit_code: rc,
                        version: local_ver,
                        uac_cancelled,
                        error: err.map(|m| redact_sensitive_text(&m, None)),
                        ..Default::default()
                    }
                }
                Err(ze) => {
                    let _ = fs::remove_dir_all(&work_dir);
                    let red = redact_sensitive_text(&ze, None);
                    emit_error(args.silent, &red);
                    safe_eprintln!("[ОШИБКА] {red}");
                    UpdateOutcome {
                        exit_code: 1,
                        version: local_ver,
                        error: Some(red),
                        ..Default::default()
                    }
                }
            };
        }
        Err(err) => {
            if args.check_only {
                let tag = match err {
                    FetchErr::NotFound => "not_found",
                    FetchErr::InvalidManifest(_) => "invalid_manifest",
                    FetchErr::Network(_) => "fetch_failed",
                };
                safe_println!("ERROR|{local_ver}|{tag}");
            } else {
                let user_msg = err.user_message("проверить релиз");
                emit_error(args.silent, &user_msg);
                emit_cb(
                    cb_ref,
                    ProgressEvent::step("check_ver", StepState::Error, 10, &user_msg),
                );
            }
            return UpdateOutcome {
                exit_code: 1,
                version: local_ver,
                error: Some(err.user_message("проверить релиз")),
                ..Default::default()
            };
        }
    };

    let target_ver = manifest.version.clone();
    let has_update = is_remote_version_newer(&local_ver, &target_ver);
    if args.check_only {
        if has_update {
            safe_println!("UPDATE_AVAILABLE|{local_ver}|{target_ver}");
            return UpdateOutcome {
                exit_code: 10,
                version: target_ver,
                ..Default::default()
            };
        }
        safe_println!("UP_TO_DATE|{local_ver}|{target_ver}");
        return UpdateOutcome {
            exit_code: 0,
            version: local_ver,
            up_to_date: true,
            ..Default::default()
        };
    }

    if !has_update && !args.force {
        emit_progress(args.silent, 100, &format!("Актуальная версия v{local_ver}"));
        emit_done(args.silent, &local_ver);
        emit_cb(
            cb_ref,
            ProgressEvent::step(
                "check_ver",
                StepState::Done,
                100,
                format!("Установлена актуальная версия v{local_ver}"),
            )
            .with_remote_version(&target_ver),
        );
        if !args.silent {
            safe_println!("У вас уже установлена актуальная версия UnityMesh VPN (v{local_ver}).");
        }
        return UpdateOutcome {
            exit_code: 0,
            version: local_ver,
            up_to_date: true,
            ..Default::default()
        };
    }

    emit_cb(
        cb_ref,
        ProgressEvent::step(
            "check_ver",
            StepState::Done,
            18,
            format!("Версия v{local_ver} → v{target_ver}"),
        )
        .with_remote_version(&target_ver),
    );
    if !args.silent {
        safe_println!("Найдена новая версия: v{target_ver} (текущая: v{local_ver}).");
    }

    emit_progress(args.silent, 22, "Сравнение SHA-256 файлов...");
    emit_cb(
        cb_ref,
        ProgressEvent::step(
            "diff_sha",
            StepState::Active,
            24,
            "Сравнение локальных файлов по SHA-256...",
        ),
    );

    let cached_shas = load_cached_config_shas(&args.base_dir);
    let plan = plan_manifest_diff(&args.base_dir, &manifest.files, &cached_shas, args.full);
    if plan.changed.is_empty() {
        emit_progress(args.silent, 100, &format!("Актуальная версия v{local_ver}"));
        emit_done(args.silent, &local_ver);
        emit_cb(
            cb_ref,
            ProgressEvent::step(
                "diff_sha",
                StepState::Done,
                100,
                "Все локальные файлы уже совпадают с релизом",
            ),
        );
        if !args.silent {
            safe_println!("Все файлы уже совпадают с релизом.");
        }
        return UpdateOutcome {
            exit_code: 0,
            version: local_ver,
            up_to_date: true,
            ..Default::default()
        };
    }

    let work_dir = updater_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("work");
    let _ = fs::remove_dir_all(&work_dir);
    let stage_dir = work_dir.join("delta");
    let stage_payload = stage_dir.join("payload");
    if fs::create_dir_all(&stage_payload).is_err() {
        let msg = "Не удалось создать рабочую папку обновления".to_string();
        emit_error(args.silent, &msg);
        return UpdateOutcome {
            exit_code: 1,
            version: target_ver,
            error: Some(msg),
            ..Default::default()
        };
    }

    let mode_note = if plan.needs_admin {
        format!(
            "Изменено файлов: {} (полное обновление службы с UAC)",
            plan.changed.len()
        )
    } else {
        format!(
            "Изменено файлов: {} (горячее обновление UI без разрыва VPN)",
            plan.changed.len()
        )
    };
    emit_cb(
        cb_ref,
        ProgressEvent::step("diff_sha", StepState::Done, 34, &mode_note),
    );
    let kb = plan.total_bytes.div_ceil(1024).max(1);
    emit_progress(
        args.silent,
        38,
        &format!("Загрузка {} файл(ов), ~{kb} КБ...", plan.changed.len()),
    );
    emit_cb(
        cb_ref,
        ProgressEvent::step(
            "download",
            StepState::Active,
            36,
            format!(
                "Загрузка дельты: {} файл(ов), ~{kb} КБ...",
                plan.changed.len()
            ),
        )
        .with_transfer(0, plan.total_bytes, 0, plan.changed.len()),
    );
    if !args.silent {
        safe_println!(
            "[1/2] Инкрементальное обновление: {} файл(ов), ~{kb} КБ...",
            plan.changed.len()
        );
    }

    let asset_base = asset_download_base_url(args, &manifest);
    if let Err(e) = download_files_parallel(
        &clients,
        &asset_base,
        &plan.changed,
        &stage_payload,
        args.silent,
        plan.total_bytes,
        "download",
        36,
        38,
        cb_ref,
    )
    .await
    {
        let _ = fs::remove_dir_all(&work_dir);
        let red = redact_sensitive_text(&e, None);
        emit_error(args.silent, &red);
        safe_eprintln!("[ОШИБКА] {red}");
        emit_cb(
            cb_ref,
            ProgressEvent::step("download", StepState::Error, 36, &red),
        );
        return UpdateOutcome {
            exit_code: 1,
            version: target_ver,
            error: Some(red),
            ..Default::default()
        };
    }

    emit_progress(args.silent, 82, "Проверка целостности SHA-256...");
    emit_cb(
        cb_ref,
        ProgressEvent::step(
            "download",
            StepState::Done,
            76,
            format!("Загружено и проверено файлов: {}", plan.changed.len()),
        ),
    );
    unblock_tree(&stage_dir);

    let user_opts = InstallUserOptions {
        is_update: true,
        create_desktop_shortcut: !args.no_desktop_shortcut,
        enable_autostart: !args.no_autostart,
        no_launch,
    };

    if !plan.needs_admin {
        match apply_hot_ui_files(
            &stage_payload,
            &args.base_dir,
            &plan.changed,
            args.silent,
            no_launch,
            cb_ref,
        ) {
            Ok(()) => {
                let _ = fs::remove_dir_all(&work_dir);
                let ver = read_local_version(&args.base_dir);
                emit_progress(args.silent, 100, &format!("Обновлено до v{ver}"));
                emit_done(args.silent, &ver);
                if !args.silent {
                    safe_println!("ГОТОВО! Быстро обновлено до v{ver} (без разрыва VPN).");
                }
                return UpdateOutcome {
                    exit_code: 0,
                    version: ver,
                    hot_ui: true,
                    ..Default::default()
                };
            }
            Err(e) => {
                if !args.silent {
                    safe_println!("Не удалось применить без UAC ({e}), запрашиваю UAC...");
                }
            }
        }
    }

    let (rc, uac_cancelled, err) = apply_elevated_stage(
        &stage_dir,
        &args.base_dir,
        args.silent,
        &user_opts,
        cb_ref,
        true,
    );
    let _ = fs::remove_dir_all(&work_dir);
    if rc == 0 {
        let ver = read_local_version(&args.base_dir);
        emit_progress(args.silent, 100, &format!("Обновлено до v{ver}"));
        emit_done(args.silent, &ver);
        return UpdateOutcome {
            exit_code: 0,
            version: ver,
            ..Default::default()
        };
    }
    UpdateOutcome {
        exit_code: rc,
        version: target_ver,
        uac_cancelled,
        error: err.map(|m| redact_sensitive_text(&m, None)),
        ..Default::default()
    }
}

/// Executes `UnityMeshSetup.exe install` (offline `--stage-dir` or `--online` from public GitHub Releases).
pub async fn run_install(args: &SetupArgs) -> i32 {
    let user_opts = InstallUserOptions {
        is_update: args.is_update,
        create_desktop_shortcut: !args.no_desktop_shortcut,
        enable_autostart: !args.no_autostart,
        no_launch: args.no_launch,
    };
    run_install_with_progress(args, &user_opts, None)
        .await
        .exit_code
}

pub async fn run_install_with_progress(
    args: &SetupArgs,
    user_opts: &InstallUserOptions,
    cb: Option<ProgressCallback>,
) -> InstallOutcome {
    let cb_ref = cb.as_ref();
    if args.online {
        let manifest_base = release_download_base_url(
            &args.repo,
            args.tag.as_deref(),
            args.release_base_url.as_deref(),
        );
        emit_cb(
            cb_ref,
            ProgressEvent::step(
                "prepare",
                StepState::Active,
                6,
                format!("Получение manifest.json ({})...", args.repo),
            ),
        );

        let clients = build_http_clients(false, false);
        let setup_work = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("UnityMeshVPN-Setup");
        let cache_dir = setup_work.join("cache");
        let stage_dir = setup_work.join(if args.dry_run { "dry_stage" } else { "stage" });
        let stage_payload = stage_dir.join("payload");
        let _ = fs::remove_dir_all(&stage_dir);
        if fs::create_dir_all(&cache_dir).is_err() || fs::create_dir_all(&stage_payload).is_err() {
            let msg = "Не удалось создать временную папку установки.".to_string();
            safe_eprintln!("[ОШИБКА] {msg}");
            return InstallOutcome {
                exit_code: 1,
                error: Some(msg),
                ..Default::default()
            };
        }

        safe_println!(
            "[1/4] Загрузка манифеста публичного релиза ({})...",
            args.repo
        );
        match fetch_release_manifest(&clients, &manifest_base).await {
            Ok(manifest) => {
                let asset_base = asset_download_base_url(args, &manifest);
                let deployable: Vec<ChangedFile> = manifest
                    .files
                    .iter()
                    .map(|e| ChangedFile {
                        manifest_path: e.path.clone(),
                        rel_path: e.path.replace('/', "\\"),
                        asset: e.asset.clone(),
                        sha256: e.sha256.clone(),
                        size: e.size,
                    })
                    .collect();

                let mut missing = Vec::new();
                let mut reused_count = 0usize;
                let mut dl_bytes = 0u64;
                for item in &deployable {
                    let dst = stage_payload.join(&item.rel_path);
                    if let Some(p) = dst.parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    let mut matched = None;
                    if !args.no_local_reuse {
                        for cand in [
                            args.base_dir.join(&item.rel_path),
                            cache_dir.join(&item.sha256),
                        ] {
                            if cand.is_file()
                                && sha256_file(&cand)
                                    .is_ok_and(|s| s.eq_ignore_ascii_case(&item.sha256))
                            {
                                matched = Some(cand);
                                break;
                            }
                        }
                    }
                    if let Some(src) = matched {
                        if fs::copy(&src, &dst).is_ok() {
                            reused_count += 1;
                        } else {
                            dl_bytes = dl_bytes.saturating_add(item.size);
                            missing.push(item.clone());
                        }
                    } else {
                        dl_bytes = dl_bytes.saturating_add(item.size);
                        missing.push(item.clone());
                    }
                }
                safe_println!(
                    "[2/4] Подготовка {} файлов (переиспользовано: {}, скачать: {}, ~{:.1} МБ)...",
                    deployable.len(),
                    reused_count,
                    missing.len(),
                    dl_bytes as f64 / 1_048_576.0
                );
                if args.dry_run {
                    safe_println!(
                        "DRY_RUN_OK version={} files={} reused={} downloaded={}",
                        manifest.version,
                        deployable.len(),
                        reused_count,
                        missing.len()
                    );
                    let _ = fs::remove_dir_all(&stage_dir);
                    return InstallOutcome {
                        exit_code: 0,
                        version: manifest.version,
                        ..Default::default()
                    };
                }
                if !missing.is_empty() {
                    if let Err(e) = download_files_parallel(
                        &clients,
                        &asset_base,
                        &missing,
                        &stage_payload,
                        args.silent,
                        dl_bytes,
                        "prepare",
                        8,
                        12,
                        cb_ref,
                    )
                    .await
                    {
                        let red = redact_sensitive_text(&e, None);
                        safe_eprintln!("[ОШИБКА] {red}");
                        emit_cb(
                            cb_ref,
                            ProgressEvent::step("prepare", StepState::Error, 10, &red),
                        );
                        let _ = fs::remove_dir_all(&stage_dir);
                        return InstallOutcome {
                            exit_code: 1,
                            error: Some(red),
                            ..Default::default()
                        };
                    }
                    for m in &missing {
                        if m.size >= 1_048_576 {
                            let cpath = cache_dir.join(&m.sha256);
                            if !cpath.is_file() {
                                let _ = fs::copy(stage_payload.join(&m.rel_path), &cpath);
                            }
                        }
                    }
                }
                emit_cb(
                    cb_ref,
                    ProgressEvent::step(
                        "prepare",
                        StepState::Done,
                        20,
                        format!("Подготовлено файлов: {}", deployable.len()),
                    )
                    .with_remote_version(&manifest.version),
                );
                let (rc, uac_cancelled, err) = apply_elevated_stage(
                    &stage_dir,
                    &args.base_dir,
                    args.silent,
                    user_opts,
                    cb_ref,
                    false,
                );
                let _ = fs::remove_dir_all(&stage_dir);
                return InstallOutcome {
                    exit_code: rc,
                    version: read_local_version(&args.base_dir),
                    uac_cancelled,
                    error: err.map(|m| redact_sensitive_text(&m, None)),
                };
            }
            Err(FetchErr::NotFound) => {
                emit_cb(
                    cb_ref,
                    ProgressEvent::step(
                        "prepare",
                        StepState::Active,
                        12,
                        "manifest.json не найден — загрузка UnityMeshVPN.zip...",
                    ),
                );
                match download_release_zip_fallback(&clients, &manifest_base, &setup_work).await {
                    Ok(zip_root) => {
                        if args.dry_run {
                            safe_println!("DRY_RUN_OK fallbackZip=true");
                            let _ = fs::remove_dir_all(&setup_work);
                            return InstallOutcome {
                                exit_code: 0,
                                ..Default::default()
                            };
                        }
                        emit_cb(
                            cb_ref,
                            ProgressEvent::step(
                                "prepare",
                                StepState::Done,
                                20,
                                "Файлы загружены из UnityMeshVPN.zip",
                            ),
                        );
                        let (rc, uac_cancelled, err) = apply_elevated_stage(
                            &zip_root,
                            &args.base_dir,
                            args.silent,
                            user_opts,
                            cb_ref,
                            false,
                        );
                        let _ = fs::remove_dir_all(&setup_work);
                        return InstallOutcome {
                            exit_code: rc,
                            version: read_local_version(&args.base_dir),
                            uac_cancelled,
                            error: err.map(|m| redact_sensitive_text(&m, None)),
                        };
                    }
                    Err(ze) => {
                        let red = redact_sensitive_text(&ze, None);
                        safe_eprintln!("[ОШИБКА] {red}");
                        emit_cb(
                            cb_ref,
                            ProgressEvent::step("prepare", StepState::Error, 10, &red),
                        );
                        return InstallOutcome {
                            exit_code: 1,
                            error: Some(red),
                            ..Default::default()
                        };
                    }
                }
            }
            Err(err) => {
                let msg = err.user_message("получить список файлов релиза");
                safe_eprintln!("[ОШИБКА] {msg}");
                emit_cb(
                    cb_ref,
                    ProgressEvent::step("prepare", StepState::Error, 10, &msg),
                );
                return InstallOutcome {
                    exit_code: 1,
                    error: Some(msg),
                    ..Default::default()
                };
            }
        }
    }

    // Offline install from --stage-dir (or parent directory of current exe)
    emit_cb(
        cb_ref,
        ProgressEvent::step(
            "prepare",
            StepState::Active,
            10,
            "Проверка локального пакета установки...",
        ),
    );
    let stage_root = match &args.stage_dir {
        Some(p) => p.clone(),
        None => {
            let exe = std::env::current_exe().unwrap_or_default();
            let exe_dir = exe.parent().unwrap_or_else(|| Path::new("."));
            if exe_dir
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("payload"))
            {
                exe_dir.parent().unwrap_or(exe_dir).to_path_buf()
            } else {
                exe_dir.to_path_buf()
            }
        }
    };

    let payload_check = if stage_root.join("payload").is_dir() {
        stage_root.join("payload").join("UnityMeshVPN.exe")
    } else {
        stage_root.join("UnityMeshVPN.exe")
    };
    if !payload_check.is_file() {
        let msg = format!(
            "Не найден payload\\UnityMeshVPN.exe в {}",
            stage_root.display()
        );
        safe_eprintln!("[ОШИБКА] {msg}");
        emit_cb(
            cb_ref,
            ProgressEvent::step("prepare", StepState::Error, 10, &msg),
        );
        return InstallOutcome {
            exit_code: 1,
            error: Some(msg),
            ..Default::default()
        };
    }
    if args.dry_run {
        safe_println!(
            "DRY_RUN_OK offline stage={} base={}",
            stage_root.display(),
            args.base_dir.display()
        );
        return InstallOutcome {
            exit_code: 0,
            ..Default::default()
        };
    }

    emit_cb(
        cb_ref,
        ProgressEvent::step(
            "prepare",
            StepState::Done,
            20,
            "Локальный пакет проверен и готов",
        ),
    );
    let (rc, uac_cancelled, err) = apply_elevated_stage(
        &stage_root,
        &args.base_dir,
        args.silent,
        user_opts,
        cb_ref,
        false,
    );
    InstallOutcome {
        exit_code: rc,
        version: read_local_version(&args.base_dir),
        uac_cancelled,
        error: err,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_release_server(
        routes: HashMap<String, Vec<u8>>,
        support_range: bool,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let routes = Arc::new(routes);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let Ok(n) = sock.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut lines = req.lines();
                    let first = lines.next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let _method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    let range_hdr = lines.find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("range") {
                            Some(v.trim().to_string())
                        } else {
                            None
                        }
                    });

                    let Some(body) = routes.get(path) else {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                        return;
                    };

                    if support_range {
                        if let Some(rv) =
                            range_hdr.as_deref().and_then(|s| s.strip_prefix("bytes="))
                        {
                            if let Some((a, b)) = rv.split_once('-') {
                                if let (Ok(start), Ok(end)) =
                                    (a.parse::<usize>(), b.parse::<usize>())
                                {
                                    if start <= end && end < body.len() {
                                        let slice = &body[start..=end];
                                        let hdr = format!(
                                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                            body.len(),
                                            slice.len()
                                        );
                                        let _ = sock.write_all(hdr.as_bytes()).await;
                                        let _ = sock.write_all(slice).await;
                                        return;
                                    }
                                }
                            }
                        }
                    }

                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                });
            }
        });
        (base_url, handle)
    }

    #[test]
    fn pack_release_and_incremental_sha256_diff_hot_ui_vs_uac_and_geodata_skip() {
        let tmp = tempfile::tempdir().unwrap();
        let stage = tmp.path().join("stage");
        let payload = stage.join("payload");
        fs::create_dir_all(payload.join("bin")).unwrap();
        fs::create_dir_all(payload.join("src")).unwrap();
        fs::write(payload.join("UnityMeshVPN.exe"), b"new_gui").unwrap();
        fs::write(payload.join("UnityMeshService.exe"), b"same_svc").unwrap();
        fs::write(payload.join("version.txt"), b"3.21.0").unwrap();
        fs::write(payload.join("bin").join("geoip.dat"), vec![1u8; 700_000]).unwrap();
        fs::write(payload.join("install-admin.cmd"), b"@echo off").unwrap();
        fs::write(payload.join("src").join("old.cs"), b"legacy").unwrap();

        let out_dir = tmp.path().join("release");
        let manifest = pack_release_assets(&stage, &out_dir).unwrap();
        assert_eq!(manifest.version, "3.21.0");
        assert_eq!(manifest.tag.as_deref(), Some("v3.21.0"));
        assert_eq!(manifest.files.len(), 4);
        assert!(out_dir.join("manifest.json").is_file());
        assert!(out_dir.join("geoip.dat").is_file());
        assert!(!out_dir.join("install-admin.cmd").exists());
        assert!(!out_dir.join("old.cs").exists());

        // Local base with old GUI + same service + geodata-lastcheck
        let base = tmp.path().join("base");
        fs::create_dir_all(base.join("bin")).unwrap();
        fs::write(base.join("UnityMeshVPN.exe"), b"old_gui").unwrap();
        fs::write(base.join("UnityMeshService.exe"), b"same_svc").unwrap();
        fs::write(base.join("version.txt"), b"3.20.2").unwrap();
        fs::write(base.join("geodata-lastcheck.txt"), b"2026-12-25").unwrap();
        fs::write(base.join("bin").join("geoip.dat"), vec![0u8; 600_000]).unwrap();

        let plan = plan_manifest_diff(&base, &manifest.files, &HashMap::new(), false);
        assert!(!plan.needs_admin);
        assert_eq!(plan.changed.len(), 2);
        assert!(plan
            .changed
            .iter()
            .any(|c| c.manifest_path == "UnityMeshVPN.exe"));
        assert!(plan
            .changed
            .iter()
            .any(|c| c.manifest_path == "version.txt"));

        // Service changed -> needs_admin = true
        let mut files_svc = manifest.files.clone();
        files_svc
            .iter_mut()
            .find(|f| f.path == "UnityMeshService.exe")
            .unwrap()
            .sha256 = sha256_bytes(b"newer_svc");
        let plan2 = plan_manifest_diff(&base, &files_svc, &HashMap::new(), false);
        assert!(plan2.needs_admin);
        assert_eq!(plan2.changed.len(), 3);

        // UnityMeshSetup.exe changed -> needs_admin = true
        let mut files_setup = manifest.files.clone();
        files_setup.push(ReleaseFileEntry {
            path: "UnityMeshSetup.exe".to_string(),
            asset: "UnityMeshSetup.exe".to_string(),
            sha256: sha256_bytes(b"newer_setup"),
            size: 11,
        });
        let plan3 = plan_manifest_diff(&base, &files_setup, &HashMap::new(), false);
        assert!(plan3.needs_admin);
    }

    #[test]
    fn manifest_validation_rejects_traversal_bad_asset_and_batch_files() {
        let valid_sha = sha256_bytes(b"ok");
        let base_entry = ReleaseFileEntry {
            path: "UnityMeshVPN.exe".to_string(),
            asset: "UnityMeshVPN.exe".to_string(),
            sha256: valid_sha.clone(),
            size: 2,
        };
        assert!(validate_manifest_entry(&base_entry).is_ok());

        for bad_path in [
            "../evil.exe",
            "/abs.exe",
            "bin/../../escape.exe",
            "C:/Windows/cmd.exe",
            "install-admin.cmd",
            "setup.bat",
            "run.ps1",
            "src/a.cs",
            "lib/a.ps1",
        ] {
            let mut e = base_entry.clone();
            e.path = bad_path.to_string();
            assert!(
                validate_manifest_entry(&e).is_err(),
                "expected reject for path {bad_path}"
            );
        }

        for bad_asset in [
            "sub/a.exe",
            r"sub\a.exe",
            "..exe",
            "a.exe?x=1",
            "bad name.exe",
        ] {
            let mut e = base_entry.clone();
            e.asset = bad_asset.to_string();
            assert!(
                validate_manifest_entry(&e).is_err(),
                "expected reject for asset {bad_asset}"
            );
        }

        let mut bad_sha = base_entry.clone();
        bad_sha.sha256 = "not-a-sha256".to_string();
        assert!(validate_manifest_entry(&bad_sha).is_err());

        let mut zero_size = base_entry;
        zero_size.size = 0;
        assert!(validate_manifest_entry(&zero_size).is_err());
    }

    #[tokio::test]
    async fn mock_release_server_check_only_and_online_dry_run_without_api_or_token() {
        let tmp = tempfile::tempdir().unwrap();
        let big_data = vec![0x5Au8; 4 * 1024 * 1024 + 123];
        let small_data = b"unitymesh-small-file".to_vec();
        let manifest = ReleaseManifest {
            schema: 1,
            version: "3.21.0".to_string(),
            tag: Some("v3.21.0".to_string()),
            files: vec![
                ReleaseFileEntry {
                    path: "bin/big.bin".to_string(),
                    asset: "big.bin".to_string(),
                    sha256: sha256_bytes(&big_data),
                    size: big_data.len() as u64,
                },
                ReleaseFileEntry {
                    path: "small.txt".to_string(),
                    asset: "small.txt".to_string(),
                    sha256: sha256_bytes(&small_data),
                    size: small_data.len() as u64,
                },
            ],
        };
        let mut routes = HashMap::new();
        routes.insert(
            "/manifest.json".to_string(),
            serde_json::to_vec(&manifest).unwrap(),
        );
        routes.insert("/big.bin".to_string(), big_data.clone());
        routes.insert("/small.txt".to_string(), small_data.clone());

        let (base_url, srv) = spawn_mock_release_server(routes, true).await;

        // check-only: older local version -> exit 10
        let base_old = tmp.path().join("base_old");
        fs::create_dir_all(&base_old).unwrap();
        fs::write(base_old.join("version.txt"), b"3.20.2").unwrap();
        let args_upd = SetupArgs {
            base_dir: base_old.clone(),
            check_only: true,
            release_base_url: Some(base_url.clone()),
            ..Default::default()
        };
        let out_upd = run_update_with_progress(&args_upd, None, true).await;
        assert_eq!(out_upd.exit_code, 10);
        assert_eq!(out_upd.version, "3.21.0");

        // check-only: equal local version -> exit 0
        fs::write(base_old.join("version.txt"), b"3.21.0").unwrap();
        let out_same = run_update_with_progress(&args_upd, None, true).await;
        assert_eq!(out_same.exit_code, 0);
        assert!(out_same.up_to_date);

        // online install --dry-run
        let args_inst = SetupArgs {
            base_dir: tmp.path().join("fresh"),
            online: true,
            dry_run: true,
            release_base_url: Some(base_url.clone()),
            ..Default::default()
        };
        let out_inst =
            run_install_with_progress(&args_inst, &InstallUserOptions::default(), None).await;
        assert_eq!(out_inst.exit_code, 0);
        assert_eq!(out_inst.version, "3.21.0");

        // Range 206 download + SHA-256 verification
        let clients = build_http_clients(false, false);
        let dl_big = tmp.path().join("big_dl.bin");
        let item_big = ChangedFile {
            manifest_path: "bin/big.bin".to_string(),
            rel_path: r"bin\big.bin".to_string(),
            asset: "big.bin".to_string(),
            sha256: sha256_bytes(&big_data),
            size: big_data.len() as u64,
        };
        let ctr = Arc::new(AtomicU64::new(0));
        download_single_verified(&clients, &base_url, &item_big, &dl_big, ctr.clone())
            .await
            .unwrap();
        assert_eq!(fs::read(&dl_big).unwrap().len(), big_data.len());
        assert_eq!(ctr.load(Ordering::Relaxed), big_data.len() as u64);

        // SHA-256 mismatch must be rejected
        let bad_item = ChangedFile {
            manifest_path: "small.txt".to_string(),
            rel_path: "small.txt".to_string(),
            asset: "small.txt".to_string(),
            sha256: "0".repeat(64),
            size: small_data.len() as u64,
        };
        let dl_bad = tmp.path().join("bad.txt");
        assert!(
            download_single_verified(&clients, &base_url, &bad_item, &dl_bad, ctr)
                .await
                .is_err()
        );
        assert!(!dl_bad.exists());

        srv.abort();
    }

    #[test]
    fn latest_redirect_location_parser_extracts_version_without_api() {
        assert_eq!(
            parse_version_from_release_location(
                "https://github.com/SellfC/UnityMesh/releases/tag/v3.21.4"
            )
            .as_deref(),
            Some("3.21.4")
        );
        assert_eq!(
            parse_version_from_release_location(
                "https://github.com/SellfC/UnityMesh/releases/tag/3.22.0?ref=x"
            )
            .as_deref(),
            Some("3.22.0")
        );
        assert_eq!(
            parse_version_from_release_location("https://github.com/SellfC/UnityMesh/releases"),
            None
        );
        assert_eq!(
            release_download_base_url("SellfC/UnityMesh", None, None),
            "https://github.com/SellfC/UnityMesh/releases/latest/download"
        );
        assert_eq!(
            release_download_base_url("SellfC/UnityMesh", Some("v3.21.0"), None),
            "https://github.com/SellfC/UnityMesh/releases/download/v3.21.0"
        );
        assert_eq!(
            release_download_base_url("SellfC/UnityMesh", None, Some("http://127.0.0.1:9999/")),
            "http://127.0.0.1:9999"
        );
    }

    #[test]
    fn zip_extraction_blocks_zip_slip_and_finds_payload_root() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("test.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("repo-main/payload/UnityMeshVPN.exe", opts)
                .unwrap();
            zw.write_all(b"MZ_FAKE").unwrap();
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        let out_dir = tmp.path().join("extracted");
        let root = extract_zip_safe(&zip_path, &out_dir).unwrap();
        assert!(root.join("payload").join("UnityMeshVPN.exe").is_file());
        assert!(!tmp.path().join("escape.txt").exists());
    }

    #[tokio::test]
    async fn range_206_partial_failure_rolls_back_counter_before_single_stream_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let big_data = vec![0x3Cu8; 4 * 1024 * 1024 + 512];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let body_arc = Arc::new(big_data.clone());

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let body_arc = body_arc.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let Ok(n) = sock.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let range_hdr = req.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("range") {
                            Some(v.trim().to_string())
                        } else {
                            None
                        }
                    });
                    if let Some(rv) = range_hdr.as_deref().and_then(|s| s.strip_prefix("bytes=")) {
                        if let Some((a, b)) = rv.split_once('-') {
                            if let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>()) {
                                // Succeed for the first chunk (start == 0), fail subsequent chunks
                                // with HTTP 500 so JoinSet shutdown + rollback path runs deterministically.
                                if start == 0 && end < body_arc.len() {
                                    let slice = &body_arc[start..=end];
                                    let hdr = format!(
                                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        body_arc.len(),
                                        slice.len()
                                    );
                                    let _ = sock.write_all(hdr.as_bytes()).await;
                                    let _ = sock.write_all(slice).await;
                                } else {
                                    let _ = sock
                                        .write_all(
                                            b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                        )
                                        .await;
                                }
                                return;
                            }
                        }
                    }
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body_arc.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body_arc).await;
                });
            }
        });

        let clients = build_http_clients(false, false);
        let item = ChangedFile {
            manifest_path: "bin/big.bin".to_string(),
            rel_path: r"bin\big.bin".to_string(),
            asset: "big.bin".to_string(),
            sha256: sha256_bytes(&big_data),
            size: big_data.len() as u64,
        };
        let dl = tmp.path().join("big.bin");
        let ctr = Arc::new(AtomicU64::new(0));
        download_single_verified(&clients, &base_url, &item, &dl, ctr.clone())
            .await
            .expect("single-stream fallback must succeed");
        assert_eq!(fs::read(&dl).unwrap().len(), big_data.len());
        assert_eq!(
            ctr.load(Ordering::Relaxed),
            big_data.len() as u64,
            "rolled-back chunk counter must match exact file size without double-counting"
        );
        srv.abort();
    }

    #[test]
    fn child_apply_event_normalizes_done_to_active() {
        let mut ev = ProgressEvent::step("service", StepState::Done, 100, "Служба запущена");
        normalize_child_apply_event(&mut ev);
        assert_eq!(ev.step, "apply");
        assert_eq!(ev.pct, 96);
        assert_eq!(ev.state, StepState::Active);

        let mut err_ev = ProgressEvent::step("service", StepState::Error, 50, "Ошибка");
        normalize_child_apply_event(&mut err_ev);
        assert_eq!(err_ev.state, StepState::Error);
    }
}
