use std::path::PathBuf;

use crate::DEFAULT_BASE_DIR;
use crate::DEFAULT_GH_REPO;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandKind {
    /// No subcommand (double-click): opens native Direct2D GUI wizard with auto-detection.
    AutoGui,
    Install,
    InstallService,
    InstallUser,
    Uninstall,
    Update,
    PackRelease,
    Version,
    SelfCheck,
    Help,
}

#[derive(Debug, Clone)]
pub struct SetupArgs {
    pub command: CommandKind,
    pub base_dir: PathBuf,
    pub stage_dir: Option<PathBuf>,
    pub online: bool,
    pub silent: bool,
    pub check_only: bool,
    pub force: bool,
    pub full: bool,
    pub no_pause: bool,
    pub dry_run: bool,
    pub no_local_reuse: bool,
    pub is_update: bool,
    pub no_launch: bool,
    pub no_desktop_shortcut: bool,
    pub no_autostart: bool,
    pub elevated: bool,
    pub relocated_temp: bool,
    pub no_os_hooks: bool,
    pub repo: String,
    pub tag: Option<String>,
    pub release_base_url: Option<String>,
    pub out_dir: Option<PathBuf>,
    pub progress_file: Option<PathBuf>,
    pub cleanup_temp_exe: Option<PathBuf>,
    pub preview_screen: Option<String>,
    pub auto_exit_ms: Option<u32>,
    pub perf_log: Option<PathBuf>,
}

impl Default for SetupArgs {
    fn default() -> Self {
        Self {
            command: CommandKind::AutoGui,
            base_dir: PathBuf::from(DEFAULT_BASE_DIR),
            stage_dir: None,
            online: false,
            silent: false,
            check_only: false,
            force: false,
            full: false,
            no_pause: false,
            dry_run: false,
            no_local_reuse: false,
            is_update: false,
            no_launch: false,
            no_desktop_shortcut: false,
            no_autostart: false,
            elevated: false,
            relocated_temp: false,
            no_os_hooks: false,
            repo: DEFAULT_GH_REPO.to_string(),
            tag: None,
            release_base_url: None,
            out_dir: None,
            progress_file: None,
            cleanup_temp_exe: None,
            preview_screen: None,
            auto_exit_ms: None,
            perf_log: None,
        }
    }
}

impl SetupArgs {
    /// Returns true if this invocation should launch the native Direct2D GUI wizard
    /// instead of running strictly headless in CLI mode.
    pub fn should_launch_gui(&self) -> bool {
        if self.preview_screen.is_some() {
            return true;
        }
        match self.command {
            CommandKind::AutoGui => true,
            CommandKind::Install => !self.silent && !self.dry_run,
            CommandKind::Update => !self.silent && !self.check_only,
            CommandKind::Uninstall => !self.silent && !self.dry_run && !self.elevated,
            CommandKind::InstallService
            | CommandKind::InstallUser
            | CommandKind::PackRelease
            | CommandKind::Version
            | CommandKind::SelfCheck
            | CommandKind::Help => false,
        }
    }
}

