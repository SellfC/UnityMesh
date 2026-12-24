use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::tempdir;
use unitymesh_core::atomic_io::save_state_file;
use unitymesh_core::client_helpers::sha256_file;
use unitymesh_core::domains::{build_pac_script, RU_BYPASS_DOMAINS};
use unitymesh_core::models::DaemonState;
use unitymesh_core::uri::parse_subscription_uri;
use unitymesh_core::xray::{build_xray_runtime_config, XrayRuntimeParams};
use unitymesh_gui::daemon_client::{DaemonClient, DaemonClientConfig};
use unitymesh_gui::theme::{
    COL_BG_CARD, COL_BG_ROOT, COL_SAGE, COL_TEXT_PRIMARY, SETTINGS_EASTER_EGG_NOTE,
};
use unitymesh_gui::GUI_VERSION;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
}

struct ChildGuard(Option<Child>);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn pick_ephemeral_port() -> u16 {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    l.local_addr().expect("local addr").port()
}

fn rva_to_offset(rva: u32, sections: &[(u32, u32, u32, u32)]) -> Option<usize> {
    for &(vsize, vaddr, raw_size, raw_ptr) in sections {
        let span = vsize.max(raw_size);
        if rva >= vaddr && rva < vaddr.saturating_add(span) {
            return Some((raw_ptr + (rva - vaddr)) as usize);
        }
    }
    None
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn parse_pe64_imports(path: &Path) -> Result<(u16, u16, u16, Vec<String>), String> {
    let data = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if data.len() < 0x100 || &data[0..2] != b"MZ" {
        return Err(format!("{}: missing MZ header", path.display()));
    }
    let pe_off = read_u32_le(&data, 0x3C).ok_or("missing e_lfanew")? as usize;
    if data.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        return Err(format!("{}: missing PE signature", path.display()));
    }
    let machine = read_u16_le(&data, pe_off + 4).ok_or("missing machine")?;
    let num_sections = read_u16_le(&data, pe_off + 6).ok_or("missing num_sections")? as usize;
    let opt_size = read_u16_le(&data, pe_off + 20).ok_or("missing opt_size")? as usize;
    let opt_off = pe_off + 24;
    let magic = read_u16_le(&data, opt_off).ok_or("missing opt magic")?;
    if magic != 0x020B {
        return Err(format!(
            "{}: expected PE32+ (0x20B), got 0x{magic:04X}",
            path.display()
        ));
    }
    // OptionalHeader.Subsystem is at opt_off + 68 (2 = WINDOWS_GUI, 3 = WINDOWS_CUI)
    let subsystem = read_u16_le(&data, opt_off + 68).ok_or("missing subsystem")?;

    // PE32+ DataDirectory[1] (Import Directory) is at opt_off + 112 + 8 = opt_off + 120
    let import_rva = read_u32_le(&data, opt_off + 120).ok_or("missing import RVA")?;
    let sec_off = opt_off + opt_size;
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let base = sec_off + i * 40;
        let vsize = read_u32_le(&data, base + 8).ok_or("section vsize")?;
        let vaddr = read_u32_le(&data, base + 12).ok_or("section vaddr")?;
        let raw_size = read_u32_le(&data, base + 16).ok_or("section raw_size")?;
        let raw_ptr = read_u32_le(&data, base + 20).ok_or("section raw_ptr")?;
        sections.push((vsize, vaddr, raw_size, raw_ptr));
    }

    let mut dlls = Vec::new();
    if import_rva != 0 {
        let mut desc_off =
            rva_to_offset(import_rva, &sections).ok_or("import RVA not in any section")?;
        loop {
            let name_rva = read_u32_le(&data, desc_off + 12).unwrap_or(0);
            let first_thunk = read_u32_le(&data, desc_off + 16).unwrap_or(0);
            if name_rva == 0 && first_thunk == 0 {
                break;
            }
            if let Some(noff) = rva_to_offset(name_rva, &sections) {
                let mut end = noff;
                while end < data.len() && data[end] != 0 {
                    end += 1;
                }
                let dll = String::from_utf8_lossy(&data[noff..end]).to_ascii_lowercase();
                if !dll.is_empty() {
                    dlls.push(dll);
                }
            }
            desc_off += 20;
            if desc_off + 20 > data.len() {
                break;
            }
        }
    }
    Ok((machine, magic, subsystem, dlls))
}

