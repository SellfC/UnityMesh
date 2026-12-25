use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use unitymesh_core::client_helpers::{
    format_daemon_error_message, AppDiagResult, GeodataUpdateResult, UiSettings,
};
use unitymesh_core::models::{AppEntry, SubscriptionView};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetLastActivePopup, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, IsIconic, KillTimer,
    LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HTCAPTION,
    IDC_ARROW, IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG, SIZE_MINIMIZED, SM_CXSCREEN,
    SM_CYSCREEN, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
    WM_ENDSESSION, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONUP,
    WM_SETICON, WM_SIZE, WM_TIMER, WM_USER, WNDCLASSW, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_POPUP,
    WS_SYSMENU,
};

use crate::daemon_client::{check_ip_and_ping, DaemonClient, DaemonClientConfig, GuiStatus};
use crate::dialogs::{
    show_add_app_dialog, show_app_diag_dialog, show_domain_rules_dialog, show_leak_check_dialog,
    show_subscriptions_dialog,
};
use crate::map::{fetch_dest_geo, fetch_origin_geo_direct, GeoLookup, MapState, MapVisualMode};
use crate::renderer::{
    D2dRenderer, HitRegion, PopoverKind, PopoverRow, PopoverState, RenderView, UiAction,
    UiAnimState,
};
use crate::theme::{
    RectF, COL_AMBER, COL_DANGER, COL_SAGE_LIGHT, COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
    WIN_HEIGHT_DIP, WIN_WIDTH_DIP,
};
use crate::tray::{
    compute_tray_presentation, show_tray_context_menu, TrayIcon, IDM_TRAY_BYPASS_RU, IDM_TRAY_EXIT,
    IDM_TRAY_FULL_VPN, IDM_TRAY_MANAGE_SUBS, IDM_TRAY_OPEN, IDM_TRAY_PROFILE_AUTO,
    IDM_TRAY_RECONNECT, IDM_TRAY_RESELECT, IDM_TRAY_SUB_BASE, IDM_TRAY_TOGGLE, IDM_TRAY_UPDATE,
};
use crate::win_helpers::{
    copy_text_to_clipboard, is_process_running_by_stem, is_registry_autostart_enabled,
    launch_app_process, launch_full_uninstall, launch_gui_updater, load_local_version,
    load_ui_settings, open_logs_folder, register_toggle_hotkey, run_updater_check_sync,
    save_ui_settings, set_registry_autostart, start_service_elevated, sync_shortcut_icons_async,
    to_wide_nul, try_configure_gecko_user_js, unregister_toggle_hotkey, SingleInstanceGuard,
};
use crate::{DEFAULT_API_BASE, DEFAULT_BASE_DIR, XRAY_METRICS_ADDR};

const WM_APP_TRAY: u32 = WM_USER + 1;
const WM_APP_BG: u32 = WM_USER + 2;
const WM_APP_SHOW: u32 = WM_USER + 3;

const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;
const TIMER_BG_UPDATE: usize = 3;
const TIMER_FLASH: usize = 4;
const TIMER_BENCH_HIDE: usize = 5;
const TIMER_BENCH_EXIT: usize = 6;
const TIMER_BENCH_ANIM: usize = 7;

const POLL_VISIBLE_MS: u32 = 3000;
const POLL_HIDDEN_MS: u32 = 20000;
const ANIM_FRAME_MS: u32 = 16;

#[derive(Debug, Clone)]
pub struct AppLaunchOptions {
    pub start_minimized: bool,
    pub base_dir: PathBuf,
    pub api_base: String,
    pub metrics_addr: String,
    pub no_single_instance: bool,
    pub disable_external_net: bool,
    pub disable_bg_update: bool,
    pub trigger_map_anim: bool,
    pub hide_to_tray_ms: Option<u32>,
    pub auto_exit_ms: Option<u32>,
    pub perf_log: Option<PathBuf>,
}

impl Default for AppLaunchOptions {
    fn default() -> Self {
        Self {
            start_minimized: false,
            base_dir: PathBuf::from(DEFAULT_BASE_DIR),
            api_base: DEFAULT_API_BASE.to_string(),
            metrics_addr: XRAY_METRICS_ADDR.to_string(),
            no_single_instance: false,
            disable_external_net: false,
            disable_bg_update: false,
            trigger_map_anim: false,
            hide_to_tray_ms: None,
            auto_exit_ms: None,
            perf_log: None,
        }
    }
}

enum BgEvent {
    PollResult {
        epoch: u64,
        status: GuiStatus,
    },
    ActionResult {
        epoch: u64,
        status: GuiStatus,
        diag_ok: Option<String>,
        diag_err: Option<String>,
    },
    SubsFetched(Option<Vec<SubscriptionView>>),
    OriginGeo(Option<GeoLookup>),
    DestGeo {
        key: String,
        geo: GeoLookup,
    },
    DiagIpDone {
        seq: u64,
        text: String,
    },
    ReportReady(String),
    GeodataDone(Option<GeodataUpdateResult>),
    AppDiagReady {
        app_id: String,
        app_name: String,
        app_exe: String,
        app_mode: String,
        res: AppDiagResult,
    },
    UpdateCheckDone {
        manual: bool,
        raw: String,
    },
    ServiceStartDone(Result<i32, String>),
    AutostartSyncDone {
        enabled: bool,
        status: GuiStatus,
    },
    ShutdownVpnDone,
}

#[derive(Debug, Clone)]
enum PopoverAction {
    SelectProfile(String, String, String),
    ReselectFast,
    OpenSubsDialog,
    CopyString(String),
}

struct AppState {
    hwnd: HWND,
    opts: AppLaunchOptions,
    client: Arc<DaemonClient>,
    renderer: D2dRenderer,
    tray: Option<TrayIcon>,
    _single_guard: Option<SingleInstanceGuard>,
    stop_flag: Arc<AtomicBool>,

    tx: mpsc::Sender<BgEvent>,
    rx: mpsc::Receiver<BgEvent>,
    status_epoch: Arc<AtomicU64>,
    diag_seq: Arc<AtomicU64>,

    dpi: f32,
    width_dip: f32,
    height_dip: f32,
    px_w: u32,
    px_h: u32,
    visible: bool,
    minimized: bool,
    allow_close: bool,
    exiting: bool,
    modal_open: bool,

    active_tab: u8,
    app_version: String,
    available_update_ver: String,
    ui_settings: UiSettings,
    autostart_checked: bool,
    hotkey_registered: bool,

    status: GuiStatus,
    consecutive_offline: u32,
    subs: Vec<SubscriptionView>,
    map: MapState,
    ui_anim: UiAnimState,
    popover: PopoverState,
    popover_actions: Vec<PopoverAction>,

    poll_in_flight: bool,
    action_in_flight: bool,
    action_title: String,
    action_sub: String,
    subs_in_flight: bool,
    origin_geo_in_flight: bool,
    dest_geo_in_flight: bool,
    update_check_in_flight: bool,

    diag_text: String,
    diag_color: u32,
    last_shown_daemon_err: String,

    has_prev_traffic: bool,
    prev_down_bytes: i64,
    prev_up_bytes: i64,
    prev_traffic_at: Instant,
    speed_down_bps: f64,
    speed_up_bps: f64,
    total_traffic_bytes: i64,

    silent_update_visible: bool,
    silent_update_text: String,

    copy_proxy_flash: bool,
    copy_report_flash: bool,
    update_uptodate_flash: bool,

    apps_scroll_y: f32,
    apps_max_scroll: f32,
    settings_scroll_y: f32,
    settings_max_scroll: f32,
    popover_max_scroll: f32,

    hits: Vec<HitRegion>,
    channel_btn_rect: RectF,
    copy_proxy_btn_rect: RectF,
    hovered: Option<UiAction>,
    pressed: Option<UiAction>,
    mouse_tracking: bool,

    anim_timer_running: bool,
    poll_interval_ms: u32,
    started_at: Instant,
    first_frame_logged: bool,
    pending_ui: Option<DeferredUi>,
}

/// Modal or re-entrant Win32 UI calls that MUST execute after releasing `RefCell<AppState>` borrow
/// so nested window messages (`WM_PAINT`, `WM_TIMER`, `WM_DESTROY`) never alias `&mut AppState`.
enum DeferredUi {
    TitleDrag,
    MinimizeWindow,
    HideWindow,
    ShowWindow {
        restore: bool,
    },
    ActivatePopup,
    MoveResize(RECT),
    TrayMenu {
        status: Box<GuiStatus>,
        subs: Vec<SubscriptionView>,
        hotkey_enabled: bool,
        action_in_flight: bool,
    },
    AddApp {
        apps: Vec<AppEntry>,
    },
    DomainRules {
        client: Arc<DaemonClient>,
        direct: Vec<String>,
        proxy: Vec<String>,
    },
    Subscriptions {
        client: Arc<DaemonClient>,
        active_profile: String,
        preferred_profile: String,
        activate_owner: bool,
    },
    LeakCheck {
        client: Arc<DaemonClient>,
    },
    AppDiag {
        client: Arc<DaemonClient>,
        app_id: String,
        app_exe: String,
        app_mode: String,
        res: Box<AppDiagResult>,
    },
    DestroySelf,
}

struct MainWndCtx {
    state: RefCell<AppState>,
    stop_flag: Arc<AtomicBool>,
}

struct ModalOpenGuard<'a>(&'a RefCell<AppState>);

impl<'a> ModalOpenGuard<'a> {
    fn try_enter(cell: &'a RefCell<AppState>) -> Option<Self> {
        if let Ok(mut st) = cell.try_borrow_mut() {
            if st.modal_open {
                return None;
            }
            st.modal_open = true;
            Some(Self(cell))
        } else {
            None
        }
    }
}

impl Drop for ModalOpenGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut st) = self.0.try_borrow_mut() {
            st.modal_open = false;
        }
    }
}

impl AppState {
    fn is_actively_shown(&self) -> bool {
        self.visible && !self.minimized
    }

