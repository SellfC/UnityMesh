use std::path::{Path, PathBuf};

pub const DEFAULT_BASE_DIR: &str = r"C:\Users\Public\Documents\UnityMeshVPN";
pub const DEFAULT_CONTROL_PORT: u16 = 10810;
pub const HTTP_SHIELD_PORT: u16 = 10813;
pub const XRAY_DIAG_HTTP_PORT: u16 = 10894;
pub const XRAY_METRICS_PORT: u16 = 10814;
pub const XRAY_API_PORT: u16 = 10819;
pub const HY2_RELAY_PORT: u16 = 10895;
pub const DEFAULT_SOCKS_PORT: u16 = 10808;
pub const SINGBOX_SOCKS_PORT: u16 = 10812;

#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub base_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub bind_port: u16,
    pub no_os_hooks: bool,
    pub manage_shields: bool,
    pub is_service: bool,
}

impl DaemonConfig {
    pub fn new(
        base_dir: PathBuf,
        bin_dir: Option<PathBuf>,
        bind_port: u16,
        no_os_hooks: bool,
        is_service: bool,
    ) -> Self {
        let resolved_bin = bin_dir.unwrap_or_else(|| base_dir.join("bin"));
        // In unprivileged sandbox mode on an alternate bind port, avoid clobbering
        // the live host's 10808/10812/10813 proxy shield listeners unless explicitly enabled.
        let manage_shields = !(no_os_hooks && bind_port != DEFAULT_CONTROL_PORT);
        Self {
            base_dir,
            bin_dir: resolved_bin,
            bind_port,
            no_os_hooks,
            manage_shields,
            is_service,
        }
    }

    pub fn production_service() -> Self {
        let base = PathBuf::from(DEFAULT_BASE_DIR);
        Self::new(base, None, DEFAULT_CONTROL_PORT, false, true)
    }

    pub fn log_dir(&self) -> PathBuf {
        self.base_dir.join("logs")
    }

    pub fn probe_dir(&self) -> PathBuf {
        self.base_dir.join("probe")
    }

    pub fn daemon_log_path(&self) -> PathBuf {
        self.log_dir().join("daemon.log")
    }

    pub fn service_log_path(&self) -> PathBuf {
        self.log_dir().join("service.log")
    }

    pub fn xray_exe(&self) -> PathBuf {
        self.bin_dir.join("xray.exe")
    }

    pub fn singbox_exe(&self) -> PathBuf {
        self.bin_dir.join("sing-box.exe")
    }

    pub fn wintun_dll(&self) -> PathBuf {
        self.bin_dir.join("wintun.dll")
    }

    pub fn geosite_dat(&self) -> PathBuf {
        self.bin_dir.join("geosite.dat")
    }

    pub fn geoip_dat(&self) -> PathBuf {
        self.bin_dir.join("geoip.dat")
    }

    pub fn xray_runtime_cfg(&self) -> PathBuf {
        self.base_dir.join("xray.runtime.json")
    }

    pub fn xray_rules_cfg(&self) -> PathBuf {
        self.base_dir.join("xray.rules.json")
    }

    pub fn xray_direct_cfg(&self) -> PathBuf {
        self.base_dir.join("xray-direct.json")
    }

    pub fn singbox_cfg(&self) -> PathBuf {
        self.base_dir.join("sing-box.json")
    }

    pub fn singbox_runtime_cfg(&self) -> PathBuf {
        self.base_dir.join("sing-box.runtime.json")
    }

    pub fn hy2_cfg(&self) -> PathBuf {
        self.base_dir.join("hy2-relay.json")
    }

    pub fn xray_access_log(&self) -> PathBuf {
        self.log_dir().join("xray-access.log")
    }

    pub fn state_path(&self) -> PathBuf {
        self.base_dir.join("state.json")
    }

    pub fn subs_path(&self) -> PathBuf {
        self.base_dir.join("subscriptions.json")
    }

    pub fn token_path(&self) -> PathBuf {
        self.base_dir.join("auth.token")
    }

    pub fn geodata_last_check_path(&self) -> PathBuf {
        self.base_dir.join("geodata-lastcheck.txt")
    }

    pub fn geodata_last_result_path(&self) -> PathBuf {
        self.log_dir().join("geodata-last-result.txt")
    }

    pub fn geodata_ready_dir(&self) -> PathBuf {
        self.log_dir().join("geodata-ready")
    }

    pub fn geodata_stage_dir(&self) -> PathBuf {
        self.log_dir().join("geodata-stage")
    }

    pub fn singbox_cache_db(&self) -> PathBuf {
        self.log_dir().join("sing-box-cache.db")
    }

    pub fn gui_exe(&self) -> PathBuf {
        self.base_dir.join("UnityMeshVPN.exe")
    }

    pub fn has_geosite(&self) -> bool {
        self.geosite_dat().is_file()
    }

    pub fn has_geoip(&self) -> bool {
        self.geoip_dat().is_file()
    }

    pub fn path_str(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }
}
