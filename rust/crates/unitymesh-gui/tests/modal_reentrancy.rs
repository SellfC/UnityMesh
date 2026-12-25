use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::tempdir;
use unitymesh_core::client_helpers::{AppDiagResult, UiSettings};
use unitymesh_gui::app::{run_gui, AppLaunchOptions};
use unitymesh_gui::daemon_client::{DaemonClient, DaemonClientConfig};
use unitymesh_gui::dialogs::{
    show_add_app_dialog, show_app_diag_dialog, show_domain_rules_dialog, show_leak_check_dialog,
    show_subscriptions_dialog,
};
use unitymesh_gui::tray::IDM_TRAY_MANAGE_SUBS;
use unitymesh_gui::win_helpers::{save_ui_settings, to_wide_nul};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, UpdateWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    IsWindowEnabled, SetFocus, VK_ESCAPE, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumThreadWindows,
    GetClientRect, GetDlgItem, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, IsWindow, IsWindowVisible, PeekMessageW, PostMessageW, PostThreadMessageW,
    RegisterClassW, SendMessageW, SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage,
    GWLP_USERDATA, GW_OWNER, MSG, PM_REMOVE, SC_CLOSE, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL,
    WM_NULL, WM_QUIT, WM_SYSCOMMAND, WNDCLASSW, WS_POPUP,
};

static WIN32_MODAL_TEST_LOCK: Mutex<()> = Mutex::new(());

struct FastMockDaemon {
    port: u16,
    stop: Arc<AtomicBool>,
    subs_gets: Arc<AtomicUsize>,
    profile_posts: Arc<AtomicUsize>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FastMockDaemon {
    fn start() -> Self {
        Self::start_with_subs_json(
            r#"{"ok":true,"subscriptions":[],"vpn_enabled":false,"apps":[]}"#,
        )
    }

    fn start_with_subs_json(subs_body: &'static str) -> Self {
        Self::start_with_subs_and_add_status(subs_body, 200)
    }

    fn start_with_subs_and_add_status(subs_body: &'static str, add_status: u16) -> Self {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind mock daemon listener");
        let port = listener.local_addr().expect("mock local_addr").port();
        let _ = listener.set_nonblocking(true);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let subs_gets = Arc::new(AtomicUsize::new(0));
        let subs_gets_bg = Arc::clone(&subs_gets);
        let profile_posts = Arc::new(AtomicUsize::new(0));
        let profile_posts_bg = Arc::clone(&profile_posts);
        let handle = thread::spawn(move || {
            let st = unitymesh_core::models::StatusResponse {
                vpn_enabled: false,
                discord_tun_enabled: false,
                autostart_vpn: false,
                bypass_ru: true,
                full_vpn: false,
                xray_running: false,
                xray_mode: String::new(),
                singbox_running: false,
                socks_listening: false,
                tun_up: false,
                tun_metric: 0,
                default_route_iface: String::new(),
                nrpt_active: false,
                uptime_sec: 0,
                active_profile: "sub_eu_fi".to_string(),
                active_profile_label: "Helsinki-01".to_string(),
                active_port: 443,
                preferred_profile: "auto".to_string(),
                latency_ms: 38,
                custom_direct_domains: Vec::new(),
                custom_proxy_domains: Vec::new(),
                apps: Vec::new(),
                server_host: String::new(),
                starting: false,
                subscriptions_count: 2,
                total_nodes: 4,
                last_error_code: String::new(),
                last_error_detail: String::new(),
            };
            let status_body = serde_json::to_string(&st).expect("serialize StatusResponse");
            while !stop_bg.load(Ordering::Acquire) {
                if let Ok((mut s, _)) = listener.accept() {
                    let _ = s.set_nonblocking(false);
                    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut buf = [0u8; 2048];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let (code_line, body): (&str, &str) = if req.starts_with("POST /config/profile")
                    {
                        profile_posts_bg.fetch_add(1, Ordering::AcqRel);
                        ("200 OK", &status_body)
                    } else if req.starts_with("POST /subscriptions/add") && add_status != 200 {
                        subs_gets_bg.fetch_add(1, Ordering::AcqRel);
                        ("500 Internal Server Error", r#"{"error":"add_failed"}"#)
                    } else if req.starts_with("GET /subscriptions")
                        || req.starts_with("POST /subscriptions")
                    {
                        subs_gets_bg.fetch_add(1, Ordering::AcqRel);
                        ("200 OK", subs_body)
                    } else {
                        ("200 OK", &status_body)
                    };
                    let resp = format!(
                        "HTTP/1.1 {code_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes());
                } else {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });
        Self {
            port,
            stop,
            subs_gets,
            profile_posts,
            handle: Some(handle),
        }
    }

    fn client(&self, base_dir: &std::path::Path) -> Arc<DaemonClient> {
        let _ = std::fs::write(base_dir.join("auth.token"), "mock-test-token");
        Arc::new(DaemonClient::new(DaemonClientConfig {
            api_base: format!("http://127.0.0.1:{}", self.port),
            base_dir: base_dir.to_path_buf(),
            metrics_addr: "127.0.0.1:1".to_string(),
        }))
    }
}

impl Drop for FastMockDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

unsafe extern "system" fn test_owner_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_LBUTTONDOWN {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AtomicUsize;
        if !ptr.is_null() {
            (*ptr).fetch_add(1, Ordering::AcqRel);
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn create_test_owner(clicks: &AtomicUsize) -> HWND {
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .expect("GetModuleHandleW")
        .into();
    let cls = to_wide_nul("UM_TestModalOwner_Class");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(test_owner_wnd_proc),
        hInstance: hinst,
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }
    let title = to_wide_nul("TestOwner");
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            40,
            40,
            240,
            180,
            None,
            None,
            hinst,
            None,
        )
    }
    .expect("CreateWindowExW owner");
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, clicks as *const AtomicUsize as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    hwnd
}

struct EnumFindCtx {
    owner: HWND,
    found: HWND,
}

unsafe extern "system" fn enum_find_owned_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumFindCtx);
    let own = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
    if own == ctx.owner && IsWindowVisible(hwnd).as_bool() {
        ctx.found = hwnd;
        return BOOL(0);
    }
    BOOL(1)
}

fn wait_for_owned_dialog(gui_tid: u32, owner: HWND, timeout: Duration) -> HWND {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let mut ctx = EnumFindCtx {
            owner,
            found: HWND::default(),
        };
        unsafe {
            let _ = EnumThreadWindows(
                gui_tid,
                Some(enum_find_owned_cb),
                LPARAM(&mut ctx as *mut EnumFindCtx as isize),
            );
        }
        if !ctx.found.0.is_null() && unsafe { !IsWindowEnabled(owner).as_bool() } {
            return ctx.found;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("Timed out waiting for modal dialog owned by {owner:?} to appear and disable owner");
}

#[derive(Clone, Copy, Debug)]
enum CloseTrigger {
    SysCommandClose,
    WmClose,
    EscapeKey,
    TitleCloseClick,
}

fn assert_modal_closes_cleanly<F>(label: &str, trigger: CloseTrigger, open_dialog: F)
where
    F: FnOnce(HWND) + Send + 'static,
{
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<(Instant, bool)>();
    let owner_stop = Arc::new(AtomicBool::new(false));
    let owner_stop_bg = Arc::clone(&owner_stop);

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        open_dialog(owner);
        let enabled_after = unsafe { IsWindowEnabled(owner).as_bool() };
        let _ = done_tx.send((Instant::now(), enabled_after));
        // Pump owner messages briefly so controller can verify owner accepts clicks immediately
        let end = Instant::now() + Duration::from_millis(600);
        let mut msg = MSG::default();
        while !owner_stop_bg.load(Ordering::Acquire) && Instant::now() < end {
            unsafe {
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("GUI thread failed to create owner");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

    // Synchronize until initial ShowWindow + UpdateWindow (Direct2D target creation) completes
    // so we measure the actual modal-loop close latency rather than cold D3D11 initialization.
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }

    let sent_at = Instant::now();
    let post_res = unsafe {
        match trigger {
            CloseTrigger::SysCommandClose => {
                PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0))
            }
            CloseTrigger::WmClose => PostMessageW(dlg, WM_CLOSE, WPARAM(0), LPARAM(0)),
            CloseTrigger::EscapeKey => {
                PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0))
            }
            CloseTrigger::TitleCloseClick => {
                let mut cr = windows::Win32::Foundation::RECT::default();
                let _ = GetClientRect(dlg, &mut cr);
                let dpi = GetDpiForWindow(dlg).max(96) as f32;
                let scale = dpi / 96.0;
                // Close button is at (w - 38..w - 10, 10..34) DIP
                let cx = ((cr.right - cr.left) as f32 - 24.0 * scale).round() as i32;
                let cy = (22.0 * scale).round() as i32;
                let lp = LPARAM(((cy & 0xFFFF) << 16 | (cx & 0xFFFF)) as isize);
                let _ = PostMessageW(dlg, WM_LBUTTONDOWN, WPARAM(1), lp);
                PostMessageW(dlg, WM_LBUTTONUP, WPARAM(0), lp)
            }
        }
    };

