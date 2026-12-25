use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Local, Utc};
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::{watch, Mutex};
use tokio::task::JoinHandle;
use unitymesh_core::atomic_io::{
    load_state_file_with_status, load_subscriptions_file_with_status, save_state_file,
};
use unitymesh_core::domains::{is_safe_extra_cidr, parse_clean_domains, resolve_browser_spec};
use unitymesh_core::models::{
    default_apps, sanitize_daemon_error, AppEntry, DaemonState, StatusResponse, SubscriptionNode,
    SubscriptionRecord, SubscriptionView, SubscriptionsFile, SubscriptionsResponse, TunPlan,
};
use unitymesh_core::scoring::{
    auto_selectable_nodes, is_health_probe_stall_artifact, select_diverse_candidates,
    DegradeAntiFlap, DegradeDecision, ProbeKind, ProfilePenaltyTracker,
};
use unitymesh_core::singbox::{
    build_active_tun_plan, build_hy2_config, build_singbox_runtime_config, tun_plan_signature,
    SingBoxRuntimeParams,
};
use unitymesh_core::uri::rebuild_subscription_nodes;
use unitymesh_core::xray::{
    build_xray_rules_payload, build_xray_runtime_config, XrayRuntimeParams,
};
use uuid::Uuid;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::{
    DaemonConfig, DEFAULT_SOCKS_PORT, HTTP_SHIELD_PORT, HY2_RELAY_PORT, SINGBOX_SOCKS_PORT,
    XRAY_API_PORT, XRAY_DIAG_HTTP_PORT,
};
use crate::hooks_win::{
    add_discord_nrpt, apply_all_enabled_proxy_hooks, apply_browser_auto_config,
    diagnose_app_traffic, discover_installed_browsers, enforce_discord_tun_clean, find_app_pids,
    get_antigravity_mcp_domains, get_installed_builtin_apps, has_unitymesh_nrpt_rule,
    is_startup_approved_disabled, query_tcp_connections_for_pids, read_external_nrpt_namespaces,
    remove_browser_auto_config, remove_discord_nrpt, remove_spotify_proxy_prefs,
    resolve_custom_app_preset_with_scan, suspend_all_proxy_hooks, sync_spotify_prefs,
    sync_webview_proxy_policies, terminate_app_processes_for_autofix, test_is_chromium_app,
    test_safe_local_app_exe, ExeScanCache,
};
use crate::logging::{rotate_log_file, DaemonLogger};
use crate::net_watcher::{
    flush_system_dns_cache, get_current_network_key, get_default_route_iface_name,
    get_net_fingerprint, get_tun_interface_info, query_unbiased_seconds,
    sync_system_clock_if_skewed, NetFingerprint, NetWatcher,
};
use crate::prober::{
    build_captured_domains_json, fetch_subscription_payload, find_free_loopback_ports,
    invoke_leak_and_ip_check, probe_tcp_batch, resolve_ipv4_udp_batch, run_geodata_update_worker,
    select_fastest_profile_parallel, test_port_listening, test_profile_live, test_socks_listening,
    test_vpn_server_reachable, PROBE_36K_MIN_BYTES, PROBE_36K_PRIMARY_URL,
};
use crate::shield::{AppProxyShield, AppShieldPortSpec, HttpProxyShield};
use crate::win_acl::{
    ensure_admin_only_probe_dir, set_auth_token_acl, write_admin_only_file,
    write_file_atomic_with_acl,
};
use crate::win_job::{
    set_current_process_normal_priority, spawn_hidden_child, stop_processes_by_exact_path,
    ManagedChild, ProcessJob,
};

const HEALTH_INTERVAL_SEC: f64 = 15.0;
const HEALTH_RETRY_INTERVAL_SEC: f64 = 1.0;

#[derive(Debug, Clone)]
pub struct LoadedSubscription {
    pub record: SubscriptionRecord,
    pub nodes: Vec<SubscriptionNode>,
}

pub struct CachedTcpRtt {
    pub rtt: i32,
    pub ts_mono: f64,
}

pub struct DaemonEngine {
    pub cfg: DaemonConfig,
    pub logger: DaemonLogger,
    pub job: Option<ProcessJob>,
    pub http_shield: Arc<HttpProxyShield>,
    pub app_shield: Arc<AppProxyShield>,
    pub status_snapshot: Arc<RwLock<String>>,
    pub pac_domains: Arc<RwLock<Vec<String>>>,
    pub auth_token: Arc<RwLock<String>>,
    pub vpn_starting: Arc<AtomicBool>,
    pub shutdown_requested: Arc<AtomicBool>,
    pub shutdown_tx: watch::Sender<bool>,

    pub state: DaemonState,
    pub subscriptions: Vec<LoadedSubscription>,
    pub vpn_enabled: bool,
    pub xray_mode: String,
    pub connected_at: Option<Instant>,
    pub vpn_server_host: String,
    pub vpn_server_port: u16,

    pub xray_proc: Option<ManagedChild>,
    pub sb_proc: Option<ManagedChild>,
    pub hy2_proc: Option<ManagedChild>,
    pub hy2_active_cfg_json: String,

    pub started_mono: Instant,
    pub last_xray_started_mono: f64,
    pub last_wake_mono: f64,
    pub last_clock_sync_mono: f64,
    pub last_has_net: bool,
    pub last_net_fingerprint: String,

    pub cached_socks_ok: bool,
    pub cached_tun_up: bool,
    pub cached_tun_metric: i32,
    pub cached_def_iface: String,
    pub cached_nrpt: bool,
    pub cached_local_dns: String,
    pub active_singbox_local_dns: String,
    pub cache_last_mono: f64,

    pub external_nrpt_cache: HashSet<String>,
    pub external_nrpt_last_mono: f64,

    pub cached_spotify_ips: Vec<String>,
    pub cached_spotify_ips_mono: f64,
    pub cached_spotify_ips_net_key: String,

    pub tcp_rtt_cache: HashMap<String, CachedTcpRtt>,
    pub tcp_rtt_cache_net_key: String,

    pub penalty_tracker: ProfilePenaltyTracker,
    pub degrade_anti_flap: DegradeAntiFlap,
    pub last_probe_rtt_ms: i32,
    pub health_probe_counter: u64,
    pub health_probe_toggle: bool,
    pub health_fail_count: u32,
    pub failover_streak: u32,
    pub last_health_probe_mono: f64,
    pub last_health_probe_failed_payload: bool,
    pub last_loop_wall_jump_sec: f64,
    pub socks_dead_streak: u32,
    pub sb_fail_streak: u32,
    pub sb_next_retry_mono: f64,
    pub last_tun_clean_mono: f64,
    pub last_access_log_trim_mono: f64,

    pub wake_recovery_pending: bool,
    pub wake_recovery_reason: String,
    pub wake_recovery_started_mono: f64,
    pub wake_recovery_deadline_mono: f64,
    pub wake_recovery_last_check_mono: f64,

    pub dom_capture_active: bool,
    pub dom_capture_started_at: Option<Instant>,
    pub dom_capture_start_offset: u64,

    pub geodata_task: Option<JoinHandle<()>>,
    pub geodata_manual_pending: bool,

    pub last_error_code: String,
    pub last_error_detail: String,
    pub exe_scan_cache: ExeScanCache,
}

