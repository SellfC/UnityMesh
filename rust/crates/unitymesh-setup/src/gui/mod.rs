//! Native Direct2D + DirectWrite GUI wizard for UnityMeshSetup.

pub mod renderer;
pub mod state;
pub mod window;
pub mod worker;

use std::path::Path;

use crate::cleanup::{cleanup_stale_temp_uninstallers, relocate_to_temp_and_relaunch};
use crate::cli::{CommandKind, SetupArgs};
use crate::gui::state::{OperationKind, WizardModel, WizardScreen};
use crate::gui::window::{run_wizard_window, WindowLaunchConfig};
use crate::service::is_elevated;
use crate::updater::{detect_local_payload_dir, read_local_version};
use crate::SETUP_VERSION;

fn is_installed_dir(base_dir: &Path) -> bool {
    base_dir.join("UnityMeshVPN.exe").is_file() && base_dir.join("UnityMeshService.exe").is_file()
}

/// Builds the initial wizard model by inspecting CLI flags, local payload presence,
/// and existing installation at `base_dir`.
pub fn build_initial_wizard_model(args: &SetupArgs) -> (WizardModel, bool) {
    let mut model = WizardModel::new_default(args.base_dir.clone());
    model.repo = args.repo.clone();
    model.tag = args.tag.clone();
    model.release_base_url = args.release_base_url.clone();
    model.force_update = args.force;
    model.full_update = args.full;
    model.no_os_hooks = args.no_os_hooks;
    model.relocated_temp = args.relocated_temp;
    model.cleanup_temp_exe = args.cleanup_temp_exe.clone();
    model.is_elevated = is_elevated();
    model.options.desktop_shortcut = !args.no_desktop_shortcut;
    model.options.autostart = !args.no_autostart;
    model.options.launch_after = !args.no_launch;

    if let Some(preview) = args.preview_screen.as_deref() {
        model.apply_preview_screen(preview);
        return (model, false);
    }

    let local_payload = if args.online {
        None
    } else {
        detect_local_payload_dir(args.stage_dir.as_deref())
    };
    let installed = is_installed_dir(&args.base_dir);
    model.is_installed = installed;
    if installed {
        model.installed_version = read_local_version(&args.base_dir);
    }

    if let Some(payload_dir) = local_payload {
        // Distinguish between running from an external unpacked release archive vs
        // running UnityMeshSetup.exe directly from inside the already-installed base_dir.
        let running_from_installed_dir =
            crate::cleanup::is_path_inside_dir(&payload_dir, &args.base_dir);
        if !running_from_installed_dir {
            model.has_local_payload = true;
            model.stage_dir = Some(payload_dir.clone());
            let pv = read_local_version(&payload_dir);
            model.package_version = if pv == "0.0.0" {
                SETUP_VERSION.to_string()
            } else {
                pv
            };
        }
    }

    let mut auto_start_update = false;
    match args.command {
        CommandKind::Uninstall => {
            model.screen = WizardScreen::UninstallConfirm;
            model.operation = OperationKind::Uninstall;
        }
        CommandKind::Update => {
            model.operation = OperationKind::UpdateOnline;
            model.screen = WizardScreen::Progress;
            model.reset_steps_for(OperationKind::UpdateOnline);
            auto_start_update = true;
        }
        CommandKind::Install => {
            model.screen = WizardScreen::Install;
            model.operation = if args.online || !model.has_local_payload {
                OperationKind::InstallOnline
            } else {
                OperationKind::InstallOffline
            };
        }
        _ => {
            // AutoGui (double-click without arguments)
            if installed {
                model.screen = WizardScreen::Maintenance;
                model.operation = if model.has_local_payload {
                    OperationKind::InstallOffline
                } else {
                    OperationKind::UpdateOnline
                };
            } else if model.has_local_payload {
                model.screen = WizardScreen::Install;
                model.operation = OperationKind::InstallOffline;
            } else {
                model.screen = WizardScreen::Install;
                model.operation = OperationKind::InstallOnline;
            }
        }
    }

    (model, auto_start_update)
}

/// Launches the native Direct2D setup wizard window.
pub fn run_setup_gui(args: &SetupArgs) -> Result<i32, String> {
    cleanup_stale_temp_uninstallers(&std::env::temp_dir());

    // Self-delete protection: if launched directly into Uninstall from inside `base_dir`,
    // transparently relocate to `%TEMP%\UnityMeshSetup-uninstall-<pid>.exe` BEFORE creating
    // the window so `base_dir` has zero locked handles during deletion.
    if args.command == CommandKind::Uninstall
        && args.preview_screen.is_none()
        && !args.relocated_temp
        && !args.no_os_hooks
    {
        let mut extra = vec![
            "uninstall".to_string(),
            "--base-dir".to_string(),
            args.base_dir.to_string_lossy().to_string(),
        ];
        if let Some(ms) = args.auto_exit_ms {
            extra.push("--auto-exit-ms".to_string());
            extra.push(ms.to_string());
        }
        if let Some(pl) = &args.perf_log {
            extra.push("--perf-log".to_string());
            extra.push(pl.to_string_lossy().to_string());
        }
        if relocate_to_temp_and_relaunch(&args.base_dir, &extra)? {
            return Ok(0);
        }
        if let Ok(cwd) = std::env::current_dir() {
            if crate::cleanup::is_path_inside_dir(&cwd, &args.base_dir) {
                let _ = std::env::set_current_dir(std::env::temp_dir());
            }
        }
    }

    let (model, auto_start_update) = build_initial_wizard_model(args);
    run_wizard_window(
        model,
        WindowLaunchConfig {
            auto_start_update,
            auto_exit_ms: args.auto_exit_ms,
            perf_log: args.perf_log.clone(),
        },
    )
}