    match done_rx.recv_timeout(Duration::from_millis(500)) {
        Ok((finished_at, enabled_after)) => {
            let elapsed = finished_at.saturating_duration_since(sent_at);
            assert!(
                post_res.is_ok(),
                "{label} ({trigger:?}): PostMessageW failed: {post_res:?}"
            );
            let dlg_alive = unsafe { IsWindow(dlg).as_bool() };
            let owner_enabled_now = unsafe { IsWindowEnabled(owner).as_bool() };
            // Verify owner immediately accepts clicks after modal closes
            unsafe {
                let _ = SendMessageW(owner, WM_LBUTTONDOWN, WPARAM(1), LPARAM(0x0010_0010));
            }
            let click_count = clicks.load(Ordering::Acquire);
            owner_stop.store(true, Ordering::Release);
            let _ = gui_thread.join();

            assert!(
                elapsed < Duration::from_millis(500),
                "{label} ({trigger:?}): modal took {:?} to exit (>= 500ms)",
                elapsed
            );
            assert!(
                !dlg_alive,
                "{label} ({trigger:?}): dialog HWND was not destroyed after exit"
            );
            assert!(
                enabled_after && owner_enabled_now,
                "{label} ({trigger:?}): owner HWND stayed disabled after modal close (after={enabled_after}, now={owner_enabled_now})"
            );
            assert!(
                click_count >= 1,
                "{label} ({trigger:?}): owner did not receive click after modal close"
            );
        }
        Err(_) => {
            let dlg_alive = unsafe { IsWindow(dlg).as_bool() };
            let owner_enabled_now = unsafe { IsWindowEnabled(owner).as_bool() };
            owner_stop.store(true, Ordering::Release);
            // Unstick the hung modal loop so cargo test does not hang forever.
            unsafe {
                let _ = PostThreadMessageW(gui_tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = gui_thread.join();
            panic!(
                "{label} ({trigger:?}): MODAL HANG REPRODUCED (>500ms)! dlg_is_window={dlg_alive}, owner_is_enabled={owner_enabled_now}"
            );
        }
    }
}

fn sample_app_diag() -> AppDiagResult {
    AppDiagResult {
        ok: true,
        app_name: "Google Chrome".into(),
        mode: "chromium_policy".into(),
        port: 10808,
        status: "warn".into(),
        pids: 4,
        via_proxy: 2,
        via_tun: 0,
        direct: 1,
        udp: 0,
        summary: "Обнаружено прямое подключение".into(),
        hint: "Перезапустите браузер через кнопку Починить".into(),
        sample_direct: vec!["1.1.1.1:443".into()],
    }
}

#[test]
fn add_app_dialog_closes_on_syscommand_close_wm_close_and_escape() {
    for trigger in [
        CloseTrigger::SysCommandClose,
        CloseTrigger::WmClose,
        CloseTrigger::EscapeKey,
        CloseTrigger::TitleCloseClick,
    ] {
        assert_modal_closes_cleanly("AddAppDialog", trigger, |owner| {
            let _ = show_add_app_dialog(owner, &[]);
        });
    }
}

#[test]
fn domain_rules_dialog_closes_on_syscommand_close_wm_close_and_escape() {
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start();
    for trigger in [
        CloseTrigger::SysCommandClose,
        CloseTrigger::WmClose,
        CloseTrigger::EscapeKey,
        CloseTrigger::TitleCloseClick,
    ] {
        let client = mock.client(tmp.path());
        assert_modal_closes_cleanly("DomainRulesDialog", trigger, move |owner| {
            let _ = show_domain_rules_dialog(
                owner,
                client,
                &["vk.com".into()],
                &["youtube.com".into()],
            );
        });
    }
}

#[test]
fn domain_rules_dialog_cancel_and_save_return_expected_results() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start();

    for click_save in [false, true] {
        let clicks = Arc::new(AtomicUsize::new(0));
        let clicks_bg = Arc::clone(&clicks);
        let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
        let (res_tx, res_rx) = mpsc::channel::<Option<unitymesh_gui::dialogs::DomainRulesResult>>();
        let client = mock.client(tmp.path());

        let gui_thread = thread::spawn(move || {
            let owner = create_test_owner(&clicks_bg);
            let tid = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send((owner.0 as usize, tid));
            let res = show_domain_rules_dialog(
                owner,
                client,
                &["vk.com".into()],
                &["youtube.com".into()],
            );
            let enabled = unsafe { IsWindowEnabled(owner).as_bool() };
            assert!(enabled, "owner must be enabled after Cancel/Save");
            let _ = res_tx.send(res);
            unsafe {
                SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
                let _ = DestroyWindow(owner);
            }
        });

        let (owner_raw, gui_tid) = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("ready");
        let owner = HWND(owner_raw as *mut core::ffi::c_void);
        let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));
        unsafe {
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
            let dpi = GetDpiForWindow(dlg).max(96) as f32;
            let scale = dpi / 96.0;
            // Cancel button: (16..264, 608..642), Save button: (276..524, 608..642)
            let bx_dip = if click_save { 400.0 } else { 140.0 };
            let by_dip = 625.0;
            let cx = (bx_dip * scale).round() as i32;
            let cy = (by_dip * scale).round() as i32;
            let lp = LPARAM(((cy & 0xFFFF) << 16 | (cx & 0xFFFF)) as isize);
            let _ = PostMessageW(dlg, WM_LBUTTONDOWN, WPARAM(1), lp);
            let _ = PostMessageW(dlg, WM_LBUTTONUP, WPARAM(0), lp);
        }

