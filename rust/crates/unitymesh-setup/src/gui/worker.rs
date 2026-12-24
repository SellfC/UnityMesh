//! Background worker threads for Install, Update, and Uninstall operations.

use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;

use unitymesh_core::client_helpers::redact_sensitive_text;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::cleanup::{
    cleanup_stale_temp_uninstallers, run_uninstall_with_progress, stage_temp_uninstaller,
};
use crate::cli::SetupArgs;
use crate::gui::state::{DoneVariant, InstallUiOptions};
use crate::progress::{create_temp_progress_file, ProgressEvent, ProgressTailer, StepState};
use crate::service::{is_elevated, is_uac_cancelled_error, run_elevated_and_wait};
use crate::shortcuts::InstallUserOptions;
use crate::updater::{read_local_version, run_install_with_progress, run_update_with_progress};

#[derive(Debug, Clone)]
pub enum WorkerMsg {
    Progress(ProgressEvent),
    Finished {
        variant: DoneVariant,
        version: String,
        summary: String,
    },
    UacCancelled {
        message: String,
    },
    Failed {
        title: String,
        message: String,
    },
}

fn post_wakeup(hwnd_raw: usize, msg_id: u32) {
    if hwnd_raw == 0 {
        return;
    }
    let hw = HWND(hwnd_raw as *mut core::ffi::c_void);
    unsafe {
        let _ = PostMessageW(hw, msg_id, WPARAM(0), LPARAM(0));
    }
}

pub struct InstallWorkerParams {
    pub base_dir: PathBuf,
    pub stage_dir: Option<PathBuf>,
    pub online: bool,
    pub is_update: bool,
    pub repo: String,
    pub tag: Option<String>,
    pub release_base_url: Option<String>,
    pub ui_opts: InstallUiOptions,
}

pub fn spawn_install_worker(
    params: InstallWorkerParams,
    tx: mpsc::Sender<WorkerMsg>,
    hwnd_raw: usize,
    wakeup_msg: u32,
) {
    let _ = thread::Builder::new()
        .name("um-setup-install".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Failed {
                        title: "Ошибка инициализации".to_string(),
                        message: format!("Не удалось запустить фоновый поток: {e}"),
                    });
                    post_wakeup(hwnd_raw, wakeup_msg);
                    return;
                }
            };

            let args = SetupArgs {
                base_dir: params.base_dir.clone(),
                stage_dir: params.stage_dir.clone(),
                online: params.online,
                is_update: params.is_update,
                repo: params.repo.clone(),
                tag: params.tag.clone(),
                release_base_url: params.release_base_url.clone(),
                no_desktop_shortcut: !params.ui_opts.desktop_shortcut,
                no_autostart: !params.ui_opts.autostart,
                no_launch: true, // GUI controls final launch cleanly (no double-launch)
                ..Default::default()
            };
            let user_opts = InstallUserOptions {
                is_update: params.is_update,
                create_desktop_shortcut: params.ui_opts.desktop_shortcut,
                enable_autostart: params.ui_opts.autostart,
                no_launch: true,
            };

            let tx_cb = tx.clone();
            let cb = Arc::new(move |ev: ProgressEvent| {
                let _ = tx_cb.send(WorkerMsg::Progress(ev));
                post_wakeup(hwnd_raw, wakeup_msg);
            });

            let outcome = rt.block_on(run_install_with_progress(&args, &user_opts, Some(cb)));
            if outcome.exit_code == 0 {
                let ver = if outcome.version.is_empty() || outcome.version == "0.0.0" {
                    read_local_version(&params.base_dir)
                } else {
                    outcome.version
                };
                let (variant, summary) = if params.is_update {
                    (
                        DoneVariant::UpdatedFull,
                        "Служба Windows и клиент обновлены, настройки и подписки сохранены."
                            .to_string(),
                    )
                } else {
                    (
                        DoneVariant::Installed,
                        "Служба Windows запущена и готова к работе, права доступа и ярлыки настроены."
                            .to_string(),
                    )
                };
                let _ = tx.send(WorkerMsg::Finished {
                    variant,
                    version: ver,
                    summary,
                });
            } else if outcome.uac_cancelled {
                let _ = tx.send(WorkerMsg::UacCancelled {
                    message: "Запрос прав администратора отменён. Нажмите «Повторить», чтобы завершить установку.".to_string(),
                });
            } else {
                let msg = outcome
                    .error
                    .unwrap_or_else(|| "Установка завершилась с ошибкой.".to_string());
                let _ = tx.send(WorkerMsg::Failed {
                    title: "Не удалось завершить установку".to_string(),
                    message: redact_sensitive_text(&msg, None),
                });
            }
            post_wakeup(hwnd_raw, wakeup_msg);
        });
}