fn is_allowed_windows_system_dll(dll: &str) -> bool {
    const ALLOWLIST: &[&str] = &[
        "kernel32.dll",
        "user32.dll",
        "gdi32.dll",
        "advapi32.dll",
        "shell32.dll",
        "ole32.dll",
        "oleaut32.dll",
        "comdlg32.dll",
        "comctl32.dll",
        "dwmapi.dll",
        "d2d1.dll",
        "dwrite.dll",
        "winhttp.dll",
        "ws2_32.dll",
        "bcrypt.dll",
        "bcryptprimitives.dll",
        "ntdll.dll",
        "crypt32.dll",
        "secur32.dll",
        "ncrypt.dll",
        "iphlpapi.dll",
        "dnsapi.dll",
        "shlwapi.dll",
        "uxtheme.dll",
        "rpcrt4.dll",
        "userenv.dll",
        "propsys.dll",
        "netapi32.dll",
        "version.dll",
        "msvcrt.dll",
        "ucrtbase.dll",
        "winmm.dll",
        "powrprof.dll",
        "sechost.dll",
        "imm32.dll",
        "msimg32.dll",
    ];
    ALLOWLIST.contains(&dll) || dll.starts_with("api-ms-win-") || dll.starts_with("ext-ms-win-")
}

#[test]
fn version_txt_has_no_bom_or_newlines_and_matches_crate_versions() {
    let root = repo_root();
    let vpath = root.join("payload").join("version.txt");
    let raw = fs::read(&vpath).expect("read payload/version.txt");
    assert!(
        !(raw.len() >= 3 && raw[0] == 0xEF && raw[1] == 0xBB && raw[2] == 0xBF),
        "payload/version.txt MUST NOT have a UTF-8 BOM"
    );
    assert!(
        !raw.contains(&b'\r') && !raw.contains(&b'\n'),
        "payload/version.txt MUST NOT contain CR or LF"
    );
    let text = String::from_utf8(raw).expect("valid UTF-8 version.txt");
    let parts: Vec<&str> = text.split('.').collect();
    assert_eq!(parts.len(), 3, "version.txt must be X.Y.Z, got {text:?}");
    for p in parts {
        assert!(
            !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()),
            "invalid semver component in version.txt: {text:?}"
        );
    }
    assert_eq!(
        text, GUI_VERSION,
        "GUI_VERSION must match payload/version.txt"
    );

    let svc_exe = root.join("payload").join("UnityMeshService.exe");
    let svc_ver = Command::new(&svc_exe)
        .arg("--version")
        .output()
        .expect("run UnityMeshService --version");
    assert!(svc_ver.status.success());
    assert!(
        String::from_utf8_lossy(&svc_ver.stdout).contains(&text),
        "UnityMeshService.exe --version must match payload/version.txt"
    );
}

#[test]
fn repository_contains_no_leaked_github_tokens_or_secrets() {
    let root = repo_root();
    let mut stack = vec![root.clone()];
    let mut scanned = 0usize;

    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                let low = name.to_ascii_lowercase();
                if matches!(low.as_str(), ".git" | "target" | "node_modules" | "bin") {
                    continue;
                }
                stack.push(p);
                continue;
            }
            // Never scan local gitignored private OnlineInstall.bat with user token
            if name.eq_ignore_ascii_case("UnityMeshVPN-OnlineInstall.bat")
                || name.eq_ignore_ascii_case("auth.token")
                || name.eq_ignore_ascii_case("state.json")
            {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(
                ext.as_str(),
                "rs" | "toml"
                    | "md"
                    | "bat"
                    | "cmd"
                    | "ps1"
                    | "cs"
                    | "json"
                    | "txt"
                    | "yml"
                    | "yaml"
            ) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            scanned += 1;
            // Detect real GitHub PATs (ghp_ + >=20 alnum, github_pat_ + >=20 alnum/_)
            let bytes = text.as_bytes();
            for (prefix, min_tail) in [("ghp_", 20usize), ("github_pat_", 20usize)] {
                let mut pos = 0usize;
                while let Some(rel) = text[pos..].find(prefix) {
                    let start = pos + rel + prefix.len();
                    let tail_len = bytes[start..]
                        .iter()
                        .take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_')
                        .count();
                    assert!(
                        tail_len < min_tail,
                        "Leaked GitHub token pattern ({prefix}...) found in {}",
                        p.display()
                    );
                    pos = start;
                }
            }
        }
    }
    assert!(
        scanned >= 15,
        "secret scanner should inspect repository text files"
    );
}