        let out = res_rx
            .recv_timeout(Duration::from_millis(500))
            .expect("Cancel/Save must close dialog within 500ms");
        let _ = gui_thread.join();
        if click_save {
            let saved = out.expect("Save must return Some(DomainRulesResult)");
            assert!(saved.direct_text.contains("vk.com"));
            assert!(saved.proxy_text.contains("youtube.com"));
        } else {
            assert!(out.is_none(), "Cancel must return None");
        }
    }
}

#[test]
fn subscriptions_dialog_closes_on_syscommand_close_wm_close_and_escape() {
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start();
    for trigger in [
        CloseTrigger::SysCommandClose,
        CloseTrigger::WmClose,
        CloseTrigger::EscapeKey,
        CloseTrigger::TitleCloseClick,
    ] {
        let client = mock.client(tmp.path());
        assert_modal_closes_cleanly("SubscriptionsDialog", trigger, move |owner| {
            let _ = show_subscriptions_dialog(owner, client, "auto", "auto");
        });
    }
}

#[test]
fn leak_check_dialog_closes_on_syscommand_close_wm_close_and_escape() {
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start();
    for trigger in [
        CloseTrigger::SysCommandClose,
        CloseTrigger::WmClose,
        CloseTrigger::EscapeKey,
        CloseTrigger::TitleCloseClick,
    ] {
        let client = mock.client(tmp.path());
        assert_modal_closes_cleanly("LeakCheckDialog", trigger, move |owner| {
            show_leak_check_dialog(owner, client);
        });
    }
}

#[test]
fn app_diag_dialog_closes_on_syscommand_close_wm_close_and_escape() {
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start();
    for trigger in [
        CloseTrigger::SysCommandClose,
        CloseTrigger::WmClose,
        CloseTrigger::EscapeKey,
        CloseTrigger::TitleCloseClick,
    ] {
        let client = mock.client(tmp.path());
        assert_modal_closes_cleanly("AppDiagDialog", trigger, move |owner| {
            let _ = show_app_diag_dialog(
                owner,
                client,
                "chrome",
                "chrome.exe",
                "chromium_policy",
                &sample_app_diag(),
            );
        });
    }
}

unsafe extern "system" fn enum_find_visible_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut HWND);
    if IsWindowVisible(hwnd).as_bool() {
        *out = hwnd;
        return BOOL(0);
    }
    BOOL(1)
}

#[test]
fn main_window_closes_cleanly_on_syscommand_close() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    // Ensure WM_CLOSE actually exits instead of hiding to tray
    save_ui_settings(
        tmp.path(),
        &UiSettings {
            minimize_to_tray: false,
            hotkey_enabled: false,
        },
    );
    let mock = FastMockDaemon::start();
    let opts = AppLaunchOptions {
        start_minimized: false,
        base_dir: tmp.path().to_path_buf(),
        api_base: format!("http://127.0.0.1:{}", mock.port),
        metrics_addr: "127.0.0.1:1".to_string(),
        no_single_instance: true,
        disable_external_net: true,
        disable_bg_update: true,
        trigger_map_anim: false,
        hide_to_tray_ms: None,
        auto_exit_ms: None,
        perf_log: None,
    };

    let (tid_tx, tid_rx) = mpsc::channel::<u32>();
    let (done_tx, done_rx) = mpsc::channel::<Result<(), String>>();
    let gui_thread = thread::spawn(move || {
        let tid = unsafe { GetCurrentThreadId() };
        let _ = tid_tx.send(tid);
        let res = run_gui(opts);
        let _ = done_tx.send(res);
    });

    let gui_tid = tid_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("main GUI thread tid");

    let mut main_hwnd = HWND::default();
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        unsafe {
            let _ = EnumThreadWindows(
                gui_tid,
                Some(enum_find_visible_cb),
                LPARAM(&mut main_hwnd as *mut HWND as isize),
            );
        }
        if !main_hwnd.0.is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(
        !main_hwnd.0.is_null(),
        "Timed out waiting for main UnityMeshVPN window"
    );

    let sent_at = Instant::now();
    unsafe {
        let _ = PostMessageW(
            main_hwnd,
            WM_SYSCOMMAND,
            WPARAM(SC_CLOSE as usize),
            LPARAM(0),
        );
    }

    match done_rx.recv_timeout(Duration::from_millis(1000)) {
        Ok(res) => {
            let elapsed = sent_at.elapsed();
            let _ = gui_thread.join();
            assert!(res.is_ok(), "run_gui returned error: {res:?}");
            assert!(
                elapsed < Duration::from_millis(1000),
                "main window took {:?} to close on WM_SYSCOMMAND(SC_CLOSE)",
                elapsed
            );
        }
        Err(_) => {
            let main_alive = unsafe { IsWindow(main_hwnd).as_bool() };
            unsafe {
                let _ = PostThreadMessageW(gui_tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = gui_thread.join();
            panic!(
                "MAIN WINDOW HANG REPRODUCED on WM_SYSCOMMAND(SC_CLOSE) (>1000ms)! main_is_window={main_alive}"
            );
        }
    }
}

#[test]
fn all_five_preview_dialogs_render_first_frame_and_exit_cleanly() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    for kind in ["domains", "subs", "add_app", "leaks", "app_diag"] {
        let perf = tmp.path().join(format!("preview_{kind}.log"));
        unitymesh_gui::dialogs::run_preview_dialog(kind, Some(150), Some(perf.clone()))
            .unwrap_or_else(|e| panic!("preview {kind} failed: {e}"));
        let txt = std::fs::read_to_string(&perf)
            .unwrap_or_else(|e| panic!("read perf log for {kind}: {e}"));
        assert!(
            txt.contains("FIRST_FRAME_MS="),
            "preview {kind} must record FIRST_FRAME_MS, got {txt:?}"
        );
    }
    assert!(
        unitymesh_gui::dialogs::run_preview_dialog("unknown_dialog", Some(50), None).is_err(),
        "unknown preview dialog kind must return Err"
    );
}