pub fn parse_args<I, S>(iter: I) -> Result<SetupArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw: Vec<String> = iter.into_iter().map(|s| s.as_ref().to_string()).collect();
    let mut cfg = SetupArgs::default();
    if raw.is_empty() {
        cfg.command = CommandKind::AutoGui;
        return Ok(cfg);
    }

    let mut idx = 1usize;
    match raw[0].to_ascii_lowercase().as_str() {
        "install" => {
            cfg.command = CommandKind::Install;
        }
        "install-service" => {
            cfg.command = CommandKind::InstallService;
        }
        "install-user" => {
            cfg.command = CommandKind::InstallUser;
        }
        "uninstall" => {
            cfg.command = CommandKind::Uninstall;
        }
        "update" => {
            cfg.command = CommandKind::Update;
        }
        "pack-release" => {
            cfg.command = CommandKind::PackRelease;
        }
        "version" | "--version" | "-v" => {
            cfg.command = CommandKind::Version;
            return Ok(cfg);
        }
        "--self-check" | "self-check" => {
            cfg.command = CommandKind::SelfCheck;
        }
        "help" | "--help" | "-h" => {
            cfg.command = CommandKind::Help;
            return Ok(cfg);
        }
        first if first.starts_with("--") => {
            // Allow option-only GUI launch (e.g. `--preview-screen install --base-dir ...`
            // or `--online --base-dir ...`).
            cfg.command = CommandKind::AutoGui;
            idx = 0;
        }
        other => {
            return Err(format!(
                "Unknown subcommand '{other}'. Expected: install | install-service | install-user | uninstall | update | pack-release | --version | --self-check"
            ));
        }
    }

    while idx < raw.len() {
        let arg = raw[idx].as_str();
        match arg.to_ascii_lowercase().as_str() {
            "--online" => cfg.online = true,
            "--silent" | "-silent" => {
                cfg.silent = true;
                cfg.no_pause = true;
            }
            "--check-only" | "-checkonly" => cfg.check_only = true,
            "--force" | "-force" => cfg.force = true,
            "--full" | "-full" => cfg.full = true,
            "--no-pause" | "-nopause" => cfg.no_pause = true,
            "--dry-run" => cfg.dry_run = true,
            "--no-local-reuse" => cfg.no_local_reuse = true,
            "--is-update" | "-isupdate" => cfg.is_update = true,
            "--no-launch" => cfg.no_launch = true,
            "--no-desktop-shortcut" => cfg.no_desktop_shortcut = true,
            "--no-autostart" => cfg.no_autostart = true,
            "--elevated" => cfg.elevated = true,
            "--relocated-temp" => cfg.relocated_temp = true,
            "--no-os-hooks" => cfg.no_os_hooks = true,
            "--base-dir" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --base-dir")?;
                cfg.base_dir = PathBuf::from(v);
            }
            "--stage-dir" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --stage-dir")?;
                cfg.stage_dir = Some(PathBuf::from(v));
            }
            "--repo" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --repo")?;
                if !v.trim().is_empty() {
                    cfg.repo = v.trim().to_string();
                }
            }
            "--tag" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --tag")?;
                if !v.trim().is_empty() {
                    cfg.tag = Some(v.trim().to_string());
                }
            }
            "--release-base-url" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --release-base-url")?;
                let trimmed = v.trim().trim_end_matches('/');
                if !trimmed.is_empty() {
                    cfg.release_base_url = Some(trimmed.to_string());
                }
            }
            "--out-dir" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --out-dir")?;
                if !v.trim().is_empty() {
                    cfg.out_dir = Some(PathBuf::from(v));
                }
            }
            "--progress-file" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --progress-file")?;
                if !v.trim().is_empty() {
                    cfg.progress_file = Some(PathBuf::from(v));
                }
            }
            "--cleanup-temp-exe" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --cleanup-temp-exe")?;
                if !v.trim().is_empty() {
                    cfg.cleanup_temp_exe = Some(PathBuf::from(v));
                }
            }
            "--preview-screen" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --preview-screen")?;
                if !v.trim().is_empty() {
                    cfg.preview_screen = Some(v.trim().to_ascii_lowercase());
                }
            }
            "--auto-exit-ms" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --auto-exit-ms")?;
                let ms = v
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid --auto-exit-ms value: {v}"))?;
                cfg.auto_exit_ms = Some(ms);
            }
            "--perf-log" => {
                idx += 1;
                let v = raw.get(idx).ok_or("Missing value for --perf-log")?;
                if !v.trim().is_empty() {
                    cfg.perf_log = Some(PathBuf::from(v));
                }
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
        idx += 1;
    }

    Ok(cfg)
}