pub struct UpdateWorkerParams {
    pub base_dir: PathBuf,
    pub repo: String,
    pub tag: Option<String>,
    pub release_base_url: Option<String>,
    pub force: bool,
    pub full: bool,
    pub ui_opts: InstallUiOptions,
}

pub fn spawn_update_worker(
    params: UpdateWorkerParams,
    tx: mpsc::Sender<WorkerMsg>,
    hwnd_raw: usize,
    wakeup_msg: u32,
) {
    let _ = thread::Builder::new()
        .name("um-setup-update".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Failed {
                        title: "Ошибка инициализации".to_string(),
                        message: format!("Не удалось запустить фоновый поток: {e}"),
                    });
                    post_wakeup(hwnd_raw, wakeup_msg);
                    return;
                }
            };

            let args = SetupArgs {
                base_dir: params.base_dir.clone(),
                repo: params.repo.clone(),
                tag: params.tag.clone(),
                release_base_url: params.release_base_url.clone(),
                force: params.force,
                full: params.full,
                is_update: true,
                no_desktop_shortcut: !params.ui_opts.desktop_shortcut,
                no_autostart: !params.ui_opts.autostart,
                no_launch: true,
                ..Default::default()
            };

            let tx_cb = tx.clone();
            let cb = Arc::new(move |ev: ProgressEvent| {
                let _ = tx_cb.send(WorkerMsg::Progress(ev));
                post_wakeup(hwnd_raw, wakeup_msg);
            });

            let outcome = rt.block_on(run_update_with_progress(&args, Some(cb), true));
            if outcome.exit_code == 0 {
                let (variant, summary) = if outcome.up_to_date {
                    (
                        DoneVariant::UpToDate,
                        format!(
                            "У вас уже установлена последняя версия UnityMesh VPN (v{}).",
                            outcome.version
                        ),
                    )
                } else if outcome.hot_ui {
                    (
                        DoneVariant::UpdatedHotUi,
                        "Обновлён интерфейс клиента — активное VPN-подключение не прерывалось."
                            .to_string(),
                    )
                } else {
                    (
                        DoneVariant::UpdatedFull,
                        "Служба Windows и клиент обновлены, ярлыки синхронизированы.".to_string(),
                    )
                };
                let _ = tx.send(WorkerMsg::Finished {
                    variant,
                    version: outcome.version,
                    summary,
                });
            } else if outcome.uac_cancelled {
                let _ = tx.send(WorkerMsg::UacCancelled {
                    message: "Запрос прав администратора отменён. Нажмите «Повторить», чтобы применить обновление службы.".to_string(),
                });
            } else {
                let msg = outcome
                    .error
                    .unwrap_or_else(|| "Не удалось установить обновление.".to_string());
                let _ = tx.send(WorkerMsg::Failed {
                    title: "Не удалось завершить обновление".to_string(),
                    message: redact_sensitive_text(&msg, None),
                });
            }
            post_wakeup(hwnd_raw, wakeup_msg);
        });
}