const MOCK_TWO_SUBS_JSON: &str = r#"{
  "ok": true,
  "subscriptions": [
    {
      "id": "sub_eu",
      "name": "Europe Premium",
      "url_masked": "https://example.invalid/***",
      "updated_at": "2026-12-25 14:20",
      "excluded_count": 1,
      "total_count": 4,
      "nodes": [
        {"id":"sub_eu_fi","key":"k1","name":"🇫🇮 Helsinki-01","scheme":"vless","host":"fi.invalid","port":443,"country":"FI","is_ru":false,"rtt_ms":38},
        {"id":"sub_eu_de","key":"k2","name":"🇩🇪 Frankfurt-02","scheme":"vless","host":"de.invalid","port":443,"country":"DE","is_ru":false,"rtt_ms":54},
        {"id":"sub_eu_nl","key":"k3","name":"🇳🇱 Amsterdam-03","scheme":"hysteria2","host":"nl.invalid","port":443,"country":"NL","is_ru":false,"rtt_ms":68}
      ]
    },
    {
      "id": "sub_bk",
      "name": "Backup Global",
      "url_masked": "https://example.invalid/***",
      "updated_at": "2026-12-24 20:00",
      "excluded_count": 0,
      "total_count": 1,
      "nodes": [
        {"id":"sub_bk_lv","key":"b1","name":"🇱🇻 Riga-01","scheme":"vless","host":"lv.invalid","port":443,"country":"LV","is_ru":false,"rtt_ms":47}
      ]
    }
  ]
}"#;

fn post_dip_click(dlg: HWND, x_dip: f32, y_dip: f32) {
    unsafe {
        let dpi = GetDpiForWindow(dlg).max(96) as f32;
        let scale = dpi / 96.0;
        let cx = (x_dip * scale).round() as i32;
        let cy = (y_dip * scale).round() as i32;
        let lp = LPARAM(((cy & 0xFFFF) << 16 | (cx & 0xFFFF)) as isize);
        let _ = PostMessageW(dlg, WM_LBUTTONDOWN, WPARAM(1), lp);
        let _ = PostMessageW(dlg, WM_LBUTTONUP, WPARAM(0), lp);
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
}

#[test]
fn subscriptions_dropdown_hides_both_edits_and_escape_closes_dropdown_first() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start_with_subs_json(MOCK_TWO_SUBS_JSON);
    let client = mock.client(tmp.path());

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<bool>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let _ = show_subscriptions_dialog(owner, client, "sub_eu_fi", "auto");
        let enabled = unsafe { IsWindowEnabled(owner).as_bool() };
        let _ = done_tx.send(enabled);
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

    // Synchronize until initial cold D2D paint completes, then wait for GET /subscriptions
    // and force the post-load WM_PAINT so `st.hits` reflects the loaded subscriptions.
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    let load_deadline = Instant::now() + Duration::from_secs(3);
    while mock.subs_gets.load(Ordering::Acquire) == 0 && Instant::now() < load_deadline {
        thread::sleep(Duration::from_millis(15));
    }
    thread::sleep(Duration::from_millis(80));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = UpdateWindow(dlg);
    }

    let url_edit = unsafe { GetDlgItem(dlg, 301) }.expect("url edit");
    let search_edit = unsafe { GetDlgItem(dlg, 308) }.expect("search edit");
    assert!(unsafe { IsWindowVisible(url_edit).as_bool() });
    assert!(unsafe { IsWindowVisible(search_edit).as_bool() });

    // Open subscription dropdown: SUB_DD_RECT = (28..264, 128..158)
    post_dip_click(dlg, 120.0, 143.0);
    thread::sleep(Duration::from_millis(60));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        !unsafe { IsWindowVisible(url_edit).as_bool() },
        "url_edit must be hidden while subscription dropdown is open"
    );
    assert!(
        !unsafe { IsWindowVisible(search_edit).as_bool() },
        "search_edit must be hidden while subscription dropdown is open"
    );

    // First Esc closes ONLY the dropdown and restores BOTH child EDITs
    unsafe {
        let _ = PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
    }
    thread::sleep(Duration::from_millis(60));
    assert!(
        unsafe { IsWindow(dlg).as_bool() },
        "first Esc should close dropdown, NOT the dialog"
    );
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        unsafe { IsWindowVisible(url_edit).as_bool() },
        "url_edit must reappear after Esc closes dropdown"
    );
    assert!(
        unsafe { IsWindowVisible(search_edit).as_bool() },
        "search_edit must reappear after Esc closes dropdown"
    );

    // Re-open dropdown and select item 2 ("Backup Global") at y ~= 158 + 4 + 5 + 30 + 15 = 212
    post_dip_click(dlg, 120.0, 143.0);
    thread::sleep(Duration::from_millis(40));
    post_dip_click(dlg, 120.0, 212.0);
    thread::sleep(Duration::from_millis(60));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        unsafe { IsWindowVisible(url_edit).as_bool() && IsWindowVisible(search_edit).as_bool() },
        "child EDITs must reappear after selecting dropdown item"
    );

    // Second Esc closes the dialog cleanly
    unsafe {
        let _ = PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
    }
    let owner_enabled = done_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("second Esc must close dialog within 500ms");
    let _ = gui_thread.join();
    assert!(owner_enabled, "owner must be re-enabled after Esc close");
}