#[test]
fn preserved_settings_note_palette_and_zero_batch_wrappers_enforced() {
    assert_eq!(SETTINGS_EASTER_EGG_NOTE, "Арина иди нахуй");
    assert_eq!(COL_BG_ROOT, 0xFF181A1D);
    assert_eq!(COL_BG_CARD, 0xFF202327);
    assert_eq!(COL_SAGE, 0xFF7C9E89);
    assert_eq!(COL_TEXT_PRIMARY, 0xFFDEDAD2);

    let root = repo_root();
    // Explicitly assert all 5 legacy .bat/.cmd wrappers have been deleted.
    for removed in [
        "Setup-UnityMeshVPN.bat",
        "Uninstall-UnityMeshVPN.bat",
        "UnityMeshVPN-OnlineInstall.template.bat",
        "payload/install-admin.cmd",
        "payload/Uninstall-UnityMeshVPN.cmd",
    ] {
        assert!(
            !root.join(removed).exists(),
            "Legacy batch wrapper {removed} must be deleted (replaced by native GUI UnityMeshSetup.exe)"
        );
    }

    // Strict recursive walk: zero .bat or .cmd files anywhere in repo & payload/
    // (ignoring rust/target, .git, and gitignored local user UnityMeshVPN-OnlineInstall.bat).
    let mut stack = vec![root.clone()];
    let mut stray_batch = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                let low = name.to_ascii_lowercase();
                if matches!(low.as_str(), ".git" | "target" | "node_modules") {
                    continue;
                }
                stack.push(p);
                continue;
            }
            if name.eq_ignore_ascii_case("UnityMeshVPN-OnlineInstall.bat") {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "bat" | "cmd") {
                stray_batch.push(p);
            }
        }
    }
    assert!(
        stray_batch.is_empty(),
        "Repository and payload/ must contain ZERO .bat/.cmd wrappers, found: {stray_batch:?}"
    );

    // Assert zero GitHub REST API URLs remain in unitymesh-setup/src/.
    let mut setup_stack = vec![root.join("rust/crates/unitymesh-setup/src")];
    while let Some(dir) = setup_stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_dir() {
                setup_stack.push(p);
                continue;
            }
            if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                let txt = fs::read_to_string(&p).expect("read setup rs");
                assert!(
                    !txt.contains("api.github.com"),
                    "Found forbidden api.github.com reference in {}",
                    p.display()
                );
            }
        }
    }

    for rel_toml in [
        "rust/crates/unitymesh-gui/Cargo.toml",
        "rust/crates/unitymesh-setup/Cargo.toml",
    ] {
        let toml = fs::read_to_string(root.join(rel_toml))
            .unwrap_or_else(|e| panic!("read {rel_toml}: {e}"))
            .to_ascii_lowercase();
        assert!(
            !toml.contains("webview"),
            "{rel_toml} must not embed WebView2"
        );
        assert!(
            !toml.contains("chromium"),
            "{rel_toml} must not embed Chromium"
        );
    }
}

