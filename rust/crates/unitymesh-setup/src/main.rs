#![cfg_attr(not(test), windows_subsystem = "windows")]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use std::process::ExitCode;

use serde_json::json;
use unitymesh_setup::acl::{
    validate_sddl, SDDL_ADMIN_ONLY_DIR, SDDL_ADMIN_ONLY_FILE, SDDL_BASE_DIR,
    SDDL_USERS_MODIFY_FILE, SDDL_USERS_READ_FILE,
};
use unitymesh_setup::cleanup::run_uninstall_with_progress;
use unitymesh_setup::cli::{parse_args, usage_text, CommandKind};
use unitymesh_setup::gui::run_setup_gui;
use unitymesh_setup::service::{is_elevated, run_install_service_with_progress};
use unitymesh_setup::shortcuts::{run_install_user_with_options, InstallUserOptions};
use unitymesh_setup::updater::{run_install, run_pack_release, run_update};
use unitymesh_setup::{safe_eprintln, safe_print, safe_println, SETUP_VERSION};
use windows::Win32::System::Console::{
    AttachConsole, SetConsoleCP, SetConsoleOutputCP, ATTACH_PARENT_PROCESS,
};

fn attach_parent_console_utf8() {
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
            let _ = SetConsoleOutputCP(65001);
            let _ = SetConsoleCP(65001);
        }
    }
}

fn run_self_check(base_dir: &std::path::Path) -> i32 {
    let sddl_ok = [
        SDDL_BASE_DIR,
        SDDL_ADMIN_ONLY_FILE,
        SDDL_ADMIN_ONLY_DIR,
        SDDL_USERS_READ_FILE,
        SDDL_USERS_MODIFY_FILE,
    ]
    .iter()
    .all(|s| validate_sddl(s).is_ok());

    let out = json!({
        "ok": sddl_ok,
        "version": SETUP_VERSION,
        "renderer": "Direct2D/DirectWrite",
        "elevated": is_elevated(),
        "base_dir": base_dir.to_string_lossy(),
        "sddl_valid": sddl_ok,
    });
    safe_println!("{out}");
    if sddl_ok {
        0
    } else {
        1
    }
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            attach_parent_console_utf8();
            safe_eprintln!("ERROR: {e}\n\n{}", usage_text());
            return ExitCode::from(2);
        }
    };

    if args.should_launch_gui() {
        return match run_setup_gui(&args) {
            Ok(code) => ExitCode::from((code & 0xff) as u8),
            Err(e) => {
                attach_parent_console_utf8();
                safe_eprintln!("ERROR GUI: {e}");
                ExitCode::from(1)
            }
        };
    }

    // Headless CLI mode (never flashes a console window; attaches to parent console if present)
    attach_parent_console_utf8();

    let code = match args.command {
        CommandKind::Version => {
            safe_println!("UnityMeshSetup {SETUP_VERSION}");
            0
        }
        CommandKind::Help => {
            safe_print!("{}", usage_text());
            0
        }
        CommandKind::SelfCheck => run_self_check(&args.base_dir),
        CommandKind::InstallService => run_install_service_with_progress(
            args.stage_dir.as_deref(),
            &args.base_dir,
            args.elevated,
            args.progress_file.as_deref(),
        ),
        CommandKind::InstallUser => run_install_user_with_options(
            &args.base_dir,
            &InstallUserOptions {
                is_update: args.is_update,
                create_desktop_shortcut: !args.no_desktop_shortcut,
                enable_autostart: !args.no_autostart,
                no_launch: args.no_launch,
            },
        ),
        CommandKind::Uninstall => run_uninstall_with_progress(
            &args.base_dir,
            args.silent,
            args.dry_run,
            args.elevated,
            args.progress_file.as_deref(),
            args.cleanup_temp_exe.as_deref(),
        ),
        CommandKind::Install => {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    safe_eprintln!("ERROR tokio runtime: {e}");
                    return ExitCode::from(1);
                }
            };
            rt.block_on(run_install(&args))
        }
        CommandKind::Update => {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    safe_eprintln!("ERROR tokio runtime: {e}");
                    return ExitCode::from(1);
                }
            };
            rt.block_on(run_update(&args))
        }
        CommandKind::PackRelease => run_pack_release(&args),
        CommandKind::AutoGui => 0,
    };

    ExitCode::from((code & 0xff) as u8)
}