pub fn spawn_uninstall_worker(
    base_dir: PathBuf,
    cleanup_temp_exe: Option<PathBuf>,
    tx: mpsc::Sender<WorkerMsg>,
    hwnd_raw: usize,
    wakeup_msg: u32,
) {
    let _ = thread::Builder::new()
        .name("um-setup-uninstall".into())
        .spawn(move || {
            let prog_file = match create_temp_progress_file() {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Failed {
                        title: "Ошибка подготовки удаления".to_string(),
                        message: format!("Не удалось создать временный файл прогресса: {e}"),
                    });
                    post_wakeup(hwnd_raw, wakeup_msg);
                    return;
                }
            };

            let tx_tail = tx.clone();
            let tailer = ProgressTailer::spawn(prog_file.clone(), true, move |ev| {
                let _ = tx_tail.send(WorkerMsg::Progress(ev));
                post_wakeup(hwnd_raw, wakeup_msg);
            });

            let rc_res = if is_elevated() {
                Ok(run_uninstall_with_progress(
                    &base_dir,
                    true,
                    false,
                    true,
                    Some(&prog_file),
                    cleanup_temp_exe.as_deref(),
                ))
            } else {
                let _ = tx.send(WorkerMsg::Progress(
                    ProgressEvent::step(
                        "cleanup_svc",
                        StepState::Active,
                        8,
                        "Подтвердите запрос прав администратора (UAC)...",
                    )
                    .with_waiting_uac(true),
                ));
                post_wakeup(hwnd_raw, wakeup_msg);

                let cur_exe = match std::env::current_exe() {
                    Ok(p) => p,
                    Err(e) => {
                        tailer.stop_and_join();
                        let _ = tx.send(WorkerMsg::Failed {
                            title: "Ошибка удаления".to_string(),
                            message: format!("Не удалось определить путь программы: {e}"),
                        });
                        post_wakeup(hwnd_raw, wakeup_msg);
                        return;
                    }
                };
                let temp_dir = std::env::temp_dir();
                cleanup_stale_temp_uninstallers(&temp_dir);
                let tmp_worker = match stage_temp_uninstaller(&cur_exe, &temp_dir) {
                    Ok(p) => p,
                    Err(e) => {
                        tailer.stop_and_join();
                        let _ = tx.send(WorkerMsg::Failed {
                            title: "Ошибка удаления".to_string(),
                            message: e,
                        });
                        post_wakeup(hwnd_raw, wakeup_msg);
                        return;
                    }
                };

                let mut args = vec![
                    "uninstall".to_string(),
                    "--elevated".to_string(),
                    "--silent".to_string(),
                    "--base-dir".to_string(),
                    base_dir.to_string_lossy().to_string(),
                    "--progress-file".to_string(),
                    prog_file.to_string_lossy().to_string(),
                ];
                if let Some(cte) = &cleanup_temp_exe {
                    args.push("--cleanup-temp-exe".to_string());
                    args.push(cte.to_string_lossy().to_string());
                } else {
                    args.push("--cleanup-temp-exe".to_string());
                    args.push(tmp_worker.to_string_lossy().to_string());
                }

                let r = run_elevated_and_wait(&tmp_worker, &args, Some(&temp_dir), true);
                let _ = std::fs::remove_file(&tmp_worker);
                r
            };

            tailer.stop_and_join();

            match rc_res {
                Ok(0) => {
                    let _ = tx.send(WorkerMsg::Finished {
                        variant: DoneVariant::Uninstalled,
                        version: String::new(),
                        summary: "Служба Windows, правила DNS NRPT, политики браузеров, Spotify, ярлыки и папка установки полностью удалены.".to_string(),
                    });
                }
                Ok(code) => {
                    let _ = tx.send(WorkerMsg::Failed {
                        title: "Удаление завершилось с ошибкой".to_string(),
                        message: format!("Процесс удаления завершился с кодом {code}."),
                    });
                }
                Err(e) if is_uac_cancelled_error(&e) => {
                    let _ = tx.send(WorkerMsg::UacCancelled {
                        message: "Запрос прав администратора отменён. Удаление не выполнялось."
                            .to_string(),
                    });
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Failed {
                        title: "Ошибка запроса прав администратора".to_string(),
                        message: e,
                    });
                }
            }
            post_wakeup(hwnd_raw, wakeup_msg);
        });
}