    fn any_visual_anim_running(&self) -> bool {
        self.map.is_animating() || self.ui_anim.is_animating(&self.popover)
    }

    fn sync_anim_timer(&mut self) {
        let want = self.is_actively_shown() && self.any_visual_anim_running() && !self.allow_close;
        if want && !self.anim_timer_running {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, ANIM_FRAME_MS, None);
            }
            self.anim_timer_running = true;
        } else if !want && self.anim_timer_running {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.anim_timer_running = false;
        }
    }

    fn update_poll_cadence(&mut self, trigger_immediate: bool) {
        let target = if self.is_actively_shown() {
            POLL_VISIBLE_MS
        } else {
            POLL_HIDDEN_MS
        };
        if self.poll_interval_ms != target {
            self.poll_interval_ms = target;
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_POLL, target, None);
            }
        }
        if trigger_immediate && self.is_actively_shown() {
            self.trigger_poll();
        }
    }

    fn invalidate(&self) {
        if self.visible && !self.minimized {
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn post_bg_wakeup(hwnd_raw: usize) {
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut core::ffi::c_void),
                WM_APP_BG,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn trigger_poll(&mut self) {
        if self.poll_in_flight || self.action_in_flight || self.allow_close || self.exiting {
            return;
        }
        self.poll_in_flight = true;
        let epoch = self.status_epoch.load(Ordering::Acquire);
        let poll_traffic = self.is_actively_shown();
        let client = self.client.clone();
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let st = client.fetch_status(poll_traffic);
            let _ = tx.send(BgEvent::PollResult { epoch, status: st });
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn trigger_subs_refresh(&mut self) {
        if self.subs_in_flight || self.allow_close {
            return;
        }
        self.subs_in_flight = true;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let subs = client.fetch_subscriptions();
            let _ = tx.send(BgEvent::SubsFetched(subs));
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn trigger_origin_geo(&mut self, force: bool) {
        if self.opts.disable_external_net || self.origin_geo_in_flight || self.allow_close {
            return;
        }
        if self.status.online && self.status.status.vpn_enabled && self.status.status.full_vpn {
            if !self.map.has_origin_geo {
                self.map.origin_city = "Москва".to_string();
                self.map.origin_lat = 55.7558;
                self.map.origin_lon = 37.6173;
                self.map.ensure_camera(self.width_dip as f64, 170.0);
                self.invalidate();
            }
            return;
        }
        if !force && self.map.has_origin_geo {
            if let Some(ts) = self.map.last_origin_ok {
                if ts.elapsed() < Duration::from_secs(120) {
                    return;
                }
            }
        }
        self.origin_geo_in_flight = true;
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let geo = fetch_origin_geo_direct();
            let _ = tx.send(BgEvent::OriginGeo(geo));
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn trigger_dest_geo(&mut self, force: bool) {
        if self.allow_close {
            return;
        }
        let st = &self.status.status;
        let key = format!(
            "{}|{}|{}",
            if st.vpn_enabled { "on" } else { "off" },
            st.active_profile,
            st.server_host
        );
        if !force && key == self.map.resolved_dest_key {
            return;
        }
        if !force {
            if let Some(cached) = self.map.cached_dest_entry(&key).cloned() {
                let geo = GeoLookup {
                    ip: String::new(),
                    city: cached.city,
                    lat: cached.lat,
                    lon: cached.lon,
                    is_fallback: cached.is_fallback,
                };
                self.map.apply_dest_geo(
                    geo,
                    key,
                    self.is_actively_shown(),
                    self.width_dip as f64,
                    170.0,
                );
                self.sync_anim_timer();
                self.invalidate();
                return;
            }
        }
        if self.opts.disable_external_net {
            if let Some((c, lat, lon)) =
                crate::map::try_guess_city_from_label(&st.active_profile_label)
            {
                let geo = GeoLookup {
                    ip: String::new(),
                    city: c.to_string(),
                    lat,
                    lon,
                    is_fallback: true,
                };
                self.map.apply_dest_geo(
                    geo,
                    key,
                    self.is_actively_shown(),
                    self.width_dip as f64,
                    170.0,
                );
                self.sync_anim_timer();
                self.invalidate();
            }
            return;
        }
        if self.dest_geo_in_flight {
            return;
        }
        self.dest_geo_in_flight = true;
        let label = st.active_profile_label.clone();
        let host = st.server_host.clone();
        let vpn_on = st.vpn_enabled;
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let geo = fetch_dest_geo(&label, &host, vpn_on);
            let _ = tx.send(BgEvent::DestGeo { key, geo });
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn run_action_post(
        &mut self,
        path: &'static str,
        body: Option<String>,
        title: &str,
        sub: &str,
        diag_ok: Option<String>,
        diag_err: Option<String>,
    ) {
        if self.action_in_flight || self.allow_close || self.exiting {
            return;
        }
        let epoch = self.status_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let show_route = match path {
            "/vpn/on" | "/vpn/reconnect" => true,
            "/vpn/off" => false,
            _ => self.status.status.vpn_enabled,
        };
        let is_switch = matches!(
            path,
            "/config/profile" | "/config/reselect" | "/vpn/reconnect"
        ) && self.status.status.vpn_enabled
            && self.is_actively_shown();
        if is_switch {
            self.map
                .start_retract_to_origin_for_switch(self.width_dip as f64, 170.0, true);
        }

        self.action_in_flight = true;
        self.action_title = title.to_string();
        self.action_sub = sub.to_string();
        self.map.set_visual_mode(
            if show_route {
                MapVisualMode::TransitionOn
            } else {
                MapVisualMode::TransitionOff
            },
            self.is_actively_shown(),
            self.width_dip as f64,
            170.0,
        );
        self.update_tray();
        self.sync_anim_timer();
        self.invalidate();

        let client = self.client.clone();
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let st = client.post_status_action(path, body.as_deref(), 55000);
            let _ = tx.send(BgEvent::ActionResult {
                epoch,
                status: st,
                diag_ok,
                diag_err,
            });
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn apply_status(&mut self, gs: GuiStatus) {
        if !gs.online {
            self.consecutive_offline += 1;
            let limit = if self.client.is_api_port_open(120) {
                8
            } else {
                3
            };
            if self.status.online && self.consecutive_offline < limit {
                return;
            }
            self.status = gs;
            self.reset_traffic();
            self.map.set_visual_mode(
                MapVisualMode::Offline,
                self.is_actively_shown(),
                self.width_dip as f64,
                170.0,
            );
            self.update_tray();
            self.sync_anim_timer();
            self.invalidate();
            return;
        }

        let was_offline = !self.status.online;
        self.consecutive_offline = 0;

        if self.is_actively_shown()
            && gs.status.vpn_enabled
            && gs.traffic_down_bytes >= 0
            && gs.traffic_up_bytes >= 0
        {
            self.update_traffic(gs.traffic_down_bytes, gs.traffic_up_bytes);
        } else if !gs.status.vpn_enabled {
            self.reset_traffic();
        }

        self.status = gs;
        let st = &self.status.status;

        if !st.starting && !st.vpn_enabled && !st.last_error_code.is_empty() {
            let sig = format!("{}|{}", st.last_error_code, st.last_error_detail);
            if sig != self.last_shown_daemon_err {
                self.last_shown_daemon_err = sig;
                self.diag_text =
                    format_daemon_error_message(&st.last_error_code, &st.last_error_detail);
                self.diag_color = COL_DANGER;
            }
        } else if st.vpn_enabled || st.last_error_code.is_empty() {
            self.last_shown_daemon_err.clear();
        }

        let reg_auto = is_registry_autostart_enabled();
        self.autostart_checked = st.autostart_vpn && reg_auto;

        let mode = if st.vpn_enabled {
            MapVisualMode::On
        } else if st.starting {
            MapVisualMode::Starting
        } else {
            MapVisualMode::Off
        };
        self.map
            .set_visual_mode(mode, self.is_actively_shown(), self.width_dip as f64, 170.0);

        if was_offline {
            self.trigger_origin_geo(false);
        }
        self.trigger_dest_geo(false);

        // If a reconnect/reselect/profile action finished on the same server (so dest key did not
        // change and no new geo lookup was spawned), resume the arc launch out of retract-hold so
        // the map never stays retracted or spins TIMER_ANIM indefinitely.
        if !self.action_in_flight
            && self.status.status.vpn_enabled
            && self.map.retract_hold_at_origin
            && !self.dest_geo_in_flight
        {
            self.map.resume_launch_to_current_dest(
                self.width_dip as f64,
                170.0,
                self.is_actively_shown(),
            );
        }

        if self.status.status.subscriptions_count > 0
            && self.subs.len() != self.status.status.subscriptions_count
        {
            self.trigger_subs_refresh();
        } else if self.status.status.subscriptions_count == 0 && !self.subs.is_empty() {
            self.subs.clear();
        }

        self.update_tray();
        self.sync_anim_timer();
        self.invalidate();
    }

    fn reset_traffic(&mut self) {
        self.has_prev_traffic = false;
        self.prev_down_bytes = 0;
        self.prev_up_bytes = 0;
        self.speed_down_bps = 0.0;
        self.speed_up_bps = 0.0;
        self.total_traffic_bytes = 0;
    }

    fn update_traffic(&mut self, dn: i64, up: i64) {
        let now = Instant::now();
        if self.has_prev_traffic && dn >= self.prev_down_bytes && up >= self.prev_up_bytes {
            let dt = now
                .saturating_duration_since(self.prev_traffic_at)
                .as_secs_f64();
            if dt >= 0.25 {
                self.speed_down_bps = (dn - self.prev_down_bytes) as f64 / dt;
                self.speed_up_bps = (up - self.prev_up_bytes) as f64 / dt;
            }
        }
        self.has_prev_traffic = true;
        self.prev_down_bytes = dn;
        self.prev_up_bytes = up;
        self.prev_traffic_at = now;
        self.total_traffic_bytes = dn.saturating_add(up);
    }

    fn update_tray(&mut self) {
        if let Some(tray) = &mut self.tray {
            let (st, tip) = compute_tray_presentation(&self.status, self.action_in_flight);
            tray.update(st, &tip);
        }
    }

    fn select_tab(&mut self, idx: u8) {
        let idx = idx.min(2);
        let col_w = ((self.width_dip - 24.0) / 3.0) as f64;
        let animate = self.active_tab != idx && self.is_actively_shown();
        self.active_tab = idx;
        self.ui_anim.set_tab_target(idx as f64 * col_w, animate);
        self.sync_anim_timer();
        self.invalidate();
    }

    fn open_channel_popover(&mut self) {
        let mut rows = Vec::new();
        let mut actions = Vec::new();
        let cur_pref = if self.status.status.preferred_profile.is_empty() {
            "auto"
        } else {
            self.status.status.preferred_profile.as_str()
        };

        if !self.subs.is_empty() {
            let is_auto = cur_pref == "auto";
            rows.push(PopoverRow {
                mark: if is_auto { "\u{2713}" } else { "\u{2605}" }.to_string(),
                label: "Авто (все подписки)".to_string(),
                right_tag: "Лучший".to_string(),
                accent_hex: if is_auto {
                    COL_SAGE_LIGHT
                } else {
                    COL_TEXT_PRIMARY
                },
                selected: is_auto,
                separator_before: false,
            });
            actions.push(PopoverAction::SelectProfile(
                "auto".to_string(),
                "Автоподбор...".to_string(),
                "Подбираем самый быстрый сервер из подписок...".to_string(),
            ));

            if self.status.status.vpn_enabled && self.status.status.total_nodes > 1 {
                rows.push(PopoverRow {
                    mark: "\u{21BB}".to_string(),
                    label: "Подобрать другой быстрый".to_string(),
                    right_tag: "Авто".to_string(),
                    accent_hex: COL_TEXT_PRIMARY,
                    selected: false,
                    separator_before: false,
                });
                actions.push(PopoverAction::ReselectFast);
            }

            let mut first_sub = true;
            for s in &self.subs {
                if s.nodes.is_empty() {
                    continue;
                }
                let auto_id = format!("sub_auto_{}", s.id);
                let is_sel = cur_pref == auto_id;
                let short_name = crate::renderer::truncate_chars(&s.name, 16);
                rows.push(PopoverRow {
                    mark: if is_sel { "\u{2713}" } else { "\u{2605}" }.to_string(),
                    label: format!("Подписка: {short_name}"),
                    right_tag: format!("Авто \u{2022} {}", s.nodes.len()),
                    accent_hex: if is_sel {
                        COL_SAGE_LIGHT
                    } else {
                        COL_TEXT_PRIMARY
                    },
                    selected: is_sel,
                    separator_before: first_sub,
                });
                first_sub = false;
                actions.push(PopoverAction::SelectProfile(
                    auto_id,
                    "Подписка...".to_string(),
                    format!("Автоподбор лучшего сервера из «{}»...", s.name),
                ));

                if cur_pref.starts_with(&format!("sub_{}_", s.id)) {
                    let manual_raw = if self.status.status.active_profile_label.trim().is_empty() {
                        "Выбранный сервер"
                    } else {
                        self.status.status.active_profile_label.trim()
                    };
                    let manual_short = crate::renderer::truncate_chars(manual_raw, 21);
                    rows.push(PopoverRow {
                        mark: "\u{2713}".to_string(),
                        label: format!("  {manual_short}"),
                        right_tag: "Вручную".to_string(),
                        accent_hex: COL_SAGE_LIGHT,
                        selected: true,
                        separator_before: false,
                    });
                    actions.push(PopoverAction::OpenSubsDialog);
                }
            }
        } else {
            rows.push(PopoverRow {
                mark: "+".to_string(),
                label: "Нет серверов — добавьте подписку".to_string(),
                right_tag: "Настроить".to_string(),
                accent_hex: COL_AMBER,
                selected: false,
                separator_before: false,
            });
            actions.push(PopoverAction::OpenSubsDialog);
        }

        rows.push(PopoverRow {
            mark: "\u{2699}".to_string(),
            label: "Подписки и серверы...".to_string(),
            right_tag: if self.status.status.subscriptions_count > 0 {
                format!("{} подп.", self.status.status.subscriptions_count)
            } else {
                "+".to_string()
            },
            accent_hex: COL_TEXT_PRIMARY,
            selected: false,
            separator_before: true,
        });
        actions.push(PopoverAction::OpenSubsDialog);

        self.popover = PopoverState {
            visible: true,
            kind: PopoverKind::Channel,
            opens_upward: false,
            anchor_rect: self.channel_btn_rect,
            rows,
            scroll_y: 0.0,
            anim_active: true,
            anim_opening: true,
            anim_start: Instant::now(),
            opacity: 0.0,
            offset_y: -10.0,
        };
        self.popover_actions = actions;
        self.sync_anim_timer();
        self.invalidate();
    }

    fn open_copy_proxy_popover(&mut self) {
        let opts = [
            ("http://127.0.0.1:10813", "HTTP (локальный порт)", ":10813"),
            ("socks5://127.0.0.1:10808", "SOCKS5 + UDP", ":10808"),
            ("127.0.0.1:10813", "Адрес HTTP", "IP:порт"),
            ("127.0.0.1:10808", "Адрес SOCKS5", "IP:порт"),
        ];
        let mut rows = Vec::new();
        let mut actions = Vec::new();
        for (val, title, tag) in opts {
            rows.push(PopoverRow {
                mark: "\u{2398}".to_string(),
                label: title.to_string(),
                right_tag: tag.to_string(),
                accent_hex: COL_TEXT_PRIMARY,
                selected: false,
                separator_before: false,
            });
            actions.push(PopoverAction::CopyString(val.to_string()));
        }
        self.popover = PopoverState {
            visible: true,
            kind: PopoverKind::CopyProxy,
            opens_upward: true,
            anchor_rect: self.copy_proxy_btn_rect,
            rows,
            scroll_y: 0.0,
            anim_active: true,
            anim_opening: true,
            anim_start: Instant::now(),
            opacity: 0.0,
            offset_y: 10.0,
        };
        self.popover_actions = actions;
        self.sync_anim_timer();
        self.invalidate();
    }

    fn close_popover(&mut self, animate: bool) {
        if !self.popover.visible {
            return;
        }
        if !animate || !self.is_actively_shown() {
            self.popover.visible = false;
            self.popover.anim_active = false;
            self.popover.opacity = 0.0;
            self.popover.rows.clear();
            self.popover_actions.clear();
            self.sync_anim_timer();
            self.invalidate();
            return;
        }
        if self.popover.anim_active && !self.popover.anim_opening {
            return;
        }
        self.popover.anim_opening = false;
        self.popover.anim_active = true;
        self.popover.anim_start = Instant::now();
        self.sync_anim_timer();
        self.invalidate();
    }

    fn show_and_activate(&mut self) {
        if self.exiting || self.allow_close {
            return;
        }
        if self.modal_open {
            if self.pending_ui.is_none() {
                self.pending_ui = Some(DeferredUi::ActivatePopup);
            }
            return;
        }
        let restore = unsafe { IsIconic(self.hwnd).as_bool() };
        self.visible = true;
        self.minimized = false;
        self.update_poll_cadence(true);
        self.sync_anim_timer();
        self.invalidate();
        if self.pending_ui.is_none() {
            self.pending_ui = Some(DeferredUi::ShowWindow { restore });
        }
    }

    fn hide_to_tray(&mut self) {
        self.visible = false;
        self.close_popover(false);
        self.map.stop_animations(true, self.width_dip as f64, 170.0);
        self.sync_anim_timer();
        // Release D2D/D3D11 backbuffers while hidden in tray (lazily recreated on next paint).
        self.renderer.discard_device_resources();
        self.update_poll_cadence(false);
        self.pending_ui = Some(DeferredUi::HideWindow);
    }

    fn toggle_vpn(&mut self, from_tray_or_hotkey: bool) {
        if self.exiting || self.allow_close || self.action_in_flight || !self.status.online {
            return;
        }
        if from_tray_or_hotkey && !self.is_actively_shown() {
            if let Some(tray) = &self.tray {
                let tip = if self.status.status.vpn_enabled {
                    "Выключаем UnityMesh VPN..."
                } else {
                    "Подключаем UnityMesh VPN..."
                };
                tray.show_balloon("UnityMesh VPN", tip);
            }
        }
        if self.status.status.vpn_enabled {
            self.run_action_post(
                "/vpn/off",
                None,
                "Отключение...",
                "Останавливаем Xray, Sing-Box, NRPT и прокси-политики",
                None,
                None,
            );
        } else if self.status.status.subscriptions_count == 0 && self.status.status.total_nodes == 0
        {
            self.diag_text = "Сначала добавьте подписку VPN".to_string();
            self.diag_color = COL_AMBER;
            self.visible = true;
            self.minimized = false;
            self.update_poll_cadence(false);
            self.open_subscriptions_modal(true);
        } else {
            self.run_action_post(
                "/vpn/on",
                None,
                "Подключение...",
                "Подбираем рабочий сервер из подписки...",
                None,
                None,
            );
        }
    }

    fn open_subscriptions_modal(&mut self, activate_owner: bool) {
        if self.modal_open {
            self.pending_ui = Some(DeferredUi::ActivatePopup);
            return;
        }
        if self.action_in_flight || !self.status.online {
            return;
        }
        self.pending_ui = Some(DeferredUi::Subscriptions {
            client: self.client.clone(),
            active_profile: self.status.status.active_profile.clone(),
            preferred_profile: self.status.status.preferred_profile.clone(),
            activate_owner,
        });
    }

    fn start_update_check(&mut self, manual: bool) {
        if self.update_check_in_flight || self.allow_close {
            return;
        }
        if manual && !self.available_update_ver.is_empty() {
            self.launch_native_updater(true);
            return;
        }
        self.update_check_in_flight = true;
        if manual {
            self.diag_text = format!("Проверяем обновления (текущая v{})...", self.app_version);
            self.diag_color = COL_AMBER;
            self.invalidate();
        }
        let base_dir = self.opts.base_dir.clone();
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let raw = run_updater_check_sync(&base_dir);
            let _ = tx.send(BgEvent::UpdateCheckDone { manual, raw });
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn launch_native_updater(&mut self, force: bool) {
        if self.allow_close {
            return;
        }
        match launch_gui_updater(&self.opts.base_dir, force) {
            Ok(()) => {
                self.diag_text = if self.available_update_ver.is_empty() {
                    "Открыто окно обновления UnityMesh VPN...".to_string()
                } else {
                    format!(
                        "Открыто окно обновления до v{}...",
                        self.available_update_ver
                    )
                };
                self.diag_color = COL_SAGE_LIGHT;
            }
            Err(e) => {
                self.diag_text = e;
                self.diag_color = COL_DANGER;
            }
        }
        self.invalidate();
    }

    fn shutdown_with_vpn_off(&mut self) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        self.allow_close = true;
        self.stop_flag.store(true, Ordering::Release);
        if self.hotkey_registered {
            unregister_toggle_hotkey(self.hwnd);
            self.hotkey_registered = false;
        }
        if !self.status.online || !self.status.status.vpn_enabled {
            self.cleanup_and_quit();
            return;
        }
        self.action_in_flight = true;
        self.action_title = "Отключение...".to_string();
        self.action_sub = "Выключаем VPN перед выходом".to_string();
        self.update_tray();
        self.invalidate();

        let client = self.client.clone();
        let tx = self.tx.clone();
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let _ = client.post_status_action("/vpn/off", None, 20000);
            let _ = tx.send(BgEvent::ShutdownVpnDone);
            Self::post_bg_wakeup(hw_raw);
        });
    }

    fn cleanup_and_quit(&mut self) {
        self.allow_close = true;
        self.stop_flag.store(true, Ordering::Release);
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_POLL);
            let _ = KillTimer(self.hwnd, TIMER_ANIM);
            let _ = KillTimer(self.hwnd, TIMER_BG_UPDATE);
            let _ = KillTimer(self.hwnd, TIMER_FLASH);
        }
        if self.hotkey_registered {
            unregister_toggle_hotkey(self.hwnd);
            self.hotkey_registered = false;
        }
        if let Some(tray) = &mut self.tray {
            tray.remove();
        }
        if let Some(sg) = &self._single_guard {
            sg.signal_stop();
        }
        self.pending_ui = Some(DeferredUi::DestroySelf);
    }

    fn handle_action(&mut self, action: UiAction) {
        match action {
            UiAction::TitleDrag => {}
            UiAction::WinMinimize => {
                self.minimized = true;
                self.close_popover(false);
                self.map.stop_animations(true, self.width_dip as f64, 170.0);
                self.sync_anim_timer();
                self.update_poll_cadence(false);
                self.pending_ui = Some(DeferredUi::MinimizeWindow);
            }
            UiAction::WinClose => {
                if self.ui_settings.minimize_to_tray {
                    self.hide_to_tray();
                } else {
                    self.shutdown_with_vpn_off();
                }
            }
            UiAction::VersionBadge => {
                if !self.available_update_ver.is_empty() {
                    self.launch_native_updater(true);
                }
            }
            UiAction::StartServiceUac => {
                self.diag_text = "Запускаем службу (подтвердите UAC)...".to_string();
                self.diag_color = COL_AMBER;
                self.invalidate();
                let base = self.opts.base_dir.clone();
                let tx = self.tx.clone();
                let hw_raw = self.hwnd.0 as usize;
                let _ = thread::spawn(move || {
                    let res = start_service_elevated(&base);
                    let _ = tx.send(BgEvent::ServiceStartDone(res));
                    Self::post_bg_wakeup(hw_raw);
                });
            }
            UiAction::MapRefreshGeo => {
                self.trigger_origin_geo(true);
                self.trigger_dest_geo(true);
            }
            UiAction::PowerToggle => self.toggle_vpn(false),
            UiAction::ChannelPopoverBtn => {
                if self.popover.visible {
                    self.close_popover(true);
                } else {
                    self.open_channel_popover();
                }
            }
            UiAction::ToggleFullVpn => {
                let next = !self.status.status.full_vpn;
                self.run_action_post(
                    if next {
                        "/config/full_vpn/on"
                    } else {
                        "/config/full_vpn/off"
                    },
                    None,
                    if next {
                        "Полный VPN..."
                    } else {
                        "Сплит-режим..."
                    },
                    "Перестраиваем маршруты TUN и Xray...",
                    Some(if next {
                        "Полный VPN включён: все программы и игры идут через туннель".to_string()
                    } else {
                        "Сплит-режим возвращён: игры напрямую, браузеры через VPN".to_string()
                    }),
                    Some("Не удалось переключить Полный VPN".to_string()),
                );
            }
            UiAction::ToggleBypassRu => {
                let next = !self.status.status.bypass_ru;
                self.run_action_post(
                    if next {
                        "/config/bypass_ru/on"
                    } else {
                        "/config/bypass_ru/off"
                    },
                    None,
                    if next {
                        "Обход РФ..."
                    } else {
                        "Все сайты через VPN..."
                    },
                    "Перестраиваем правила Xray...",
                    Some(if next {
                        "Сайты РФ теперь идут напрямую (без VPN)".to_string()
                    } else {
                        "Все сайты в браузерах идут через VPN".to_string()
                    }),
                    Some("Не удалось применить настройку обхода РФ".to_string()),
                );
            }
            UiAction::DiagIp => {
                let seq = self.diag_seq.fetch_add(1, Ordering::AcqRel) + 1;
                self.diag_text = "Измеряем прямой IP, VPN IP и пинг...".to_string();
                self.diag_color = COL_AMBER;
                self.invalidate();
                let host = self.status.status.server_host.clone();
                let port = if self.status.status.active_port > 0 {
                    self.status.status.active_port
                } else {
                    443
                };
                let vpn_on = self.status.online && self.status.status.vpn_enabled;
                let full_vpn = vpn_on && self.status.status.full_vpn;
                let tx = self.tx.clone();
                let hw_raw = self.hwnd.0 as usize;
                let _ = thread::spawn(move || {
                    let text = check_ip_and_ping(&host, port, vpn_on, full_vpn);
                    let _ = tx.send(BgEvent::DiagIpDone { seq, text });
                    Self::post_bg_wakeup(hw_raw);
                });
            }
            UiAction::Reconnect => {
                self.run_action_post(
                    "/vpn/reconnect",
                    None,
                    "Переключение канала...",
                    "Ищем лучший рабочий канал...",
                    None,
                    None,
                );
            }
            UiAction::AppsRescan => {
                self.run_action_post(
                    "/browsers/rescan",
                    None,
                    "Поиск программ...",
                    "Обновляем список браузеров и приложений...",
                    Some("Список программ и браузеров обновлён по установленным на ПК".to_string()),
                    Some("Не удалось обновить список программ".to_string()),
                );
            }
            UiAction::AppsAdd => {
                if !self.modal_open {
                    self.pending_ui = Some(DeferredUi::AddApp {
                        apps: self.status.status.apps.clone(),
                    });
                }
            }
            UiAction::AppLaunch(idx) => {
                if let Some(app) = self.status.status.apps.get(idx).cloned() {
                    let already = is_process_running_by_stem(&app.exe);
                    match launch_app_process(&app.exe, &app.mode, app.port, app.http_port) {
                        Ok(()) => {
                            if (app.mode == "chromium" || app.mode == "chromium_lnk") && already {
                                self.diag_text = format!(
                                    "Совет: закройте все окна {} и нажмите ▶ снова, чтобы прокси применился",
                                    app.name
                                );
                                self.diag_color = COL_AMBER;
                            } else {
                                self.diag_text =
                                    format!("Запущено через VPN: {} (:{} )", app.name, app.port);
                                self.diag_color = COL_SAGE_LIGHT;
                            }
                        }
                        Err(e) => {
                            self.diag_text = e;
                            self.diag_color = COL_DANGER;
                        }
                    }
                    self.invalidate();
                }
            }
            UiAction::AppDiag(idx) => {
                if let Some(app) = self.status.status.apps.get(idx).cloned() {
                    self.diag_text = format!("Проверяем соединения {}...", app.name);
                    self.diag_color = COL_AMBER;
                    self.invalidate();
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    let hw_raw = self.hwnd.0 as usize;
                    let _ = thread::spawn(move || {
                        let res = client.diagnose_app(&app.id);
                        let _ = tx.send(BgEvent::AppDiagReady {
                            app_id: app.id,
                            app_name: app.name,
                            app_exe: app.exe,
                            app_mode: app.mode,
                            res,
                        });
                        Self::post_bg_wakeup(hw_raw);
                    });
                }
            }
            UiAction::AppToggle(idx) => {
                if let Some(app) = self.status.status.apps.get(idx).cloned() {
                    let next = !app.enabled;
                    let body = serde_json::json!({ "id": app.id, "enabled": next }).to_string();
                    self.run_action_post(
                        "/apps/toggle",
                        Some(body),
                        &format!(
                            "{} {}...",
                            if next {
                                "Включение"
                            } else {
                                "Отключение"
                            },
                            app.name
                        ),
                        "Обновляем маршруты и политики...",
                        Some(format!(
                            "{}: {}",
                            app.name,
                            if next {
                                "трафик через VPN"
                            } else {
                                "переведён напрямую"
                            }
                        )),
                        Some(format!("Не удалось переключить {}", app.name)),
                    );
                }
            }
            UiAction::AppRemove(idx) => {
                if let Some(app) = self.status.status.apps.get(idx).cloned() {
                    if app.builtin {
                        return;
                    }
                    if app.mode == "gecko" {
                        try_configure_gecko_user_js(&app.exe, app.port, false);
                    }
                    let body = serde_json::json!({ "id": app.id }).to_string();
                    self.run_action_post(
                        "/apps/remove",
                        Some(body),
                        &format!("Удаляем {}...", app.name),
                        "Откатываем политики и прокси...",
                        Some(format!("{} удалён из списка VPN", app.name)),
                        Some(format!("Не удалось удалить {}", app.name)),
                    );
                }
            }
            UiAction::SettingsDomains => {
                if !self.modal_open {
                    self.pending_ui = Some(DeferredUi::DomainRules {
                        client: self.client.clone(),
                        direct: self.status.status.custom_direct_domains.clone(),
                        proxy: self.status.status.custom_proxy_domains.clone(),
                    });
                }
            }
            UiAction::SettingsSubs => self.open_subscriptions_modal(false),
            UiAction::ToggleAutostart => {
                let next = !self.autostart_checked;
                self.autostart_checked = next;
                let exe = self.opts.base_dir.join("UnityMeshVPN.exe");
                set_registry_autostart(&exe, next);
                self.status_epoch.fetch_add(1, Ordering::AcqRel);
                let api_path = if next {
                    "/config/autostart_vpn/on"
                } else {
                    "/config/autostart_vpn/off"
                };
                let client = self.client.clone();
                let tx = self.tx.clone();
                let hw_raw = self.hwnd.0 as usize;
                let _ = thread::spawn(move || {
                    let st = client.post_status_action(api_path, None, 15000);
                    let _ = tx.send(BgEvent::AutostartSyncDone {
                        enabled: next,
                        status: st,
                    });
                    Self::post_bg_wakeup(hw_raw);
                });
                self.invalidate();
            }
            UiAction::ToggleMinToTray => {
                self.ui_settings.minimize_to_tray = !self.ui_settings.minimize_to_tray;
                save_ui_settings(&self.opts.base_dir, &self.ui_settings);
                self.invalidate();
            }
            UiAction::ToggleHotkey => {
                self.ui_settings.hotkey_enabled = !self.ui_settings.hotkey_enabled;
                save_ui_settings(&self.opts.base_dir, &self.ui_settings);
                if self.hotkey_registered {
                    unregister_toggle_hotkey(self.hwnd);
                    self.hotkey_registered = false;
                }
                if self.ui_settings.hotkey_enabled {
                    self.hotkey_registered = register_toggle_hotkey(self.hwnd);
                    if self.hotkey_registered {
                        self.diag_text = "Горячая клавиша Ctrl+Alt+V включена".to_string();
                        self.diag_color = COL_SAGE_LIGHT;
                    } else {
                        self.diag_text = "Ctrl+Alt+V занято другой программой".to_string();
                        self.diag_color = COL_AMBER;
                    }
                } else {
                    self.diag_text = "Горячая клавиша Ctrl+Alt+V отключена".to_string();
                    self.diag_color = COL_TEXT_SECONDARY;
                }
                self.invalidate();
            }
            UiAction::ToolLeakCheck => {
                if !self.modal_open {
                    self.pending_ui = Some(DeferredUi::LeakCheck {
                        client: self.client.clone(),
                    });
                }
            }
            UiAction::ToolGeodata => {
                self.diag_text = "Загружаем свежие базы РФ (geosite / geoip)...".to_string();
                self.diag_color = COL_AMBER;
                self.invalidate();
                let client = self.client.clone();
                let tx = self.tx.clone();
                let hw_raw = self.hwnd.0 as usize;
                let _ = thread::spawn(move || {
                    let res = client.trigger_geodata_update();
                    let _ = tx.send(BgEvent::GeodataDone(res));
                    Self::post_bg_wakeup(hw_raw);
                });
            }
            UiAction::ToolCopyProxy => {
                if self.popover.visible {
                    self.close_popover(true);
                } else {
                    self.open_copy_proxy_popover();
                }
            }
            UiAction::ToolCopyReport => {
                self.diag_text = "Собираем диагностический отчёт...".to_string();
                self.diag_color = COL_AMBER;
                self.invalidate();
                let client = self.client.clone();
                let snap = self.status.clone();
                let ver = self.app_version.clone();
                let tx = self.tx.clone();
                let hw_raw = self.hwnd.0 as usize;
                let _ = thread::spawn(move || {
                    let rep = client.build_diagnostic_report(&snap, &ver);
                    let _ = tx.send(BgEvent::ReportReady(rep));
                    Self::post_bg_wakeup(hw_raw);
                });
            }
            UiAction::ToolOpenLogs => open_logs_folder(&self.opts.base_dir),
            UiAction::ToolUpdate => self.start_update_check(true),
            UiAction::ToolRepairService => {
                self.run_action_post(
                    "/service/repair",
                    None,
                    "Восстановление...",
                    "Сбрасываем NRPT/DNS, политики и перезапускаем службу",
                    Some("Служба и сетевые политики восстановлены".to_string()),
                    Some("Не удалось восстановить службу".to_string()),
                );
            }
            UiAction::ToolUninstall => {
                match launch_full_uninstall(&self.opts.base_dir) {
                    Ok(()) => {
                        self.diag_text = "Открыто окно удаления UnityMesh VPN...".to_string();
                        self.diag_color = COL_AMBER;
                    }
                    Err(e) => {
                        self.diag_text = e;
                        self.diag_color = COL_DANGER;
                    }
                }
                self.invalidate();
            }
            UiAction::SelectTab(t) => self.select_tab(t),
            UiAction::PopoverBackdrop => self.close_popover(true),
            UiAction::PopoverItem(idx) => {
                let act = self.popover_actions.get(idx).cloned();
                self.close_popover(true);
                if let Some(pa) = act {
                    match pa {
                        PopoverAction::SelectProfile(prof, title, sub) => {
                            let body = serde_json::json!({ "profile": prof }).to_string();
                            self.run_action_post(
                                "/config/profile",
                                Some(body),
                                &title,
                                &sub,
                                None,
                                None,
                            );
                        }
                        PopoverAction::ReselectFast => {
                            self.run_action_post(
                                "/config/reselect",
                                Some(r#"{"exclude_current":true}"#.to_string()),
                                "Переподбор...",
                                "Ищем другой быстрый и стабильный сервер...",
                                None,
                                None,
                            );
                        }
                        PopoverAction::OpenSubsDialog => self.open_subscriptions_modal(false),
                        PopoverAction::CopyString(val) => {
                            match copy_text_to_clipboard(&val) {
                                Ok(()) => {
                                    self.copy_proxy_flash = true;
                                    self.diag_text = format!("Скопировано: {val}");
                                    self.diag_color = COL_SAGE_LIGHT;
                                    unsafe {
                                        let _ = SetTimer(self.hwnd, TIMER_FLASH, 1800, None);
                                    }
                                }
                                Err(e) => {
                                    self.diag_text = e;
                                    self.diag_color = COL_DANGER;
                                }
                            }
                            self.invalidate();
                        }
                    }
                }
            }
        }
    }

    fn process_bg_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                BgEvent::PollResult { epoch, status } => {
                    self.poll_in_flight = false;
                    if !self.action_in_flight && epoch == self.status_epoch.load(Ordering::Acquire)
                    {
                        self.apply_status(status);
                    }
                }
                BgEvent::ActionResult {
                    epoch,
                    status,
                    diag_ok,
                    diag_err,
                } => {
                    self.action_in_flight = false;
                    if epoch != self.status_epoch.load(Ordering::Acquire) {
                        continue;
                    }
                    if status.online {
                        if let Some(m) = diag_ok {
                            self.diag_text = m;
                            self.diag_color = COL_SAGE_LIGHT;
                        }
                        // Also configure Gecko user.js for newly added gecko apps ONLY when VPN is active
                        if status.status.vpn_enabled {
                            for a in &status.status.apps {
                                if a.mode == "gecko" && a.enabled && a.port > 0 {
                                    // Only touch Gecko profiles in production dir, never during sandbox tests
                                    if self.opts.base_dir.as_os_str() == DEFAULT_BASE_DIR {
                                        try_configure_gecko_user_js(&a.exe, a.port, true);
                                    }
                                }
                            }
                        }
                    } else if let Some(m) = diag_err {
                        self.diag_text = m;
                        self.diag_color = COL_DANGER;
                    }
                    self.apply_status(status);
                }
                BgEvent::SubsFetched(opt_list) => {
                    self.subs_in_flight = false;
                    if let Some(list) = opt_list {
                        self.subs = list;
                        self.invalidate();
                    }
                }
                BgEvent::OriginGeo(geo) => {
                    self.origin_geo_in_flight = false;
                    if let Some(g) = geo {
                        let full_vpn_on = self.status.online
                            && self.status.status.vpn_enabled
                            && self.status.status.full_vpn;
                        if !full_vpn_on {
                            self.map.apply_origin_geo(g, self.width_dip as f64, 170.0);
                        }
                    } else if !self.map.has_origin_geo {
                        self.map.origin_city = "Москва".to_string();
                        self.map.origin_lat = 55.7558;
                        self.map.origin_lon = 37.6173;
                        self.map.ensure_camera(self.width_dip as f64, 170.0);
                    }
                    self.invalidate();
                }
                BgEvent::DestGeo { key, geo } => {
                    self.dest_geo_in_flight = false;
                    self.map.apply_dest_geo(
                        geo,
                        key,
                        self.is_actively_shown(),
                        self.width_dip as f64,
                        170.0,
                    );
                    self.sync_anim_timer();
                    self.invalidate();
                }
                BgEvent::DiagIpDone { seq, text } => {
                    if seq == self.diag_seq.load(Ordering::Acquire) {
                        self.diag_text = text;
                        self.diag_color = COL_SAGE_LIGHT;
                        self.invalidate();
                    }
                }
                BgEvent::ReportReady(report) => {
                    match copy_text_to_clipboard(&report) {
                        Ok(()) => {
                            self.copy_report_flash = true;
                            self.diag_text =
                                "Диагностический отчёт скопирован в буфер (без секретов)"
                                    .to_string();
                            self.diag_color = COL_SAGE_LIGHT;
                            unsafe {
                                let _ = SetTimer(self.hwnd, TIMER_FLASH, 1800, None);
                            }
                        }
                        Err(e) => {
                            self.diag_text = e;
                            self.diag_color = COL_DANGER;
                        }
                    }
                    self.invalidate();
                }
                BgEvent::GeodataDone(res) => {
                    if let Some(g) = res {
                        self.diag_text = if g.message.is_empty() {
                            "Проверка баз РФ запущена".to_string()
                        } else {
                            g.message
                        };
                        self.diag_color = if g.running { COL_SAGE_LIGHT } else { COL_AMBER };
                    } else {
                        self.diag_text = "Не удалось запустить обновление баз РФ".to_string();
                        self.diag_color = COL_DANGER;
                    }
                    self.invalidate();
                }
                BgEvent::AppDiagReady {
                    app_id,
                    app_name,
                    app_exe,
                    app_mode,
                    res,
                } => {
                    if !res.ok {
                        self.diag_text =
                            format!("Не удалось проверить трафик {app_name} (служба не отвечает)");
                        self.diag_color = COL_DANGER;
                        self.invalidate();
                    } else {
                        self.diag_text = format!("{app_name}: {}", res.summary);
                        self.diag_color = match res.status.as_str() {
                            "ok" => COL_SAGE_LIGHT,
                            "warn" => COL_AMBER,
                            _ => COL_TEXT_PRIMARY,
                        };
                        self.invalidate();
                        if !self.modal_open {
                            self.pending_ui = Some(DeferredUi::AppDiag {
                                client: self.client.clone(),
                                app_id,
                                app_exe,
                                app_mode,
                                res: Box::new(res),
                            });
                        }
                    }
                }
                BgEvent::UpdateCheckDone { manual, raw } => {
                    self.update_check_in_flight = false;
                    let parts: Vec<&str> = raw.split('|').collect();
                    let kind = parts.first().copied().unwrap_or("ERROR");
                    let local_v = parts
                        .get(1)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&self.app_version);
                    let remote_v = parts.get(2).copied().unwrap_or("");
                    match kind {
                        "UPDATE_AVAILABLE" if !remote_v.is_empty() => {
                            self.available_update_ver = remote_v.to_string();
                            if manual {
                                self.launch_native_updater(true);
                            }
                        }
                        "UP_TO_DATE" => {
                            self.available_update_ver.clear();
                            if manual {
                                self.update_uptodate_flash = true;
                                self.diag_text = format!(
                                    "Установлена актуальная версия (v{local_v}) — обновление не требуется"
                                );
                                self.diag_color = COL_SAGE_LIGHT;
                                unsafe {
                                    let _ = SetTimer(self.hwnd, TIMER_FLASH, 1800, None);
                                }
                            }
                        }
                        _ if manual => {
                            self.diag_text =
                                "Не удалось проверить обновления (проверьте интернет или релиз на GitHub)"
                                    .to_string();
                            self.diag_color = COL_DANGER;
                        }
                        _ => {}
                    }
                    self.invalidate();
                }
                BgEvent::ServiceStartDone(res) => {
                    match res {
                        Ok(0) => {
                            self.diag_text = "Служба запущена".to_string();
                            self.diag_color = COL_SAGE_LIGHT;
                        }
                        Ok(code) => {
                            self.diag_text = format!(
                                "Служба запускается или заблокирована (код {code}) — см. logs\\install.log"
                            );
                            self.diag_color = COL_AMBER;
                        }
                        Err(e) => {
                            self.diag_text = e;
                            self.diag_color = COL_TEXT_SECONDARY;
                        }
                    }
                    self.trigger_poll();
                    self.invalidate();
                }
                BgEvent::AutostartSyncDone { enabled, status } => {
                    if status.online {
                        self.diag_text = if enabled {
                            "Автозапуск включён (окно в трей + автоподключение VPN)".to_string()
                        } else {
                            "Автозапуск отключён (Windows и автоподключение VPN)".to_string()
                        };
                        self.diag_color = COL_SAGE_LIGHT;
                        if !self.action_in_flight {
                            self.apply_status(status);
                        }
                    } else {
                        self.diag_text = if enabled {
                            "Автозапуск включён локально (служба не ответила)".to_string()
                        } else {
                            "Автозапуск отключён локально (служба не ответила)".to_string()
                        };
                        self.diag_color = COL_AMBER;
                        self.invalidate();
                    }
                }
                BgEvent::ShutdownVpnDone => self.cleanup_and_quit(),
            }
        }
    }

    fn hit_test(&self, px: f32, py: f32) -> Option<(UiAction, bool)> {
        // Reverse order so top-most elements (popovers, buttons) win over background regions
        for hr in self.hits.iter().rev() {
            if hr.rect.contains(px, py) {
                return Some((hr.action, hr.enabled));
            }
        }
        None
    }

    fn paint_now(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        unsafe {
            let _ = BeginPaint(self.hwnd, &mut ps);
        }
        self.map.ensure_camera(self.width_dip as f64, 170.0);
        let view = RenderView {
            width: self.width_dip,
            height: self.height_dip,
            active_tab: self.active_tab,
            app_version: &self.app_version,
            available_update_ver: &self.available_update_ver,
            status: &self.status,
            subs: &self.subs,
            map: &self.map,
            ui_anim: &self.ui_anim,
            popover: &self.popover,
            action_in_flight: self.action_in_flight,
            action_title: &self.action_title,
            action_sub: &self.action_sub,
            autostart_checked: self.autostart_checked,
            minimize_to_tray: self.ui_settings.minimize_to_tray,
            hotkey_enabled: self.ui_settings.hotkey_enabled,
            diag_text: &self.diag_text,
            diag_color: self.diag_color,
            speed_down_bps: self.speed_down_bps,
            speed_up_bps: self.speed_up_bps,
            total_traffic_bytes: self.total_traffic_bytes,
            silent_update_visible: self.silent_update_visible,
            silent_update_text: &self.silent_update_text,
            copy_proxy_flash: self.copy_proxy_flash,
            copy_report_flash: self.copy_report_flash,
            update_uptodate_flash: self.update_uptodate_flash,
            apps_scroll_y: self.apps_scroll_y,
            settings_scroll_y: self.settings_scroll_y,
            hovered: self.hovered,
            pressed: self.pressed,
        };
        let mut needs_recreate = false;
        if let Ok(out) = self.renderer.paint(self.hwnd, self.px_w, self.px_h, &view) {
            self.hits = out.hits;
            self.apps_max_scroll = out.apps_max_scroll;
            self.settings_max_scroll = out.settings_max_scroll;
            self.popover_max_scroll = out.popover_max_scroll;
            self.apps_scroll_y = self.apps_scroll_y.clamp(0.0, self.apps_max_scroll);
            self.settings_scroll_y = self.settings_scroll_y.clamp(0.0, self.settings_max_scroll);
            self.channel_btn_rect = out.channel_btn_rect;
            self.copy_proxy_btn_rect = out.copy_proxy_btn_rect;
            needs_recreate = out.needs_recreate;
            if !self.first_frame_logged {
                self.first_frame_logged = true;
                let ms = self.started_at.elapsed().as_secs_f64() * 1000.0;
                if let Some(p) = &self.opts.perf_log {
                    let _ = fs::write(p, format!("FIRST_FRAME_MS={ms:.2}\n"));
                }
            }
        }
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
        // Re-invalidate strictly AFTER EndPaint so D2DERR_RECREATE_TARGET triggers immediate redraw.
        if needs_recreate {
            self.invalidate();
        }
    }
}