#[test]
fn pe64_and_system_only_dll_imports_for_all_three_binaries() {
    let root = repo_root();
    let payload = root.join("payload");
    for (exe, expect_gui_subsystem) in [
        ("UnityMeshService.exe", false),
        ("UnityMeshVPN.exe", true),
        ("UnityMeshSetup.exe", true),
    ] {
        let path = payload.join(exe);
        assert!(
            path.is_file(),
            "Release binary must be deployed at {}",
            path.display()
        );
        let (machine, magic, subsystem, dlls) =
            parse_pe64_imports(&path).unwrap_or_else(|e| panic!("PE parse failed: {e}"));
        assert_eq!(machine, 0x8664, "{exe} must be x86_64 (AMD64)");
        assert_eq!(magic, 0x020B, "{exe} must be PE32+ 64-bit");
        if expect_gui_subsystem {
            assert_eq!(
                subsystem, 2,
                "{exe} must use IMAGE_SUBSYSTEM_WINDOWS_GUI (2) to prevent console flash, got {subsystem}"
            );
        }
        assert!(!dlls.is_empty(), "{exe} should have import table");
        for dll in &dlls {
            assert!(
                !dll.contains("mscoree")
                    && !dll.contains("webview2")
                    && !dll.contains("libcef")
                    && !dll.contains("vcruntime"),
                "{exe} must NOT import forbidden runtime {dll}"
            );
            assert!(
                is_allowed_windows_system_dll(dll),
                "{exe} imports unexpected non-system DLL: {dll} (all imports: {dlls:?})"
            );
        }
    }
}

#[test]
fn ai_services_never_bypassed_to_direct_by_default() {
    let ai_domains = [
        "gemini.google.com",
        "chatgpt.com",
        "openai.com",
        "claude.ai",
        "anthropic.com",
        "notebooklm.google.com",
        "labs.google",
    ];
    for d in ai_domains {
        assert!(
            !RU_BYPASS_DOMAINS.iter().any(|b| b.eq_ignore_ascii_case(d)),
            "AI domain {d} MUST NEVER be in RU_BYPASS_DOMAINS"
        );
    }

    let pac = build_pac_script(10821, &[]);
    assert!(
        !pac.contains("dnsResolve"),
        "PAC script must never call dnsResolve (prevents DNS leaks/stalls)"
    );
    for d in ai_domains {
        assert!(
            !pac.contains(d),
            "PAC direct bypass list must not contain AI domain {d}"
        );
    }

    let node = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls#DE",
        "sub1",
    )
    .expect("parse sample node");
    let state = DaemonState {
        bypass_ru: true,
        ..Default::default()
    };
    let cfg = build_xray_runtime_config(&XrayRuntimeParams {
        vpn_on: true,
        state: &state,
        active_profile: Some(&node),
        local_dns_ip: "77.88.8.8",
        access_log_path: "none",
        has_geosite: true,
        has_geoip: true,
    })
    .expect("build xray config");
    let rules = cfg["routing"]["rules"]
        .as_array()
        .expect("routing rules array");
    let direct_domains: Vec<String> = rules
        .iter()
        .filter(|r| r["outboundTag"].as_str() == Some("direct"))
        .filter_map(|r| r["domain"].as_array())
        .flatten()
        .filter_map(|v| v.as_str().map(|s| s.to_ascii_lowercase()))
        .collect();
    for d in ai_domains {
        assert!(
            !direct_domains.iter().any(|entry| entry.contains(d)),
            "Xray direct rule must never bypass AI domain {d}"
        );
    }
}