#[test]
fn subscriptions_double_click_pins_node_and_returns_profile_changed() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start_with_subs_json(MOCK_TWO_SUBS_JSON);
    let client = mock.client(tmp.path());

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (res_tx, res_rx) = mpsc::channel::<unitymesh_gui::dialogs::SubscriptionsDialogResult>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let res = show_subscriptions_dialog(owner, client, "sub_eu_fi", "auto");
        assert!(unsafe { IsWindowEnabled(owner).as_bool() });
        let _ = res_tx.send(res);
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    let load_deadline = Instant::now() + Duration::from_secs(3);
    while mock.subs_gets.load(Ordering::Acquire) == 0 && Instant::now() < load_deadline {
        thread::sleep(Duration::from_millis(15));
    }
    thread::sleep(Duration::from_millis(80));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = UpdateWindow(dlg);
        // Double-click row 1 inside NODES_LIST_RECT (inner starts y=259, row 1 = 289..317)
        let dpi = GetDpiForWindow(dlg).max(96) as f32;
        let scale = dpi / 96.0;
        let cx = (220.0 * scale).round() as i32;
        let cy = (303.0 * scale).round() as i32;
        let lp = LPARAM(((cy & 0xFFFF) << 16 | (cx & 0xFFFF)) as isize);
        let _ = PostMessageW(dlg, WM_LBUTTONDBLCLK, WPARAM(1), lp);
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    while mock.profile_posts.load(Ordering::Acquire) == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        mock.profile_posts.load(Ordering::Acquire) >= 1,
        "double-clicking server row must trigger POST /config/profile"
    );
    thread::sleep(Duration::from_millis(80));
    unsafe {
        let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }

    let res = res_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("subscriptions dialog must close within 500ms");
    let _ = gui_thread.join();
    assert!(
        res.profile_changed,
        "profile_changed must be true after pin"
    );
    assert_eq!(res.subscriptions.as_ref().map(Vec::len), Some(2));
}

#[test]
fn domain_rules_keyboard_tab_enter_and_multiline_scroll_sync() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start();
    let client = mock.client(tmp.path());

    let direct: Vec<String> = (1..=12).map(|i| format!("site{i}.ru")).collect();
    let proxy: Vec<String> = (1..=10).map(|i| format!("proxy{i}.com")).collect();

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<bool>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let _ = show_domain_rules_dialog(owner, client, &direct, &proxy);
        let _ = done_tx.send(unsafe { IsWindowEnabled(owner).as_bool() });
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }

    let direct_edit = unsafe { GetDlgItem(dlg, 230) }.expect("direct edit");
    let proxy_edit = unsafe { GetDlgItem(dlg, 231) }.expect("proxy edit");

    // Tab moves focus into direct_edit, then proxy_edit
    unsafe {
        let _ = PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_TAB.0 as usize), LPARAM(0));
        let _ = PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_TAB.0 as usize), LPARAM(0));
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        // Pressing Enter inside multiline proxy_edit must NOT close the dialog
        let _ = PostMessageW(
            proxy_edit,
            WM_KEYDOWN,
            WPARAM(VK_RETURN.0 as usize),
            LPARAM(0),
        );
    }
    thread::sleep(Duration::from_millis(60));
    assert!(
        unsafe { IsWindow(dlg).as_bool() },
        "Enter inside multiline EDIT must not close DomainRulesDialog"
    );

    // Wheel down over DIRECT_BOX_RECT (28..512, 356..450) must scroll direct_edit
    const EM_GETFIRSTVISIBLELINE: u32 = 0x00CE;
    let before =
        unsafe { SendMessageW(direct_edit, EM_GETFIRSTVISIBLELINE, WPARAM(0), LPARAM(0)).0 };
    unsafe {
        let dpi = GetDpiForWindow(dlg).max(96) as f32;
        let scale = dpi / 96.0;
        let mut pt = POINT {
            x: (160.0 * scale).round() as i32,
            y: (400.0 * scale).round() as i32,
        };
        let _ = ClientToScreen(dlg, &mut pt);
        let lp = LPARAM(((pt.y & 0xFFFF) << 16 | (pt.x & 0xFFFF)) as isize);
        let wp = WPARAM(((-120i16 as u16) as usize) << 16);
        let _ = PostMessageW(dlg, WM_MOUSEWHEEL, wp, lp);
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    thread::sleep(Duration::from_millis(50));
    let after =
        unsafe { SendMessageW(direct_edit, EM_GETFIRSTVISIBLELINE, WPARAM(0), LPARAM(0)).0 };
    assert!(
        after > before,
        "mouse wheel down over multiline EDIT must scroll lines (before={before}, after={after})"
    );

    unsafe {
        let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
    let owner_enabled = done_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("close within 500ms");
    let _ = gui_thread.join();
    assert!(owner_enabled);
}

#[test]
fn modal_dialogs_survive_wm_dpichanged_125_and_150_percent() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start_with_subs_json(MOCK_TWO_SUBS_JSON);
    let client = mock.client(tmp.path());

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<bool>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let _ = show_domain_rules_dialog(
            owner,
            client,
            &["vk.com".into(), "ozon.ru".into()],
            &["youtube.com".into()],
        );
        let _ = done_tx.send(unsafe { IsWindowEnabled(owner).as_bool() });
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }

    let direct_edit = unsafe { GetDlgItem(dlg, 230) }.expect("direct edit");
    let mut rc_before = RECT::default();
    unsafe {
        let _ = GetWindowRect(direct_edit, &mut rc_before);
    }
    let w_before = rc_before.right - rc_before.left;

    // Simulate 125% (120 DPI) then 150% (144 DPI) WM_DPICHANGED
    for dpi in [120usize, 144usize] {
        let scale = dpi as f32 / 96.0;
        let suggested = RECT {
            left: 50,
            top: 50,
            right: 50 + (540.0 * scale).round() as i32,
            bottom: 50 + (656.0 * scale).round() as i32,
        };
        let wp = WPARAM((dpi << 16) | dpi);
        unsafe {
            let _ = SendMessageW(
                dlg,
                WM_DPICHANGED,
                wp,
                LPARAM(&suggested as *const RECT as isize),
            );
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        }
    }

    let mut rc_after = RECT::default();
    unsafe {
        let _ = GetWindowRect(direct_edit, &mut rc_after);
    }
    let w_after = rc_after.right - rc_after.left;
    assert!(
        w_after > w_before,
        "child EDIT width must grow at 150% DPI (before={w_before}, after={w_after})"
    );

    unsafe {
        let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
    let owner_enabled = done_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("dialog must close cleanly after WM_DPICHANGED");
    let _ = gui_thread.join();
    assert!(owner_enabled);
}