impl DaemonEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: DaemonConfig,
        logger: DaemonLogger,
        job: Option<ProcessJob>,
        http_shield: Arc<HttpProxyShield>,
        app_shield: Arc<AppProxyShield>,
        status_snapshot: Arc<RwLock<String>>,
        pac_domains: Arc<RwLock<Vec<String>>>,
        auth_token: Arc<RwLock<String>>,
        vpn_starting: Arc<AtomicBool>,
        shutdown_requested: Arc<AtomicBool>,
        shutdown_tx: watch::Sender<bool>,
    ) -> Self {
        Self {
            cfg,
            logger,
            job,
            http_shield,
            app_shield,
            status_snapshot,
            pac_domains,
            auth_token,
            vpn_starting,
            shutdown_requested,
            shutdown_tx,
            state: DaemonState::default(),
            subscriptions: Vec::new(),
            vpn_enabled: false,
            xray_mode: "stopped".to_string(),
            connected_at: None,
            vpn_server_host: String::new(),
            vpn_server_port: 0,
            xray_proc: None,
            sb_proc: None,
            hy2_proc: None,
            hy2_active_cfg_json: String::new(),
            started_mono: Instant::now(),
            last_xray_started_mono: 0.0,
            last_wake_mono: -10_000.0,
            last_clock_sync_mono: -10_000.0,
            last_has_net: false,
            last_net_fingerprint: String::new(),
            cached_socks_ok: false,
            cached_tun_up: false,
            cached_tun_metric: 0,
            cached_def_iface: String::new(),
            cached_nrpt: false,
            cached_local_dns: "1.1.1.1".to_string(),
            active_singbox_local_dns: String::new(),
            cache_last_mono: -10_000.0,
            external_nrpt_cache: HashSet::new(),
            external_nrpt_last_mono: -10_000.0,
            cached_spotify_ips: Vec::new(),
            cached_spotify_ips_mono: -10_000.0,
            cached_spotify_ips_net_key: String::new(),
            tcp_rtt_cache: HashMap::new(),
            tcp_rtt_cache_net_key: String::new(),
            penalty_tracker: ProfilePenaltyTracker::new(),
            degrade_anti_flap: DegradeAntiFlap::new(),
            last_probe_rtt_ms: -1,
            health_probe_counter: 0,
            health_probe_toggle: false,
            health_fail_count: 0,
            failover_streak: 0,
            last_health_probe_mono: -10_000.0,
            last_health_probe_failed_payload: false,
            last_loop_wall_jump_sec: 0.0,
            socks_dead_streak: 0,
            sb_fail_streak: 0,
            sb_next_retry_mono: 0.0,
            last_tun_clean_mono: 0.0,
            last_access_log_trim_mono: 0.0,
            wake_recovery_pending: false,
            wake_recovery_reason: String::new(),
            wake_recovery_started_mono: 0.0,
            wake_recovery_deadline_mono: 0.0,
            wake_recovery_last_check_mono: -10_000.0,
            dom_capture_active: false,
            dom_capture_started_at: None,
            dom_capture_start_offset: 0,
            geodata_task: None,
            geodata_manual_pending: false,
            last_error_code: String::new(),
            last_error_detail: String::new(),
            exe_scan_cache: ExeScanCache::new(),
        }
    }

    pub fn mono_sec(&self) -> f64 {
        self.started_mono.elapsed().as_secs_f64()
    }

    pub fn set_daemon_error(&mut self, code: &str, detail: &str) {
        let (c, d) = sanitize_daemon_error(code, detail);
        self.last_error_code = c;
        self.last_error_detail = d;
        self.publish_status_snapshot();
    }

    pub fn clear_daemon_error(&mut self) {
        if !self.last_error_code.is_empty() || !self.last_error_detail.is_empty() {
            self.last_error_code.clear();
            self.last_error_detail.clear();
            self.publish_status_snapshot();
        }
    }

    pub fn all_subscription_nodes(&self) -> Vec<SubscriptionNode> {
        let mut all = Vec::new();
        for s in &self.subscriptions {
            all.extend(s.nodes.iter().cloned());
        }
        all
    }

    pub fn get_profile_by_id(&self, id: &str) -> Option<SubscriptionNode> {
        if id.trim().is_empty() {
            return None;
        }
        for s in &self.subscriptions {
            if let Some(n) = s.nodes.iter().find(|n| n.id == id) {
                return Some(n.clone());
            }
        }
        None
    }

    pub fn get_sub_index_by_id(&self, sub_id: &str) -> Option<usize> {
        self.subscriptions
            .iter()
            .position(|s| s.record.id == sub_id)
    }

    pub fn get_active_profile(&self) -> Option<SubscriptionNode> {
        if let Some(found) = self.get_profile_by_id(&self.state.active_profile) {
            return Some(found);
        }
        if let Some(sub_id) = self.state.preferred_profile.strip_prefix("sub_auto_") {
            if let Some(sub) = self.subscriptions.iter().find(|s| s.record.id == sub_id) {
                if let Some(first) = sub.nodes.first() {
                    return Some(first.clone());
                }
            }
        }
        self.all_subscription_nodes().into_iter().next()
    }

    pub fn load_subscriptions(&mut self) {
        self.subscriptions.clear();
        if let Some((sf, from_bak)) = load_subscriptions_file_with_status(&self.cfg.subs_path()) {
            if from_bak {
                self.logger
                    .log("WARNING: Recovered valid data from backup: subscriptions.json.bak");
            }
            for mut rec in sf.subscriptions {
                let sid = rec.id.trim().to_string();
                if sid.is_empty() {
                    continue;
                }
                rec.id = sid;
                if rec.name.trim().is_empty() {
                    rec.name = "Подписка".to_string();
                }
                let nodes = rebuild_record_nodes(&rec, &HashMap::new());
                self.subscriptions
                    .push(LoadedSubscription { record: rec, nodes });
            }
        }
    }

    pub fn save_subscriptions(&self) {
        let sf = SubscriptionsFile {
            subscriptions: self
                .subscriptions
                .iter()
                .map(|s| s.record.clone())
                .collect(),
        };
        match serde_json::to_string(&sf) {
            Ok(json) => {
                if let Err(e) = write_file_atomic_with_acl(
                    &self.cfg.subs_path(),
                    &json,
                    true,
                    true,
                    self.cfg.no_os_hooks,
                ) {
                    self.logger
                        .log(&format!("ERROR saving subscriptions.json: {e}"));
                }
            }
            Err(e) => self
                .logger
                .log(&format!("ERROR serializing subscriptions.json: {e}")),
        }
    }

    pub fn get_subscriptions_json(&self) -> String {
        let resp = SubscriptionsResponse {
            subscriptions: self
                .subscriptions
                .iter()
                .map(|s| SubscriptionView::from_record(&s.record, &s.nodes))
                .collect(),
        };
        serde_json::to_string(&resp).unwrap_or_else(|_| "{\"subscriptions\":[]}".to_string())
    }

    pub fn save_state(&mut self) {
        if let Some(disc) = self.state.apps.iter().find(|a| a.id == "discord") {
            self.state.discord_tun_enabled = disc.enabled;
        }
        let act_id = self.get_active_profile().map(|p| p.id).unwrap_or_default();
        self.state.active_profile = act_id;
        if self.state.preferred_profile.trim().is_empty() {
            self.state.preferred_profile = "auto".to_string();
        }
        if self.state.profile_epoch == 0 {
            self.state.profile_epoch = 3;
        }
        if let Err(e) = save_state_file(&self.cfg.state_path(), &self.state) {
            self.logger
                .log(&format!("ERROR: Failed to save state.json: {e}"));
        }
    }

    pub fn load_state(&mut self) {
        let mut needs_save = false;
        let all_nodes = self.all_subscription_nodes();
        let default_active = all_nodes.first().map(|n| n.id.clone()).unwrap_or_default();

        if let Some((mut loaded, from_bak)) = load_state_file_with_status(&self.cfg.state_path()) {
            if from_bak {
                self.logger
                    .log("WARNING: Recovered valid data from backup: state.json.bak");
            }
            if loaded.profile_epoch < 3 {
                loaded.profile_epoch = 3;
                needs_save = true;
            }
            let pref = loaded.preferred_profile.trim().to_string();
            if pref == "auto" {
                loaded.preferred_profile = "auto".to_string();
            } else if let Some(sid) = pref.strip_prefix("sub_auto_") {
                if self.get_sub_index_by_id(sid).is_some() {
                    loaded.preferred_profile = pref;
                } else {
                    loaded.preferred_profile = "auto".to_string();
                    needs_save = true;
                }
            } else if self.get_profile_by_id(&pref).is_some() {
                loaded.preferred_profile = pref.clone();
                loaded.active_profile = pref;
            } else {
                loaded.preferred_profile = "auto".to_string();
                needs_save = true;
            }

            if !loaded.active_profile.trim().is_empty() {
                if self.get_profile_by_id(&loaded.active_profile).is_none() {
                    loaded.active_profile = default_active;
                    needs_save = true;
                }
            } else if !default_active.is_empty() {
                loaded.active_profile = default_active;
                needs_save = true;
            }

            // Deduplicate ignored_exes (lowercased)
            let mut clean_ign = Vec::new();
            for ix in loaded.ignored_exes {
                let norm = ix.trim().to_ascii_lowercase();
                if !norm.is_empty() && !clean_ign.contains(&norm) {
                    clean_ign.push(norm);
                }
            }
            loaded.ignored_exes = clean_ign;
            loaded.custom_direct_domains =
                parse_clean_domains(&loaded.custom_direct_domains.join(","));
            loaded.custom_proxy_domains =
                parse_clean_domains(&loaded.custom_proxy_domains.join(","));

            // Filter network_profiles to existing node IDs (max 20)
            let mut clean_np = BTreeMap::new();
            for (k, v) in loaded.network_profiles {
                if self.get_profile_by_id(&v).is_some() && clean_np.len() < 20 {
                    clean_np.insert(k, v);
                } else {
                    needs_save = true;
                }
            }
            loaded.network_profiles = clean_np;

            // Canonical installed built-ins + custom apps
            let mut final_apps = get_installed_builtin_apps(
                loaded.discord_tun_enabled,
                &loaded.apps,
                self.cfg.no_os_hooks,
            );
            for custom in &loaded.apps {
                let c_leaf = Path::new(custom.exe.trim().trim_matches('"'))
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !custom.builtin
                    && !matches!(
                        custom.id.as_str(),
                        "spotify" | "discord" | "serein" | "telegram"
                    )
                    && !matches!(
                        c_leaf.as_str(),
                        "telegram.exe" | "discord.exe" | "serein.exe" | "spotify.exe"
                    )
                {
                    final_apps.push(custom.clone());
                }
            }
            if final_apps.len() != loaded.apps.len() {
                needs_save = true;
            }
            loaded.apps = final_apps;
            self.state = loaded;
        } else {
            let mut st = DaemonState {
                active_profile: default_active,
                ..DaemonState::default()
            };
            st.apps = get_installed_builtin_apps(true, &[], self.cfg.no_os_hooks);
            self.state = st;
            needs_save = true;
        }

        if let Some(disc) = self.state.apps.iter().find(|a| a.id == "discord") {
            self.state.discord_tun_enabled = disc.enabled;
        }
        if needs_save {
            self.save_state();
        }
    }

    pub fn sync_pac_bypass_domains(&self) {
        if let Ok(mut guard) = self.pac_domains.write() {
            *guard = self.state.custom_direct_domains.clone();
        }
    }

    pub fn build_status_response(&mut self) -> StatusResponse {
        let xray_running = self
            .xray_proc
            .as_mut()
            .is_some_and(ManagedChild::is_running);
        let mode_str = if xray_running {
            self.xray_mode.clone()
        } else {
            "stopped".to_string()
        };
        let sb_running = self.sb_proc.as_mut().is_some_and(ManagedChild::is_running);
        let socks_ok = xray_running && self.cached_socks_ok;
        let uptime_sec = if self.vpn_enabled {
            self.connected_at
                .map(|t| t.elapsed().as_secs())
                .unwrap_or(0)
        } else {
            0
        };
        let disc_enabled = self
            .state
            .apps
            .iter()
            .find(|a| a.id == "discord")
            .is_some_and(|a| a.enabled);
        let prof = self.get_active_profile();
        let total_nodes = self.all_subscription_nodes().len();
        let pref_prof = if self.state.preferred_profile.trim().is_empty() {
            "auto".to_string()
        } else {
            self.state.preferred_profile.clone()
        };
        let lat_ms = if self.vpn_enabled {
            self.last_probe_rtt_ms
        } else {
            -1
        };
        let (act_id, act_label, act_port, srv_host) = match prof {
            Some(p) => (
                p.id,
                p.label,
                p.port,
                if !p.host.is_empty() {
                    p.host
                } else {
                    self.vpn_server_host.clone()
                },
            ),
            None => (
                String::new(),
                String::new(),
                0,
                self.vpn_server_host.clone(),
            ),
        };

        StatusResponse {
            vpn_enabled: self.vpn_enabled,
            discord_tun_enabled: disc_enabled,
            autostart_vpn: self.state.autostart_vpn,
            bypass_ru: self.state.bypass_ru,
            full_vpn: self.state.full_vpn,
            xray_running,
            xray_mode: mode_str,
            singbox_running: sb_running,
            socks_listening: socks_ok,
            tun_up: self.cached_tun_up,
            tun_metric: self.cached_tun_metric,
            default_route_iface: self.cached_def_iface.clone(),
            nrpt_active: self.cached_nrpt,
            uptime_sec,
            active_profile: act_id,
            active_profile_label: act_label,
            active_port: act_port,
            preferred_profile: pref_prof,
            latency_ms: lat_ms,
            custom_direct_domains: self.state.custom_direct_domains.clone(),
            custom_proxy_domains: self.state.custom_proxy_domains.clone(),
            apps: self.state.apps.clone(),
            server_host: srv_host,
            starting: self.vpn_starting.load(Ordering::Acquire),
            subscriptions_count: self.subscriptions.len(),
            total_nodes,
            last_error_code: self.last_error_code.clone(),
            last_error_detail: self.last_error_detail.clone(),
        }
    }

    pub async fn get_status_json_live(&mut self) -> String {
        let xray_running = self
            .xray_proc
            .as_mut()
            .is_some_and(ManagedChild::is_running);
        if xray_running {
            self.cached_socks_ok = test_socks_listening().await;
        } else {
            self.cached_socks_ok = false;
        }
        let resp = self.build_status_response();
        let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
        if let Ok(mut guard) = self.status_snapshot.write() {
            *guard = json.clone();
        }
        json
    }

    pub fn publish_status_snapshot(&mut self) {
        let resp = self.build_status_response();
        if let Ok(json) = serde_json::to_string(&resp) {
            if let Ok(mut guard) = self.status_snapshot.write() {
                *guard = json;
            }
        }
    }

    pub fn get_external_nrpt_namespaces(&mut self, force: bool) -> HashSet<String> {
        let now = self.mono_sec();
        if !force && (now - self.external_nrpt_last_mono) < 30.0 {
            return self.external_nrpt_cache.clone();
        }
        self.external_nrpt_cache = read_external_nrpt_namespaces(self.cfg.no_os_hooks);
        self.external_nrpt_last_mono = now;
        self.external_nrpt_cache.clone()
    }

    pub fn get_active_tun_plan(&mut self) -> TunPlan {
        let ext = self.get_external_nrpt_namespaces(false);
        let mcp = get_antigravity_mcp_domains(self.cfg.no_os_hooks);
        let srv = (!self.vpn_server_host.is_empty()).then_some(self.vpn_server_host.as_str());
        let dns = (!self.cached_local_dns.is_empty()).then_some(self.cached_local_dns.as_str());
        build_active_tun_plan(&self.state, &ext, &mcp, srv, dns)
    }

    pub fn refresh_net_cache(&mut self, force: bool) {
        let now = self.mono_sec();
        if !force && (now - self.cache_last_mono) < 15.0 {
            return;
        }
        let tun = get_tun_interface_info("unitymesh-discord");
        self.cached_tun_up = tun.exists && tun.up;
        self.cached_tun_metric = if self.cached_tun_up { tun.metric_v4 } else { 0 };

        let fp = get_net_fingerprint();
        if force {
            let def_iface = get_default_route_iface_name();
            self.cached_def_iface = if !def_iface.is_empty() {
                def_iface
            } else {
                fp.iface_name.clone()
            };
            self.cached_nrpt = has_unitymesh_nrpt_rule(self.cfg.no_os_hooks);
        } else if fp.has_net && !fp.iface_name.is_empty() {
            self.cached_def_iface = fp.iface_name.clone();
        }

        if fp.has_net && fp.dns.parse::<Ipv4Addr>().is_ok() {
            let octs = fp
                .dns
                .parse::<Ipv4Addr>()
                .map(|ip| ip.octets())
                .unwrap_or([127, 0, 0, 1]);
            if octs[0] != 127 && !(octs[0] == 172 && octs[1] == 20 && octs[2] == 0) {
                self.cached_local_dns = fp.dns;
            }
        }
        self.cache_last_mono = self.mono_sec();
    }

    pub async fn sync_app_proxy_shield_ports(&self) {
        if !self.cfg.manage_shields {
            return;
        }
        let mut seen = HashSet::new();
        let mut specs = Vec::new();
        seen.insert(DEFAULT_SOCKS_PORT);
        specs.push(AppShieldPortSpec {
            listen_port: DEFAULT_SOCKS_PORT,
            backend_port: DEFAULT_SOCKS_PORT + 10_000,
            is_socks: true,
            strict_vpn_only: false,
        });
        seen.insert(SINGBOX_SOCKS_PORT);
        specs.push(AppShieldPortSpec {
            listen_port: SINGBOX_SOCKS_PORT,
            backend_port: SINGBOX_SOCKS_PORT + 10_000,
            is_socks: true,
            strict_vpn_only: true,
        });
        for a in &self.state.apps {
            if a.port > 0 && seen.insert(a.port) {
                specs.push(AppShieldPortSpec {
                    listen_port: a.port,
                    backend_port: a.port.saturating_add(10_000),
                    is_socks: true,
                    strict_vpn_only: false,
                });
            }
            if a.http_port > 0 && seen.insert(a.http_port) {
                specs.push(AppShieldPortSpec {
                    listen_port: a.http_port,
                    backend_port: a.http_port.saturating_add(10_000),
                    is_socks: false,
                    strict_vpn_only: false,
                });
            }
        }
        let prev = self.app_shield.listening_port_count();
        let next = self.app_shield.sync_ports(&specs).await;
        if next != prev {
            let ports_s: Vec<String> = specs.iter().map(|s| s.listen_port.to_string()).collect();
            self.logger.log(&format!(
                "Synced AppProxyShield ports ({next} listening: {})",
                ports_s.join(",")
            ));
        }
    }

    pub async fn stop_hy2_relay(&mut self) {
        self.hy2_active_cfg_json.clear();
        if let Some(mut p) = self.hy2_proc.take() {
            if p.is_running() {
                self.logger
                    .log(&format!("Stopping Hysteria2 relay PID={}", p.pid()));
                p.kill_and_wait(Duration::from_secs(2)).await;
            }
        }
        if !self.cfg.no_os_hooks {
            let dl = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < dl {
                if !test_port_listening(HY2_RELAY_PORT).await {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        }
    }

    pub async fn start_hy2_relay(&mut self, prof: &SubscriptionNode, force_restart: bool) -> bool {
        let Ok(cfg_val) = build_hy2_config(prof, HY2_RELAY_PORT, 0) else {
            return false;
        };
        let Ok(json) = serde_json::to_string(&cfg_val) else {
            return false;
        };
        if !force_restart
            && self.hy2_proc.as_mut().is_some_and(ManagedChild::is_running)
            && self.hy2_active_cfg_json == json
            && test_port_listening(HY2_RELAY_PORT).await
        {
            return true;
        }
        self.stop_hy2_relay().await;
        let hy2_log = self.cfg.log_dir().join("hy2.log");
        let hy2_err = self.cfg.log_dir().join("hy2.err.log");
        rotate_log_file(&hy2_log, 1_048_576, false);
        rotate_log_file(&hy2_err, 1_048_576, false);
        if write_file_atomic_with_acl(
            &self.cfg.hy2_cfg(),
            &json,
            false,
            true,
            self.cfg.no_os_hooks,
        )
        .is_err()
        {
            return false;
        }
        let args = vec![
            "run".to_string(),
            "-c".to_string(),
            DaemonConfig::path_str(&self.cfg.hy2_cfg()),
        ];
        let mut child = match spawn_hidden_child(
            &self.cfg.singbox_exe(),
            &args,
            &self.cfg.bin_dir,
            Some(&hy2_log),
            Some(&hy2_err),
            true,
            self.job.as_ref(),
        ) {
            Ok(c) => c,
            Err(e) => {
                self.logger
                    .log(&format!("ERROR: Failed to launch Hysteria2 relay: {e}"));
                return false;
            }
        };
        self.logger.log(&format!(
            "Started Hysteria2 relay PID={} on 127.0.0.1:{HY2_RELAY_PORT}",
            child.pid()
        ));
        let dl = Instant::now() + Duration::from_secs(5);
        while Instant::now() < dl {
            if let Some(code) = child.try_exit_code() {
                self.logger.log(&format!(
                    "ERROR: Hysteria2 relay exited prematurely with code {code}"
                ));
                return false;
            }
            if test_port_listening(HY2_RELAY_PORT).await {
                self.hy2_active_cfg_json = json;
                self.hy2_proc = Some(child);
                return true;
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        self.logger
            .log("WARNING: Timed out waiting for Hysteria2 relay :10895; stopping.");
        child.kill_and_wait(Duration::from_secs(1)).await;
        false
    }

    pub async fn stop_xray(&mut self) {
        self.http_shield.begin_recovery();
        if self.app_shield.is_vpn_active() {
            self.app_shield.begin_recovery();
        }
        if let Some(mut p) = self.xray_proc.take() {
            if p.is_running() {
                self.logger
                    .log(&format!("Stopping xray.exe PID={}", p.pid()));
                p.kill_and_wait(Duration::from_millis(1500)).await;
            }
        }
        if !self.cfg.no_os_hooks {
            let _ = stop_processes_by_exact_path(&self.cfg.xray_exe());
        }
        self.stop_hy2_relay().await;
        self.xray_mode = "stopped".to_string();
        if !self.cfg.no_os_hooks {
            let dl = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < dl {
                if !test_port_listening(XRAY_DIAG_HTTP_PORT).await
                    && !test_port_listening(20808).await
                    && !test_port_listening(20812).await
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        }
    }

    pub async fn start_xray(&mut self, vpn_on: bool, force_hy2_restart: bool) -> bool {
        let mode = if vpn_on { "proxy" } else { "direct" };
        self.http_shield.begin_recovery();
        self.app_shield.begin_recovery();
        self.sync_app_proxy_shield_ports().await;

        let cur_prof = self.get_active_profile();
        if vpn_on && cur_prof.is_none() {
            self.logger
                .log("WARNING: Aborting Start-Xray because no subscription server is configured.");
            self.xray_mode = "stopped".to_string();
            self.set_daemon_error("no_subscription_nodes", "Нет серверов подписки");
            return false;
        }
        if let Some(ref prof) = cur_prof {
            if vpn_on && prof.network == "hy2_udp" {
                if !self.start_hy2_relay(prof, force_hy2_restart).await {
                    self.logger
                        .log("ERROR: Aborting Start-Xray because Hysteria2 relay failed to start.");
                    self.xray_mode = "stopped".to_string();
                    self.set_daemon_error(
                        "hy2_start_failed",
                        "Не удалось запустить Hysteria2 relay",
                    );
                    return false;
                }
            } else {
                self.stop_hy2_relay().await;
            }
        }

        let access_log_str = DaemonConfig::path_str(&self.cfg.xray_access_log());
        let cfg_res = build_xray_runtime_config(&XrayRuntimeParams {
            vpn_on,
            state: &self.state,
            active_profile: cur_prof.as_ref(),
            local_dns_ip: &self.cached_local_dns,
            access_log_path: &access_log_str,
            has_geosite: self.cfg.has_geosite(),
            has_geoip: self.cfg.has_geoip(),
        });
        let cfg_val = match cfg_res {
            Ok(v) => v,
            Err(e) => {
                self.logger.log(&format!(
                    "ERROR building xray.runtime.json (mode={mode}): {e}"
                ));
                self.xray_mode = "stopped".to_string();
                self.stop_hy2_relay().await;
                self.set_daemon_error(
                    "xray_config_failed",
                    &format!("Не удалось собрать конфиг xray (mode={mode})"),
                );
                return false;
            }
        };
        if let Some(ref prof) = cur_prof {
            if vpn_on {
                self.vpn_server_host = prof.host.clone();
                self.vpn_server_port = prof.port;
            }
        }
        let cfg_json = match serde_json::to_string(&cfg_val) {
            Ok(s) => s,
            Err(_) => return false,
        };
        if write_file_atomic_with_acl(
            &self.cfg.xray_runtime_cfg(),
            &cfg_json,
            false,
            true,
            self.cfg.no_os_hooks,
        )
        .is_err()
        {
            self.set_daemon_error(
                "xray_config_failed",
                "Не удалось записать xray.runtime.json",
            );
            return false;
        }

        if let Some(mut old) = self.xray_proc.take() {
            old.kill_and_wait(Duration::from_secs(1)).await;
        }
        if !self.cfg.no_os_hooks {
            let _ = stop_processes_by_exact_path(&self.cfg.xray_exe());
            let stop_dl = Instant::now() + Duration::from_millis(1800);
            while Instant::now() < stop_dl {
                if !test_port_listening(XRAY_DIAG_HTTP_PORT).await
                    && !test_port_listening(20808).await
                    && !test_port_listening(20812).await
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        }

        let xray_log = self.cfg.log_dir().join("xray.log");
        let xray_err = self.cfg.log_dir().join("xray.err.log");
        rotate_log_file(&xray_log, 2_097_152, false);
        rotate_log_file(&xray_err, 2_097_152, false);

        let args = vec![
            "run".to_string(),
            "-c".to_string(),
            DaemonConfig::path_str(&self.cfg.xray_runtime_cfg()),
        ];
        let mut child = match spawn_hidden_child(
            &self.cfg.xray_exe(),
            &args,
            &self.cfg.bin_dir,
            Some(&xray_log),
            Some(&xray_err),
            true,
            self.job.as_ref(),
        ) {
            Ok(c) => c,
            Err(e) => {
                self.logger
                    .log(&format!("ERROR: Failed to launch xray.exe: {e}"));
                self.xray_mode = "stopped".to_string();
                self.cached_socks_ok = false;
                self.stop_hy2_relay().await;
                self.set_daemon_error("xray_launch_failed", "Не удалось запустить xray.exe");
                return false;
            }
        };

        let pid = child.pid();
        let now = self.mono_sec();
        self.xray_mode = mode.to_string();
        self.last_xray_started_mono = now;
        self.last_health_probe_mono = now - (HEALTH_INTERVAL_SEC - 6.0);
        self.penalty_tracker.set_stable_since_mono(now);
        self.socks_dead_streak = 0;
        self.logger
            .log(&format!("Started xray.exe PID={pid} mode={mode}"));

        let dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < dl {
            if let Some(code) = child.try_exit_code() {
                self.logger.log(&format!(
                    "ERROR: xray.exe exited prematurely with code {code}"
                ));
                self.xray_mode = "stopped".to_string();
                self.cached_socks_ok = false;
                self.stop_hy2_relay().await;
                self.set_daemon_error(
                    "xray_exited_early",
                    &format!("xray.exe завершился (код {code})"),
                );
                return false;
            }
            if test_port_listening(XRAY_DIAG_HTTP_PORT).await
                && test_port_listening(20808).await
                && test_port_listening(20812).await
                && child.is_running()
            {
                self.xray_proc = Some(child);
                self.http_shield.set_vpn_active(vpn_on);
                self.http_shield.set_backend_ready(vpn_on);
                self.app_shield.set_vpn_active(vpn_on);
                self.app_shield.set_backend_ready(vpn_on);
                self.cached_socks_ok = true;
                if vpn_on {
                    self.clear_daemon_error();
                }
                self.publish_status_snapshot();
                self.logger
                    .log(&format!("xray.exe listening (mode={mode})"));
                return true;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        self.logger.log(
            "WARNING: Timed out waiting for 127.0.0.1:10894/20808/20812; killing hung xray.exe.",
        );
        child.kill_and_wait(Duration::from_secs(1)).await;
        self.xray_mode = "stopped".to_string();
        self.cached_socks_ok = false;
        self.stop_hy2_relay().await;
        self.set_daemon_error("xray_exited_early", "Таймаут запуска локальных портов xray");
        false
    }

    pub async fn hot_update_xray_routing(&mut self) -> bool {
        if !self.vpn_enabled {
            return true;
        }
        if !self
            .xray_proc
            .as_mut()
            .is_some_and(ManagedChild::is_running)
        {
            return false;
        }
        if !test_port_listening(XRAY_API_PORT).await {
            return false;
        }
        let payload =
            build_xray_rules_payload(&self.state, self.cfg.has_geosite(), self.cfg.has_geoip());
        let Ok(json) = serde_json::to_string(&payload) else {
            return false;
        };
        if write_file_atomic_with_acl(
            &self.cfg.xray_rules_cfg(),
            &json,
            false,
            true,
            self.cfg.no_os_hooks,
        )
        .is_err()
        {
            return false;
        }
        let out = tokio::time::timeout(
            Duration::from_secs(5),
            Command::new(self.cfg.xray_exe())
                .args([
                    "api",
                    "adrules",
                    "-s",
                    &format!("127.0.0.1:{XRAY_API_PORT}"),
                    "-t",
                    "3",
                    &DaemonConfig::path_str(&self.cfg.xray_rules_cfg()),
                ])
                .current_dir(&self.cfg.bin_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW.0)
                .output(),
        )
        .await;
        if let Ok(Ok(o)) = out {
            if o.status.success() {
                self.logger.log("Hot-updated xray routing rules via :10819");
                return true;
            }
            let err_txt = String::from_utf8_lossy(&o.stderr);
            self.logger.log(&format!(
                "WARNING: xray api adrules failed ({}): {}",
                o.status,
                err_txt.trim()
            ));
        }
        false
    }

    pub async fn stop_singbox(&mut self) {
        if let Some(mut p) = self.sb_proc.take() {
            if p.is_running() {
                self.logger
                    .log(&format!("Stopping sing-box.exe PID={}", p.pid()));
                p.kill_and_wait(Duration::from_secs(3)).await;
            }
        }
        if !self.cfg.no_os_hooks {
            let dl = Instant::now() + Duration::from_secs(3);
            while Instant::now() < dl {
                if !get_tun_interface_info("unitymesh-discord").exists {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        self.cached_tun_up = false;
        self.cached_tun_metric = 0;
    }

    pub async fn start_singbox(&mut self, plan: &TunPlan) -> bool {
        if self.cfg.no_os_hooks {
            return false;
        }
        self.stop_singbox().await;
        self.refresh_net_cache(true);

        let sb_log = self.cfg.log_dir().join("sing-box.log");
        let sb_err = self.cfg.log_dir().join("sing-box.err.log");
        rotate_log_file(&sb_log, 2_097_152, false);
        rotate_log_file(&sb_err, 2_097_152, false);

        let dns_ip = self.cached_local_dns.clone();
        self.active_singbox_local_dns = dns_ip.clone();

        // Resolve VPN server IPv4s for Full-VPN exclusion
        let act_prof = self.get_active_profile();
        let mut resolved_srv_ips = Vec::new();
        if plan.full_vpn {
            let mut hostnames = Vec::new();
            for h in [
                Some(self.vpn_server_host.as_str()),
                act_prof.as_ref().map(|p| p.host.as_str()),
            ]
            .into_iter()
            .flatten()
            {
                let c = h.trim().trim_start_matches('[').trim_end_matches(']');
                if !c.is_empty() && c.parse::<std::net::IpAddr>().is_err() {
                    hostnames.push(c.to_string());
                }
            }
            if !hostnames.is_empty() {
                resolved_srv_ips = resolve_ipv4_udp_batch(&hostnames, &dns_ip, 1500).await;
            }
        }

        // Resolve Spotify CIDRs (cached 300s per network)
        let mut spotify_cidrs = Vec::new();
        if !plan.full_vpn && plan.domains.iter().any(|d| d == "spotify.com") {
            let fp = get_net_fingerprint();
            let net_key = get_current_network_key(&fp).await;
            let age = self.mono_sec() - self.cached_spotify_ips_mono;
            if !self.cached_spotify_ips.is_empty()
                && self.cached_spotify_ips_net_key == net_key
                && age < 300.0
            {
                spotify_cidrs = self.cached_spotify_ips.clone();
            } else {
                let sp_hosts: Vec<String> = [
                    "ap.spotify.com",
                    "apresolve.spotify.com",
                    "api.spotify.com",
                    "accounts.spotify.com",
                    "login5.spotify.com",
                    "spclient.wg.spotify.com",
                ]
                .into_iter()
                .map(String::from)
                .collect();
                let ips = resolve_ipv4_udp_batch(&sp_hosts, &dns_ip, 1200).await;
                let mut fresh = Vec::new();
                for ip in ips {
                    let cidr = format!("{ip}/32");
                    if is_safe_extra_cidr(&cidr, Some(&self.vpn_server_host), Some(&dns_ip))
                        && !fresh.contains(&cidr)
                    {
                        fresh.push(cidr);
                    }
                }
                if !fresh.is_empty() {
                    self.cached_spotify_ips = fresh.clone();
                    self.cached_spotify_ips_mono = self.mono_sec();
                    self.cached_spotify_ips_net_key = net_key;
                    spotify_cidrs = fresh;
                } else {
                    spotify_cidrs = self.cached_spotify_ips.clone();
                }
            }
        }

        let cache_db = DaemonConfig::path_str(&self.cfg.singbox_cache_db());
        let cfg_val = match build_singbox_runtime_config(&SingBoxRuntimeParams {
            plan,
            state: &self.state,
            local_dns_ip: &dns_ip,
            cache_db_path: &cache_db,
            vpn_server_host: (!self.vpn_server_host.is_empty())
                .then_some(self.vpn_server_host.as_str()),
            active_profile_host: act_prof.as_ref().map(|p| p.host.as_str()),
            resolved_server_ipv4s: &resolved_srv_ips,
            resolved_spotify_cidrs: &spotify_cidrs,
        }) {
            Ok(v) => v,
            Err(e) => {
                self.logger
                    .log(&format!("ERROR building sing-box.runtime.json: {e}"));
                self.set_daemon_error(
                    "singbox_config_failed",
                    "Не удалось собрать конфиг sing-box",
                );
                return false;
            }
        };
        let Ok(json) = serde_json::to_string(&cfg_val) else {
            return false;
        };
        if write_file_atomic_with_acl(
            &self.cfg.singbox_runtime_cfg(),
            &json,
            false,
            true,
            self.cfg.no_os_hooks,
        )
        .is_err()
        {
            self.set_daemon_error(
                "singbox_config_failed",
                "Не удалось записать sing-box.runtime.json",
            );
            return false;
        }

        let args = vec![
            "run".to_string(),
            "-c".to_string(),
            DaemonConfig::path_str(&self.cfg.singbox_runtime_cfg()),
        ];
        let mut child = match spawn_hidden_child(
            &self.cfg.singbox_exe(),
            &args,
            &self.cfg.bin_dir,
            Some(&sb_log),
            Some(&sb_err),
            true,
            self.job.as_ref(),
        ) {
            Ok(c) => c,
            Err(e) => {
                self.logger
                    .log(&format!("ERROR: Failed to launch sing-box.exe: {e}"));
                self.set_daemon_error("singbox_launch_failed", "Не удалось запустить sing-box.exe");
                return false;
            }
        };
        self.logger
            .log(&format!("Started sing-box.exe PID={}", child.pid()));

        // Wait up to 15s for Wintun interface `unitymesh-discord`
        let mut configured = false;
        let dl = Instant::now() + Duration::from_secs(15);
        while Instant::now() < dl {
            if let Some(code) = child.try_exit_code() {
                self.logger.log(&format!(
                    "WARNING: sing-box.exe exited (code={code}) while waiting for unitymesh-discord."
                ));
                break;
            }
            if enforce_discord_tun_clean(plan.full_vpn, self.cfg.no_os_hooks) {
                configured = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        if configured && child.is_running() {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = enforce_discord_tun_clean(plan.full_vpn, self.cfg.no_os_hooks);
            tokio::time::sleep(Duration::from_millis(250)).await;
            let _ = enforce_discord_tun_clean(plan.full_vpn, self.cfg.no_os_hooks);
            self.sb_proc = Some(child);
            self.refresh_net_cache(true);
            self.sb_fail_streak = 0;
            self.sb_next_retry_mono = 0.0;
            self.last_tun_clean_mono = self.mono_sec();
            self.publish_status_snapshot();
            self.logger.log(&format!(
                "Configured unitymesh-discord: Metric={}",
                self.cached_tun_metric
            ));
            return true;
        }

        child.kill_and_wait(Duration::from_secs(2)).await;
        self.refresh_net_cache(true);
        self.set_daemon_error(
            "singbox_tun_failed",
            "Туннель unitymesh-discord не поднялся",
        );
        false
    }

    pub async fn sync_singbox_and_nrpt(&mut self) {
        if !self.vpn_enabled {
            self.stop_singbox().await;
            let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
            self.cached_nrpt = false;
            return;
        }
        let _ = self.get_external_nrpt_namespaces(true);
        let plan = self.get_active_tun_plan();
        if plan.need_singbox && !self.cfg.no_os_hooks {
            if self.start_singbox(&plan).await {
                if plan.full_vpn {
                    self.cached_nrpt =
                        add_discord_nrpt(&[], true, self.cfg.no_os_hooks, &self.logger);
                } else {
                    self.cached_nrpt =
                        add_discord_nrpt(&plan.domains, false, self.cfg.no_os_hooks, &self.logger);
                }
            } else {
                let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
                self.cached_nrpt = false;
            }
        } else {
            self.stop_singbox().await;
            let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
            self.cached_nrpt = false;
        }
        flush_system_dns_cache(self.cfg.no_os_hooks);
        self.refresh_net_cache(true);
    }

    pub async fn stop_all_core_processes(&mut self) {
        self.stop_singbox().await;
        self.stop_xray().await;
        if !self.cfg.no_os_hooks {
            let _ = stop_processes_by_exact_path(&self.cfg.singbox_exe());
            let _ = stop_processes_by_exact_path(&self.cfg.xray_exe());
        }
    }

    pub async fn remember_network_profile(&mut self, profile_id: &str) {
        if profile_id.trim().is_empty() || self.get_profile_by_id(profile_id).is_none() {
            return;
        }
        let fp = get_net_fingerprint();
        let net_key = get_current_network_key(&fp).await;
        if net_key.is_empty() {
            return;
        }
        let same = self
            .state
            .network_profiles
            .get(&net_key)
            .is_some_and(|v| v == profile_id);
        self.state
            .network_profiles
            .insert(net_key.clone(), profile_id.to_string());
        while self.state.network_profiles.len() > 20 {
            if let Some(first_k) = self.state.network_profiles.keys().next().cloned() {
                self.state.network_profiles.remove(&first_k);
            } else {
                break;
            }
        }
        self.save_state();
        if !same {
            self.logger.log(&format!(
                "Remembered profile {profile_id} for network {net_key}"
            ));
        }
    }

    pub async fn test_nodes_tcp_fast(
        &mut self,
        nodes: &mut [SubscriptionNode],
        timeout_ms: u64,
        force_probe: bool,
    ) -> HashMap<String, i32> {
        let mut res = HashMap::new();
        if nodes.is_empty() {
            return res;
        }
        let fp = get_net_fingerprint();
        let net_key = get_current_network_key(&fp).await;
        if net_key != self.tcp_rtt_cache_net_key {
            self.tcp_rtt_cache.clear();
            self.tcp_rtt_cache_net_key = net_key;
        }
        let now = self.mono_sec();
        let mut to_probe_indices = Vec::new();
        for (i, n) in nodes.iter_mut().enumerate() {
            if n.network == "hy2_udp" {
                if n.rtt_ms == 0 {
                    n.rtt_ms = -1;
                }
                res.insert(n.id.clone(), n.rtt_ms);
                continue;
            }
            let ck = format!(
                "{}:{}",
                n.host
                    .trim_matches(|c| c == '[' || c == ']')
                    .to_ascii_lowercase(),
                n.port
            );
            if !force_probe {
                if let Some(entry) = self.tcp_rtt_cache.get(&ck) {
                    if (now - entry.ts_mono) < 180.0 {
                        n.rtt_ms = entry.rtt;
                        res.insert(n.id.clone(), entry.rtt);
                        continue;
                    }
                }
            }
            to_probe_indices.push(i);
        }
        if to_probe_indices.is_empty() {
            return res;
        }

        // Full-VPN direct TCP probe bypass helper via ephemeral sing-box SOCKS5
        let mut socks_port = None;
        let mut sb_bypass_proc: Option<ManagedChild> = None;
        let p_dir = ensure_admin_only_probe_dir(
            &self.cfg.probe_dir(),
            &self.cfg.log_dir(),
            self.cfg.no_os_hooks,
        );
        let bypass_cfg = p_dir.join(format!(
            "probe_tcp_bypass_{}.json",
            &Uuid::new_v4().simple().to_string()[..6]
        ));
        struct BypassCfgGuard(std::path::PathBuf);
        impl Drop for BypassCfgGuard {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }
        let _bypass_guard = BypassCfgGuard(bypass_cfg.clone());
        if self.state.full_vpn
            && self.vpn_enabled
            && self.sb_proc.as_mut().is_some_and(ManagedChild::is_running)
        {
            if let Some(&p_socks) = find_free_loopback_ports(1, 10898, 10965).first() {
                let dns_ip = if self.cached_local_dns.parse::<Ipv4Addr>().is_ok() {
                    self.cached_local_dns.clone()
                } else {
                    "1.1.1.1".to_string()
                };
                let cfg_obj = json!({
                    "log": {"level": "error"},
                    "dns": {"servers": [{"tag": "dns-local", "type": "udp", "server": dns_ip, "server_port": 53}], "final": "dns-local"},
                    "inbounds": [{"type": "socks", "tag": "socks-probe", "listen": "127.0.0.1", "listen_port": p_socks}],
                    "outbounds": [{"type": "direct", "tag": "direct"}],
                    "route": {"auto_detect_interface": true, "default_domain_resolver": "dns-local", "final": "direct"}
                });
                if let Ok(s) = serde_json::to_string(&cfg_obj) {
                    if write_admin_only_file(&bypass_cfg, s.as_bytes(), self.cfg.no_os_hooks)
                        .is_ok()
                    {
                        let args = vec![
                            "run".to_string(),
                            "-c".to_string(),
                            DaemonConfig::path_str(&bypass_cfg),
                        ];
                        if let Ok(mut c) = spawn_hidden_child(
                            &self.cfg.singbox_exe(),
                            &args,
                            &self.cfg.bin_dir,
                            None,
                            None,
                            false,
                            self.job.as_ref(),
                        ) {
                            let dl = Instant::now() + Duration::from_secs(2);
                            while Instant::now() < dl {
                                if !c.is_running() {
                                    break;
                                }
                                if test_port_listening(p_socks).await {
                                    socks_port = Some(p_socks);
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(30)).await;
                            }
                            sb_bypass_proc = Some(c);
                        }
                    }
                }
            }
        }

        let targets: Vec<(String, u16)> = to_probe_indices
            .iter()
            .map(|&idx| (nodes[idx].host.clone(), nodes[idx].port))
            .collect();
        let rtts = probe_tcp_batch(&targets, timeout_ms, socks_port).await;
        let done_mono = self.mono_sec();
        for (k, &idx) in to_probe_indices.iter().enumerate() {
            let ms = rtts.get(k).copied().unwrap_or(-1);
            nodes[idx].rtt_ms = ms;
            res.insert(nodes[idx].id.clone(), ms);
            let ck = format!(
                "{}:{}",
                nodes[idx]
                    .host
                    .trim_matches(|c| c == '[' || c == ']')
                    .to_ascii_lowercase(),
                nodes[idx].port
            );
            self.tcp_rtt_cache.insert(
                ck,
                CachedTcpRtt {
                    rtt: ms,
                    ts_mono: done_mono,
                },
            );
        }

        if let Some(mut c) = sb_bypass_proc {
            c.kill_and_wait(Duration::from_millis(800)).await;
        }
        let _ = fs::remove_file(&bypass_cfg);

        // Sync updated rtt_ms back into self.subscriptions
        for s in &mut self.subscriptions {
            for n in &mut s.nodes {
                if let Some(&ms) = res.get(&n.id) {
                    n.rtt_ms = ms;
                }
            }
        }
        res
    }

    async fn select_working_pool(
        &mut self,
        mut pool_source: Vec<SubscriptionNode>,
        reason: &str,
        exclude_node_id: &str,
        remember_network: bool,
    ) -> bool {
        if pool_source.is_empty() || self.shutdown_requested.load(Ordering::Acquire) {
            return false;
        }
        let now = self.mono_sec();
        let penalized = self.penalty_tracker.penalized_ids_at(now);
        let mut active_pool: Vec<SubscriptionNode> = auto_selectable_nodes(
            &pool_source,
            if exclude_node_id.is_empty() {
                None
            } else {
                Some(exclude_node_id)
            },
            &penalized,
            false,
        )
        .into_iter()
        .cloned()
        .collect();
        if active_pool.is_empty() {
            return false;
        }

        let _ = self
            .test_nodes_tcp_fast(&mut active_pool, 1300, false)
            .await;
        pool_source.clear();
        let pool_refs: Vec<&SubscriptionNode> = active_pool.iter().collect();
        let cands: Vec<SubscriptionNode> = select_diverse_candidates(
            &pool_refs,
            self.penalty_tracker.quality_map(),
            self.penalty_tracker.fail_streaks(),
            12,
        )
        .into_iter()
        .cloned()
        .collect();
        if cands.is_empty() {
            return false;
        }

        let cfg_clone = self.cfg.clone();
        let logger_clone = self.logger.clone();
        let cancel_arc = Arc::clone(&self.shutdown_requested);
        if cancel_arc.load(Ordering::Acquire) {
            return false;
        }
        let mut outcome = select_fastest_profile_parallel(
            &cfg_clone,
            &cands,
            7500,
            false,
            0,
            &mut self.penalty_tracker,
            self.job.as_ref(),
            &logger_clone,
            Some(cancel_arc.as_ref()),
        )
        .await;

        if outcome.winner.is_none() && !cancel_arc.load(Ordering::Acquire) {
            let seen_w1: HashSet<String> = cands.iter().map(|c| c.id.clone()).collect();
            let mut wave2: Vec<SubscriptionNode> = active_pool
                .iter()
                .filter(|n| !seen_w1.contains(&n.id) && (n.rtt_ms > 0 || n.network == "hy2_udp"))
                .cloned()
                .collect();
            wave2.sort_by_key(|n| {
                let mut prio = if n.rtt_ms > 0 { n.rtt_ms } else { 80 };
                let cc = n.country.to_ascii_uppercase();
                if matches!(
                    cc.as_str(),
                    "NL" | "DE"
                        | "FI"
                        | "SE"
                        | "PL"
                        | "EE"
                        | "LV"
                        | "LT"
                        | "CZ"
                        | "AT"
                        | "CH"
                        | "FR"
                        | "GB"
                        | "NO"
                        | "DK"
                        | "EU"
                ) {
                    prio -= 120;
                }
                prio
            });
            wave2.truncate(10);
            if !wave2.is_empty() {
                self.logger.log(&format!(
                    "Auto-select wave 1 had no winner; trying wave 2 ({} fallback nodes)",
                    wave2.len()
                ));
                outcome = select_fastest_profile_parallel(
                    &cfg_clone,
                    &wave2,
                    7500,
                    false,
                    0,
                    &mut self.penalty_tracker,
                    self.job.as_ref(),
                    &logger_clone,
                    Some(cancel_arc.as_ref()),
                )
                .await;
            }
        }

        if let Some(win) = outcome.winner {
            self.last_probe_rtt_ms = win.rtt_ms;
            self.penalty_tracker.clear_penalty(&win.node.id);
            let now2 = self.mono_sec();
            self.penalty_tracker.set_stable_since_mono(now2);
            self.state.active_profile = win.node.id.clone();
            if !win.node.host.is_empty() {
                self.vpn_server_host = win.node.host.clone();
            }
            for s in &mut self.subscriptions {
                for n in &mut s.nodes {
                    if n.id == win.node.id {
                        n.rtt_ms = win.rtt_ms;
                    }
                }
            }
            self.save_state();
            if remember_network {
                self.remember_network_profile(&win.node.id).await;
            }
            self.logger.log(&format!(
                "Selected smartest subscription node ({}, {}ms, score={}): {reason}",
                win.node.id, win.rtt_ms, win.score
            ));
            return true;
        }
        false
    }

    pub async fn select_working_sub_auto_profile(
        &mut self,
        sub_id: &str,
        reason: &str,
        exclude_node_id: &str,
    ) -> bool {
        let Some(idx) = self.get_sub_index_by_id(sub_id) else {
            return false;
        };
        let nodes = self.subscriptions[idx].nodes.clone();
        self.select_working_pool(nodes, reason, exclude_node_id, false)
            .await
    }

    pub async fn select_working_all_subs_auto_profile(
        &mut self,
        reason: &str,
        exclude_node_id: &str,
    ) -> bool {
        let nodes = self.all_subscription_nodes();
        self.select_working_pool(nodes, reason, exclude_node_id, true)
            .await
    }

    pub async fn select_working_profile(
        &mut self,
        reason: &str,
        prefer_different: bool,
        allow_same_first: bool,
        ignore_remembered: bool,
    ) -> bool {
        if ignore_remembered {
            self.penalty_tracker.clear_all_penalties();
        }
        let all_nodes = self.all_subscription_nodes();
        if all_nodes.is_empty() {
            self.logger.log(&format!(
                "WARNING: No subscription nodes available ({reason})."
            ));
            return false;
        }
        let cur = self.get_active_profile();
        let cur_id = cur.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        let pref = self.state.preferred_profile.clone();

        if !pref.is_empty() && pref != "auto" {
            if let Some(sub_id) = pref.strip_prefix("sub_auto_") {
                let sub_nodes_len = self
                    .get_sub_index_by_id(sub_id)
                    .map(|i| self.subscriptions[i].nodes.len())
                    .unwrap_or(0);
                let excl = if prefer_different
                    && cur.as_ref().is_some_and(|c| c.sub_id == sub_id)
                    && sub_nodes_len > 1
                {
                    cur_id.as_str()
                } else {
                    ""
                };
                if self
                    .select_working_sub_auto_profile(sub_id, reason, excl)
                    .await
                {
                    return true;
                }
                self.logger.log(&format!(
                    "WARNING: Subscription auto-select ({sub_id}) found no working node ({reason}); falling back to all subscriptions."
                ));
            } else if let Some(pinned) = self.get_profile_by_id(&pref) {
                if let Some((rtt, _)) = test_profile_live(
                    &self.cfg,
                    &pinned,
                    self.job.as_ref(),
                    &self.logger,
                    Some(self.shutdown_requested.as_ref()),
                )
                .await
                {
                    self.last_probe_rtt_ms = rtt;
                    if self.state.active_profile != pinned.id {
                        self.state.active_profile = pinned.id.clone();
                        self.save_state();
                    }
                    self.vpn_server_host = pinned.host.clone();
                    self.logger.log(&format!(
                        "Verified pinned VPN node ({}): {reason}",
                        pinned.id
                    ));
                    return true;
                }
                if self.shutdown_requested.load(Ordering::Acquire) {
                    return false;
                }
                if !pinned.sub_id.is_empty()
                    && self
                        .select_working_sub_auto_profile(
                            &pinned.sub_id,
                            &format!("failover from {}: {reason}", pinned.id),
                            &pinned.id,
                        )
                        .await
                {
                    return true;
                }
                if self.shutdown_requested.load(Ordering::Acquire) {
                    return false;
                }
                if get_net_fingerprint().has_net && self.maybe_sync_clock().await {
                    if let Some((rtt, _)) = test_profile_live(
                        &self.cfg,
                        &pinned,
                        self.job.as_ref(),
                        &self.logger,
                        Some(self.shutdown_requested.as_ref()),
                    )
                    .await
                    {
                        self.last_probe_rtt_ms = rtt;
                        self.state.active_profile = pinned.id.clone();
                        self.vpn_server_host = pinned.host.clone();
                        self.save_state();
                        return true;
                    }
                }
                if self
                    .select_working_all_subs_auto_profile(
                        &format!("emergency failover from {}: {reason}", pinned.id),
                        &pinned.id,
                    )
                    .await
                {
                    return true;
                }
                if self.state.active_profile != pinned.id {
                    self.state.active_profile = pinned.id.clone();
                    self.save_state();
                }
                return false;
            } else {
                self.state.preferred_profile = "auto".to_string();
                self.save_state();
            }
        }

        let mut excl_auto = if prefer_different && !allow_same_first && all_nodes.len() > 1 {
            cur_id.clone()
        } else {
            String::new()
        };

        if !ignore_remembered && !prefer_different {
            let fp = get_net_fingerprint();
            let net_key = get_current_network_key(&fp).await;
            if let Some(mem_id) = self.state.network_profiles.get(&net_key).cloned() {
                if let Some(mem_prof) = self.get_profile_by_id(&mem_id) {
                    let cc = mem_prof.country.to_ascii_uppercase();
                    let blocked = mem_prof.is_ru
                        || matches!(cc.as_str(), "RU" | "BY" | "CN" | "IR" | "KP" | "AQ");
                    let now = self.mono_sec();
                    if !blocked && !self.penalty_tracker.is_penalized(&mem_prof.id, now) {
                        self.logger.log(&format!(
                            "Checking remembered subscription node {} for network {net_key}",
                            mem_prof.id
                        ));
                        if let Some((rtt, payload_ms)) = test_profile_live(
                            &self.cfg,
                            &mem_prof,
                            self.job.as_ref(),
                            &self.logger,
                            Some(self.shutdown_requested.as_ref()),
                        )
                        .await
                        {
                            self.penalty_tracker.record_probe(
                                &mem_prof.id,
                                true,
                                rtt,
                                ProbeKind::Race,
                                payload_ms,
                            );
                            if rtt <= 750 {
                                self.last_probe_rtt_ms = rtt;
                                self.penalty_tracker.clear_penalty(&mem_prof.id);
                                let now2 = self.mono_sec();
                                self.penalty_tracker.set_stable_since_mono(now2);
                                if mem_prof.id != cur_id {
                                    self.state.active_profile = mem_prof.id.clone();
                                    self.save_state();
                                }
                                self.vpn_server_host = mem_prof.host.clone();
                                self.remember_network_profile(&mem_prof.id).await;
                                self.logger.log(&format!(
                                    "Verified remembered subscription node ({}, {rtt}ms): {reason}",
                                    mem_prof.id
                                ));
                                return true;
                            }
                            self.logger.log(&format!(
                                "Remembered node {} is slow ({rtt}ms); racing subscriptions for faster route",
                                mem_prof.id
                            ));
                        } else {
                            let now2 = self.mono_sec();
                            self.penalty_tracker.mark_failed(&mem_prof.id, now2);
                            if all_nodes.len() > 1 {
                                excl_auto = mem_prof.id;
                            }
                        }
                    }
                }
            }
        }

        if self
            .select_working_all_subs_auto_profile(reason, &excl_auto)
            .await
        {
            return true;
        }
        if !excl_auto.is_empty()
            && self
                .select_working_all_subs_auto_profile(
                    &format!("{reason} (retry including {excl_auto})"),
                    "",
                )
                .await
        {
            return true;
        }
        self.logger.log(&format!(
            "WARNING: No working subscription node found during probe ({reason}); keeping {cur_id}"
        ));
        false
    }

    pub async fn try_switch_to_faster_profile(&mut self, current_rtt: i32) -> bool {
        if !self.vpn_enabled {
            return false;
        }
        let pref = self.state.preferred_profile.clone();
        let is_sub_auto = pref.starts_with("sub_auto_");
        if !pref.is_empty() && pref != "auto" && !is_sub_auto {
            return false;
        }
        let Some(cur) = self.get_active_profile() else {
            return false;
        };
        let base_nodes = if is_sub_auto {
            let sid = pref.strip_prefix("sub_auto_").unwrap_or("");
            match self.get_sub_index_by_id(sid) {
                Some(i) => self.subscriptions[i].nodes.clone(),
                None => return false,
            }
        } else {
            self.all_subscription_nodes()
        };
        let now = self.mono_sec();
        let penalized = self.penalty_tracker.penalized_ids_at(now);
        let mut pool: Vec<SubscriptionNode> =
            auto_selectable_nodes(&base_nodes, Some(&cur.id), &penalized, false)
                .into_iter()
                .filter(|n| n.id != cur.id)
                .cloned()
                .collect();
        if pool.is_empty() {
            return false;
        }

        let _ = self.test_nodes_tcp_fast(&mut pool, 1200, false).await;
        let pool_refs: Vec<&SubscriptionNode> = pool.iter().collect();
        let alts: Vec<SubscriptionNode> = select_diverse_candidates(
            &pool_refs,
            self.penalty_tracker.quality_map(),
            self.penalty_tracker.fail_streaks(),
            11,
        )
        .into_iter()
        .cloned()
        .collect();
        if alts.is_empty() {
            return false;
        }
        let mut race_cands = Vec::with_capacity(12);
        race_cands.push(cur.clone());
        for a in alts {
            if race_cands.len() >= 12 {
                break;
            }
            if a.id != cur.id {
                race_cands.push(a);
            }
        }

        let cfg_clone = self.cfg.clone();
        let logger_clone = self.logger.clone();
        let cancel_arc = Arc::clone(&self.shutdown_requested);
        let race_out = select_fastest_profile_parallel(
            &cfg_clone,
            &race_cands,
            7500,
            true,
            0,
            &mut self.penalty_tracker,
            self.job.as_ref(),
            &logger_clone,
            Some(cancel_arc.as_ref()),
        )
        .await;
        let cur_res = race_out.results.get(&cur.id);
        let mut alt_wins: Vec<_> = race_out
            .results
            .values()
            .filter(|r| r.node.id != cur.id)
            .collect();
        alt_wins.sort_by_key(|r| (r.score, r.rtt_ms));

        if let Some(best) = alt_wins.first() {
            let should_switch = match cur_res {
                None => true,
                Some(cr) => {
                    let rtt_win = best.rtt_ms > 0
                        && best.rtt_ms <= (0.60 * cr.rtt_ms as f64).round() as i32
                        && (cr.rtt_ms - best.rtt_ms) >= 250;
                    let score_win = best.score > 0
                        && best.score <= (0.65 * cr.score as f64).round() as i32
                        && (cr.score - best.score) >= 250;
                    rtt_win || score_win
                }
            };
            if should_switch {
                self.penalty_tracker.clear_penalty(&best.node.id);
                let now2 = self.mono_sec();
                self.penalty_tracker.set_stable_since_mono(now2);
                self.state.active_profile = best.node.id.clone();
                if !best.node.host.is_empty() {
                    self.vpn_server_host = best.node.host.clone();
                }
                self.save_state();
                self.remember_network_profile(&best.node.id).await;
                self.logger.log(&format!(
                    "Smart failover (degraded): {} (health={current_rtt}ms) -> {} ({}ms/score={})",
                    cur.id, best.node.id, best.rtt_ms, best.score
                ));
                let _ = self.start_xray(true, false).await;
                if self.state.full_vpn {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
                self.last_probe_rtt_ms = best.rtt_ms;
                return true;
            }
        }
        false
    }

    pub async fn maybe_sync_clock(&mut self) -> bool {
        let now = self.mono_sec();
        if (now - self.last_clock_sync_mono) < 120.0 {
            return false;
        }
        self.last_clock_sync_mono = now;
        if let Some(msg) = sync_system_clock_if_skewed(self.cfg.no_os_hooks).await {
            self.last_clock_sync_mono = self.mono_sec();
            self.logger.log(&msg);
            return true;
        }
        false
    }

    pub async fn enable_vpn(&mut self) {
        self.vpn_starting.store(true, Ordering::Release);
        self.publish_status_snapshot();
        let all_nodes = self.all_subscription_nodes();
        if all_nodes.is_empty() {
            self.logger
                .log("WARNING: Enable-Vpn skipped because no subscription servers are configured.");
            self.vpn_enabled = false;
            self.http_shield.set_vpn_active(false);
            self.app_shield.set_vpn_active(false);
            self.vpn_starting.store(false, Ordering::Release);
            self.set_daemon_error(
                "no_subscription_nodes",
                "Добавьте подписку VPN в Настройки -> Подписки",
            );
            return;
        }

        self.sync_app_proxy_shield_ports().await;
        self.http_shield.set_vpn_active(true);
        self.http_shield.begin_recovery();
        self.app_shield.set_vpn_active(true);
        self.app_shield.begin_recovery();
        self.health_fail_count = 0;
        self.failover_streak = 0;
        self.degrade_anti_flap.reset_streak();
        self.sb_fail_streak = 0;
        self.sb_next_retry_mono = 0.0;
        self.wake_recovery_pending = false;

        let _ = self.get_external_nrpt_namespaces(true);
        let plan = self.get_active_tun_plan();
        self.logger.log(&format!(
            "Enable-Vpn requested (discord={}, full_vpn={}, domains={})",
            plan.discord_on,
            plan.full_vpn,
            plan.domains.len()
        ));

        if self.shutdown_requested.load(Ordering::Acquire) {
            self.vpn_starting.store(false, Ordering::Release);
            self.publish_status_snapshot();
            return;
        }
        self.penalty_tracker.clear_all_penalties();
        let _ = self
            .select_working_profile("vpn enable", false, false, false)
            .await;
        if self.shutdown_requested.load(Ordering::Acquire) {
            self.vpn_starting.store(false, Ordering::Release);
            self.publish_status_snapshot();
            return;
        }
        if !self.start_xray(true, false).await {
            self.logger
                .log("ERROR: Enable-Vpn failed to start xray.exe; aborting.");
            self.vpn_enabled = false;
            self.http_shield.set_vpn_active(false);
            self.app_shield.set_vpn_active(false);
            if self.last_error_code.is_empty() {
                self.set_daemon_error("xray_start_failed", "Не удалось запустить ядро xray");
            }
            self.vpn_starting.store(false, Ordering::Release);
            self.publish_status_snapshot();
            return;
        }
        if self.shutdown_requested.load(Ordering::Acquire) {
            self.vpn_starting.store(false, Ordering::Release);
            self.publish_status_snapshot();
            return;
        }
        // Recompute TunPlan AFTER select_working_profile + start_xray so vpn_server_host
        // and cached_local_dns reflect the selected endpoint before sing-box route exclusion.
        let plan = self.get_active_tun_plan();
        if plan.need_singbox && !self.cfg.no_os_hooks {
            if self.start_singbox(&plan).await {
                if plan.full_vpn {
                    self.cached_nrpt =
                        add_discord_nrpt(&[], true, self.cfg.no_os_hooks, &self.logger);
                } else {
                    self.cached_nrpt =
                        add_discord_nrpt(&plan.domains, false, self.cfg.no_os_hooks, &self.logger);
                }
            } else {
                let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
                self.cached_nrpt = false;
            }
        } else {
            self.stop_singbox().await;
            let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
            self.cached_nrpt = false;
        }
        if self.shutdown_requested.load(Ordering::Acquire) {
            self.vpn_starting.store(false, Ordering::Release);
            self.publish_status_snapshot();
            return;
        }
        apply_all_enabled_proxy_hooks(
            &self.state,
            &self.cfg.base_dir,
            &self.cfg.gui_exe(),
            self.cfg.no_os_hooks,
            &self.logger,
        );
        flush_system_dns_cache(self.cfg.no_os_hooks);
        self.vpn_enabled = true;
        self.connected_at = Some(Instant::now());
        self.refresh_net_cache(true);
        let fp = get_net_fingerprint();
        self.last_has_net = fp.has_net;
        self.last_net_fingerprint = fp.fingerprint;
        self.clear_daemon_error();
        self.vpn_starting.store(false, Ordering::Release);
        self.publish_status_snapshot();
        self.logger.log("Enable-Vpn complete.");
    }

    pub async fn disable_vpn(&mut self, cleanup_hooks: bool) {
        self.logger.log(&format!(
            "Disable-Vpn requested (cleanupHooks={cleanup_hooks})"
        ));
        self.vpn_enabled = false;
        self.vpn_starting.store(false, Ordering::Release);
        self.cached_socks_ok = false;
        self.wake_recovery_pending = false;
        self.connected_at = None;
        self.last_probe_rtt_ms = -1;
        self.http_shield.set_vpn_active(false);
        self.app_shield.set_vpn_active(false);
        self.health_fail_count = 0;
        self.failover_streak = 0;
        self.degrade_anti_flap.reset_streak();
        self.stop_singbox().await;
        self.stop_xray().await;
        let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
        self.cached_nrpt = false;
        if cleanup_hooks {
            suspend_all_proxy_hooks(
                &self.state,
                &self.cfg.base_dir,
                &self.cfg.gui_exe(),
                self.cfg.no_os_hooks,
                &self.logger,
            );
        } else {
            self.sync_app_proxy_shield_ports().await;
        }
        flush_system_dns_cache(self.cfg.no_os_hooks);
        self.refresh_net_cache(true);
        self.clear_daemon_error();
        self.publish_status_snapshot();
        self.logger.log("Disable-Vpn complete.");
    }

    pub async fn invoke_self_heal(&mut self, full_repair: bool) {
        for req_bin in [self.cfg.xray_exe(), self.cfg.singbox_exe()] {
            if !req_bin.is_file() {
                self.logger.log(&format!(
                    "WARNING (self-heal): missing core file {}",
                    req_bin.display()
                ));
            }
        }

        let need_token = self
            .auth_token
            .read()
            .map(|t| t.trim().is_empty())
            .unwrap_or(true)
            || !self.cfg.token_path().is_file();
        if need_token {
            let mut bytes = [0u8; 24];
            if getrandom::getrandom(&mut bytes).is_ok() {
                let mut hex = String::with_capacity(48);
                for b in bytes {
                    hex.push_str(&format!("{b:02x}"));
                }
                if fs::write(self.cfg.token_path(), hex.as_bytes()).is_ok() {
                    set_auth_token_acl(&self.cfg.token_path(), self.cfg.no_os_hooks);
                    if let Ok(mut g) = self.auth_token.write() {
                        *g = hex.clone();
                    }
                    self.logger.update_secret_token(&hex);
                    self.logger.log("Self-heal: regenerated missing auth.token");
                }
            }
        }

        // Remove stale probe*.json files
        for dir in [self.cfg.log_dir(), self.cfg.probe_dir()] {
            if let Ok(entries) = fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.starts_with("probe") && name.ends_with(".json") {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
        }

        if !full_repair {
            let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
            return;
        }

        self.logger.log("Self-heal FULL REPAIR requested...");
        let was_enabled = self.vpn_enabled;
        self.health_fail_count = 0;
        self.failover_streak = 0;
        self.degrade_anti_flap.reset_streak();
        self.socks_dead_streak = 0;
        self.http_shield.begin_recovery();
        self.app_shield.begin_recovery();
        self.stop_all_core_processes().await;
        let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
        let _ = self.maybe_sync_clock().await;
        if was_enabled {
            self.enable_vpn().await;
        } else {
            self.disable_vpn(false).await;
        }
        self.logger.log("Self-heal FULL REPAIR finished.");
    }

    pub async fn sync_installed_browsers(&mut self, clear_ignored: bool) -> bool {
        let mut changed = false;
        if clear_ignored && !self.state.ignored_exes.is_empty() {
            self.state.ignored_exes.clear();
            changed = true;
        }

        let disc_flag = self
            .state
            .apps
            .iter()
            .find(|a| a.id == "discord")
            .map(|a| a.enabled)
            .unwrap_or(self.state.discord_tun_enabled);
        let desired_builtins =
            get_installed_builtin_apps(disc_flag, &self.state.apps, self.cfg.no_os_hooks);
        let old_ids: Vec<String> = self
            .state
            .apps
            .iter()
            .filter(|a| a.builtin)
            .map(|a| a.id.clone())
            .collect();
        let new_ids: Vec<String> = desired_builtins.iter().map(|a| a.id.clone()).collect();
        if old_ids != new_ids {
            let custom: Vec<AppEntry> = self
                .state
                .apps
                .iter()
                .filter(|a| !a.builtin)
                .cloned()
                .collect();
            let mut next = desired_builtins;
            next.extend(custom);
            self.state.apps = next;
            changed = true;
            self.logger.log(&format!(
                "Synced installed built-in apps: [{}] -> [{}]",
                old_ids.join(","),
                new_ids.join(",")
            ));
        }

        // Upgrade existing apps (browser specs, legacy app-<ts> ID migration, Chromium layout, preset backfill)
        let existing_ids: HashSet<String> = self.state.apps.iter().map(|a| a.id.clone()).collect();
        let mut new_taken_ids = existing_ids;
        for app in &mut self.state.apps {
            if let Some(sp) = resolve_browser_spec(&app.exe, None) {
                if app.mode != sp.mode {
                    app.mode = sp.mode.clone();
                    changed = true;
                }
                if is_legacy_app_ts_id(&app.id) {
                    let safe_key: String = sp
                        .key
                        .chars()
                        .filter(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-'
                        })
                        .collect();
                    if !safe_key.is_empty() {
                        let canon = format!("browser-{safe_key}");
                        if !new_taken_ids.contains(&canon) {
                            let old_id = app.id.clone();
                            app.id = canon.clone();
                            new_taken_ids.insert(canon.clone());
                            changed = true;
                            self.logger.log(&format!(
                                "Migrated legacy browser entry id={old_id} -> {canon} ('{}')",
                                app.name
                            ));
                        }
                    }
                }
            } else if !app.builtin
                && app.mode == "proxy_env"
                && test_is_chromium_app(&app.exe, &self.cfg.base_dir)
            {
                app.mode = "chromium".to_string();
                changed = true;
            }
            if resolve_browser_spec(&app.exe, None).is_none()
                && !app.builtin
                && app.domains.trim().is_empty()
            {
                if let Some(pr) = resolve_custom_app_preset_with_scan(
                    &app.exe,
                    &self.cfg.base_dir,
                    &self.exe_scan_cache,
                ) {
                    if !pr.domains.trim().is_empty() {
                        app.domains = pr.domains;
                        changed = true;
                    }
                }
            }
        }

        let discovered = discover_installed_browsers(self.cfg.no_os_hooks);
        for spec in discovered {
            let norm_exe = spec.exe.to_ascii_lowercase();
            if !clear_ignored {
                let is_ignored = self.state.ignored_exes.iter().any(|ix| {
                    let ix_low = ix.trim().to_ascii_lowercase();
                    ix_low == norm_exe
                        || resolve_browser_spec(&ix_low, None).is_some_and(|sp| sp.key == spec.key)
                });
                if is_ignored {
                    continue;
                }
            }
            let exists = self.state.apps.iter().any(|a| {
                a.exe.trim().to_ascii_lowercase() == norm_exe
                    || resolve_browser_spec(&a.exe, None).is_some_and(|sp| sp.key == spec.key)
            });
            if exists {
                continue;
            }

            let used_10808 = self.state.apps.iter().any(|a| a.port == DEFAULT_SOCKS_PORT);
            let (port, http_port) = if spec.key == "zen" && !used_10808 {
                (DEFAULT_SOCKS_PORT, 10809)
            } else {
                let p = self.allocate_custom_port().await;
                if p == 0 {
                    continue;
                }
                (p, p + 100)
            };
            let safe_key: String = spec
                .key
                .chars()
                .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-')
                .collect();
            let base_id = format!(
                "browser-{}",
                if safe_key.is_empty() {
                    "custom"
                } else {
                    &safe_key
                }
            );
            let new_id = if self.state.apps.iter().any(|a| a.id == base_id) {
                format!("{base_id}-{}", Utc::now().timestamp_millis())
            } else {
                base_id
            };
            self.logger.log(&format!(
                "Auto-discovered browser: id={new_id} name='{}' exe='{}' mode={} port={port}",
                spec.name, spec.exe, spec.mode
            ));
            self.state.apps.push(AppEntry {
                id: new_id,
                name: spec.name,
                exe: spec.exe,
                mode: spec.mode,
                port,
                http_port,
                enabled: true,
                builtin: false,
                domains: String::new(),
                extra_cidrs: String::new(),
            });
            changed = true;
        }

        if changed {
            self.save_state();
        }
        self.sync_app_proxy_shield_ports().await;
        apply_all_enabled_proxy_hooks(
            &self.state,
            &self.cfg.base_dir,
            &self.cfg.gui_exe(),
            self.cfg.no_os_hooks,
            &self.logger,
        );
        changed
    }

    pub async fn allocate_custom_port(&self) -> u16 {
        let used: HashSet<u16> = self
            .state
            .apps
            .iter()
            .filter(|a| a.port > 0)
            .map(|a| a.port)
            .collect();
        for p in 10820u16..=10890 {
            if used.contains(&p) {
                continue;
            }
            if self.cfg.no_os_hooks {
                return p;
            }
            if !test_port_listening(p).await
                && !test_port_listening(p + 100).await
                && !test_port_listening(p + 10_000).await
                && !test_port_listening(p + 10_100).await
            {
                return p;
            }
        }
        0
    }

    pub fn is_geodata_running(&self) -> bool {
        self.geodata_task.as_ref().is_some_and(|h| !h.is_finished())
    }

    pub fn start_geodata_update_if_due(&mut self, force: bool) -> bool {
        if !self.vpn_enabled {
            return false;
        }
        let now = self.mono_sec();
        if !force {
            if !self.last_has_net {
                return false;
            }
            if self
                .connected_at
                .is_none_or(|t| t.elapsed().as_secs() < 300)
            {
                return false;
            }
            if (now - self.last_wake_mono) < 300.0 {
                return false;
            }
        }
        if self.is_geodata_running() {
            return false;
        }

        if !force {
            if let Ok(raw_ts) = fs::read_to_string(self.cfg.geodata_last_check_path()) {
                if let Ok(dt) = DateTime::parse_from_rfc3339(raw_ts.trim()) {
                    let age_days = (Utc::now() - dt.with_timezone(&Utc)).num_days();
                    if age_days < 7 {
                        return false;
                    }
                }
            }
        }
        if force {
            self.geodata_manual_pending = true;
        }
        let cfg_c = self.cfg.clone();
        let log_c = self.logger.clone();
        self.geodata_task = Some(tokio::spawn(async move {
            run_geodata_update_worker(cfg_c, log_c).await;
        }));
        self.logger
            .log("Started background geodata update check (native Rust worker).");
        true
    }

    pub async fn apply_pending_geodata_update(&mut self, force: bool) {
        let ready_flag = self.cfg.geodata_ready_dir().join("ready.flag");
        if self.geodata_task.as_ref().is_some_and(|h| h.is_finished()) {
            self.geodata_task = None;
            if !ready_flag.is_file() {
                self.geodata_manual_pending = false;
            }
        }
        if !self.vpn_enabled || !ready_flag.is_file() {
            return;
        }
        let now = self.mono_sec();
        let immediate = force || self.geodata_manual_pending;
        if !immediate
            && ((now - self.last_wake_mono) < 300.0 || (now - self.last_xray_started_mono) < 120.0)
        {
            return;
        }
        self.geodata_manual_pending = false;
        self.logger.log("Applying validated geodata update...");

        self.http_shield.begin_recovery();
        self.app_shield.begin_recovery();
        self.stop_xray().await;

        let mut backups: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
        let mut applied = Vec::new();
        let mut ok = true;
        for name in ["geosite.dat", "geoip.dat"] {
            let ready_file = self.cfg.geodata_ready_dir().join(name);
            if !ready_file.is_file() {
                continue;
            }
            let dst = self.cfg.bin_dir.join(name);
            let bak = self.cfg.bin_dir.join(format!("{name}.bak"));
            if dst.is_file() {
                if fs::copy(&dst, &bak).is_err() {
                    ok = false;
                    break;
                }
                backups.push((dst.clone(), bak));
            }
            if fs::copy(&ready_file, &dst).is_err() {
                ok = false;
                break;
            }
            applied.push(name);
        }
        if ok {
            for (_, bak) in &backups {
                let _ = fs::remove_file(bak);
            }
            self.logger.log(&format!(
                "Geodata updated successfully: {}",
                applied.join(", ")
            ));
        } else {
            self.logger
                .log("ERROR applying geodata update, rolling back.");
            for (dst, bak) in &backups {
                let _ = fs::copy(bak, dst);
                let _ = fs::remove_file(bak);
            }
        }
        let _ = fs::remove_dir_all(self.cfg.geodata_ready_dir());
        if self.vpn_enabled {
            let _ = self.start_xray(true, false).await;
        }
        flush_system_dns_cache(self.cfg.no_os_hooks);
    }

    /// Prepares a due health probe without holding the engine mutex across network I/O.
    /// Returns `Some((is_payload, url, max_wait_sec, xray_generation_mono))`.
    pub fn prepare_health_probe(&mut self) -> Option<(bool, &'static str, f64, f64)> {
        if !self.vpn_enabled || self.wake_recovery_pending || !self.last_has_net {
            return None;
        }
        let now = self.mono_sec();
        if (now - self.last_xray_started_mono) < 6.0
            || (now - self.last_health_probe_mono) < HEALTH_INTERVAL_SEC
        {
            return None;
        }
        self.last_health_probe_mono = now;
        self.health_probe_counter = self.health_probe_counter.wrapping_add(1);
        let is_payload =
            (self.health_probe_counter % 10 == 0) || self.last_health_probe_failed_payload;
        let (url, max_wait_sec) = if is_payload {
            (PROBE_36K_PRIMARY_URL, 6.0)
        } else {
            self.health_probe_toggle = !self.health_probe_toggle;
            if self.health_probe_toggle {
                ("http://cp.cloudflare.com/generate_204", 4.0)
            } else {
                ("http://www.gstatic.com/generate_204", 4.0)
            }
        };
        Some((is_payload, url, max_wait_sec, self.last_xray_started_mono))
    }

    /// Applies a completed health probe result (runs under engine mutex after lock-free HTTP I/O).
    pub async fn apply_health_probe_result(
        &mut self,
        is_payload: bool,
        max_wait_sec: f64,
        xray_gen_mono: f64,
        ok: bool,
        probe_ms: i32,
    ) {
        if !self.vpn_enabled
            || self.wake_recovery_pending
            || self.shutdown_requested.load(Ordering::Acquire)
            || (self.last_xray_started_mono - xray_gen_mono).abs() > 1e-6
        {
            return;
        }
        let now_after = self.mono_sec();

        if ok {
            self.health_fail_count = 0;
            self.failover_streak = 0;
            self.last_health_probe_failed_payload = false;
            if is_health_probe_stall_artifact(probe_ms, max_wait_sec, self.last_loop_wall_jump_sec)
            {
                self.degrade_anti_flap.reset_streak();
                return;
            }
            if !is_payload || self.last_probe_rtt_ms <= 0 {
                self.last_probe_rtt_ms = probe_ms;
            }
            if let Some(cur) = self.get_active_profile() {
                self.penalty_tracker
                    .record_probe(&cur.id, true, probe_ms, ProbeKind::Health, -1);
                let _ = self
                    .penalty_tracker
                    .clear_penalty_if_stable(&cur.id, now_after, probe_ms);
            }
            match self.degrade_anti_flap.evaluate(
                &self.state.preferred_profile,
                probe_ms,
                is_payload,
                now_after,
                self.last_loop_wall_jump_sec,
            ) {
                DegradeDecision::TriggerSwitch => {
                    let _ = self.try_switch_to_faster_profile(probe_ms).await;
                }
                DegradeDecision::StreakPending { .. } => {
                    self.last_health_probe_mono = now_after - (HEALTH_INTERVAL_SEC - 4.0);
                }
                DegradeDecision::Healthy
                | DegradeDecision::IgnoredWallJump
                | DegradeDecision::CooldownActive { .. } => {}
            }
            return;
        }

        self.last_health_probe_failed_payload = is_payload;
        if is_payload {
            self.logger
                .log("WARNING: 36KB payload health check failed (possible TSPU cutoff)");
        }
        self.health_fail_count += 1;
        if self.health_fail_count == 1 {
            self.last_health_probe_mono =
                now_after - (HEALTH_INTERVAL_SEC - HEALTH_RETRY_INTERVAL_SEC);
            return;
        }

        self.last_probe_rtt_ms = -1;
        self.last_health_probe_failed_payload = false;
        let cooldown = match self.failover_streak {
            0 => 6.0,
            1 => 10.0,
            2 => 20.0,
            _ => 30.0,
        };
        if (now_after - self.last_xray_started_mono) < cooldown {
            self.last_health_probe_mono = now_after - (HEALTH_INTERVAL_SEC - 2.0);
            return;
        }

        let mut targets = Vec::new();
        if !self.vpn_server_host.is_empty() && self.vpn_server_port > 0 {
            targets.push((self.vpn_server_host.clone(), self.vpn_server_port));
        }
        if let Some(act) = self.get_active_profile() {
            if !act.host.is_empty() && act.port > 0 {
                targets.push((act.host, act.port));
            }
        }
        targets.push(("1.1.1.1".to_string(), 443));
        targets.push(("8.8.8.8".to_string(), 443));

        if test_vpn_server_reachable(&targets).await {
            if let Some(failed) = self.get_active_profile() {
                let n2 = self.mono_sec();
                self.penalty_tracker.mark_failed(&failed.id, n2);
            }
            let reason = format!(
                "health probe failed {}x (streak={})",
                self.health_fail_count, self.failover_streak
            );
            let found = self
                .select_working_profile(&reason, true, false, false)
                .await;
            self.health_fail_count = 0;
            if found {
                self.failover_streak = 0;
                let _ = self.start_xray(true, true).await;
                if self.state.full_vpn {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            } else {
                self.failover_streak += 1;
                let retry_s = (8.0 * self.failover_streak as f64).min(30.0);
                self.last_health_probe_mono = self.mono_sec() - (HEALTH_INTERVAL_SEC - retry_s);
            }
        } else {
            self.logger.log(&format!(
                "Health probe failed {}x and VPN server is unreachable (Wi-Fi offline); waiting for network.",
                self.health_fail_count
            ));
            self.health_fail_count = 0;
        }
    }

    pub async fn invoke_wake_recovery(&mut self, reason: &str, watcher: &NetWatcher) {
        let now = self.mono_sec();
        let shield_stalled = self.vpn_enabled
            && self.cfg.manage_shields
            && (!self.http_shield.is_backend_ready() || !self.app_shield.is_backend_ready());
        if self.wake_recovery_pending || (!shield_stalled && (now - self.last_wake_mono) < 4.0) {
            let _ = watcher.consume_wake();
            return;
        }
        self.last_wake_mono = now;
        if !self.vpn_enabled {
            let _ = watcher.consume_wake();
            let _ = watcher.consume_net_change(0);
            return;
        }
        self.logger
            .log(&format!("Wake/resume recovery ({reason})..."));
        self.http_shield.begin_recovery();
        self.app_shield.begin_recovery();
        self.penalty_tracker.clear_all_penalties();
        self.health_fail_count = 0;
        self.failover_streak = 0;
        self.degrade_anti_flap.reset_streak();
        let _ = watcher.consume_wake();
        let _ = watcher.consume_net_change(0);

        self.wake_recovery_reason = reason.to_string();
        self.wake_recovery_started_mono = now;
        self.wake_recovery_deadline_mono = now + 25.0;
        self.wake_recovery_last_check_mono = -10_000.0;
        self.wake_recovery_pending = true;
        self.step_wake_recovery(watcher).await;
    }

    pub async fn step_wake_recovery(&mut self, watcher: &NetWatcher) {
        if !self.wake_recovery_pending {
            return;
        }
        if !self.vpn_enabled {
            self.wake_recovery_pending = false;
            return;
        }
        let now = self.mono_sec();
        if (now - self.wake_recovery_last_check_mono) < 0.25 {
            return;
        }
        self.wake_recovery_last_check_mono = now;

        let fp = get_net_fingerprint();
        let mut targets = Vec::new();
        if !self.vpn_server_host.is_empty() && self.vpn_server_port > 0 {
            targets.push((self.vpn_server_host.clone(), self.vpn_server_port));
        }
        targets.push(("1.1.1.1".to_string(), 443));
        targets.push(("8.8.8.8".to_string(), 443));

        if fp.has_net && test_vpn_server_reachable(&targets).await {
            let fp_changed = fp.fingerprint != self.last_net_fingerprint;
            self.wake_recovery_pending = false;
            self.last_has_net = fp.has_net;
            self.last_net_fingerprint = fp.fingerprint;
            self.refresh_net_cache(true);
            self.http_shield.begin_recovery();
            self.app_shield.begin_recovery();
            if fp_changed {
                let _ = self
                    .select_working_profile("wake network changed", false, false, false)
                    .await;
            }
            let plan = self.get_active_tun_plan();
            let _ = self.start_xray(true, true).await;
            self.last_health_probe_mono = self.mono_sec() - (HEALTH_INTERVAL_SEC - 3.0);
            if plan.need_singbox && !self.cfg.no_os_hooks {
                if plan.full_vpn
                    || !self.cached_tun_up
                    || !self.sb_proc.as_mut().is_some_and(ManagedChild::is_running)
                    || (!self.cached_local_dns.is_empty()
                        && self.cached_local_dns != self.active_singbox_local_dns)
                {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    let _ = enforce_discord_tun_clean(plan.full_vpn, self.cfg.no_os_hooks);
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            } else {
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
            let _ = watcher.consume_wake();
            let _ = watcher.consume_net_change(0);
            let el_ms = ((self.mono_sec() - self.wake_recovery_started_mono) * 1000.0)
                .round()
                .max(1.0) as i64;
            self.logger.log(&format!(
                "Wake recovery complete in {el_ms}ms ({})",
                self.wake_recovery_reason
            ));
            return;
        }

        if now >= self.wake_recovery_deadline_mono {
            self.wake_recovery_pending = false;
            self.last_has_net = false;
            self.last_net_fingerprint.clear();
            self.last_health_probe_mono = now - (HEALTH_INTERVAL_SEC - 5.0);
            let _ = watcher.consume_wake();
            self.logger.log(
                "Wake: Wi-Fi/VPN server not reachable yet after 25s; waiting for network return.",
            );
        }
    }

    pub async fn invoke_net_change_recovery(&mut self, reason: &str, fp: &NetFingerprint) {
        self.refresh_net_cache(true);
        let plan = self.get_active_tun_plan();
        if self.vpn_enabled && fp.has_net {
            self.logger.log(&format!(
                "Network change recovery ({reason}): {} -> {}",
                self.last_net_fingerprint, fp.fingerprint
            ));
            self.http_shield.begin_recovery();
            self.app_shield.begin_recovery();
            self.penalty_tracker.clear_all_penalties();
            self.health_fail_count = 0;
            self.failover_streak = 0;
            self.degrade_anti_flap.reset_streak();
            let found = self
                .select_working_profile(reason, false, false, false)
                .await;
            let _ = self.start_xray(true, true).await;
            if !found {
                self.last_health_probe_mono = self.mono_sec() - (HEALTH_INTERVAL_SEC - 3.0);
            }
            if plan.need_singbox && !self.cfg.no_os_hooks {
                if plan.full_vpn
                    || !self.cached_tun_up
                    || !self.sb_proc.as_mut().is_some_and(ManagedChild::is_running)
                    || (!self.cached_local_dns.is_empty()
                        && self.cached_local_dns != self.active_singbox_local_dns)
                {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    let _ = enforce_discord_tun_clean(plan.full_vpn, self.cfg.no_os_hooks);
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            } else {
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
        }
    }

    // --- Control API Route Handlers ---

    pub async fn handle_route(
        &mut self,
        method: &str,
        path: &str,
        body: &str,
    ) -> (u16, &'static str, String) {
        let route_key = format!("{method} {path}");
        if self.vpn_starting.load(Ordering::Acquire)
            && route_key != "GET /status"
            && route_key != "POST /vpn/disable"
        {
            return (
                503,
                "Service Unavailable",
                r#"{"error":"starting"}"#.to_string(),
            );
        }

        let res = match route_key.as_str() {
            "GET /status" => (200, "OK", self.get_status_json_live().await),
            "POST /profiles/probe" => (200, "OK", r#"{"results":{}}"#.to_string()),
            "POST /vpn/on" => {
                self.enable_vpn().await;
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /vpn/off" => {
                self.disable_vpn(false).await;
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /vpn/disable" => {
                self.shutdown_requested.store(true, Ordering::Release);
                self.disable_vpn(true).await;
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /vpn/reconnect" => self.route_vpn_reconnect().await,
            "POST /config/profile" => self.route_config_profile(body).await,
            "POST /config/reselect" => self.route_config_reselect(body).await,
            "POST /config/autostart_vpn/on" => {
                self.state.autostart_vpn = true;
                self.save_state();
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /config/autostart_vpn/off" => {
                self.state.autostart_vpn = false;
                self.save_state();
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /config/bypass_ru/on" => self.route_bypass_ru(true).await,
            "POST /config/bypass_ru/off" => self.route_bypass_ru(false).await,
            "POST /config/full_vpn/on" => self.route_full_vpn(true).await,
            "POST /config/full_vpn/off" => self.route_full_vpn(false).await,
            "POST /config/domains" => self.route_config_domains(body).await,
            "POST /domains/capture/start" => {
                let off = fs::metadata(self.cfg.xray_access_log())
                    .map(|m| m.len())
                    .unwrap_or(0);
                self.dom_capture_start_offset = off;
                self.dom_capture_started_at = Some(Instant::now());
                self.dom_capture_active = true;
                (200, "OK", r#"{"ok":true,"duration_sec":30}"#.to_string())
            }
            "GET /domains/capture" => {
                let v = build_captured_domains_json(
                    &self.cfg.xray_access_log(),
                    &mut self.dom_capture_active,
                    self.dom_capture_started_at,
                    self.dom_capture_start_offset,
                );
                (
                    200,
                    "OK",
                    serde_json::to_string(&v).unwrap_or_else(|_| "{}".to_string()),
                )
            }
            "POST /domains/capture/stop" => {
                self.dom_capture_active = false;
                (200, "OK", r#"{"ok":true}"#.to_string())
            }
            "POST /diag/leaks" => {
                let plan = self.get_active_tun_plan();
                let sb_run = self.sb_proc.as_mut().is_some_and(ManagedChild::is_running);
                let geo_upd = self.is_geodata_running();
                let v = invoke_leak_and_ip_check(
                    &self.cfg,
                    self.vpn_enabled,
                    self.state.full_vpn,
                    plan.need_singbox,
                    sb_run,
                    geo_upd,
                )
                .await;
                (
                    200,
                    "OK",
                    serde_json::to_string(&v).unwrap_or_else(|_| "{}".to_string()),
                )
            }
            "POST /geodata/update" => {
                if self.is_geodata_running() {
                    (
                        200,
                        "OK",
                        r#"{"started":false,"running":true,"message":"Обновление баз РФ уже выполняется..."}"#
                            .to_string(),
                    )
                } else if !self.vpn_enabled {
                    (
                        200,
                        "OK",
                        r#"{"started":false,"running":false,"message":"Включите VPN, чтобы загрузить базы РФ"}"#
                            .to_string(),
                    )
                } else {
                    let _ = fs::remove_file(self.cfg.geodata_last_result_path());
                    self.start_geodata_update_if_due(true);
                    (
                        200,
                        "OK",
                        r#"{"started":true,"running":true,"message":"Проверяем и загружаем geosite.dat / geoip.dat..."}"#
                            .to_string(),
                    )
                }
            }
            "POST /config/discord_tun/on" => self.route_discord_tun(true).await,
            "POST /config/discord_tun/off" => self.route_discord_tun(false).await,
            "POST /apps/toggle" => self.route_apps_toggle(body).await,
            "POST /apps/diagnose" => self.route_apps_diagnose(body),
            "POST /apps/autofix" => self.route_apps_autofix(body).await,
            "POST /service/repair" => {
                self.invoke_self_heal(true).await;
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /browsers/rescan" => {
                let sig_before = tun_plan_signature(&self.get_active_tun_plan());
                let added = self.sync_installed_browsers(true).await;
                self.sync_app_proxy_shield_ports().await;
                if added && self.vpn_enabled {
                    let _ = self.start_xray(true, false).await;
                    let sig_after = tun_plan_signature(&self.get_active_tun_plan());
                    if sig_after != sig_before {
                        self.sync_singbox_and_nrpt().await;
                    }
                }
                (200, "OK", self.get_status_json_live().await)
            }
            "POST /apps/add" => self.route_apps_add(body).await,
            "POST /apps/remove" => self.route_apps_remove(body).await,
            "GET /subscriptions" => (200, "OK", self.get_subscriptions_json()),
            "POST /subscriptions/add" => self.route_subs_add(body).await,
            "POST /subscriptions/refresh" => self.route_subs_refresh(body).await,
            "POST /subscriptions/delete" => self.route_subs_delete(body).await,
            "POST /subscriptions/nodes/exclude" => self.route_subs_exclude(body).await,
            "POST /subscriptions/nodes/restore" => self.route_subs_restore(body),
            "POST /subscriptions/probe" => self.route_subs_probe(body).await,
            _ => (404, "Not Found", r#"{"error":"not_found"}"#.to_string()),
        };
        self.publish_status_snapshot();
        res
    }

    async fn route_vpn_reconnect(&mut self) -> (u16, &'static str, String) {
        self.logger.log("Reconnect requested");
        if !self.vpn_enabled {
            self.enable_vpn().await;
        } else {
            self.vpn_starting.store(true, Ordering::Release);
            self.publish_status_snapshot();
            self.failover_streak = 0;
            self.degrade_anti_flap.reset_streak();
            self.health_fail_count = 0;
            let found = self
                .select_working_profile("manual reconnect", true, false, false)
                .await;
            if !found && !self.shutdown_requested.load(Ordering::Acquire) {
                let _ = self
                    .select_working_profile("manual reconnect fallback", true, true, false)
                    .await;
            }
            if self.shutdown_requested.load(Ordering::Acquire) {
                self.vpn_starting.store(false, Ordering::Release);
                return (200, "OK", self.get_status_json_live().await);
            }
            let plan = self.get_active_tun_plan();
            let _ = self.start_xray(true, true).await;
            if plan.need_singbox && !self.cfg.no_os_hooks {
                self.refresh_net_cache(true);
                let tun_up = get_tun_interface_info("unitymesh-discord").exists;
                let dns_changed = !self.cached_local_dns.is_empty()
                    && !self.active_singbox_local_dns.is_empty()
                    && self.cached_local_dns != self.active_singbox_local_dns;
                if plan.full_vpn
                    || !tun_up
                    || !self.sb_proc.as_mut().is_some_and(ManagedChild::is_running)
                    || dns_changed
                {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    let _ = enforce_discord_tun_clean(plan.full_vpn, self.cfg.no_os_hooks);
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            } else {
                self.stop_singbox().await;
                let _ = remove_discord_nrpt(self.cfg.no_os_hooks, Some(&self.logger));
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
            if self.connected_at.is_none() {
                self.connected_at = Some(Instant::now());
            }
            self.refresh_net_cache(true);
            let fp = get_net_fingerprint();
            self.last_has_net = fp.has_net;
            self.last_net_fingerprint = fp.fingerprint;
            self.vpn_starting.store(false, Ordering::Release);
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_config_profile(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let req_prof = payload
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let valid = req_prof == "auto"
            || req_prof
                .strip_prefix("sub_auto_")
                .is_some_and(|sid| self.get_sub_index_by_id(sid).is_some())
            || self.get_profile_by_id(&req_prof).is_some();
        if !valid {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_profile"}"#.to_string(),
            );
        }
        let auto_connect = payload
            .get("auto_connect")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.state.preferred_profile = req_prof.clone();

        if req_prof == "auto" {
            self.save_state();
            self.logger.log("VPN profile mode -> auto (fresh race)");
            if self.vpn_enabled {
                let _ = self
                    .select_working_profile("switched to auto (fresh race)", false, false, true)
                    .await;
            } else {
                let first = self.all_subscription_nodes().into_iter().next();
                self.state.active_profile =
                    first.as_ref().map(|n| n.id.clone()).unwrap_or_default();
                self.vpn_server_host = first.map(|n| n.host).unwrap_or_default();
                self.save_state();
            }
        } else if let Some(sub_id) = req_prof.strip_prefix("sub_auto_") {
            self.penalty_tracker.clear_all_penalties();
            self.save_state();
            self.logger.log(&format!("VPN profile mode -> {req_prof}"));
            if self.vpn_enabled {
                let ok_sub = self
                    .select_working_sub_auto_profile(sub_id, "switched to sub_auto", "")
                    .await;
                if !ok_sub {
                    if let Some(i) = self.get_sub_index_by_id(sub_id) {
                        if let Some(first) = self.subscriptions[i].nodes.first().cloned() {
                            if !self
                                .state
                                .active_profile
                                .starts_with(&format!("sub_{sub_id}_"))
                            {
                                self.state.active_profile = first.id;
                                self.vpn_server_host = first.host;
                                self.save_state();
                            }
                        }
                    }
                }
            } else if !auto_connect {
                if let Some(i) = self.get_sub_index_by_id(sub_id) {
                    if let Some(first) = self.subscriptions[i].nodes.first().cloned() {
                        self.state.active_profile = first.id;
                        self.vpn_server_host = first.host;
                        self.save_state();
                    }
                }
            }
        } else {
            self.save_state();
            self.logger
                .log(&format!("Pinned VPN profile -> {req_prof}"));
            self.vpn_server_host = self
                .get_profile_by_id(&req_prof)
                .map(|p| p.host)
                .unwrap_or_default();
            if self.vpn_enabled {
                let found = self
                    .select_working_profile(&format!("manual pin {req_prof}"), false, true, false)
                    .await;
                if !found && self.state.active_profile != req_prof {
                    self.state.active_profile = req_prof;
                    self.save_state();
                }
            } else if !auto_connect {
                self.state.active_profile = req_prof;
                self.save_state();
            }
        }

        if !self.vpn_enabled && auto_connect {
            self.enable_vpn().await;
        } else if self.vpn_enabled {
            self.health_fail_count = 0;
            self.failover_streak = 0;
            self.degrade_anti_flap.reset_streak();
            let _ = self.start_xray(true, false).await;
            if self.state.full_vpn {
                self.sync_singbox_and_nrpt().await;
            } else {
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_config_reselect(&mut self, body: &str) -> (u16, &'static str, String) {
        let exclude_cur = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v.get("exclude_current").and_then(Value::as_bool))
            .unwrap_or(true);
        let all_nodes = self.all_subscription_nodes();
        if all_nodes.is_empty() {
            return (
                400,
                "Bad Request",
                r#"{"error":"no_subscription_nodes"}"#.to_string(),
            );
        }
        self.penalty_tracker.clear_all_penalties();
        let cur_id = self.get_active_profile().map(|p| p.id).unwrap_or_default();
        let mut pref = self.state.preferred_profile.clone();
        if !pref.is_empty() && pref != "auto" && !pref.starts_with("sub_auto_") {
            self.state.preferred_profile = "auto".to_string();
            pref = "auto".to_string();
            self.save_state();
        }
        let excl_id = if exclude_cur && all_nodes.len() > 1 {
            cur_id.clone()
        } else {
            String::new()
        };
        let selected = if let Some(sid) = pref.strip_prefix("sub_auto_") {
            let sub_len = self
                .get_sub_index_by_id(sid)
                .map(|i| self.subscriptions[i].nodes.len())
                .unwrap_or(0);
            let sub_excl = if exclude_cur && sub_len > 1 {
                cur_id.as_str()
            } else {
                ""
            };
            let mut ok = self
                .select_working_sub_auto_profile(sid, "manual reselect", sub_excl)
                .await;
            if !ok && !sub_excl.is_empty() {
                ok = self
                    .select_working_sub_auto_profile(sid, "manual reselect fallback", "")
                    .await;
            }
            if !ok {
                ok = self
                    .select_working_all_subs_auto_profile("manual reselect sub fallback", &excl_id)
                    .await;
            }
            ok
        } else {
            let mut ok = self
                .select_working_all_subs_auto_profile("manual reselect", &excl_id)
                .await;
            if !ok && !excl_id.is_empty() {
                ok = self
                    .select_working_all_subs_auto_profile("manual reselect fallback", "")
                    .await;
            }
            ok
        };

        if self.vpn_enabled {
            self.health_fail_count = 0;
            self.failover_streak = 0;
            self.degrade_anti_flap.reset_streak();
            if selected {
                let _ = self.start_xray(true, false).await;
                if self.state.full_vpn {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            }
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_bypass_ru(&mut self, enable: bool) -> (u16, &'static str, String) {
        self.state.bypass_ru = enable;
        self.save_state();
        self.logger.log(if enable {
            "Bypass RU enabled"
        } else {
            "Bypass RU disabled"
        });
        if self.vpn_enabled {
            let _ = self.start_xray(true, false).await;
            let plan = self.get_active_tun_plan();
            if plan.need_singbox {
                self.sync_singbox_and_nrpt().await;
            } else {
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_full_vpn(&mut self, enable: bool) -> (u16, &'static str, String) {
        self.state.full_vpn = enable;
        self.save_state();
        self.logger.log(if enable {
            "Full VPN mode enabled"
        } else {
            "Full VPN mode disabled"
        });
        apply_all_enabled_proxy_hooks(
            &self.state,
            &self.cfg.base_dir,
            &self.cfg.gui_exe(),
            self.cfg.no_os_hooks,
            &self.logger,
        );
        if self.vpn_enabled {
            if !self.hot_update_xray_routing().await {
                let _ = self.start_xray(true, false).await;
            }
            self.sync_singbox_and_nrpt().await;
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_config_domains(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let direct_list = parse_json_domain_field(payload.get("direct"));
        let raw_proxy = parse_json_domain_field(payload.get("proxy"));
        let proxy_list: Vec<String> = raw_proxy
            .into_iter()
            .filter(|p| !direct_list.contains(p))
            .collect();
        self.state.custom_direct_domains = direct_list;
        self.state.custom_proxy_domains = proxy_list;
        self.save_state();
        self.sync_pac_bypass_domains();
        self.logger.log(&format!(
            "Updated custom domains: direct={}, proxy={}",
            self.state.custom_direct_domains.len(),
            self.state.custom_proxy_domains.len()
        ));
        if self.vpn_enabled {
            if !self.hot_update_xray_routing().await {
                let _ = self.start_xray(true, false).await;
            }
            self.sync_singbox_and_nrpt().await;
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_discord_tun(&mut self, enable: bool) -> (u16, &'static str, String) {
        if let Some(disc) = self.state.apps.iter_mut().find(|a| a.id == "discord") {
            disc.enabled = enable;
        }
        self.state.discord_tun_enabled = enable;
        self.save_state();
        self.sync_singbox_and_nrpt().await;
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_apps_toggle(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let id = payload.get("id").and_then(Value::as_str).unwrap_or("");
        let new_enabled = payload
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let Some(idx) = self.state.apps.iter().position(|a| a.id == id) else {
            return (404, "Not Found", r#"{"error":"app_not_found"}"#.to_string());
        };
        self.state.apps[idx].enabled = new_enabled;
        if self.state.apps[idx].id == "discord" {
            self.state.discord_tun_enabled = new_enabled;
        }
        let app_clone = self.state.apps[idx].clone();
        self.save_state();
        self.logger.log(&format!(
            "Toggled app '{}' -> enabled={new_enabled}",
            app_clone.id
        ));

        if app_clone.enabled {
            apply_browser_auto_config(
                &app_clone,
                &self.cfg.base_dir,
                &self.cfg.gui_exe(),
                self.cfg.no_os_hooks,
                &self.logger,
            );
            if app_clone.id == "spotify" {
                sync_spotify_prefs(self.cfg.no_os_hooks, &self.logger);
            }
        } else {
            remove_browser_auto_config(
                &app_clone,
                &self.cfg.base_dir,
                &self.cfg.gui_exe(),
                self.cfg.no_os_hooks,
                &self.logger,
            );
            if app_clone.id == "spotify" {
                remove_spotify_proxy_prefs(self.cfg.no_os_hooks, &self.logger);
            }
        }
        self.sync_app_proxy_shield_ports().await;
        if app_clone.port > 0 {
            self.app_shield.close_port_sessions(app_clone.port);
        }
        if app_clone.http_port > 0 {
            self.app_shield.close_port_sessions(app_clone.http_port);
        }
        if self.vpn_enabled {
            if app_clone.port > 0 && !self.hot_update_xray_routing().await {
                let _ = self.start_xray(true, false).await;
            }
            sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
            if app_needs_tun_sync(&app_clone) {
                self.sync_singbox_and_nrpt().await;
            }
            flush_system_dns_cache(self.cfg.no_os_hooks);
        } else {
            sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
        }
        (200, "OK", self.get_status_json_live().await)
    }

    fn route_apps_diagnose(&self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let id = payload.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(app) = self.state.apps.iter().find(|a| a.id == id) else {
            return (404, "Not Found", r#"{"error":"app_not_found"}"#.to_string());
        };
        let v = diagnose_app_traffic(app, self.vpn_enabled, &self.cfg.base_dir);
        (
            200,
            "OK",
            serde_json::to_string(&v).unwrap_or_else(|_| "{}".to_string()),
        )
    }

    async fn route_apps_autofix(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let id = payload.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(idx) = self.state.apps.iter().position(|a| a.id == id) else {
            return (404, "Not Found", r#"{"error":"app_not_found"}"#.to_string());
        };

        let mut did_enable_vpn = false;
        let mut state_dirty = false;
        if !self.vpn_enabled && !self.all_subscription_nodes().is_empty() {
            self.enable_vpn().await;
            did_enable_vpn = true;
        }
        if !self.state.apps[idx].enabled {
            self.state.apps[idx].enabled = true;
            if self.state.apps[idx].id == "discord" {
                self.state.discord_tun_enabled = true;
            }
            state_dirty = true;
            if self.state.apps[idx].port > 0
                && self.vpn_enabled
                && !self.hot_update_xray_routing().await
            {
                let _ = self.start_xray(true, false).await;
            }
        }

        let app_snap = self.state.apps[idx].clone();
        let (pids, resolved_exe) = find_app_pids(&app_snap, &self.cfg.base_dir, true);

        let mut added_cidrs = Vec::new();
        if !app_snap.builtin
            && matches!(app_snap.mode.as_str(), "proxy_env" | "chromium")
            && !pids.is_empty()
        {
            let mut current_extra: Vec<String> = app_snap
                .extra_cidrs
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .map(str::trim)
                .filter(|c| {
                    is_safe_extra_cidr(c, Some(&self.vpn_server_host), Some(&self.cached_local_dns))
                })
                .map(String::from)
                .collect();
            let pid_set: HashSet<u32> = pids.iter().copied().collect();
            let conns = query_tcp_connections_for_pids(&pid_set);
            for c in conns {
                if c.state
                    != windows::Win32::NetworkManagement::IpHelper::MIB_TCP_STATE_ESTAB.0 as u32
                    && c.state
                        != windows::Win32::NetworkManagement::IpHelper::MIB_TCP_STATE_SYN_SENT.0
                            as u32
                {
                    continue;
                }
                if let std::net::IpAddr::V4(v4) = c.remote_ip {
                    if c.local_ip == std::net::IpAddr::V4(Ipv4Addr::new(172, 20, 0, 1)) {
                        continue;
                    }
                    let [a, b, c_oct, _] = v4.octets();
                    let subnet = format!("{a}.{b}.{c_oct}.0/24");
                    if !is_safe_extra_cidr(
                        &subnet,
                        Some(&self.vpn_server_host),
                        Some(&self.cached_local_dns),
                    ) {
                        continue;
                    }
                    if current_extra.len() < 16 && !current_extra.contains(&subnet) {
                        current_extra.push(subnet.clone());
                        added_cidrs.push(subnet);
                    }
                }
            }
            if !added_cidrs.is_empty() {
                self.state.apps[idx].extra_cidrs = current_extra.join(", ");
                state_dirty = true;
                self.logger.log(&format!(
                    "AutoFix learned CIDRs for '{}': {}",
                    app_snap.name,
                    added_cidrs.join(", ")
                ));
            }
        }

        if state_dirty {
            self.save_state();
        }
        let app_cur = self.state.apps[idx].clone();
        apply_browser_auto_config(
            &app_cur,
            &self.cfg.base_dir,
            &self.cfg.gui_exe(),
            self.cfg.no_os_hooks,
            &self.logger,
        );
        if app_cur.id == "spotify" {
            sync_spotify_prefs(self.cfg.no_os_hooks, &self.logger);
        }
        sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
        self.sync_app_proxy_shield_ports().await;

        if self.vpn_enabled && app_cur.port > 0 {
            self.app_shield.close_port_sessions(app_cur.port);
            if app_cur.http_port > 0 {
                self.app_shield.close_port_sessions(app_cur.http_port);
            }
            let backend_port = app_cur.port.saturating_add(10_000);
            if !self.cfg.no_os_hooks
                && (!test_port_listening(backend_port).await
                    || !test_port_listening(app_cur.port).await)
            {
                self.logger.log(&format!(
                    "AutoFix detected missing proxy listener for '{}'; restarting xray...",
                    app_cur.name
                ));
                let _ = self.start_xray(true, true).await;
                self.sync_app_proxy_shield_ports().await;
            }
        }

        let is_tun_mode = matches!(
            app_cur.mode.as_str(),
            "discord_tun" | "serein_tun" | "telegram_tun"
        );
        if !added_cidrs.is_empty()
            || is_tun_mode
            || (state_dirty && !did_enable_vpn && app_needs_tun_sync(&app_cur))
        {
            self.sync_singbox_and_nrpt().await;
        }
        flush_system_dns_cache(self.cfg.no_os_hooks);

        let is_browser = matches!(
            app_cur.mode.as_str(),
            "chromium_policy" | "chromium_lnk" | "gecko" | "chromium"
        );
        let killed =
            terminate_app_processes_for_autofix(&pids, is_browser, self.cfg.no_os_hooks).await;

        let launch_exe = if test_safe_local_app_exe(&app_cur.exe, &self.cfg.base_dir)
            && Path::new(&app_cur.exe).is_file()
        {
            app_cur.exe.clone()
        } else if test_safe_local_app_exe(&resolved_exe, &self.cfg.base_dir) {
            resolved_exe
        } else {
            String::new()
        };
        let relaunch = !launch_exe.is_empty();
        let mut msg = format!("Готово: закрыто процессов={killed}");
        if !added_cidrs.is_empty() {
            msg.push_str(&format!(", добавлено подсетей={}", added_cidrs.len()));
        }
        if relaunch {
            msg.push_str(", перезапуск...");
        }
        let v = json!({
            "ok": true,
            "relaunch": relaunch,
            "full_vpn": self.state.full_vpn,
            "exe": launch_exe,
            "mode": app_cur.mode,
            "port": app_cur.port,
            "http_port": app_cur.http_port,
            "killed": killed,
            "added_cidrs": added_cidrs,
            "message": msg
        });
        (
            200,
            "OK",
            serde_json::to_string(&v).unwrap_or_else(|_| "{}".to_string()),
        )
    }

    async fn route_apps_add(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let name = payload
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let exe = payload
            .get("exe")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .to_string();
        let mut mode = payload
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let doms = payload
            .get("domains")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        if name.is_empty() || exe.is_empty() {
            return (
                400,
                "Bad Request",
                r#"{"error":"missing_name_or_exe"}"#.to_string(),
            );
        }
        if !test_safe_local_app_exe(&exe, &self.cfg.base_dir) {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_exe_path"}"#.to_string(),
            );
        }
        if !matches!(
            mode.as_str(),
            "chromium_policy"
                | "chromium_lnk"
                | "chromium"
                | "gecko"
                | "proxy_env"
                | "discord_tun"
                | "serein_tun"
        ) {
            mode = "proxy_env".to_string();
        }

        let norm_exe = exe.to_ascii_lowercase();
        let exe_leaf = Path::new(&exe)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let b_spec = resolve_browser_spec(&exe, None);

        self.state.ignored_exes.retain(|ix| {
            let ix_low = ix.trim().to_ascii_lowercase();
            if ix_low == norm_exe {
                return false;
            }
            if let Some(ref bs) = b_spec {
                if resolve_browser_spec(&ix_low, None).is_some_and(|sp| sp.key == bs.key) {
                    return false;
                }
            }
            true
        });

        if exe_leaf == "serein.exe" || exe_leaf.contains("serein") {
            mode = "serein_tun".to_string();
        } else if matches!(
            exe_leaf.as_str(),
            "discord.exe" | "discordptb.exe" | "discordcanary.exe"
        ) {
            mode = "discord_tun".to_string();
        } else if let Some(ref bs) = b_spec {
            mode = bs.mode.clone();
        } else if !matches!(mode.as_str(), "discord_tun" | "serein_tun")
            && test_is_chromium_app(&exe, &self.cfg.base_dir)
        {
            mode = "chromium".to_string();
        }

        // Duplicate reactivation / legacy migration
        let has_dir_new = exe.contains('\\') || exe.contains('/');
        let dup_idx = self.state.apps.iter().position(|existing| {
            let ex_norm = existing.exe.trim().trim_matches('"').to_ascii_lowercase();
            let ex_leaf = Path::new(&ex_norm)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let has_dir_ex = ex_norm.contains('\\') || ex_norm.contains('/');
            let browser_key_match = b_spec.as_ref().is_some_and(|bs| {
                resolve_browser_spec(&existing.exe, None).is_some_and(|es| es.key == bs.key)
            });
            ex_norm == norm_exe
                || browser_key_match
                || ((!has_dir_new || !has_dir_ex) && ex_leaf == exe_leaf)
        });

        if let Some(idx) = dup_idx {
            let mut id_migrated = false;
            if let Some(ref bs) = b_spec {
                self.state.apps[idx].mode = bs.mode.clone();
                if is_legacy_app_ts_id(&self.state.apps[idx].id) {
                    let safe_key: String = bs
                        .key
                        .chars()
                        .filter(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-'
                        })
                        .collect();
                    if !safe_key.is_empty() {
                        let canon = format!("browser-{safe_key}");
                        if !self.state.apps.iter().any(|a| a.id == canon) {
                            self.state.apps[idx].id = canon;
                            id_migrated = true;
                        }
                    }
                }
            }
            self.state.apps[idx].enabled = true;
            if has_dir_new {
                self.state.apps[idx].exe = exe;
            }
            if !doms.is_empty() {
                let parsed = parse_clean_domains(&doms);
                if !parsed.is_empty() {
                    self.state.apps[idx].domains = parsed.join(", ");
                }
            }
            let ex_clone = self.state.apps[idx].clone();
            self.save_state();
            apply_browser_auto_config(
                &ex_clone,
                &self.cfg.base_dir,
                &self.cfg.gui_exe(),
                self.cfg.no_os_hooks,
                &self.logger,
            );
            sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
            self.sync_app_proxy_shield_ports().await;
            if ex_clone.id == "spotify" {
                sync_spotify_prefs(self.cfg.no_os_hooks, &self.logger);
            }
            if self.vpn_enabled {
                let can_hot = !id_migrated
                    && ex_clone.port > 0
                    && test_port_listening(ex_clone.port.saturating_add(10_000)).await;
                if !can_hot || !self.hot_update_xray_routing().await {
                    let _ = self.start_xray(true, false).await;
                }
                if app_needs_tun_sync(&ex_clone) {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            }
            return (200, "OK", self.get_status_json_live().await);
        }

        // Built-in promotion if previously hidden
        let builtin_id = match exe_leaf.as_str() {
            "discord.exe" => Some("discord"),
            "serein.exe" => Some("serein"),
            "spotify.exe" => Some("spotify"),
            "telegram.exe" => Some("telegram"),
            _ => None,
        };
        if let Some(bid) = builtin_id {
            if let Some(mut def) = default_apps(true).into_iter().find(|a| a.id == bid) {
                def.exe = exe;
                def.enabled = true;
                self.state.apps.insert(0, def);
                self.save_state();
                if bid == "spotify" {
                    sync_spotify_prefs(self.cfg.no_os_hooks, &self.logger);
                }
                sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
                self.sync_app_proxy_shield_ports().await;
                if self.vpn_enabled {
                    let _ = self.start_xray(true, false).await;
                    self.sync_singbox_and_nrpt().await;
                }
                return (200, "OK", self.get_status_json_live().await);
            }
        }

        let preset = if b_spec.is_some() {
            None
        } else {
            resolve_custom_app_preset_with_scan(&exe, &self.cfg.base_dir, &self.exe_scan_cache)
        };
        let mut parsed_doms = parse_clean_domains(&doms);
        if parsed_doms.is_empty() {
            if let Some(ref pr) = preset {
                parsed_doms = parse_clean_domains(&pr.domains);
            }
        }
        let clean_doms = parsed_doms.join(", ");

        let used_10808 = self.state.apps.iter().any(|a| a.port == DEFAULT_SOCKS_PORT);
        let (port, http_port) = if b_spec.as_ref().is_some_and(|b| b.key == "zen") && !used_10808 {
            (DEFAULT_SOCKS_PORT, 10809)
        } else {
            let p = self.allocate_custom_port().await;
            if p == 0 {
                return (
                    409,
                    "Conflict",
                    r#"{"error":"port_pool_exhausted"}"#.to_string(),
                );
            }
            (p, p + 100)
        };

        let new_id = if let Some(ref bs) = b_spec {
            let safe_key: String = bs
                .key
                .chars()
                .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-')
                .collect();
            let base_id = format!(
                "browser-{}",
                if safe_key.is_empty() {
                    "custom"
                } else {
                    &safe_key
                }
            );
            if self.state.apps.iter().any(|a| a.id == base_id) {
                format!("{base_id}-{}", Utc::now().timestamp_millis())
            } else {
                base_id
            }
        } else {
            format!("app-{}", Utc::now().timestamp_millis())
        };

        let new_app = AppEntry {
            id: new_id.clone(),
            name: name.clone(),
            exe: exe.clone(),
            mode: mode.clone(),
            port,
            http_port,
            enabled: true,
            builtin: false,
            domains: clean_doms.clone(),
            extra_cidrs: String::new(),
        };
        self.state.apps.push(new_app.clone());
        self.save_state();
        apply_browser_auto_config(
            &new_app,
            &self.cfg.base_dir,
            &self.cfg.gui_exe(),
            self.cfg.no_os_hooks,
            &self.logger,
        );
        sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
        self.sync_app_proxy_shield_ports().await;
        self.logger.log(&format!(
            "Added custom app id={new_id} name='{name}' exe='{exe}' mode={mode} port={port} http={http_port} domains='{clean_doms}'"
        ));
        if self.vpn_enabled {
            let _ = self.start_xray(true, false).await;
            if app_needs_tun_sync(&new_app) {
                self.sync_singbox_and_nrpt().await;
            } else {
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_apps_remove(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"invalid_json"}"#.to_string(),
            );
        };
        let target_id = payload.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(idx) = self.state.apps.iter().position(|a| a.id == target_id) else {
            return (
                400,
                "Bad Request",
                r#"{"error":"cannot_remove"}"#.to_string(),
            );
        };
        if self.state.apps[idx].builtin {
            return (
                400,
                "Bad Request",
                r#"{"error":"cannot_remove"}"#.to_string(),
            );
        }
        let app = self.state.apps.remove(idx);
        let needs_tun = app_needs_tun_sync(&app);
        let rem_exe = app.exe.trim().to_ascii_lowercase();
        if !rem_exe.is_empty() && !self.state.ignored_exes.contains(&rem_exe) {
            self.state.ignored_exes.push(rem_exe);
        }
        remove_browser_auto_config(
            &app,
            &self.cfg.base_dir,
            &self.cfg.gui_exe(),
            self.cfg.no_os_hooks,
            &self.logger,
        );
        self.save_state();
        self.logger.log(&format!(
            "Removed custom app id={} name='{}'",
            app.id, app.name
        ));
        sync_webview_proxy_policies(&self.state, self.cfg.no_os_hooks, &self.logger);
        self.sync_app_proxy_shield_ports().await;
        if self.vpn_enabled {
            let _ = self.start_xray(true, false).await;
            if needs_tun {
                self.sync_singbox_and_nrpt().await;
            } else {
                flush_system_dns_cache(self.cfg.no_os_hooks);
            }
        }
        (200, "OK", self.get_status_json_live().await)
    }

    async fn route_subs_add(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (400, "Bad Request", r#"{"error":"missing_url"}"#.to_string());
        };
        let sub_url = payload
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if sub_url.is_empty() {
            return (400, "Bad Request", r#"{"error":"missing_url"}"#.to_string());
        }
        if !(sub_url.starts_with("http://") || sub_url.starts_with("https://")) {
            return (400, "Bad Request", r#"{"error":"invalid_url"}"#.to_string());
        }
        let Some((fetched_title, fetched_uris)) = fetch_subscription_payload(&sub_url).await else {
            return (
                400,
                "Bad Request",
                r#"{"error":"fetch_or_parse_failed"}"#.to_string(),
            );
        };
        if fetched_uris.is_empty() {
            return (
                400,
                "Bad Request",
                r#"{"error":"fetch_or_parse_failed"}"#.to_string(),
            );
        }
        let req_name = payload
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let sub_name = if !req_name.is_empty() {
            req_name.clone()
        } else if !fetched_title.is_empty() {
            fetched_title.clone()
        } else {
            "Подписка".to_string()
        };
        let now_fmt = Local::now().format("%Y-%m-%d %H:%M").to_string();

        if let Some(ex_idx) = self
            .subscriptions
            .iter()
            .position(|s| s.record.url == sub_url)
        {
            let ex_id = self.subscriptions[ex_idx].record.id.clone();
            let cur_act_id = self.state.active_profile.clone();
            let old_act_uri = self
                .get_profile_by_id(&cur_act_id)
                .filter(|n| n.sub_id == ex_id)
                .map(|n| n.uri)
                .unwrap_or_default();
            let old_rtt: HashMap<String, i32> = self.subscriptions[ex_idx]
                .nodes
                .iter()
                .map(|n| (n.key.clone(), n.rtt_ms))
                .collect();
            let cand_rec = SubscriptionRecord {
                id: ex_id.clone(),
                name: sub_name.clone(),
                url: sub_url,
                updated_at: now_fmt.clone(),
                excluded_keys: self.subscriptions[ex_idx].record.excluded_keys.clone(),
                raw_uris: fetched_uris,
            };
            let new_nodes = rebuild_record_nodes(&cand_rec, &old_rtt);
            if new_nodes.is_empty() {
                return (
                    400,
                    "Bad Request",
                    r#"{"error":"no_valid_nodes"}"#.to_string(),
                );
            }
            self.subscriptions[ex_idx].record.raw_uris = cand_rec.raw_uris;
            self.subscriptions[ex_idx].nodes = new_nodes;
            if !req_name.is_empty() || !fetched_title.is_empty() {
                self.subscriptions[ex_idx].record.name = sub_name;
            }
            self.subscriptions[ex_idx].record.updated_at = now_fmt;
            self.save_subscriptions();

            if cur_act_id.starts_with(&format!("sub_{ex_id}_")) {
                let new_act = self.get_profile_by_id(&cur_act_id);
                let changed = new_act.as_ref().is_none_or(|n| n.uri != old_act_uri);
                if changed {
                    if new_act.is_none() {
                        if self.state.preferred_profile == cur_act_id {
                            self.state.preferred_profile = format!("sub_auto_{ex_id}");
                        }
                        if let Some(first) = self.subscriptions[ex_idx].nodes.first().cloned() {
                            self.state.active_profile = first.id;
                            self.vpn_server_host = first.host;
                        }
                        self.save_state();
                    }
                    if self.vpn_enabled {
                        if new_act.is_none() {
                            let _ = self
                                .select_working_sub_auto_profile(
                                    &ex_id,
                                    "subscription updated (active node removed)",
                                    "",
                                )
                                .await;
                        }
                        let _ = self.start_xray(true, false).await;
                        if self.state.full_vpn {
                            self.sync_singbox_and_nrpt().await;
                        } else {
                            flush_system_dns_cache(self.cfg.no_os_hooks);
                        }
                    }
                }
            }
            return (200, "OK", self.get_subscriptions_json());
        }

        let new_id = format!("s{}", &Uuid::new_v4().simple().to_string()[..6]);
        let new_rec = SubscriptionRecord {
            id: new_id.clone(),
            name: sub_name.clone(),
            url: sub_url,
            updated_at: now_fmt,
            excluded_keys: Vec::new(),
            raw_uris: fetched_uris,
        };
        let nodes = rebuild_record_nodes(&new_rec, &HashMap::new());
        if nodes.is_empty() {
            return (
                400,
                "Bad Request",
                r#"{"error":"no_valid_nodes"}"#.to_string(),
            );
        }
        let first_node = nodes[0].clone();
        self.subscriptions.push(LoadedSubscription {
            record: new_rec,
            nodes,
        });
        self.save_subscriptions();
        if self.state.active_profile.trim().is_empty()
            || self.get_profile_by_id(&self.state.active_profile).is_none()
        {
            self.state.preferred_profile = "auto".to_string();
            self.state.active_profile = first_node.id;
            self.vpn_server_host = first_node.host;
            self.save_state();
        }
        self.logger
            .log(&format!("Added subscription id={new_id} name='{sub_name}'"));
        (200, "OK", self.get_subscriptions_json())
    }

    async fn route_subs_refresh(&mut self, body: &str) -> (u16, &'static str, String) {
        let req_id = extract_id_or_sub_id(body);
        let Some(idx) = self.get_sub_index_by_id(&req_id) else {
            return (404, "Not Found", r#"{"error":"sub_not_found"}"#.to_string());
        };
        let url = self.subscriptions[idx].record.url.clone();
        let Some((_, fetched_uris)) = fetch_subscription_payload(&url).await else {
            return (
                400,
                "Bad Request",
                r#"{"error":"refresh_failed"}"#.to_string(),
            );
        };
        if fetched_uris.is_empty() {
            return (
                400,
                "Bad Request",
                r#"{"error":"refresh_failed"}"#.to_string(),
            );
        }
        let sub_id = self.subscriptions[idx].record.id.clone();
        let cur_act_id = self.state.active_profile.clone();
        let old_act_uri = self
            .get_profile_by_id(&cur_act_id)
            .filter(|n| n.sub_id == sub_id)
            .map(|n| n.uri)
            .unwrap_or_default();
        let old_rtt: HashMap<String, i32> = self.subscriptions[idx]
            .nodes
            .iter()
            .map(|n| (n.key.clone(), n.rtt_ms))
            .collect();
        let cand_rec = SubscriptionRecord {
            id: sub_id.clone(),
            name: self.subscriptions[idx].record.name.clone(),
            url,
            updated_at: Local::now().format("%Y-%m-%d %H:%M").to_string(),
            excluded_keys: self.subscriptions[idx].record.excluded_keys.clone(),
            raw_uris: fetched_uris,
        };
        let new_nodes = rebuild_record_nodes(&cand_rec, &old_rtt);
        if new_nodes.is_empty() && cand_rec.excluded_keys.is_empty() {
            return (
                400,
                "Bad Request",
                r#"{"error":"no_valid_nodes"}"#.to_string(),
            );
        }
        self.subscriptions[idx].record = cand_rec;
        self.subscriptions[idx].nodes = new_nodes;
        self.save_subscriptions();

        if cur_act_id.starts_with(&format!("sub_{sub_id}_")) {
            let new_act = self.get_profile_by_id(&cur_act_id);
            if new_act.as_ref().is_none_or(|n| n.uri != old_act_uri) {
                if !self.subscriptions[idx].nodes.is_empty() {
                    if new_act.is_none() {
                        if self.state.preferred_profile == cur_act_id {
                            self.state.preferred_profile = format!("sub_auto_{sub_id}");
                        }
                        let first = self.subscriptions[idx].nodes[0].clone();
                        self.state.active_profile = first.id;
                        self.vpn_server_host = first.host;
                        self.save_state();
                    }
                    if self.vpn_enabled {
                        if new_act.is_none() {
                            let _ = self
                                .select_working_sub_auto_profile(
                                    &sub_id,
                                    "subscription refreshed (active node removed)",
                                    "",
                                )
                                .await;
                        }
                        let _ = self.start_xray(true, false).await;
                        if self.state.full_vpn {
                            self.sync_singbox_and_nrpt().await;
                        } else {
                            flush_system_dns_cache(self.cfg.no_os_hooks);
                        }
                    }
                } else {
                    self.reconcile_after_sub_emptied(
                        "subscription refreshed (0 active nodes left)",
                    )
                    .await;
                }
            }
        }
        (200, "OK", self.get_subscriptions_json())
    }

    async fn route_subs_delete(&mut self, body: &str) -> (u16, &'static str, String) {
        let req_id = extract_id_or_sub_id(body);
        let Some(idx) = self.get_sub_index_by_id(&req_id) else {
            return (404, "Not Found", r#"{"error":"sub_not_found"}"#.to_string());
        };
        self.subscriptions.remove(idx);
        self.save_subscriptions();
        let pref = self.state.preferred_profile.clone();
        let act = self.state.active_profile.clone();
        if pref == format!("sub_auto_{req_id}")
            || pref.starts_with(&format!("sub_{req_id}_"))
            || act.starts_with(&format!("sub_{req_id}_"))
        {
            self.reconcile_after_sub_emptied("subscription deleted")
                .await;
        }
        self.logger
            .log(&format!("Deleted subscription id={req_id}"));
        (200, "OK", self.get_subscriptions_json())
    }

    async fn route_subs_exclude(&mut self, body: &str) -> (u16, &'static str, String) {
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return (404, "Not Found", r#"{"error":"sub_not_found"}"#.to_string());
        };
        let sub_id = payload
            .get("sub_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(idx) = self.get_sub_index_by_id(&sub_id) else {
            return (404, "Not Found", r#"{"error":"sub_not_found"}"#.to_string());
        };
        let mut keys_excluded = Vec::new();
        if let Some(arr) = payload.get("keys").and_then(Value::as_array) {
            for item in arr {
                if let Some(ks) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    keys_excluded.push(ks.to_string());
                    if !self.subscriptions[idx]
                        .record
                        .excluded_keys
                        .iter()
                        .any(|e| e == ks)
                    {
                        self.subscriptions[idx]
                            .record
                            .excluded_keys
                            .push(ks.to_string());
                    }
                }
            }
        }
        let old_rtt: HashMap<String, i32> = self.subscriptions[idx]
            .nodes
            .iter()
            .map(|n| (n.key.clone(), n.rtt_ms))
            .collect();
        self.subscriptions[idx].nodes =
            rebuild_record_nodes(&self.subscriptions[idx].record, &old_rtt);
        self.save_subscriptions();

        let cur_pref = self.state.preferred_profile.clone();
        let cur_act = self.state.active_profile.clone();
        let active_deleted = keys_excluded.iter().any(|ek| {
            let del_id = format!("sub_{sub_id}_{ek}");
            cur_pref == del_id || cur_act == del_id
        });
        if active_deleted {
            if !self.subscriptions[idx].nodes.is_empty() {
                if cur_pref == cur_act {
                    self.state.preferred_profile = format!("sub_auto_{sub_id}");
                }
                if self.vpn_enabled {
                    let ok = self
                        .select_working_sub_auto_profile(&sub_id, "active node excluded", "")
                        .await;
                    if !ok {
                        let first = self.subscriptions[idx].nodes[0].clone();
                        self.state.active_profile = first.id;
                        self.vpn_server_host = first.host;
                        self.save_state();
                    }
                    let _ = self.start_xray(true, false).await;
                    if self.state.full_vpn {
                        self.sync_singbox_and_nrpt().await;
                    } else {
                        flush_system_dns_cache(self.cfg.no_os_hooks);
                    }
                } else {
                    self.state.active_profile = self.subscriptions[idx].nodes[0].id.clone();
                    self.save_state();
                }
            } else {
                self.reconcile_after_sub_emptied("all sub nodes excluded")
                    .await;
            }
        }
        (200, "OK", self.get_subscriptions_json())
    }

    fn route_subs_restore(&mut self, body: &str) -> (u16, &'static str, String) {
        let sub_id = extract_sub_id_or_id(body);
        let Some(idx) = self.get_sub_index_by_id(&sub_id) else {
            return (404, "Not Found", r#"{"error":"sub_not_found"}"#.to_string());
        };
        self.subscriptions[idx].record.excluded_keys.clear();
        let old_rtt: HashMap<String, i32> = self.subscriptions[idx]
            .nodes
            .iter()
            .map(|n| (n.key.clone(), n.rtt_ms))
            .collect();
        self.subscriptions[idx].nodes =
            rebuild_record_nodes(&self.subscriptions[idx].record, &old_rtt);
        self.save_subscriptions();
        (200, "OK", self.get_subscriptions_json())
    }

    async fn route_subs_probe(&mut self, body: &str) -> (u16, &'static str, String) {
        let sub_id = extract_sub_id_or_id(body);
        let Some(idx) = self.get_sub_index_by_id(&sub_id) else {
            return (404, "Not Found", r#"{"error":"sub_not_found"}"#.to_string());
        };
        let mut nodes = self.subscriptions[idx].nodes.clone();
        let _ = self.test_nodes_tcp_fast(&mut nodes, 1800, true).await;
        (200, "OK", self.get_subscriptions_json())
    }

    async fn reconcile_after_sub_emptied(&mut self, reason: &str) {
        self.state.preferred_profile = "auto".to_string();
        let rem = self.all_subscription_nodes();
        if let Some(first) = rem.into_iter().next() {
            self.state.active_profile = first.id;
            self.vpn_server_host = first.host;
            self.save_state();
            if self.vpn_enabled {
                let _ = self
                    .select_working_profile(reason, false, false, true)
                    .await;
                let _ = self.start_xray(true, false).await;
                if self.state.full_vpn {
                    self.sync_singbox_and_nrpt().await;
                } else {
                    flush_system_dns_cache(self.cfg.no_os_hooks);
                }
            }
        } else {
            self.state.active_profile.clear();
            self.vpn_server_host.clear();
            self.save_state();
            if self.vpn_enabled {
                self.disable_vpn(false).await;
            }
        }
    }
}

fn rebuild_record_nodes(
    rec: &SubscriptionRecord,
    old_rtt: &HashMap<String, i32>,
) -> Vec<SubscriptionNode> {
    rebuild_subscription_nodes(&rec.id, &rec.raw_uris, &rec.excluded_keys, old_rtt)
}

fn is_legacy_app_ts_id(id: &str) -> bool {
    id.strip_prefix("app-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn app_needs_tun_sync(app: &AppEntry) -> bool {
    if matches!(
        app.id.as_str(),
        "discord" | "serein" | "telegram" | "spotify"
    ) {
        return true;
    }
    let has_domains = !app.domains.trim().is_empty();
    let has_cidrs = !app.extra_cidrs.trim().is_empty();
    let leaf = Path::new(app.exe.trim().trim_matches('"'))
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_tun_mode = matches!(
        app.mode.as_str(),
        "proxy_env" | "chromium" | "discord_tun" | "serein_tun" | "telegram_tun"
    );
    has_domains || has_cidrs || is_tun_mode || leaf == "antigravity.exe"
}

fn parse_json_domain_field(val: Option<&Value>) -> Vec<String> {
    let Some(v) = val else {
        return Vec::new();
    };
    match v {
        Value::String(s) => parse_clean_domains(s),
        Value::Array(arr) => {
            let joined: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
            parse_clean_domains(&joined.join(","))
        }
        _ => Vec::new(),
    }
}

fn extract_id_or_sub_id(body: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return String::new();
    };
    v.get("id")
        .or_else(|| v.get("sub_id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn extract_sub_id_or_id(body: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return String::new();
    };
    v.get("sub_id")
        .or_else(|| v.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Shared handle to a running daemon instance (used by CLI `--console`, Windows Service, and tests).
pub struct RunningDaemon {
    pub bind_port: u16,
    pub engine: Arc<Mutex<DaemonEngine>>,
    pub status_snapshot: Arc<RwLock<String>>,
    pub pac_domains: Arc<RwLock<Vec<String>>>,
    pub auth_token: Arc<RwLock<String>>,
    pub vpn_starting: Arc<AtomicBool>,
    pub shutdown_requested: Arc<AtomicBool>,
    pub shutdown_tx: watch::Sender<bool>,
    pub net_watcher: Arc<NetWatcher>,
    server_task: JoinHandle<()>,
    supervisor_task: JoinHandle<()>,
}

impl RunningDaemon {
    pub async fn start(cfg: DaemonConfig) -> std::io::Result<Self> {
        let _ = fs::create_dir_all(cfg.log_dir());
        if !cfg.no_os_hooks {
            set_current_process_normal_priority();
        }

        let initial_tok = fs::read_to_string(cfg.token_path())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let logger = DaemonLogger::new(cfg.daemon_log_path(), initial_tok.clone());
        if initial_tok.is_empty() {
            logger.log(&format!(
                "WARNING: auth.token not found at {}",
                cfg.token_path().display()
            ));
        }

        let job = ProcessJob::new().ok();
        let http_shield = HttpProxyShield::new(HTTP_SHIELD_PORT, XRAY_DIAG_HTTP_PORT);
        let app_shield = AppProxyShield::new();
        let status_snapshot = Arc::new(RwLock::new(String::new()));
        let pac_domains = Arc::new(RwLock::new(Vec::new()));
        let auth_token = Arc::new(RwLock::new(initial_tok));
        let vpn_starting = Arc::new(AtomicBool::new(false));
        let shutdown_requested = Arc::new(AtomicBool::new(false));
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let net_watcher = Arc::new(NetWatcher::start(!cfg.no_os_hooks));

        let mut engine = DaemonEngine::new(
            cfg.clone(),
            logger.clone(),
            job,
            Arc::clone(&http_shield),
            Arc::clone(&app_shield),
            Arc::clone(&status_snapshot),
            Arc::clone(&pac_domains),
            Arc::clone(&auth_token),
            Arc::clone(&vpn_starting),
            Arc::clone(&shutdown_requested),
            shutdown_tx.clone(),
        );

        if !cfg.no_os_hooks {
            engine.stop_all_core_processes().await;
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        engine.load_subscriptions();
        engine.load_state();
        engine.sync_pac_bypass_domains();

        let has_nodes = !engine.all_subscription_nodes().is_empty();
        let will_autostart = engine.state.autostart_vpn && has_nodes;
        vpn_starting.store(will_autostart, Ordering::Release);
        engine.publish_status_snapshot();

        // Bind Control API listener BEFORE finishing slow startup so GUI gets immediate `/status`
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, cfg.bind_port)).await?;
        let actual_port = listener.local_addr()?.port();
        logger.log(&format!(
            "Control API listening on http://127.0.0.1:{actual_port} (native Rust daemon)"
        ));

        if cfg.manage_shields {
            if let Err(e) = http_shield
                .start(HTTP_SHIELD_PORT, XRAY_DIAG_HTTP_PORT)
                .await
            {
                logger.log(&format!(
                    "WARNING: Failed to start HTTP proxy shield on :{HTTP_SHIELD_PORT}: {e}"
                ));
            } else {
                logger.log(&format!(
                    "HTTP Proxy Shield listening on 127.0.0.1:{HTTP_SHIELD_PORT} -> 127.0.0.1:{XRAY_DIAG_HTTP_PORT}"
                ));
            }
            engine.sync_app_proxy_shield_ports().await;
        }

        let engine_arc = Arc::new(Mutex::new(engine));
        // Hold engine lock BEFORE spawning HTTP Control Server so early requests
        // cannot race with post-bind init / self-heal / autostart.
        let init_guard = Arc::clone(&engine_arc).lock_owned().await;

        // Spawn HTTP Control Server
        let srv_engine = Arc::clone(&engine_arc);
        let srv_snap = Arc::clone(&status_snapshot);
        let srv_pac = Arc::clone(&pac_domains);
        let srv_tok = Arc::clone(&auth_token);
        let srv_starting = Arc::clone(&vpn_starting);
        let srv_shutdown = Arc::clone(&shutdown_requested);
        let srv_shut_tx = shutdown_tx.clone();
        let server_task = tokio::spawn(async move {
            crate::http_api::serve_control_http(
                listener,
                srv_engine,
                srv_snap,
                srv_pac,
                srv_tok,
                srv_starting,
                srv_shutdown,
                srv_shut_tx,
            )
            .await;
        });

        // Finish startup initialization & run supervisor loop in background task
        let sup_engine = Arc::clone(&engine_arc);
        let sup_shutdown = Arc::clone(&shutdown_requested);
        let sup_shut_rx = shutdown_tx.subscribe();
        let sup_watcher = Arc::clone(&net_watcher);
        let sup_starting = Arc::clone(&vpn_starting);
        let supervisor_task = tokio::spawn(async move {
            // Post-bind initialization (self-heal, browser sync, autostart VPN)
            {
                let mut eng = init_guard;
                if !sup_shutdown.load(Ordering::Acquire) {
                    eng.invoke_self_heal(false).await;
                }
                if !sup_shutdown.load(Ordering::Acquire) {
                    if is_startup_approved_disabled(eng.cfg.no_os_hooks) && eng.state.autostart_vpn
                    {
                        eng.state.autostart_vpn = false;
                        eng.save_state();
                        eng.logger.log(
                            "Detected UnityMeshVPN disabled in Windows StartupApproved; set autostart_vpn=false.",
                        );
                    }
                    let _ = eng.sync_installed_browsers(false).await;
                    eng.sync_app_proxy_shield_ports().await;
                    eng.logger.log(&format!(
                        "Loaded state: autostart_vpn={}, apps={}, subs={}",
                        eng.state.autostart_vpn,
                        eng.state.apps.len(),
                        eng.subscriptions.len()
                    ));
                    let fp = get_net_fingerprint();
                    eng.last_has_net = fp.has_net;
                    eng.last_net_fingerprint = fp.fingerprint;
                }
                if !sup_shutdown.load(Ordering::Acquire) {
                    let has_sub_nodes = !eng.all_subscription_nodes().is_empty();
                    if eng.state.autostart_vpn && has_sub_nodes {
                        eng.enable_vpn().await;
                    } else {
                        eng.disable_vpn(false).await;
                        apply_all_enabled_proxy_hooks(
                            &eng.state,
                            &eng.cfg.base_dir,
                            &eng.cfg.gui_exe(),
                            eng.cfg.no_os_hooks,
                            &eng.logger,
                        );
                    }
                }
                sup_starting.store(false, Ordering::Release);
                eng.publish_status_snapshot();
            }

            run_supervisor_loop(sup_engine, sup_shutdown, sup_shut_rx, sup_watcher).await;
        });

        Ok(Self {
            bind_port: actual_port,
            engine: engine_arc,
            status_snapshot,
            pac_domains,
            auth_token,
            vpn_starting,
            shutdown_requested,
            shutdown_tx,
            net_watcher,
            server_task,
            supervisor_task,
        })
    }

    pub async fn wait_for_shutdown(&self) {
        let mut rx = self.shutdown_tx.subscribe();
        let _ = rx.wait_for(|&stopped| stopped).await;
    }

    pub fn request_shutdown(&self) {
        self.shutdown_requested.store(true, Ordering::Release);
        self.shutdown_tx.send_replace(true);
    }

    pub async fn shutdown(mut self) {
        self.request_shutdown();
        if tokio::time::timeout(Duration::from_secs(5), &mut self.supervisor_task)
            .await
            .is_err()
        {
            self.supervisor_task.abort();
            let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.supervisor_task).await;
        }
        self.server_task.abort();

        let no_os_hooks =
            match tokio::time::timeout(Duration::from_secs(4), self.engine.lock()).await {
                Ok(mut eng) => {
                    eng.logger.log("Shutting down UnityMeshVPN daemon...");
                    eng.app_shield.stop();
                    eng.http_shield.stop();
                    if let Some(h) = eng.geodata_task.take() {
                        h.abort();
                    }
                    suspend_all_proxy_hooks(
                        &eng.state,
                        &eng.cfg.base_dir,
                        &eng.cfg.gui_exe(),
                        eng.cfg.no_os_hooks,
                        &eng.logger,
                    );
                    let _ = remove_discord_nrpt(eng.cfg.no_os_hooks, Some(&eng.logger));
                    eng.stop_all_core_processes().await;
                    flush_system_dns_cache(eng.cfg.no_os_hooks);
                    // Drop Job Object explicitly last to guarantee zero surviving children
                    eng.job = None;
                    return;
                }
                Err(_) => self
                    .engine
                    .try_lock()
                    .map(|e| e.cfg.no_os_hooks)
                    .unwrap_or(true),
            };
        // Defensive fallback if an in-flight request stalled past the shutdown lock timeout.
        if !no_os_hooks {
            let _ = remove_discord_nrpt(false, None);
            flush_system_dns_cache(false);
        }
    }
}

async fn execute_health_probe_http(
    is_payload: bool,
    url: &str,
    max_wait_sec: f64,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Option<(bool, i32)> {
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{XRAY_DIAG_HTTP_PORT}")).ok()?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .timeout(Duration::from_secs_f64(max_wait_sec))
        .build()
        .ok()?;
    let sw = Instant::now();
    let probe_fut = async {
        if is_payload {
            match client.get(url).send().await {
                Ok(mut resp) => {
                    let mut total = 0usize;
                    let mut good = false;
                    while let Ok(Some(chunk)) = resp.chunk().await {
                        total += chunk.len();
                        if total >= PROBE_36K_MIN_BYTES {
                            good = true;
                            break;
                        }
                    }
                    good
                }
                Err(_) => false,
            }
        } else {
            client
                .get(url)
                .send()
                .await
                .is_ok_and(|r| (200..400).contains(&r.status().as_u16()))
        }
    };
    tokio::select! {
        _ = shutdown_rx.wait_for(|&stopped| stopped) => None,
        ok = probe_fut => Some((ok, (sw.elapsed().as_millis() as i32).max(1))),
    }
}

fn advance_wall_clock_if_no_sleep(last_wall: &mut SystemTime, last_unbiased: &mut f64) {
    let end_wall = SystemTime::now();
    let end_unb = query_unbiased_seconds();
    let elapsed_wall = end_wall
        .duration_since(*last_wall)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    if *last_unbiased < 0.0 || end_unb < 0.0 || (elapsed_wall - (end_unb - *last_unbiased)) < 6.0 {
        *last_wall = end_wall;
        *last_unbiased = end_unb;
    }
}

async fn run_supervisor_loop(
    engine: Arc<Mutex<DaemonEngine>>,
    shutdown_requested: Arc<AtomicBool>,
    mut shutdown_rx: watch::Receiver<bool>,
    watcher: Arc<NetWatcher>,
) {
    let mut last_wall = SystemTime::now();
    let mut last_unbiased = query_unbiased_seconds();
    let mut last_watchdog = Instant::now();
    let mut last_browser_sync = Instant::now();
    let mut last_status_pub = Instant::now();

    while !shutdown_requested.load(Ordering::Acquire) && !*shutdown_rx.borrow() {
        let sleep_ms = {
            if let Ok(eng) = engine.try_lock() {
                if eng.wake_recovery_pending {
                    50
                } else {
                    200
                }
            } else {
                200
            }
        };
        tokio::select! {
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(sleep_ms)) => {}
        }
        if shutdown_requested.load(Ordering::Acquire) || *shutdown_rx.borrow() {
            break;
        }

        // Acquire engine lock FIRST before consuming watcher events or advancing wall clock,
        // so wake/net/sleep events are NEVER lost when a Control API request holds the lock.
        let pending_health: Option<(bool, &'static str, f64, f64)>;
        {
            let Ok(mut eng) = engine.try_lock() else {
                continue;
            };

            let now_wall = SystemTime::now();
            let wall_jump = now_wall
                .duration_since(last_wall)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            let cur_unbiased = query_unbiased_seconds();
            let sleep_sec = if last_unbiased >= 0.0 && cur_unbiased >= 0.0 {
                wall_jump - (cur_unbiased - last_unbiased)
            } else {
                wall_jump
            };
            last_wall = now_wall;
            last_unbiased = cur_unbiased;

            let wake_evt = watcher.consume_wake();
            let net_evt = watcher.consume_net_change(500);
            let need_watchdog = last_watchdog.elapsed() >= Duration::from_secs(5);
            let need_browser_sync = last_browser_sync.elapsed() >= Duration::from_secs(1800);
            let need_status_pub = last_status_pub.elapsed() >= Duration::from_secs(1);

            eng.last_loop_wall_jump_sec = wall_jump;

            let now_mono = eng.mono_sec();
            let recent_clock_sync = (now_mono - eng.last_clock_sync_mono) < 5.0;
            if wall_jump >= 10.0 && !recent_clock_sync {
                if sleep_sec < 6.0 {
                    eng.logger.log(&format!(
                        "Detected CPU/scheduler stall ({}s, sleep={}s); keeping xray running.",
                        wall_jump as i64, sleep_sec as i64
                    ));
                    eng.health_fail_count = 0;
                    eng.last_health_probe_mono = now_mono;
                } else {
                    let reason = format!(
                        "wake from sleep (wall={}s, sleep={}s)",
                        wall_jump as i64, sleep_sec as i64
                    );
                    eng.invoke_wake_recovery(&reason, &watcher).await;
                }
            }

            if wake_evt {
                eng.invoke_wake_recovery("system PowerMode Resume event", &watcher)
                    .await;
            } else if net_evt && !eng.wake_recovery_pending {
                let fp_evt = get_net_fingerprint();
                if eng.vpn_enabled
                    && fp_evt.has_net
                    && (!eng.last_has_net || fp_evt.fingerprint != eng.last_net_fingerprint)
                {
                    eng.invoke_net_change_recovery("system NetworkChange event", &fp_evt)
                        .await;
                }
                eng.last_has_net = fp_evt.has_net;
                eng.last_net_fingerprint = fp_evt.fingerprint;
            }

            eng.step_wake_recovery(&watcher).await;

            // Prepare health probe metadata under lock; HTTP I/O executes lock-free below.
            pending_health = eng.prepare_health_probe();

            if need_browser_sync {
                last_browser_sync = Instant::now();
                eng.logger.rotate_now();
                if is_startup_approved_disabled(eng.cfg.no_os_hooks) && eng.state.autostart_vpn {
                    eng.state.autostart_vpn = false;
                    eng.save_state();
                }
                let sig_before = tun_plan_signature(&eng.get_active_tun_plan());
                if eng.sync_installed_browsers(false).await && eng.vpn_enabled {
                    let _ = eng.start_xray(true, false).await;
                    let sig_after = tun_plan_signature(&eng.get_active_tun_plan());
                    if sig_after != sig_before {
                        eng.sync_singbox_and_nrpt().await;
                    }
                }
                let _ = eng.start_geodata_update_if_due(false);
            }

            if need_watchdog {
                last_watchdog = Instant::now();
                eng.apply_pending_geodata_update(false).await;
                eng.refresh_net_cache(false);
                let xray_alive = eng.xray_proc.as_mut().is_some_and(ManagedChild::is_running);
                eng.cached_socks_ok = xray_alive && test_socks_listening().await;

                if eng.cfg.manage_shields {
                    if !eng.http_shield.is_listening() {
                        eng.logger
                            .log("Watchdog: HTTP proxy shield stopped; restarting :10813...");
                        let _ = eng
                            .http_shield
                            .start(HTTP_SHIELD_PORT, XRAY_DIAG_HTTP_PORT)
                            .await;
                    }
                    if !eng.app_shield.is_port_listening(DEFAULT_SOCKS_PORT)
                        || !eng.app_shield.is_port_listening(SINGBOX_SOCKS_PORT)
                    {
                        eng.logger.log(
                            "Watchdog: App proxy shield slot missing (:10808/:10812); syncing...",
                        );
                        eng.sync_app_proxy_shield_ports().await;
                    }
                }

                // Trim xray-access.log (>512KB) when not capturing
                let now_m = eng.mono_sec();
                if !eng.dom_capture_active && (now_m - eng.last_access_log_trim_mono) >= 60.0 {
                    eng.last_access_log_trim_mono = now_m;
                    let acc = eng.cfg.xray_access_log();
                    if fs::metadata(&acc).is_ok_and(|m| m.len() > 524_288) {
                        if let Ok(f) = fs::OpenOptions::new().write(true).open(&acc) {
                            let _ = f.set_len(0);
                        }
                        eng.dom_capture_start_offset = 0;
                    }
                }

                if eng.vpn_enabled {
                    let cur_prof = eng.get_active_profile();
                    let xray_alive_now =
                        eng.xray_proc.as_mut().is_some_and(ManagedChild::is_running);
                    if !xray_alive_now {
                        eng.logger.log("Watchdog: xray.exe stopped, restarting...");
                        eng.socks_dead_streak = 0;
                        let _ = eng.start_xray(true, true).await;
                    } else if cur_prof.as_ref().is_some_and(|p| p.network == "hy2_udp")
                        && !eng.hy2_proc.as_mut().is_some_and(ManagedChild::is_running)
                    {
                        eng.logger
                            .log("Watchdog: Hysteria2 relay stopped, restarting...");
                        if let Some(ref p) = cur_prof {
                            let _ = eng.start_hy2_relay(p, true).await;
                        }
                    } else if !eng.wake_recovery_pending
                        && test_port_listening(XRAY_DIAG_HTTP_PORT).await
                        && test_socks_listening().await
                    {
                        eng.socks_dead_streak = 0;
                        if eng.cfg.manage_shields
                            && (!eng.http_shield.is_backend_ready()
                                || !eng.app_shield.is_backend_ready())
                        {
                            eng.logger.log(
                                "Watchdog: shields stuck not-ready while xray listening; re-arming.",
                            );
                            eng.http_shield.set_vpn_active(true);
                            eng.http_shield.set_backend_ready(true);
                            eng.app_shield.set_vpn_active(true);
                            eng.app_shield.set_backend_ready(true);
                        }
                    } else if (now_m - eng.last_xray_started_mono) >= 20.0 {
                        if test_socks_listening().await {
                            eng.socks_dead_streak = 0;
                        } else {
                            eng.socks_dead_streak += 1;
                            if eng.socks_dead_streak >= 3 {
                                eng.logger.log(
                                    "Watchdog: xray.exe alive but SOCKS :20808/:20812 unresponsive 3x; restarting...",
                                );
                                eng.socks_dead_streak = 0;
                                let _ = eng.start_xray(true, true).await;
                            }
                        }
                    }
                }

                let plan = eng.get_active_tun_plan();
                if eng.vpn_enabled && plan.need_singbox && !eng.cfg.no_os_hooks {
                    let sb_alive = eng.sb_proc.as_mut().is_some_and(ManagedChild::is_running);
                    if !sb_alive {
                        if now_m >= eng.sb_next_retry_mono {
                            eng.logger
                                .log("Watchdog: sing-box.exe stopped, restarting...");
                            if eng.start_singbox(&plan).await {
                                eng.sb_fail_streak = 0;
                                eng.sb_next_retry_mono = 0.0;
                                if plan.full_vpn {
                                    eng.cached_nrpt = add_discord_nrpt(
                                        &[],
                                        true,
                                        eng.cfg.no_os_hooks,
                                        &eng.logger,
                                    );
                                } else {
                                    eng.cached_nrpt = add_discord_nrpt(
                                        &plan.domains,
                                        false,
                                        eng.cfg.no_os_hooks,
                                        &eng.logger,
                                    );
                                }
                            } else {
                                eng.sb_fail_streak += 1;
                                let backoff = (5.0 * eng.sb_fail_streak as f64).min(60.0);
                                eng.sb_next_retry_mono = now_m + backoff;
                                let _ = remove_discord_nrpt(eng.cfg.no_os_hooks, Some(&eng.logger));
                            }
                        }
                    } else if (now_m - eng.last_tun_clean_mono) >= 30.0 {
                        eng.last_tun_clean_mono = now_m;
                        let _ = enforce_discord_tun_clean(plan.full_vpn, eng.cfg.no_os_hooks);
                    }
                }

                if eng.vpn_enabled && !eng.wake_recovery_pending {
                    let fp = get_net_fingerprint();
                    if fp.has_net
                        && (!eng.last_has_net || fp.fingerprint != eng.last_net_fingerprint)
                    {
                        tokio::time::sleep(Duration::from_millis(600)).await;
                        let fp2 = get_net_fingerprint();
                        if fp2.has_net {
                            eng.invoke_net_change_recovery("watchdog network/Wi-Fi change", &fp2)
                                .await;
                        }
                        eng.last_has_net = fp2.has_net;
                        eng.last_net_fingerprint = fp2.fingerprint;
                    } else {
                        if plan.need_singbox
                            && !eng.cfg.no_os_hooks
                            && fp.has_net
                            && !fp.dns.is_empty()
                            && !eng.active_singbox_local_dns.is_empty()
                            && fp.dns != eng.active_singbox_local_dns
                        {
                            eng.logger.log(&format!(
                                "Detected Wi-Fi/Router DNS change ({} -> {}), reloading sing-box...",
                                eng.active_singbox_local_dns, fp.dns
                            ));
                            eng.refresh_net_cache(true);
                            eng.sync_singbox_and_nrpt().await;
                            flush_system_dns_cache(eng.cfg.no_os_hooks);
                        }
                        eng.last_has_net = fp.has_net;
                        eng.last_net_fingerprint = fp.fingerprint;
                    }
                }
            }

            if need_status_pub {
                last_status_pub = Instant::now();
                eng.publish_status_snapshot();
            }

            advance_wall_clock_if_no_sleep(&mut last_wall, &mut last_unbiased);
        }

        // Execute HTTP health probe WITHOUT holding the engine mutex so Control API stays responsive
        if let Some((is_payload, url, max_wait_sec, xray_gen)) = pending_health {
            if let Some((ok, probe_ms)) =
                execute_health_probe_http(is_payload, url, max_wait_sec, &mut shutdown_rx).await
            {
                if !shutdown_requested.load(Ordering::Acquire) && !*shutdown_rx.borrow() {
                    let mut eng = engine.lock().await;
                    eng.apply_health_probe_result(is_payload, max_wait_sec, xray_gen, ok, probe_ms)
                        .await;
                    eng.publish_status_snapshot();
                }
            }
            advance_wall_clock_if_no_sleep(&mut last_wall, &mut last_unbiased);
        }
    }
}