#[test]
fn setup_binary_cli_self_check_and_dry_run_safety() {
    let root = repo_root();
    let setup_exe = root.join("payload").join("UnityMeshSetup.exe");
    assert!(setup_exe.is_file(), "payload/UnityMeshSetup.exe must exist");

    let ver_out = Command::new(&setup_exe)
        .arg("--version")
        .output()
        .expect("run UnityMeshSetup --version");
    assert!(ver_out.status.success());
    let ver_stdout = String::from_utf8_lossy(&ver_out.stdout);
    assert!(
        ver_stdout.contains(GUI_VERSION),
        "setup --version output mismatch: {ver_stdout}"
    );

    let sc_out = Command::new(&setup_exe)
        .arg("--self-check")
        .output()
        .expect("run UnityMeshSetup --self-check");
    assert!(sc_out.status.success());
    let sc_json: serde_json::Value =
        serde_json::from_slice(&sc_out.stdout).expect("valid self-check JSON");
    assert_eq!(sc_json["ok"], true);
    assert_eq!(sc_json["sddl_valid"], true);
    assert_eq!(sc_json["renderer"], "Direct2D/DirectWrite");

    let tmp = tempdir().expect("tempdir");
    // Exercise install --dry-run from a path with Cyrillic, spaces, and parentheses
    let paren_dir = tmp.path().join("Тест (1) Папка");
    let paren_payload = paren_dir.join("payload");
    fs::create_dir_all(&paren_payload).expect("create paren payload dir");
    fs::write(paren_payload.join("UnityMeshVPN.exe"), b"MZ").expect("write stub gui exe");
    let dry_inst = Command::new(&setup_exe)
        .args([
            "install",
            "--stage-dir",
            &paren_dir.to_string_lossy(),
            "--base-dir",
            &tmp.path().join("base").to_string_lossy(),
            "--dry-run",
            "--no-pause",
        ])
        .output()
        .expect("run install --dry-run on Cyrillic/parens path");
    assert!(
        dry_inst.status.success(),
        "install --dry-run failed: {}",
        String::from_utf8_lossy(&dry_inst.stderr)
    );
    assert!(String::from_utf8_lossy(&dry_inst.stdout).contains("DRY_RUN_OK"));

    let dry_uninst = Command::new(&setup_exe)
        .args([
            "uninstall",
            "--base-dir",
            &tmp.path().to_string_lossy(),
            "--dry-run",
            "--no-pause",
        ])
        .output()
        .expect("run uninstall --dry-run");
    assert!(dry_uninst.status.success());
    let uninst_out = String::from_utf8_lossy(&dry_uninst.stdout);
    assert!(
        uninst_out.contains("DRY_RUN uninstall"),
        "expected DRY_RUN uninstall output, got: {uninst_out}"
    );

    // Pack public GitHub Releases assets + manifest.json from payload/ and verify via local mock HTTP server
    let rel_dir = tmp.path().join("release_assets");
    let pack_out = Command::new(&setup_exe)
        .args([
            "pack-release",
            "--stage-dir",
            &root.to_string_lossy(),
            "--out-dir",
            &rel_dir.to_string_lossy(),
        ])
        .output()
        .expect("run pack-release");
    assert!(
        pack_out.status.success(),
        "pack-release failed: stdout={} stderr={}",
        String::from_utf8_lossy(&pack_out.stdout),
        String::from_utf8_lossy(&pack_out.stderr)
    );
    let manifest_bytes = fs::read(rel_dir.join("manifest.json")).expect("read manifest.json");
    let manifest_json: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).expect("parse manifest.json");
    assert_eq!(manifest_json["version"], GUI_VERSION);
    let files_arr = manifest_json["files"]
        .as_array()
        .expect("manifest files array");
    assert_eq!(
        files_arr.len(),
        12,
        "expected 12 flat payload release assets"
    );
    for entry in files_arr {
        let asset = entry["asset"].as_str().expect("asset name");
        let sha_exp = entry["sha256"].as_str().expect("sha256");
        let asset_path = rel_dir.join(asset);
        assert!(asset_path.is_file(), "missing packed asset {asset}");
        assert_eq!(
            sha256_file(&asset_path).expect("hash asset"),
            sha_exp,
            "SHA-256 mismatch for packed asset {asset}"
        );
    }

    // Serve manifest.json from a loopback mock server (zero GitHub API, zero tokens)
    let rel_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind mock rel server");
    let rel_port = rel_listener.local_addr().unwrap().port();
    let _ = rel_listener.set_nonblocking(true);
    let stop_rel = Arc::new(AtomicBool::new(false));
    let stop_rel_bg = Arc::clone(&stop_rel);
    let manifest_bg = manifest_bytes.clone();
    let rel_thread = thread::spawn(move || {
        let resp = [
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                manifest_bg.len()
            )
            .into_bytes(),
            manifest_bg,
        ]
        .concat();
        while !stop_rel_bg.load(Ordering::Relaxed) {
            if let Ok((mut s, _)) = rel_listener.accept() {
                let mut req = [0u8; 512];
                let _ = s.read(&mut req);
                let req_txt = String::from_utf8_lossy(&req);
                if req_txt.contains("/manifest.json") {
                    let _ = s.write_all(&resp);
                } else {
                    let _ = s.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
    });
    let rel_url = format!("http://127.0.0.1:{rel_port}");

    // 1) UP_TO_DATE (exit 0)
    let base_same = tmp.path().join("base_same");
    fs::create_dir_all(&base_same).expect("mkdir base_same");
    fs::write(base_same.join("version.txt"), GUI_VERSION).expect("write same version");
    let chk_same = Command::new(&setup_exe)
        .args([
            "update",
            "--check-only",
            "--release-base-url",
            &rel_url,
            "--base-dir",
            &base_same.to_string_lossy(),
        ])
        .output()
        .expect("run update --check-only same");
    assert_eq!(chk_same.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&chk_same.stdout)
            .contains(&format!("UP_TO_DATE|{GUI_VERSION}|{GUI_VERSION}")),
        "expected UP_TO_DATE, got: {}",
        String::from_utf8_lossy(&chk_same.stdout)
    );

    // 2) UPDATE_AVAILABLE (exit 10)
    let base_old = tmp.path().join("base_old");
    fs::create_dir_all(&base_old).expect("mkdir base_old");
    fs::write(base_old.join("version.txt"), "3.20.1").expect("write old version");
    let chk_old = Command::new(&setup_exe)
        .args([
            "update",
            "--check-only",
            "--release-base-url",
            &rel_url,
            "--base-dir",
            &base_old.to_string_lossy(),
        ])
        .output()
        .expect("run update --check-only older");
    assert_eq!(chk_old.status.code(), Some(10));
    assert!(
        String::from_utf8_lossy(&chk_old.stdout)
            .contains(&format!("UPDATE_AVAILABLE|3.20.1|{GUI_VERSION}")),
        "expected UPDATE_AVAILABLE, got: {}",
        String::from_utf8_lossy(&chk_old.stdout)
    );

    // 3) install --online --dry-run (no token!)
    let dry_online = Command::new(&setup_exe)
        .args([
            "install",
            "--online",
            "--dry-run",
            "--release-base-url",
            &rel_url,
            "--base-dir",
            &tmp.path().join("base_fresh").to_string_lossy(),
        ])
        .output()
        .expect("run install --online --dry-run");
    assert!(
        dry_online.status.success(),
        "install --online --dry-run failed: stdout={} stderr={}",
        String::from_utf8_lossy(&dry_online.stdout),
        String::from_utf8_lossy(&dry_online.stderr)
    );
    assert!(
        String::from_utf8_lossy(&dry_online.stdout).contains("DRY_RUN_OK"),
        "expected DRY_RUN_OK, got: {}",
        String::from_utf8_lossy(&dry_online.stdout)
    );

    stop_rel.store(true, Ordering::Relaxed);
    let _ = rel_thread.join();

    // Verify UnityMeshSetup.exe never panics with exit 101 if caller closes stdout pipe
    // (critical during silent self-update after killing UnityMeshVPN.exe).
    let mut pipe_child = Command::new(&setup_exe)
        .arg("--help")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn UnityMeshSetup --help");
    drop(pipe_child.stdout.take());
    let pipe_out = pipe_child
        .wait_with_output()
        .expect("wait on broken-pipe UnityMeshSetup");
    assert!(
        pipe_out.status.success(),
        "UnityMeshSetup.exe panicked on closed stdout pipe: status={:?}, stderr={}",
        pipe_out.status,
        String::from_utf8_lossy(&pipe_out.stderr)
    );

    // Verify real native Direct2D GUI preview launches cleanly without host side effects
    // and records FIRST_FRAME_MS after Direct2D EndDraw.
    let setup_perf = tmp.path().join("setup_perf.log");
    let gui_preview = Command::new(&setup_exe)
        .args([
            "--preview-screen",
            "install",
            "--base-dir",
            &tmp.path().join("sandbox_base").to_string_lossy(),
            "--no-os-hooks",
            "--auto-exit-ms",
            "450",
            "--perf-log",
            &setup_perf.to_string_lossy(),
        ])
        .output()
        .expect("spawn UnityMeshSetup.exe --preview-screen install");
    assert!(
        gui_preview.status.success(),
        "UnityMeshSetup.exe preview GUI exited non-zero: {:?}, stderr={}",
        gui_preview.status,
        String::from_utf8_lossy(&gui_preview.stderr)
    );
    let perf_txt = fs::read_to_string(&setup_perf).expect("read setup perf log");
    assert!(
        perf_txt.contains("FIRST_FRAME_MS="),
        "UnityMeshSetup.exe GUI must record FIRST_FRAME_MS, got: {perf_txt:?}"
    );

    // Live self-delete relocation E2E: run UnityMeshSetup.exe uninstall FROM INSIDE a sandbox
    // Cyrillic/spaces/parens install dir -> original process relocates to %TEMP% and exits so
    // the entire original install directory can be deleted immediately with ZERO Sharing Violation!
    let reloc_base = tmp.path().join("Папка (Удаление) VPN");
    fs::create_dir_all(&reloc_base).expect("create reloc_base");
    let reloc_src_exe = reloc_base.join("UnityMeshSetup.exe");
    fs::copy(&setup_exe, &reloc_src_exe).expect("copy UnityMeshSetup.exe into reloc_base");
    let reloc_perf = tmp.path().join("reloc_perf.log");

    let reloc_orig = Command::new(&reloc_src_exe)
        .args([
            "uninstall",
            "--base-dir",
            &reloc_base.to_string_lossy(),
            "--auto-exit-ms",
            "700",
            "--perf-log",
            &reloc_perf.to_string_lossy(),
        ])
        .current_dir(&reloc_base)
        .output()
        .expect("spawn relocating UnityMeshSetup.exe uninstall");
    assert!(
        reloc_orig.status.success(),
        "original relocating process must exit 0: {:?}",
        reloc_orig.status
    );

    // Original directory MUST be completely removable right away (no locked file / cwd handle!)
    let mut removed_ok = false;
    for _ in 0..15 {
        if fs::remove_dir_all(&reloc_base).is_ok() || !reloc_base.exists() {
            removed_ok = true;
            break;
        }
        thread::sleep(Duration::from_millis(80));
    }
    assert!(
        removed_ok && !reloc_base.exists(),
        "reloc_base must be deletable immediately after %TEMP% relocation (no Sharing Violation)"
    );

    // Relocated %TEMP%\UnityMeshSetup-uninstall-*.exe must paint its first frame and auto-exit cleanly
    let reloc_dl = Instant::now() + Duration::from_secs(6);
    while Instant::now() < reloc_dl && !reloc_perf.is_file() {
        thread::sleep(Duration::from_millis(80));
    }
    let reloc_perf_txt = fs::read_to_string(&reloc_perf).expect("read relocated perf log");
    assert!(
        reloc_perf_txt.contains("FIRST_FRAME_MS="),
        "relocated %TEMP% uninstaller must render Direct2D GUI, got: {reloc_perf_txt:?}"
    );
}