struct EnumCountOwnedCtx {
    owner: HWND,
    count: usize,
}

unsafe extern "system" fn enum_count_owned_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumCountOwnedCtx);
    let own = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
    if own == ctx.owner && IsWindowVisible(hwnd).as_bool() {
        ctx.count += 1;
    }
    BOOL(1)
}

#[test]
fn main_window_modal_open_guard_blocks_nested_modal_from_tray() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let _ = std::fs::write(tmp.path().join("auth.token"), "mock-test-token");
    save_ui_settings(
        tmp.path(),
        &UiSettings {
            minimize_to_tray: false,
            hotkey_enabled: false,
        },
    );
    let mock = FastMockDaemon::start_with_subs_json(MOCK_TWO_SUBS_JSON);
    let opts = AppLaunchOptions {
        start_minimized: false,
        base_dir: tmp.path().to_path_buf(),
        api_base: format!("http://127.0.0.1:{}", mock.port),
        metrics_addr: "127.0.0.1:1".to_string(),
        no_single_instance: true,
        disable_external_net: true,
        disable_bg_update: true,
        trigger_map_anim: false,
        hide_to_tray_ms: None,
        auto_exit_ms: None,
        perf_log: None,
    };

    let (tid_tx, tid_rx) = mpsc::channel::<u32>();
    let (done_tx, done_rx) = mpsc::channel::<Result<(), String>>();
    let gui_thread = thread::spawn(move || {
        let tid = unsafe { GetCurrentThreadId() };
        let _ = tid_tx.send(tid);
        let _ = done_tx.send(run_gui(opts));
    });

    let gui_tid = tid_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("main GUI tid");
    let mut main_hwnd = HWND::default();
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        unsafe {
            let _ = EnumThreadWindows(
                gui_tid,
                Some(enum_find_visible_cb),
                LPARAM(&mut main_hwnd as *mut HWND as isize),
            );
        }
        if !main_hwnd.0.is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(!main_hwnd.0.is_null(), "main window not found");

    // Wait briefly for initial status poll so `status.online == true`
    thread::sleep(Duration::from_millis(250));

    // Trigger Subscriptions modal via tray command IDM_TRAY_MANAGE_SUBS
    unsafe {
        let _ = PostMessageW(
            main_hwnd,
            WM_COMMAND,
            WPARAM(IDM_TRAY_MANAGE_SUBS),
            LPARAM(0),
        );
    }
    let modal1 = wait_for_owned_dialog(gui_tid, main_hwnd, Duration::from_secs(6));
    unsafe {
        let _ = SendMessageW(modal1, WM_NULL, WPARAM(0), LPARAM(0));
    }

    // Fire a SECOND IDM_TRAY_MANAGE_SUBS while modal1 is open — modal_open guard MUST block nesting
    unsafe {
        let _ = PostMessageW(
            main_hwnd,
            WM_COMMAND,
            WPARAM(IDM_TRAY_MANAGE_SUBS),
            LPARAM(0),
        );
    }
    thread::sleep(Duration::from_millis(180));
    let mut cnt = EnumCountOwnedCtx {
        owner: main_hwnd,
        count: 0,
    };
    unsafe {
        let _ = EnumThreadWindows(
            gui_tid,
            Some(enum_count_owned_cb),
            LPARAM(&mut cnt as *mut EnumCountOwnedCtx as isize),
        );
    }
    assert_eq!(
        cnt.count, 1,
        "modal_open guard must block nested modals while one is active"
    );

    // Close modal1 cleanly via WM_SYSCOMMAND(SC_CLOSE) and verify main_hwnd becomes enabled again
    unsafe {
        let _ = PostMessageW(modal1, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
    let re_enable_deadline = Instant::now() + Duration::from_millis(800);
    while !unsafe { IsWindowEnabled(main_hwnd).as_bool() } && Instant::now() < re_enable_deadline {
        thread::sleep(Duration::from_millis(15));
    }
    assert!(
        unsafe { IsWindowEnabled(main_hwnd).as_bool() },
        "main window must be re-enabled after closing tray-triggered modal"
    );

    // Now close main window cleanly via WM_SYSCOMMAND(SC_CLOSE)
    unsafe {
        let _ = PostMessageW(
            main_hwnd,
            WM_SYSCOMMAND,
            WPARAM(SC_CLOSE as usize),
            LPARAM(0),
        );
    }
    let res = done_rx
        .recv_timeout(Duration::from_millis(1000))
        .expect("main window must exit cleanly");
    let _ = gui_thread.join();
    assert!(res.is_ok(), "run_gui error: {res:?}");
}

fn read_hwnd_text(hw: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hw) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let copied = unsafe { GetWindowTextW(hw, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

#[test]
fn subscriptions_dropdown_hide_focused_edit_keeps_escape_working() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start_with_subs_json(MOCK_TWO_SUBS_JSON);
    let client = mock.client(tmp.path());

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<bool>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let _ = show_subscriptions_dialog(owner, client, "sub_eu_fi", "auto");
        let _ = done_tx.send(unsafe { IsWindowEnabled(owner).as_bool() });
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

    let load_deadline = Instant::now() + Duration::from_secs(3);
    while mock.subs_gets.load(Ordering::Acquire) == 0 && Instant::now() < load_deadline {
        thread::sleep(Duration::from_millis(15));
    }
    thread::sleep(Duration::from_millis(80));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = UpdateWindow(dlg);
    }

    let url_edit = unsafe { GetDlgItem(dlg, 301) }.expect("url edit");
    unsafe {
        let _ = SetFocus(url_edit);
    }
    // Click inside URL_RECT to guarantee dialog tracks focus on url_edit too
    post_dip_click(dlg, 200.0, 102.0);
    thread::sleep(Duration::from_millis(30));

    // Open dropdown while url_edit is focused (SetEditsVisible must move focus to dlg before hiding)
    post_dip_click(dlg, 120.0, 143.0);
    thread::sleep(Duration::from_millis(60));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        !unsafe { IsWindowVisible(url_edit).as_bool() },
        "url_edit must be hidden when dropdown opens"
    );

    // First Esc closes ONLY the dropdown and restores url_edit
    unsafe {
        let _ = PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
    }
    thread::sleep(Duration::from_millis(60));
    assert!(
        unsafe { IsWindow(dlg).as_bool() },
        "first Esc should close dropdown, NOT the dialog"
    );
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        unsafe { IsWindowVisible(url_edit).as_bool() },
        "url_edit must reappear after Esc closes dropdown"
    );

    // Second Esc closes the dialog cleanly
    unsafe {
        let _ = PostMessageW(dlg, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
    }
    let owner_enabled = done_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("second Esc must close dialog within 500ms");
    let _ = gui_thread.join();
    assert!(owner_enabled, "owner must be re-enabled after Esc close");
}

