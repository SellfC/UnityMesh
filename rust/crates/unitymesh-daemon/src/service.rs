use std::ffi::OsString;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows_service::service::{
    PowerEventParam, ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState,
    ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use crate::config::DaemonConfig;
use crate::daemon::RunningDaemon;
use crate::hooks_win::remove_discord_nrpt;
use crate::logging::write_service_log;
use crate::net_watcher::{flush_system_dns_cache, NetWatcher};

pub const SERVICE_NAME: &str = "UnityMeshVPN";

define_windows_service!(ffi_service_main, windows_service_main);

pub fn run_windows_service() -> windows_service::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
}

fn windows_service_main(_arguments: Vec<OsString>) {
    let cfg = DaemonConfig::production_service();
    let svc_log = cfg.service_log_path();
    write_service_log(
        &svc_log,
        &format!(
            "Native Rust UnityMeshService {} starting under SCM...",
            env!("CARGO_PKG_VERSION")
        ),
    );

    let (scm_stop_tx, mut scm_stop_rx) = tokio::sync::watch::channel(false);
    let watcher_slot: Arc<Mutex<Option<Arc<NetWatcher>>>> = Arc::new(Mutex::new(None));

    let stop_tx_cb = scm_stop_tx.clone();
    let watcher_cb = Arc::clone(&watcher_slot);
    let svc_log_cb = svc_log.clone();

    let status_handle =
        match service_control_handler::register(SERVICE_NAME, move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                write_service_log(
                    &svc_log_cb,
                    &format!("SCM received {control:?}; stopping..."),
                );
                stop_tx_cb.send_replace(true);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::PowerEvent(param) => {
                if matches!(
                    param,
                    PowerEventParam::ResumeAutomatic | PowerEventParam::ResumeSuspend
                ) {
                    if let Ok(guard) = watcher_cb.lock() {
                        if let Some(ref w) = *guard {
                            w.signal_wake();
                        }
                    }
                }
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        }) {
            Ok(h) => h,
            Err(e) => {
                write_service_log(
                    &svc_log,
                    &format!("ERROR: service_control_handler::register failed: {e}"),
                );
                return;
            }
        };

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::StartPending,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::from_secs(15),
        process_id: None,
    });

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            write_service_log(
                &svc_log,
                &format!("ERROR: failed building Tokio runtime: {e}"),
            );
            let _ = status_handle.set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: ServiceState::Stopped,
                controls_accepted: ServiceControlAccept::empty(),
                exit_code: ServiceExitCode::ServiceSpecific(1),
                checkpoint: 0,
                wait_hint: Duration::default(),
                process_id: None,
            });
            return;
        }
    };

    let exit_code = rt.block_on(async {
        let daemon = match RunningDaemon::start(cfg.clone()).await {
            Ok(d) => d,
            Err(e) => {
                write_service_log(&svc_log, &format!("ERROR: Daemon start failed: {e}"));
                return ServiceExitCode::ServiceSpecific(2);
            }
        };

        if let Ok(mut guard) = watcher_slot.lock() {
            *guard = Some(Arc::clone(&daemon.net_watcher));
        }

        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Running,
            controls_accepted: ServiceControlAccept::STOP
                | ServiceControlAccept::SHUTDOWN
                | ServiceControlAccept::POWER_EVENT,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        });
        write_service_log(
            &svc_log,
            &format!(
                "Native Rust UnityMeshService running on 127.0.0.1:{} (0 powershell.exe children).",
                daemon.bind_port
            ),
        );

        // Wait until either SCM Stop/Shutdown or POST /vpn/disable arrives (zero lost-wakeup watch)
        tokio::select! {
            _ = scm_stop_rx.wait_for(|&stopped| stopped) => {}
            _ = daemon.wait_for_shutdown() => {}
        }

        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::StopPending,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 1,
            wait_hint: Duration::from_secs(30),
            process_id: None,
        });

        if let Ok(mut guard) = watcher_slot.lock() {
            *guard = None;
        }
        daemon.shutdown().await;

        // Emergency safety belt: verify NRPT rules are cleared and DNS cache flushed
        let cleaned_nrpt = remove_discord_nrpt(false, None);
        if cleaned_nrpt > 0 {
            write_service_log(
                &svc_log,
                &format!("Emergency NRPT cleanup removed {cleaned_nrpt} leftover rule(s)."),
            );
            flush_system_dns_cache(false);
        }
        write_service_log(&svc_log, "Native Rust UnityMeshService stopped cleanly.");
        ServiceExitCode::Win32(0)
    });

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code,
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    });
}