#[test]
fn sandbox_e2e_gui_and_daemon_client_roundtrip() {
    let root = repo_root();
    let svc_exe = root.join("payload").join("UnityMeshService.exe");
    let gui_exe = root.join("payload").join("UnityMeshVPN.exe");
    assert!(svc_exe.is_file(), "payload/UnityMeshService.exe must exist");
    assert!(gui_exe.is_file(), "payload/UnityMeshVPN.exe must exist");

    // 1. Prepare completely isolated sandbox base_dir (NEVER touches live host service!)
    let tmp = tempdir().expect("sandbox tempdir");
    let base_dir = tmp.path();
    fs::create_dir_all(base_dir.join("logs")).expect("create sandbox logs");
    let sandbox_token = "sandbox_e2e_secret_token_9876543210abcdef";
    fs::write(base_dir.join("auth.token"), sandbox_token).expect("write sandbox token");
    let state = DaemonState {
        autostart_vpn: false,
        discord_tun_enabled: false,
        full_vpn: false,
        bypass_ru: true,
        apps: Vec::new(),
        ..Default::default()
    };
    save_state_file(&base_dir.join("state.json"), &state).expect("save sandbox state");

    let api_port = pick_ephemeral_port();
    let _daemon = ChildGuard(Some(
        Command::new(&svc_exe)
            .args([
                "--console",
                "--base-dir",
                &base_dir.to_string_lossy(),
                "--bin-dir",
                &root.join("payload").join("bin").to_string_lossy(),
                "--bind-port",
                &api_port.to_string(),
                "--no-os-hooks",
                "--disable-shields",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sandbox UnityMeshService.exe"),
    ));

    // 2. Start mock Xray /debug/vars loopback metrics server
    let metrics_listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind mock metrics listener");
    let metrics_port = metrics_listener.local_addr().unwrap().port();
    let _ = metrics_listener.set_nonblocking(true);
    let stop_metrics = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop_metrics);
    let metrics_thread = thread::spawn(move || {
        let body = r#"{"stats":{"outbound":{"proxy":{"uplink":123456,"downlink":654321}}}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        while !stop_flag.load(Ordering::Relaxed) {
            if let Ok((mut s, _)) = metrics_listener.accept() {
                let mut req = [0u8; 512];
                let _ = s.read(&mut req);
                let _ = s.write_all(resp.as_bytes());
            } else {
                thread::sleep(Duration::from_millis(15));
            }
        }
    });

    // 3. Exercise DaemonClient against the real sandbox UnityMeshService.exe
    let client = DaemonClient::new(DaemonClientConfig {
        api_base: format!("http://127.0.0.1:{api_port}"),
        base_dir: base_dir.to_path_buf(),
        metrics_addr: format!("127.0.0.1:{metrics_port}"),
    });

    let mut online_status = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let st = client.fetch_status(true);
        if st.online {
            online_status = Some(st);
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let st = online_status.expect("sandbox daemon should become online on ephemeral port");
    assert!(!st.status.vpn_enabled);
    assert!(st.status.bypass_ru);

    let subs = client
        .fetch_subscriptions()
        .expect("fetch_subscriptions from sandbox daemon");
    assert!(subs.is_empty());

    let (down, up) = client
        .fetch_xray_traffic_bytes()
        .expect("fetch_xray_traffic_bytes from mock server");
    assert_eq!(down, 654_321);
    assert_eq!(up, 123_456);

    // Diagnostic report must never leak the sandbox token
    let report = client.build_diagnostic_report(&st, GUI_VERSION);
    assert!(report.contains("UnityMesh VPN Diagnostic Report"));
    assert!(
        !report.contains(sandbox_token),
        "Diagnostic report MUST NOT leak auth.token"
    );

    // 4. Launch real native Direct2D UnityMeshVPN.exe against the sandbox daemon and verify first painted frame!
    let perf_log = base_dir.join("gui_perf.log");
    let gui_out = Command::new(&gui_exe)
        .args([
            "--api-base",
            &format!("http://127.0.0.1:{api_port}"),
            "--base-dir",
            &base_dir.to_string_lossy(),
            "--metrics-addr",
            &format!("127.0.0.1:{metrics_port}"),
            "--no-single-instance",
            "--no-geo",
            "--no-update-check",
            "--auto-exit-ms",
            "800",
            "--perf-log",
            &perf_log.to_string_lossy(),
        ])
        .output()
        .expect("spawn native UnityMeshVPN.exe in sandbox");
    assert!(
        gui_out.status.success(),
        "UnityMeshVPN.exe exited non-zero: {:?}, stderr={}",
        gui_out.status,
        String::from_utf8_lossy(&gui_out.stderr)
    );
    let perf_txt = fs::read_to_string(&perf_log).expect("read GUI perf log");
    assert!(
        perf_txt.contains("FIRST_FRAME_MS="),
        "GUI must record FIRST_FRAME_MS after Direct2D render, got: {perf_txt:?}"
    );

    // 5. Verify UnityMeshVPN.exe --self-check CLI
    let gui_sc = Command::new(&gui_exe)
        .arg("--self-check")
        .output()
        .expect("run UnityMeshVPN --self-check");
    assert!(gui_sc.status.success());
    let gui_sc_json: serde_json::Value =
        serde_json::from_slice(&gui_sc.stdout).expect("parse GUI self-check JSON");
    assert_eq!(gui_sc_json["ok"], true);
    assert_eq!(gui_sc_json["version"], GUI_VERSION);

    stop_metrics.store(true, Ordering::Relaxed);
    let _ = metrics_thread.join();
}
