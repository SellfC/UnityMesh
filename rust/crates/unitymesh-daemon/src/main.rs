#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::json;
use unitymesh_core::atomic_io::{load_state_file, load_subscriptions_file};
use unitymesh_core::xray::{build_xray_runtime_config, XrayRuntimeParams};
use unitymesh_daemon::config::{DaemonConfig, DEFAULT_BASE_DIR, DEFAULT_CONTROL_PORT};
use unitymesh_daemon::daemon::RunningDaemon;
use unitymesh_daemon::service::run_windows_service;

#[derive(Debug)]
enum CliMode {
    Service,
    Version,
    SelfCheck(DaemonConfig),
    Console(DaemonConfig),
    Help,
}

fn parse_args() -> Result<CliMode, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Ok(CliMode::Service);
    }

    let mut console = false;
    let mut self_check = false;
    let mut base_dir = PathBuf::from(DEFAULT_BASE_DIR);
    let mut bin_dir: Option<PathBuf> = None;
    let mut bind_port: u16 = DEFAULT_CONTROL_PORT;
    let mut no_os_hooks = false;
    let mut enable_shields: Option<bool> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => return Ok(CliMode::Version),
            "--help" | "-h" => return Ok(CliMode::Help),
            "--console" => console = true,
            "--self-check" => self_check = true,
            "--no-os-hooks" => no_os_hooks = true,
            "--enable-shields" => enable_shields = Some(true),
            "--disable-shields" => enable_shields = Some(false),
            "--base-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --base-dir".to_string());
                };
                base_dir = PathBuf::from(val);
            }
            "--bin-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --bin-dir".to_string());
                };
                bin_dir = Some(PathBuf::from(val));
            }
            "--bind-port" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --bind-port".to_string());
                };
                bind_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Invalid --bind-port value: {val}"))?;
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
        i += 1;
    }

    let mut cfg = DaemonConfig::new(base_dir, bin_dir, bind_port, no_os_hooks, false);
    if let Some(sh) = enable_shields {
        cfg.manage_shields = sh;
    }
    if self_check {
        Ok(CliMode::SelfCheck(cfg))
    } else if console {
        Ok(CliMode::Console(cfg))
    } else {
        Ok(CliMode::Service)
    }
}

fn run_self_check(cfg: &DaemonConfig) -> ExitCode {
    let base_exists = cfg.base_dir.is_dir();
    let xray_exists = cfg.xray_exe().is_file();
    let singbox_exists = cfg.singbox_exe().is_file();
    let wintun_exists = cfg.wintun_dll().is_file();
    let token_exists = cfg.token_path().is_file();
    let state_exists = cfg.state_path().is_file();
    let subs_exists = cfg.subs_path().is_file();

    let state_valid = if state_exists {
        load_state_file(&cfg.state_path()).is_some()
    } else {
        true
    };
    let subs_valid = if subs_exists {
        load_subscriptions_file(&cfg.subs_path()).is_some()
    } else {
        true
    };

    let sample_state = load_state_file(&cfg.state_path()).unwrap_or_default();
    let direct_cfg_ok = build_xray_runtime_config(&XrayRuntimeParams {
        vpn_on: false,
        state: &sample_state,
        active_profile: None,
        local_dns_ip: "1.1.1.1",
        access_log_path: "none",
        has_geosite: cfg.has_geosite(),
        has_geoip: cfg.has_geoip(),
    })
    .is_ok();

    let ok = state_valid && subs_valid && direct_cfg_ok;
    let report = json!({
        "ok": ok,
        "version": env!("CARGO_PKG_VERSION"),
        "base_dir": cfg.base_dir.to_string_lossy(),
        "base_exists": base_exists,
        "bin_dir": cfg.bin_dir.to_string_lossy(),
        "xray_exists": xray_exists,
        "singbox_exists": singbox_exists,
        "wintun_exists": wintun_exists,
        "token_exists": token_exists,
        "state_exists": state_exists,
        "state_valid": state_valid,
        "subs_exists": subs_exists,
        "subs_valid": subs_valid,
        "direct_cfg_ok": direct_cfg_ok,
    });
    println!("{report}");
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_console(cfg: DaemonConfig) -> ExitCode {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed to initialize Tokio runtime: {e}");
            return ExitCode::FAILURE;
        }
    };

    rt.block_on(async move {
        let daemon = match RunningDaemon::start(cfg).await {
            Ok(d) => d,
            Err(e) => {
                eprintln!("Failed to start UnityMesh daemon: {e}");
                return ExitCode::FAILURE;
            }
        };
        println!(
            "UnityMeshService {} console mode listening on http://127.0.0.1:{}",
            env!("CARGO_PKG_VERSION"),
            daemon.bind_port
        );

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                daemon.request_shutdown();
            }
            _ = daemon.wait_for_shutdown() => {}
        }

        daemon.shutdown().await;
        ExitCode::SUCCESS
    })
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(CliMode::Version) => {
            println!("UnityMeshService {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(CliMode::Help) => {
            println!(
                "UnityMeshService {} (native Rust daemon & Windows Service)",
                env!("CARGO_PKG_VERSION")
            );
            println!("Usage:");
            println!("  UnityMeshService.exe                                       Run as Windows Service (SCM)");
            println!("  UnityMeshService.exe --console [--base-dir <dir>] [--bin-dir <dir>] [--bind-port <port>] [--no-os-hooks]");
            println!("  UnityMeshService.exe --self-check [--base-dir <dir>] [--bin-dir <dir>]");
            println!("  UnityMeshService.exe --version");
            ExitCode::SUCCESS
        }
        Ok(CliMode::SelfCheck(cfg)) => run_self_check(&cfg),
        Ok(CliMode::Console(cfg)) => run_console(cfg),
        Ok(CliMode::Service) => match run_windows_service() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Failed starting Windows Service dispatcher (use --console for interactive mode): {e}");
                ExitCode::FAILURE
            }
        },
        Err(msg) => {
            eprintln!("Argument error: {msg}");
            ExitCode::from(2)
        }
    }
}