#[test]
fn subscriptions_dropdown_padding_click_does_not_dismiss() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let mock = FastMockDaemon::start_with_subs_json(MOCK_TWO_SUBS_JSON);
    let client = mock.client(tmp.path());

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<bool>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let _ = show_subscriptions_dialog(owner, client, "sub_eu_fi", "auto");
        let _ = done_tx.send(unsafe { IsWindowEnabled(owner).as_bool() });
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    let load_deadline = Instant::now() + Duration::from_secs(3);
    while mock.subs_gets.load(Ordering::Acquire) == 0 && Instant::now() < load_deadline {
        thread::sleep(Duration::from_millis(15));
    }
    thread::sleep(Duration::from_millis(150));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = UpdateWindow(dlg);
    }

    let url_edit = unsafe { GetDlgItem(dlg, 301) }.expect("url edit");
    let open_deadline = Instant::now() + Duration::from_secs(2);
    while unsafe { IsWindowVisible(url_edit).as_bool() } && Instant::now() < open_deadline {
        post_dip_click(dlg, 120.0, 143.0);
        thread::sleep(Duration::from_millis(50));
        unsafe {
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
    assert!(
        !unsafe { IsWindowVisible(url_edit).as_bool() },
        "dropdown must open before testing padding click"
    );

    // Click inside dropdown card padding (card starts at x=28, y=162; inner inset 5px => 30, 164 is padding)
    post_dip_click(dlg, 30.0, 164.0);
    thread::sleep(Duration::from_millis(60));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        !unsafe { IsWindowVisible(url_edit).as_bool() },
        "clicking dropdown padding must NOT fall through to backdrop dismiss"
    );

    unsafe {
        let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
    let owner_enabled = done_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("close within 500ms");
    let _ = gui_thread.join();
    assert!(owner_enabled);
}

#[test]
fn add_app_rejects_nonexistent_exe_without_closing() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    let missing_exe = tmp.path().join("does_not_exist_12345.exe");

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (res_tx, res_rx) = mpsc::channel::<(bool, bool)>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let res = show_add_app_dialog(owner, &[]);
        let _ = res_tx.send((res.is_none(), unsafe { IsWindowEnabled(owner).as_bool() }));
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }

    let path_edit = unsafe { GetDlgItem(dlg, 102) }.expect("path edit");
    let path_w = to_wide_nul(&missing_exe.to_string_lossy());
    unsafe {
        let _ = SetWindowTextW(path_edit, PCWSTR(path_w.as_ptr()));
        let _ = UpdateWindow(dlg);
    }

    // Click Submit button: RectF(256.0, 414.0, 228.0, 34.0) -> (370.0, 431.0)
    post_dip_click(dlg, 370.0, 431.0);
    thread::sleep(Duration::from_millis(80));
    assert!(
        unsafe { IsWindow(dlg).as_bool() },
        "AddAppDialog must stay open when submitted exe path does not exist"
    );

    unsafe {
        let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
    let (was_none, owner_enabled) = res_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("close within 500ms");
    let _ = gui_thread.join();
    assert!(was_none, "cancelled AddAppDialog must return None");
    assert!(owner_enabled);
}

#[test]
fn domain_rules_capture_start_failure_stops_timer_cleanly() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let tmp = tempdir().expect("tempdir");
    // Grab an ephemeral port and immediately close it so POST /domains/capture/start gets ConnectionRefused
    let dead_port = {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("ephemeral bind");
        l.local_addr().expect("local_addr").port()
    };
    let _ = std::fs::write(tmp.path().join("auth.token"), "mock-test-token");
    let client = Arc::new(DaemonClient::new(DaemonClientConfig {
        api_base: format!("http://127.0.0.1:{dead_port}"),
        base_dir: tmp.path().to_path_buf(),
        metrics_addr: "127.0.0.1:1".to_string(),
    }));

    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_bg = Arc::clone(&clicks);
    let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
    let (done_tx, done_rx) = mpsc::channel::<bool>();

    let gui_thread = thread::spawn(move || {
        let owner = create_test_owner(&clicks_bg);
        let tid = unsafe { GetCurrentThreadId() };
        let _ = ready_tx.send((owner.0 as usize, tid));
        let _ = show_domain_rules_dialog(owner, client, &["vk.com".into()], &[]);
        let _ = done_tx.send(unsafe { IsWindowEnabled(owner).as_bool() });
        unsafe {
            SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
            let _ = DestroyWindow(owner);
        }
    });

    let (owner_raw, gui_tid) = ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("ready");
    let owner = HWND(owner_raw as *mut core::ffi::c_void);
    let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = UpdateWindow(dlg);
    }

    // Click Capture button: RectF(374.0, 160.0, 138.0, 26.0) -> (440.0, 173.0)
    post_dip_click(dlg, 440.0, 173.0);
    // Allow async StartResult { ok: false } to arrive on unreachable port
    thread::sleep(Duration::from_millis(400));
    unsafe {
        let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
    }
    assert!(
        unsafe { IsWindow(dlg).as_bool() },
        "DomainRulesDialog must remain open and responsive after capture start failure"
    );

    unsafe {
        let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
    let owner_enabled = done_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("dialog must close cleanly after failed capture start");
    let _ = gui_thread.join();
    assert!(owner_enabled);
}