pub fn usage_text() -> &'static str {
    concat!(
        "UnityMeshSetup — native Direct2D installer, uninstaller, and public GitHub Releases updater for UnityMesh VPN\n",
        "\n",
        "Usage:\n",
        "  UnityMeshSetup.exe                                    Launch native GUI wizard (auto-detect mode)\n",
        "  UnityMeshSetup.exe install [--stage-dir <dir>] [--online] [--repo <owner/name>] [--tag <vX.Y.Z>] [--silent] [--dry-run]\n",
        "  UnityMeshSetup.exe install-service [--stage-dir <dir>] [--base-dir <dir>] [--progress-file <p>]\n",
        "  UnityMeshSetup.exe install-user [--base-dir <dir>] [--is-update] [--no-launch] [--no-desktop-shortcut] [--no-autostart]\n",
        "  UnityMeshSetup.exe uninstall [--base-dir <dir>] [--silent] [--dry-run]\n",
        "  UnityMeshSetup.exe update [--check-only] [--force] [--full] [--silent] [--repo <owner/name>] [--tag <vX.Y.Z>]\n",
        "  UnityMeshSetup.exe pack-release [--stage-dir <dir>] [--out-dir <dir>]\n",
        "  UnityMeshSetup.exe --preview-screen <install|maintenance|online|update|progress|uninstall|done|error> [--base-dir <tmp>] [--auto-exit-ms <ms>] [--perf-log <file>]\n",
        "  UnityMeshSetup.exe --version | --self-check | --help\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_args_defaults_to_auto_gui_and_headless_flags_stay_cli() {
        let empty = parse_args(Vec::<&str>::new()).unwrap();
        assert_eq!(empty.command, CommandKind::AutoGui);
        assert!(empty.should_launch_gui());

        let gui_upd = parse_args(["update"]).unwrap();
        assert!(gui_upd.should_launch_gui());
        let cli_upd = parse_args(["update", "--check-only"]).unwrap();
        assert!(!cli_upd.should_launch_gui());
        let silent_upd = parse_args(["update", "--silent"]).unwrap();
        assert!(!silent_upd.should_launch_gui());

        let gui_uninst = parse_args(["uninstall"]).unwrap();
        assert!(gui_uninst.should_launch_gui());
        let cli_uninst = parse_args(["uninstall", "--dry-run"]).unwrap();
        assert!(!cli_uninst.should_launch_gui());
        let elev_uninst = parse_args(["uninstall", "--elevated"]).unwrap();
        assert!(!elev_uninst.should_launch_gui());

        let preview = parse_args([
            "--preview-screen",
            "online",
            "--auto-exit-ms",
            "500",
            "--no-os-hooks",
        ])
        .unwrap();
        assert_eq!(preview.command, CommandKind::AutoGui);
        assert_eq!(preview.preview_screen.as_deref(), Some("online"));
        assert_eq!(preview.auto_exit_ms, Some(500));
        assert!(preview.no_os_hooks);
        assert!(preview.should_launch_gui());
    }

    #[test]
    fn parses_all_subcommands_and_flags() {
        let a = parse_args(["update", "--check-only", "--silent", "--force", "--full"]).unwrap();
        assert_eq!(a.command, CommandKind::Update);
        assert!(a.check_only && a.silent && a.no_pause && a.force && a.full);

        let b = parse_args([
            "install",
            "--stage-dir",
            r"C:\Папка с пробелами\UnityMesh",
            "--no-pause",
            "--no-desktop-shortcut",
            "--no-autostart",
        ])
        .unwrap();
        assert_eq!(b.command, CommandKind::Install);
        assert!(b.no_desktop_shortcut && b.no_autostart);
        assert_eq!(
            b.stage_dir.as_deref(),
            Some(std::path::Path::new(r"C:\Папка с пробелами\UnityMesh"))
        );

        let c = parse_args(["uninstall", "--silent", "--dry-run"]).unwrap();
        assert_eq!(c.command, CommandKind::Uninstall);
        assert!(c.silent && c.dry_run);

        let d = parse_args([
            "install-service",
            "--elevated",
            "--progress-file",
            r"C:\Temp\prog.jsonl",
        ])
        .unwrap();
        assert_eq!(d.command, CommandKind::InstallService);
        assert!(d.elevated);
        assert_eq!(
            d.progress_file.as_deref(),
            Some(std::path::Path::new(r"C:\Temp\prog.jsonl"))
        );

        let pack = parse_args([
            "pack-release",
            "--stage-dir",
            r"C:\repo",
            "--out-dir",
            r"C:\out",
        ])
        .unwrap();
        assert_eq!(pack.command, CommandKind::PackRelease);
        assert!(!pack.should_launch_gui());
        assert_eq!(
            pack.out_dir.as_deref(),
            Some(std::path::Path::new(r"C:\out"))
        );

        let mirror = parse_args([
            "update",
            "--check-only",
            "--tag",
            "v3.21.0",
            "--release-base-url",
            "http://127.0.0.1:8080/rel/",
        ])
        .unwrap();
        assert_eq!(mirror.tag.as_deref(), Some("v3.21.0"));
        assert_eq!(
            mirror.release_base_url.as_deref(),
            Some("http://127.0.0.1:8080/rel")
        );

        assert!(parse_args(["bogus"]).is_err());
        assert!(parse_args(["install", "--stage-dir"]).is_err());
    }
}