fn dip_from_lparam(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(1.0);
    (x / scale, y / scale)
}

unsafe fn run_deferred_ui(hwnd: HWND, cell: &RefCell<AppState>, mut next: Option<DeferredUi>) {
    while let Some(task) = next.take() {
        match task {
            DeferredUi::TitleDrag => {
                let _ = ReleaseCapture();
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
            DeferredUi::MinimizeWindow => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            DeferredUi::HideWindow => {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            DeferredUi::ShowWindow { restore } => {
                let _ = ShowWindow(hwnd, if restore { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(hwnd);
            }
            DeferredUi::ActivatePopup => {
                let popup = GetLastActivePopup(hwnd);
                if !popup.is_invalid() && !popup.0.is_null() {
                    let _ = SetForegroundWindow(popup);
                } else {
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            DeferredUi::MoveResize(suggested) => {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            DeferredUi::TrayMenu {
                status,
                subs,
                hotkey_enabled,
                action_in_flight,
            } => {
                show_tray_context_menu(hwnd, &status, &subs, hotkey_enabled, action_in_flight);
            }
            DeferredUi::AddApp { apps } => {
                let Some(_modal_guard) = ModalOpenGuard::try_enter(cell) else {
                    continue;
                };
                if let Some(res) = show_add_app_dialog(hwnd, &apps) {
                    drop(_modal_guard);
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        let body = serde_json::json!({
                            "name": res.name,
                            "exe": res.exe,
                            "mode": res.mode,
                            "domains": res.domains
                        })
                        .to_string();
                        let name_ok = res.name.clone();
                        let is_running = is_process_running_by_stem(&res.exe);
                        let msg = if is_running
                            && matches!(
                                res.mode.as_str(),
                                "chromium_policy" | "gecko" | "chromium_lnk"
                            ) {
                            format!("{name_ok} добавлен — перезапустите браузер (или ? → Починить)")
                        } else {
                            format!("{name_ok} добавлен и настроен автоматически")
                        };
                        st.run_action_post(
                            "/apps/add",
                            Some(body),
                            &format!("Добавляем {}...", res.name),
                            "Применяем маршруты и прокси...",
                            Some(msg),
                            Some("Не удалось добавить программу".to_string()),
                        );
                        next = st.pending_ui.take();
                    }
                }
            }
            DeferredUi::DomainRules {
                client,
                direct,
                proxy,
            } => {
                let Some(_modal_guard) = ModalOpenGuard::try_enter(cell) else {
                    continue;
                };
                if let Some(res) = show_domain_rules_dialog(hwnd, client, &direct, &proxy) {
                    drop(_modal_guard);
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        let body = serde_json::json!({
                            "direct": res.direct_text,
                            "proxy": res.proxy_text
                        })
                        .to_string();
                        st.run_action_post(
                            "/config/domains",
                            Some(body),
                            "Правила доменов...",
                            "Применяем правила без разрыва соединений...",
                            Some("Правила доменов применены без разрыва соединений".to_string()),
                            Some("Не удалось применить правила доменов".to_string()),
                        );
                        next = st.pending_ui.take();
                    }
                }
            }
            DeferredUi::Subscriptions {
                client,
                active_profile,
                preferred_profile,
                activate_owner,
            } => {
                let Some(_modal_guard) = ModalOpenGuard::try_enter(cell) else {
                    continue;
                };
                if activate_owner {
                    let _ = ShowWindow(
                        hwnd,
                        if IsIconic(hwnd).as_bool() {
                            SW_RESTORE
                        } else {
                            SW_SHOW
                        },
                    );
                    let _ = SetForegroundWindow(hwnd);
                }
                let res =
                    show_subscriptions_dialog(hwnd, client, &active_profile, &preferred_profile);
                drop(_modal_guard);
                if let Ok(mut st) = cell.try_borrow_mut() {
                    if let Some(subs) = res.subscriptions {
                        st.subs = subs;
                    }
                    if res.profile_changed {
                        st.status_epoch.fetch_add(1, Ordering::AcqRel);
                        st.trigger_poll();
                    }
                    st.invalidate();
                    next = st.pending_ui.take();
                }
            }
            DeferredUi::LeakCheck { client } => {
                let Some(_modal_guard) = ModalOpenGuard::try_enter(cell) else {
                    continue;
                };
                show_leak_check_dialog(hwnd, client);
            }
            DeferredUi::AppDiag {
                client,
                app_id,
                app_exe,
                app_mode,
                res,
            } => {
                let Some(_modal_guard) = ModalOpenGuard::try_enter(cell) else {
                    continue;
                };
                let fixed = show_app_diag_dialog(hwnd, client, &app_id, &app_exe, &app_mode, &res);
                drop(_modal_guard);
                if fixed {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        st.trigger_poll();
                        next = st.pending_ui.take();
                    }
                }
            }
            DeferredUi::DestroySelf => {
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
        }
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const MainWndCtx;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &*ptr;
    let cell = &ctx.state;
    let mut deferred: Option<DeferredUi> = None;

    // CRITICAL: Never hold RefCell<AppState> across DefWindowProcW!
    // WM_SYSCOMMAND(SC_CLOSE) synchronously dispatches WM_CLOSE -> DestroyWindow -> WM_DESTROY;
    // holding RefMut across DefWindowProcW causes nested WM_CLOSE/WM_DESTROY to fail try_borrow_mut().
    let result = match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.paint_now();
            } else {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if let Ok(mut st_guard) = cell.try_borrow_mut() {
                let st: &mut AppState = &mut st_guard;
                st.minimized = wparam.0 == SIZE_MINIMIZED as usize;
                let pw = (lparam.0 & 0xFFFF) as u32;
                let ph = ((lparam.0 >> 16) & 0xFFFF) as u32;
                if pw > 0 && ph > 0 {
                    st.px_w = pw;
                    st.px_h = ph;
                    let scale = (st.dpi / 96.0).max(1.0);
                    st.width_dip = pw as f32 / scale;
                    st.height_dip = ph as f32 / scale;
                    st.renderer.resize(pw, ph);
                    let col_w = ((st.width_dip - 24.0) / 3.0) as f64;
                    st.ui_anim
                        .set_tab_target(st.active_tab as f64 * col_w, false);
                }
                if st.minimized {
                    st.map.stop_animations(true, st.width_dip as f64, 170.0);
                }
                st.sync_anim_timer();
                let active_vis = !st.minimized;
                st.update_poll_cadence(active_vis);
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            let suggested = *(lparam.0 as *const RECT);
            if new_dpi >= 96.0 {
                if let Ok(mut st_guard) = cell.try_borrow_mut() {
                    let st: &mut AppState = &mut st_guard;
                    st.dpi = new_dpi;
                    st.renderer.set_dpi(new_dpi);
                    let pw = (suggested.right - suggested.left).max(1) as u32;
                    let ph = (suggested.bottom - suggested.top).max(1) as u32;
                    st.px_w = pw;
                    st.px_h = ph;
                    let scale = (new_dpi / 96.0).max(1.0);
                    st.width_dip = pw as f32 / scale;
                    st.height_dip = ph as f32 / scale;
                    st.renderer.resize(pw, ph);
                    let col_w = ((st.width_dip - 24.0) / 3.0) as f64;
                    st.ui_anim
                        .set_tab_target(st.active_tab as f64 * col_w, false);
                    st.pending_ui = Some(DeferredUi::MoveResize(suggested));
                    st.invalidate();
                    deferred = st.pending_ui.take();
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if !st.mouse_tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.mouse_tracking = true;
                }
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                let hit = st.hit_test(x, y);
                let next_hov = hit.and_then(|(a, en)| if en { Some(a) } else { None });
                let use_hand = matches!(next_hov, Some(a) if a != UiAction::TitleDrag && a != UiAction::PopoverBackdrop);
                if let Ok(cur) = LoadCursorW(None, if use_hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(cur);
                }
                if next_hov != st.hovered {
                    st.hovered = next_hov;
                    st.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.mouse_tracking = false;
                if st.hovered.is_some() || st.pressed.is_some() {
                    st.hovered = None;
                    st.pressed = None;
                    st.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                if let Some((act, en)) = st.hit_test(x, y) {
                    if act == UiAction::TitleDrag {
                        st.pending_ui = Some(DeferredUi::TitleDrag);
                    } else if en {
                        st.pressed = Some(act);
                        st.invalidate();
                    }
                }
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                let prev_pressed = st.pressed.take();
                if let Some(p_act) = prev_pressed {
                    st.invalidate();
                    if let Some((act, en)) = st.hit_test(x, y) {
                        if en && act == p_act {
                            st.handle_action(act);
                        }
                    }
                }
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                let step = -delta * 36.0;
                if st.popover.visible {
                    st.popover.scroll_y =
                        (st.popover.scroll_y + step).clamp(0.0, st.popover_max_scroll);
                    st.invalidate();
                } else if st.active_tab == 1 {
                    st.apps_scroll_y = (st.apps_scroll_y + step).clamp(0.0, st.apps_max_scroll);
                    st.invalidate();
                } else if st.active_tab == 2 {
                    st.settings_scroll_y =
                        (st.settings_scroll_y + step).clamp(0.0, st.settings_max_scroll);
                    st.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if wparam.0 == 0x1B && st.popover.visible {
                    st.close_popover(true);
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 == crate::win_helpers::HOTKEY_TOGGLE_ID as usize {
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.toggle_vpn(true);
                    deferred = st.pending_ui.take();
                }
            }
            LRESULT(0)
        }
        WM_APP_SHOW => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.show_and_activate();
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_APP_BG => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.process_bg_events();
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let ev = (lparam.0 & 0xFFFF) as u32;
                match ev {
                    WM_LBUTTONUP => st.show_and_activate(),
                    WM_MBUTTONUP => st.toggle_vpn(true),
                    WM_RBUTTONUP if st.tray.is_some() => {
                        st.pending_ui = Some(DeferredUi::TrayMenu {
                            status: Box::new(st.status.clone()),
                            subs: st.subs.clone(),
                            hotkey_enabled: st.ui_settings.hotkey_enabled,
                            action_in_flight: st.action_in_flight,
                        });
                    }
                    _ => {}
                }
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let id = wparam.0 & 0xFFFF;
                match id {
                    IDM_TRAY_OPEN => st.show_and_activate(),
                    IDM_TRAY_TOGGLE => st.toggle_vpn(true),
                    IDM_TRAY_RECONNECT => st.handle_action(UiAction::Reconnect),
                    IDM_TRAY_PROFILE_AUTO => st.run_action_post(
                        "/config/profile",
                        Some(r#"{"profile":"auto"}"#.to_string()),
                        "Автоподбор...",
                        "Подбираем самый быстрый сервер...",
                        None,
                        None,
                    ),
                    IDM_TRAY_RESELECT => st.run_action_post(
                        "/config/reselect",
                        Some(r#"{"exclude_current":true}"#.to_string()),
                        "Переподбор...",
                        "Ищем другой быстрый сервер...",
                        None,
                        None,
                    ),
                    IDM_TRAY_MANAGE_SUBS => {
                        if st.modal_open {
                            st.pending_ui = Some(DeferredUi::ActivatePopup);
                        } else {
                            st.visible = true;
                            st.minimized = false;
                            st.update_poll_cadence(false);
                            st.open_subscriptions_modal(true);
                        }
                    }
                    IDM_TRAY_FULL_VPN => st.handle_action(UiAction::ToggleFullVpn),
                    IDM_TRAY_BYPASS_RU => st.handle_action(UiAction::ToggleBypassRu),
                    IDM_TRAY_UPDATE => st.start_update_check(true),
                    IDM_TRAY_EXIT => st.shutdown_with_vpn_off(),
                    x if x >= IDM_TRAY_SUB_BASE => {
                        let sub_idx = x - IDM_TRAY_SUB_BASE;
                        if let Some(s) = st.subs.get(sub_idx).cloned() {
                            let body =
                                serde_json::json!({ "profile": format!("sub_auto_{}", s.id) })
                                    .to_string();
                            st.run_action_post(
                                "/config/profile",
                                Some(body),
                                "Подписка...",
                                &format!("Умный автоподбор в «{}»...", s.name),
                                None,
                                None,
                            );
                        }
                    }
                    _ => {}
                }
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if let Ok(mut st_guard) = cell.try_borrow_mut() {
                let st: &mut AppState = &mut st_guard;
                match wparam.0 {
                    TIMER_POLL => st.trigger_poll(),
                    TIMER_ANIM => {
                        let now = Instant::now();
                        let d1 = st.map.tick(now);
                        let d2 = st.ui_anim.tick(&mut st.popover, now);
                        if d1 || d2 {
                            st.invalidate();
                        }
                        st.sync_anim_timer();
                    }
                    TIMER_BG_UPDATE => {
                        let _ = SetTimer(hwnd, TIMER_BG_UPDATE, 6 * 3600 * 1000, None);
                        st.start_update_check(false);
                    }
                    TIMER_FLASH => {
                        let _ = KillTimer(hwnd, TIMER_FLASH);
                        st.copy_proxy_flash = false;
                        st.copy_report_flash = false;
                        st.update_uptodate_flash = false;
                        st.invalidate();
                    }
                    TIMER_BENCH_ANIM => {
                        let _ = KillTimer(hwnd, TIMER_BENCH_ANIM);
                        st.map.origin_city = "Ростов-на-Дону".to_string();
                        st.map.origin_lat = 47.2220;
                        st.map.origin_lon = 39.7203;
                        st.map.dest_city = "Хельсинки".to_string();
                        st.map.dest_lat = 60.1699;
                        st.map.dest_lon = 24.9384;
                        st.map.disp_dest_city = "Хельсинки".to_string();
                        st.map.disp_dest_lat = 60.1699;
                        st.map.disp_dest_lon = 24.9384;
                        st.map.initial_synced = true;
                        st.map
                            .set_visual_mode(MapVisualMode::On, true, st.width_dip as f64, 170.0);
                        st.sync_anim_timer();
                        st.invalidate();
                    }
                    TIMER_BENCH_HIDE => {
                        let _ = KillTimer(hwnd, TIMER_BENCH_HIDE);
                        st.hide_to_tray();
                    }
                    TIMER_BENCH_EXIT => {
                        let _ = KillTimer(hwnd, TIMER_BENCH_EXIT);
                        st.cleanup_and_quit();
                    }
                    _ => {}
                }
                deferred = st.pending_ui.take();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if st.modal_open && !st.allow_close && st.ui_settings.minimize_to_tray {
                    // Never hide the owner window out from under an open modal dialog.
                    st.pending_ui = Some(DeferredUi::ActivatePopup);
                } else if !st.allow_close && st.ui_settings.minimize_to_tray {
                    st.hide_to_tray();
                } else if !st.allow_close {
                    st.shutdown_with_vpn_off();
                } else {
                    st.cleanup_and_quit();
                }
                deferred = st.pending_ui.take();
            } else {
                deferred = Some(DeferredUi::DestroySelf);
            }
            LRESULT(0)
        }
        WM_ENDSESSION => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if let Some(tray) = &mut st.tray {
                    tray.remove();
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            ctx.stop_flag.store(true, Ordering::Release);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    };

    if deferred.is_some() {
        run_deferred_ui(hwnd, cell, deferred);
    }
    result
}

pub fn run_gui(opts: AppLaunchOptions) -> Result<(), String> {
    let started_at = Instant::now();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let single_guard = if opts.no_single_instance {
        None
    } else {
        match SingleInstanceGuard::acquire()? {
            Some(g) => Some(g),
            None => return Ok(()), // Existing instance signaled cleanly!
        }
    };

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW: {e}"))?
        .into();

    let class_w = to_wide_nul("UnityMeshVPN_D2D_Window");
    let title_w = to_wide_nul("UnityMesh VPN");

    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: PCWSTR(class_w.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    // Center window inside primary monitor work area
    let mut work = RECT::default();
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    let screen_w = if work.right > work.left {
        work.right - work.left
    } else {
        unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800)
    };
    let screen_h = if work.bottom > work.top {
        work.bottom - work.top
    } else {
        unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600)
    };

    let init_w = WIN_WIDTH_DIP as i32;
    let init_h = (WIN_HEIGHT_DIP as i32).min((screen_h - 24).max(480));
    let x = work.left + (screen_w - init_w) / 2;
    let y = work.top + (screen_h - init_h) / 2;

    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN,
            x,
            y,
            init_w,
            init_h,
            None,
            None,
            hinst,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))?;

    // Apply DPI-scaled window size immediately
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
    let scale = dpi / 96.0;
    let scaled_w = (WIN_WIDTH_DIP * scale).round() as i32;
    let scaled_h = (WIN_HEIGHT_DIP * scale).round().min((screen_h - 24) as f32) as i32;
    let sx = work.left + (screen_w - scaled_w) / 2;
    let sy = work.top + (screen_h - scaled_h) / 2;
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            sx,
            sy,
            scaled_w,
            scaled_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }

    // Native Win11 rounded corners (zero blur/Acrylic/shader overhead)
    let corner_pref = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&corner_pref) as u32,
        );
    }

    // Set embedded app.ico (resource ID 1 in build.rs; MAKEINTRESOURCEW(1), NOT dangling::<u16>() which is 2!)
    unsafe {
        if let Ok(hico) = LoadImageW(
            hinst,
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        ) {
            SendMessageW(hwnd, WM_SETICON, WPARAM(1), LPARAM(hico.0 as isize));
            SendMessageW(hwnd, WM_SETICON, WPARAM(0), LPARAM(hico.0 as isize));
        }
    }

    let mut cr = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut cr) };
    let px_w = (cr.right - cr.left).max(1) as u32;
    let px_h = (cr.bottom - cr.top).max(1) as u32;

    let renderer = D2dRenderer::new(dpi)?;
    let app_version = load_local_version(&opts.base_dir);
    let ui_settings = load_ui_settings(&opts.base_dir);
    let autostart_checked = is_registry_autostart_enabled();

    let client = Arc::new(DaemonClient::new(DaemonClientConfig {
        api_base: opts.api_base.clone(),
        base_dir: opts.base_dir.clone(),
        metrics_addr: opts.metrics_addr.clone(),
    }));

    let tray = TrayIcon::new(hwnd, WM_APP_TRAY);
    let hotkey_registered = if ui_settings.hotkey_enabled && !opts.no_single_instance {
        register_toggle_hotkey(hwnd)
    } else {
        false
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Some(sg) = &single_guard {
        sg.spawn_show_listener(hwnd, WM_APP_SHOW, stop_flag.clone());
    }

    let (tx, rx) = mpsc::channel();
    let poll_ms = if opts.start_minimized {
        POLL_HIDDEN_MS
    } else {
        POLL_VISIBLE_MS
    };

    let ctx = Box::new(MainWndCtx {
        stop_flag: Arc::clone(&stop_flag),
        state: RefCell::new(AppState {
            hwnd,
            opts: opts.clone(),
            client,
            renderer,
            tray,
            _single_guard: single_guard,
            stop_flag,
            tx,
            rx,
            status_epoch: Arc::new(AtomicU64::new(0)),
            diag_seq: Arc::new(AtomicU64::new(0)),
            dpi,
            width_dip: px_w as f32 / scale,
            height_dip: px_h as f32 / scale,
            px_w,
            px_h,
            visible: !opts.start_minimized,
            minimized: false,
            allow_close: false,
            exiting: false,
            modal_open: false,
            active_tab: 0,
            app_version,
            available_update_ver: String::new(),
            ui_settings,
            autostart_checked,
            hotkey_registered,
            status: GuiStatus::default(),
            consecutive_offline: 0,
            subs: Vec::new(),
            map: MapState::default(),
            ui_anim: UiAnimState::default(),
            popover: PopoverState::default(),
            popover_actions: Vec::new(),
            poll_in_flight: false,
            action_in_flight: false,
            action_title: String::new(),
            action_sub: String::new(),
            subs_in_flight: false,
            origin_geo_in_flight: false,
            dest_geo_in_flight: false,
            update_check_in_flight: false,
            diag_text: "Готов к работе \u{2022} Нажмите «Проверить IP» для замера".to_string(),
            diag_color: COL_TEXT_SECONDARY,
            last_shown_daemon_err: String::new(),
            has_prev_traffic: false,
            prev_down_bytes: 0,
            prev_up_bytes: 0,
            prev_traffic_at: Instant::now(),
            speed_down_bps: 0.0,
            speed_up_bps: 0.0,
            total_traffic_bytes: 0,
            silent_update_visible: false,
            silent_update_text: String::new(),
            copy_proxy_flash: false,
            copy_report_flash: false,
            update_uptodate_flash: false,
            apps_scroll_y: 0.0,
            apps_max_scroll: 0.0,
            settings_scroll_y: 0.0,
            settings_max_scroll: 0.0,
            popover_max_scroll: 0.0,
            hits: Vec::new(),
            channel_btn_rect: RectF::default(),
            copy_proxy_btn_rect: RectF::default(),
            hovered: None,
            pressed: None,
            mouse_tracking: false,
            anim_timer_running: false,
            poll_interval_ms: poll_ms,
            started_at,
            first_frame_logged: false,
            pending_ui: None,
        }),
    });

    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            ctx.as_ref() as *const MainWndCtx as isize,
        );
        let _ = SetTimer(hwnd, TIMER_POLL, poll_ms, None);
        if !opts.disable_bg_update {
            let _ = SetTimer(hwnd, TIMER_BG_UPDATE, 4000, None);
        }
        if opts.trigger_map_anim {
            let _ = SetTimer(hwnd, TIMER_BENCH_ANIM, 150, None);
        }
        if let Some(ms) = opts.hide_to_tray_ms {
            let _ = SetTimer(hwnd, TIMER_BENCH_HIDE, ms, None);
        }
        if let Some(ms) = opts.auto_exit_ms {
            let _ = SetTimer(hwnd, TIMER_BENCH_EXIT, ms, None);
        }
    }

    if !opts.start_minimized {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }

    {
        let mut st = ctx.state.borrow_mut();
        st.trigger_poll();
        st.trigger_origin_geo(false);
    }
    if !opts.no_single_instance && opts.base_dir.as_os_str() == DEFAULT_BASE_DIR {
        sync_shortcut_icons_async(opts.base_dir.clone());
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0).0 } > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    Ok(())
}