#[test]
fn subscriptions_add_failure_preserves_url_and_success_sets_profile_changed() {
    let _guard = WIN32_MODAL_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let test_url = "https://example.invalid/sub";

    // Case 1: POST /subscriptions/add fails (HTTP 500) -> URL input MUST be preserved
    {
        let tmp = tempdir().expect("tempdir");
        let mock = FastMockDaemon::start_with_subs_and_add_status(MOCK_TWO_SUBS_JSON, 500);
        let client = mock.client(tmp.path());

        let clicks = Arc::new(AtomicUsize::new(0));
        let clicks_bg = Arc::clone(&clicks);
        let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
        let (res_tx, res_rx) =
            mpsc::channel::<(unitymesh_gui::dialogs::SubscriptionsDialogResult, bool)>();

        let gui_thread = thread::spawn(move || {
            let owner = create_test_owner(&clicks_bg);
            let tid = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send((owner.0 as usize, tid));
            let res = show_subscriptions_dialog(owner, client, "sub_eu_fi", "auto");
            let _ = res_tx.send((res, unsafe { IsWindowEnabled(owner).as_bool() }));
            unsafe {
                SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
                let _ = DestroyWindow(owner);
            }
        });

        let (owner_raw, gui_tid) = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("ready");
        let owner = HWND(owner_raw as *mut core::ffi::c_void);
        let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

        let load_deadline = Instant::now() + Duration::from_secs(3);
        while mock.subs_gets.load(Ordering::Acquire) == 0 && Instant::now() < load_deadline {
            thread::sleep(Duration::from_millis(15));
        }
        thread::sleep(Duration::from_millis(80));
        let url_edit = unsafe { GetDlgItem(dlg, 301) }.expect("url edit");
        let url_w = to_wide_nul(test_url);
        unsafe {
            let _ = SetWindowTextW(url_edit, PCWSTR(url_w.as_ptr()));
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = UpdateWindow(dlg);
        }
        let before_reqs = mock.subs_gets.load(Ordering::Acquire);
        // Click "+ Добавить": RectF(522.0, 86.0, 110.0, 32.0) -> (577.0, 102.0)
        post_dip_click(dlg, 577.0, 102.0);
        let post_deadline = Instant::now() + Duration::from_secs(2);
        while mock.subs_gets.load(Ordering::Acquire) == before_reqs
            && Instant::now() < post_deadline
        {
            thread::sleep(Duration::from_millis(15));
        }
        thread::sleep(Duration::from_millis(120));
        unsafe {
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        }
        assert_eq!(
            read_hwnd_text(url_edit),
            test_url,
            "failed POST /subscriptions/add must preserve user URL"
        );
        unsafe {
            let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
        }
        let (res, owner_enabled) = res_rx
            .recv_timeout(Duration::from_millis(500))
            .expect("close within 500ms");
        let _ = gui_thread.join();
        assert!(owner_enabled);
        assert!(
            !res.profile_changed,
            "failed add must not set profile_changed"
        );
    }

    // Case 2: POST /subscriptions/add succeeds (HTTP 200) -> URL cleared & profile_changed = true
    {
        let tmp = tempdir().expect("tempdir");
        let mock = FastMockDaemon::start_with_subs_and_add_status(MOCK_TWO_SUBS_JSON, 200);
        let client = mock.client(tmp.path());

        let clicks = Arc::new(AtomicUsize::new(0));
        let clicks_bg = Arc::clone(&clicks);
        let (ready_tx, ready_rx) = mpsc::channel::<(usize, u32)>();
        let (res_tx, res_rx) =
            mpsc::channel::<(unitymesh_gui::dialogs::SubscriptionsDialogResult, bool)>();

        let gui_thread = thread::spawn(move || {
            let owner = create_test_owner(&clicks_bg);
            let tid = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send((owner.0 as usize, tid));
            let res = show_subscriptions_dialog(owner, client, "sub_eu_fi", "auto");
            let _ = res_tx.send((res, unsafe { IsWindowEnabled(owner).as_bool() }));
            unsafe {
                SetWindowLongPtrW(owner, GWLP_USERDATA, 0);
                let _ = DestroyWindow(owner);
            }
        });

        let (owner_raw, gui_tid) = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("ready");
        let owner = HWND(owner_raw as *mut core::ffi::c_void);
        let dlg = wait_for_owned_dialog(gui_tid, owner, Duration::from_secs(8));

        let load_deadline = Instant::now() + Duration::from_secs(3);
        while mock.subs_gets.load(Ordering::Acquire) == 0 && Instant::now() < load_deadline {
            thread::sleep(Duration::from_millis(15));
        }
        thread::sleep(Duration::from_millis(80));
        let url_edit = unsafe { GetDlgItem(dlg, 301) }.expect("url edit");
        let url_w = to_wide_nul(test_url);
        unsafe {
            let _ = SetWindowTextW(url_edit, PCWSTR(url_w.as_ptr()));
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = UpdateWindow(dlg);
        }
        let before_reqs = mock.subs_gets.load(Ordering::Acquire);
        post_dip_click(dlg, 577.0, 102.0);
        let post_deadline = Instant::now() + Duration::from_secs(2);
        while mock.subs_gets.load(Ordering::Acquire) == before_reqs
            && Instant::now() < post_deadline
        {
            thread::sleep(Duration::from_millis(15));
        }
        thread::sleep(Duration::from_millis(120));
        unsafe {
            let _ = SendMessageW(dlg, WM_NULL, WPARAM(0), LPARAM(0));
        }
        assert_eq!(
            read_hwnd_text(url_edit),
            "",
            "successful POST /subscriptions/add must clear URL input"
        );
        unsafe {
            let _ = PostMessageW(dlg, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
        }
        let (res, owner_enabled) = res_rx
            .recv_timeout(Duration::from_millis(500))
            .expect("close within 500ms");
        let _ = gui_thread.join();
        assert!(owner_enabled);
        assert!(
            res.profile_changed,
            "successful add must set profile_changed = true"
        );
    }
}
