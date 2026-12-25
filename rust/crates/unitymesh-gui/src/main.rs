#![cfg_attr(not(test), windows_subsystem = "windows")]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::json;
use unitymesh_gui::app::{run_gui, AppLaunchOptions};
use unitymesh_gui::dialogs::run_preview_dialog;
use unitymesh_gui::theme::SETTINGS_EASTER_EGG_NOTE;
use unitymesh_gui::win_helpers::{launch_full_uninstall, run_launch_proxy, show_error_messagebox};
use unitymesh_gui::{DEFAULT_API_BASE, DEFAULT_BASE_DIR, GUI_VERSION};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

fn attach_parent_console_if_available() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(first) = args.first() {
        if first.eq_ignore_ascii_case("--version") || first.eq_ignore_ascii_case("-v") {
            attach_parent_console_if_available();
            println!("UnityMeshVPN {GUI_VERSION}");
            return ExitCode::SUCCESS;
        }
        if first.eq_ignore_ascii_case("--self-check") {
            attach_parent_console_if_available();
            let out = json!({
                "ok": true,
                "version": GUI_VERSION,
                "renderer": "Direct2D/DirectWrite",
                "settings_note_present": !SETTINGS_EASTER_EGG_NOTE.is_empty(),
            });
            println!("{out}");
            return ExitCode::SUCCESS;
        }
        if first.eq_ignore_ascii_case("--uninstall") {
            let mut base_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .filter(|d| d.join("UnityMeshSetup.exe").is_file())
                .unwrap_or_else(|| PathBuf::from(DEFAULT_BASE_DIR));
            for i in 1..args.len() {
                if args[i].eq_ignore_ascii_case("--base-dir") {
                    if let Some(v) = args.get(i + 1) {
                        base_dir = PathBuf::from(v);
                    }
                }
            }
            if let Err(e) = launch_full_uninstall(&base_dir) {
                show_error_messagebox(HWND::default(), &e);
                return ExitCode::from(1);
            }
            return ExitCode::SUCCESS;
        }
        if first.eq_ignore_ascii_case("--launch-proxy") {
            if args.len() >= 4 {
                let sp = args[1].parse::<u16>().unwrap_or(0);
                let hp = args[2].parse::<u16>().unwrap_or(0);
                let target_exe = &args[3];
                let extra = if args.len() > 4 { &args[4..] } else { &[] };
                run_launch_proxy(
                    sp,
                    hp,
                    target_exe,
                    extra,
                    &PathBuf::from(DEFAULT_BASE_DIR),
                    DEFAULT_API_BASE,
                );
            }
            return ExitCode::SUCCESS;
        }
    }

    let mut opts = AppLaunchOptions::default();
    let mut preview_dialog: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].to_ascii_lowercase().as_str() {
            "--minimized" => opts.start_minimized = true,
            "--no-single-instance" => opts.no_single_instance = true,
            "--no-geo" => opts.disable_external_net = true,
            "--no-update-check" => opts.disable_bg_update = true,
            "--trigger-map-anim" => opts.trigger_map_anim = true,
            "--preview-dialog" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    preview_dialog = Some(v.clone());
                }
            }
            "--base-dir" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    opts.base_dir = PathBuf::from(v);
                }
            }
            "--api-base" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    opts.api_base = v.clone();
                }
            }
            "--metrics-addr" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    opts.metrics_addr = v.clone();
                }
            }
            "--hide-to-tray-ms" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    opts.hide_to_tray_ms = v.parse::<u32>().ok();
                }
            }
            "--auto-exit-ms" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    opts.auto_exit_ms = v.parse::<u32>().ok();
                }
            }
            "--perf-log" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    opts.perf_log = Some(PathBuf::from(v));
                }
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(kind) = preview_dialog {
        return match run_preview_dialog(&kind, opts.auto_exit_ms, opts.perf_log) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                attach_parent_console_if_available();
                eprintln!("{e}");
                ExitCode::from(1)
            }
        };
    }

    match run_gui(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            show_error_messagebox(
                HWND::default(),
                &format!("Ошибка запуска UnityMesh VPN: {e}"),
            );
            ExitCode::from(1)
        }
    }
}
