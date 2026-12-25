//! Native Win32 frameless window, event loop, clipboard helpers, and strictly on-demand
//! Direct2D rendering for UnityMeshSetup (`G20`, `G25`, `G26` compliant).

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use unitymesh_core::theme_tokens::RectF;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GlobalFree, HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, KillTimer, LoadCursorW, LoadImageW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, SystemParametersInfoW, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HTCAPTION, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG, SIZE_MINIMIZED, SM_CXSCREEN,
    SM_CYSCREEN, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SW_MINIMIZE, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN,
    WM_PAINT, WM_SETICON, WM_SIZE, WM_TIMER, WM_USER, WNDCLASSW, WS_CLIPCHILDREN, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

use crate::acl::to_wide_nul;
use crate::cleanup::{is_path_inside_dir, relocate_to_temp_and_relaunch};
use crate::gui::renderer::{HitRegion, SetupRenderer};
use crate::gui::state::{
    DoneVariant, MaintenanceChoice, OperationKind, WizardAction, WizardModel, WizardScreen,
    WIN_HEIGHT_DIP, WIN_WIDTH_DIP,
};
use crate::gui::worker::{
    spawn_install_worker, spawn_uninstall_worker, spawn_update_worker, InstallWorkerParams,
    UpdateWorkerParams, WorkerMsg,
};

const WM_APP_WORKER: u32 = WM_USER + 140;
const TIMER_ANIM: usize = 301;
const TIMER_FLASH: usize = 303;
const TIMER_COUNTDOWN: usize = 304;
const TIMER_AUTO_EXIT: usize = 305;
const TIMER_AUTO_START: usize = 306;
const CF_UNICODETEXT: u32 = 13;

#[derive(Debug, Clone)]
pub struct WindowLaunchConfig {
    pub auto_start_update: bool,
    pub auto_exit_ms: Option<u32>,
    pub perf_log: Option<PathBuf>,
}

enum DeferredAction {
    TitleDrag,
    Minimize,
    MoveResize(RECT),
    DestroySelf,
    LaunchAppAndClose(PathBuf),
    RelocateUninstallAndQuit(PathBuf),
}

struct WindowState {
    hwnd: HWND,
    renderer: SetupRenderer,
    model: WizardModel,
    tx: mpsc::Sender<WorkerMsg>,
    rx: mpsc::Receiver<WorkerMsg>,
    dpi: f32,
    width_dip: f32,
    height_dip: f32,
    px_w: u32,
    px_h: u32,
    minimized: bool,
    worker_running: bool,
    hits: Vec<HitRegion>,
    log_area_rect: Option<RectF>,
    log_max_visible: usize,
    hovered: Option<WizardAction>,
    pressed: Option<WizardAction>,
    mouse_tracking: bool,
    anim_timer_running: bool,
    last_anim_tick: Instant,
    started_at: Instant,
    first_frame_logged: bool,
    perf_log: Option<PathBuf>,
    pending: Option<DeferredAction>,
    final_exit_code: i32,
}

impl WindowState {
    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn sync_window_title(&self) {
        let w = to_wide_nul(self.model.window_title());
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(w.as_ptr()));
        }
    }

    fn sync_timers(&mut self) {
        let want_anim = !self.minimized && self.model.is_animating();
        if want_anim && !self.anim_timer_running {
            self.last_anim_tick = Instant::now();
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, 16, None);
            }
            self.anim_timer_running = true;
        } else if !want_anim && self.anim_timer_running {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.anim_timer_running = false;
        }
    }

    fn cancel_countdown(&mut self) {
        if self.model.auto_launch_countdown.is_some() {
            self.model.auto_launch_countdown = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_COUNTDOWN);
            }
        }
    }

    fn start_operation(&mut self, op: OperationKind) {
        if self.worker_running || self.model.preview_mode {
            return;
        }

        if op == OperationKind::Uninstall {
            if let Ok(cwd) = std::env::current_dir() {
                if is_path_inside_dir(&cwd, &self.model.base_dir) {
                    let _ = std::env::set_current_dir(std::env::temp_dir());
                }
            }
        }

        self.model.screen = WizardScreen::Progress;
        self.model.reset_steps_for(op);
        self.worker_running = true;
        self.sync_window_title();
        self.sync_timers();
        self.invalidate();

        let hw_raw = self.hwnd.0 as usize;
        match op {
            OperationKind::InstallOffline => {
                let params = InstallWorkerParams {
                    base_dir: self.model.base_dir.clone(),
                    stage_dir: self.model.stage_dir.clone(),
                    online: false,
                    is_update: self.model.is_installed,
                    repo: self.model.repo.clone(),
                    tag: self.model.tag.clone(),
                    release_base_url: self.model.release_base_url.clone(),
                    ui_opts: self.model.options.clone(),
                };
                spawn_install_worker(params, self.tx.clone(), hw_raw, WM_APP_WORKER);
            }
            OperationKind::InstallOnline => {
                let params = InstallWorkerParams {
                    base_dir: self.model.base_dir.clone(),
                    stage_dir: None,
                    online: true,
                    is_update: self.model.is_installed,
                    repo: self.model.repo.clone(),
                    tag: self.model.tag.clone(),
                    release_base_url: self.model.release_base_url.clone(),
                    ui_opts: self.model.options.clone(),
                };
                spawn_install_worker(params, self.tx.clone(), hw_raw, WM_APP_WORKER);
            }
            OperationKind::UpdateOnline => {
                let params = UpdateWorkerParams {
                    base_dir: self.model.base_dir.clone(),
                    repo: self.model.repo.clone(),
                    tag: self.model.tag.clone(),
                    release_base_url: self.model.release_base_url.clone(),
                    force: self.model.force_update,
                    full: self.model.full_update,
                    ui_opts: self.model.options.clone(),
                };
                spawn_update_worker(params, self.tx.clone(), hw_raw, WM_APP_WORKER);
            }
            OperationKind::Uninstall => {
                spawn_uninstall_worker(
                    self.model.base_dir.clone(),
                    self.model.cleanup_temp_exe.clone(),
                    self.tx.clone(),
                    hw_raw,
                    WM_APP_WORKER,
                );
            }
        }
    }

    fn process_worker_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Progress(ev) => {
                    self.model.apply_progress_event(ev);
                }
                WorkerMsg::Finished {
                    variant,
                    version,
                    summary,
                } => {
                    self.worker_running = false;
                    self.model.waiting_uac = false;
                    self.model.uac_cancelled = false;
                    self.model.progress_target = 100.0;
                    self.model.progress_display = 100.0;
                    self.model.screen = WizardScreen::Done;
                    self.model.done_variant = variant;
                    self.model.final_version = version;
                    self.model.final_summary = summary;
                    self.final_exit_code = 0;
                    self.sync_window_title();

                    let should_auto_launch = self.model.options.launch_after
                        && matches!(
                            variant,
                            DoneVariant::Installed
                                | DoneVariant::UpdatedHotUi
                                | DoneVariant::UpdatedFull
                        )
                        && !self.model.preview_mode;
                    if should_auto_launch {
                        self.model.auto_launch_countdown = Some(3);
                        unsafe {
                            let _ = SetTimer(self.hwnd, TIMER_COUNTDOWN, 1000, None);
                        }
                    }
                }
                WorkerMsg::UacCancelled { message } => {
                    self.worker_running = false;
                    self.model.waiting_uac = false;
                    self.model.uac_cancelled = true;
                    self.model.status_line = "Запрос прав администратора отменён".to_string();
                    self.model.push_log(&message);
                    self.final_exit_code = 1223;
                }
                WorkerMsg::Failed { title, message } => {
                    self.worker_running = false;
                    self.model.waiting_uac = false;
                    self.model.uac_cancelled = false;
                    self.model.screen = WizardScreen::Error;
                    self.model.error_title = title;
                    self.model.error_message = message.clone();
                    self.model.push_log(&message);
                    self.final_exit_code = 1;
                    self.sync_window_title();
                }
            }
        }
        self.sync_timers();
        self.invalidate();
    }

    fn handle_action(&mut self, action: WizardAction) {
        self.cancel_countdown();
        match action {
            WizardAction::TitleDrag => {
                self.pending = Some(DeferredAction::TitleDrag);
            }
            WizardAction::WinMinimize => {
                self.pending = Some(DeferredAction::Minimize);
            }
            WizardAction::WinClose | WizardAction::FinishClose => {
                if !self.worker_running || self.model.uac_cancelled {
                    self.pending = Some(DeferredAction::DestroySelf);
                }
            }
            WizardAction::ToggleDesktopShortcut => {
                self.model.options.desktop_shortcut = !self.model.options.desktop_shortcut;
                self.invalidate();
            }
            WizardAction::ToggleAutostart => {
                self.model.options.autostart = !self.model.options.autostart;
                self.invalidate();
            }
            WizardAction::ToggleLaunchAfter => {
                self.model.options.launch_after = !self.model.options.launch_after;
                self.invalidate();
            }
            WizardAction::SelectMaintUpdate => {
                self.model.maintenance_choice = MaintenanceChoice::UpdateOrReinstall;
                self.sync_timers();
                self.invalidate();
            }
            WizardAction::SelectMaintUninstall => {
                self.model.maintenance_choice = MaintenanceChoice::Uninstall;
                self.sync_timers();
                self.invalidate();
            }
            WizardAction::StartPrimary => {
                if self.model.preview_mode {
                    return;
                }
                match self.model.screen {
                    WizardScreen::Install => {
                        let op = self.model.operation;
                        self.start_operation(op);
                    }
                    WizardScreen::Maintenance => match self.model.maintenance_choice {
                        MaintenanceChoice::UpdateOrReinstall => {
                            let op = if self.model.has_local_payload {
                                OperationKind::InstallOffline
                            } else {
                                OperationKind::UpdateOnline
                            };
                            self.start_operation(op);
                        }
                        MaintenanceChoice::Uninstall => {
                            if !self.model.relocated_temp {
                                if let Ok(cur) = std::env::current_exe() {
                                    if is_path_inside_dir(&cur, &self.model.base_dir) {
                                        self.pending =
                                            Some(DeferredAction::RelocateUninstallAndQuit(
                                                self.model.base_dir.clone(),
                                            ));
                                        return;
                                    }
                                }
                            }
                            self.model.screen = WizardScreen::UninstallConfirm;
                            self.model.operation = OperationKind::Uninstall;
                            self.sync_window_title();
                            self.invalidate();
                        }
                    },
                    _ => {}
                }
            }
            WizardAction::CancelUninstall => {
                if self.model.is_installed && !self.model.relocated_temp {
                    self.model.screen = WizardScreen::Maintenance;
                    self.sync_window_title();
                    self.invalidate();
                } else {
                    self.pending = Some(DeferredAction::DestroySelf);
                }
            }
            WizardAction::ConfirmUninstall => {
                if self.model.preview_mode {
                    return;
                }
                if !self.model.relocated_temp {
                    if let Ok(cur) = std::env::current_exe() {
                        if is_path_inside_dir(&cur, &self.model.base_dir) {
                            self.pending = Some(DeferredAction::RelocateUninstallAndQuit(
                                self.model.base_dir.clone(),
                            ));
                            return;
                        }
                    }
                }
                self.start_operation(OperationKind::Uninstall);
            }
            WizardAction::ToggleDetails => {
                self.model.details_expanded = !self.model.details_expanded;
                self.invalidate();
            }
            WizardAction::RetryOperation => {
                if self.model.preview_mode {
                    return;
                }
                let op = self.model.operation;
                self.start_operation(op);
            }
            WizardAction::BackToStart => {
                self.model.uac_cancelled = false;
                self.model.waiting_uac = false;
                self.model.screen = match self.model.operation {
                    OperationKind::Uninstall => WizardScreen::UninstallConfirm,
                    _ if self.model.is_installed => WizardScreen::Maintenance,
                    _ => WizardScreen::Install,
                };
                self.sync_window_title();
                self.sync_timers();
                self.invalidate();
            }
            WizardAction::CopyLog => {
                let text = self.model.copyable_log_text();
                if copy_clipboard_text(&text).is_ok() {
                    self.model.copy_log_flash = true;
                    unsafe {
                        let _ = SetTimer(self.hwnd, TIMER_FLASH, 1800, None);
                    }
                    self.invalidate();
                }
            }
            WizardAction::LaunchAndClose => {
                if self.model.preview_mode {
                    self.pending = Some(DeferredAction::DestroySelf);
                } else {
                    self.pending = Some(DeferredAction::LaunchAppAndClose(
                        self.model.base_dir.clone(),
                    ));
                }
            }
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<WizardAction> {
        for h in self.hits.iter().rev() {
            if h.enabled && h.rect.contains(x, y) {
                return Some(h.action);
            }
        }
        None
    }

    fn paint_now(&mut self) -> bool {
        if self.minimized {
            return false;
        }
        if let Ok(out) = self.renderer.paint(
            self.hwnd,
            self.px_w,
            self.px_h,
            self.width_dip,
            self.height_dip,
            &self.model,
            self.hovered,
            self.pressed,
        ) {
            self.hits = out.hits;
            self.log_area_rect = out.log_area_rect;
            self.log_max_visible = out.log_max_visible.max(1);
            if !self.first_frame_logged {
                self.first_frame_logged = true;
                if let Some(p) = &self.perf_log {
                    let ms = self.started_at.elapsed().as_millis();
                    let _ = fs::write(p, format!("FIRST_FRAME_MS={ms}\r\n"));
                }
            }
            return out.needs_recreate;
        }
        false
    }
}

fn dip_from_lparam(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(1.0);
    (x / scale, y / scale)
}

unsafe fn run_deferred(hwnd: HWND, cell: &RefCell<WindowState>, mut next: Option<DeferredAction>) {
    if let Some(act) = next.take() {
        match act {
            DeferredAction::TitleDrag => {
                let _ = ReleaseCapture();
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
            DeferredAction::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            DeferredAction::MoveResize(rc) => {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rc.left,
                    rc.top,
                    rc.right - rc.left,
                    rc.bottom - rc.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            DeferredAction::DestroySelf => {
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
            DeferredAction::LaunchAppAndClose(base_dir) => {
                let gui_exe = base_dir.join("UnityMeshVPN.exe");
                if gui_exe.is_file() {
                    let _ = Command::new(&gui_exe).current_dir(&base_dir).spawn();
                }
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
            DeferredAction::RelocateUninstallAndQuit(base_dir) => {
                let args = vec![
                    "uninstall".to_string(),
                    "--base-dir".to_string(),
                    base_dir.to_string_lossy().to_string(),
                ];
                match relocate_to_temp_and_relaunch(&base_dir, &args) {
                    Ok(_) => {
                        let _ = DestroyWindow(hwnd);
                        PostQuitMessage(0);
                    }
                    Err(e) => {
                        if let Ok(mut st) = cell.try_borrow_mut() {
                            st.model.screen = WizardScreen::Error;
                            st.model.error_title = "Не удалось подготовить удаление".to_string();
                            st.model.error_message = e.clone();
                            st.model.push_log(&e);
                            st.final_exit_code = 1;
                            st.sync_window_title();
                            st.invalidate();
                        }
                    }
                }
            }
        }
    }
}

unsafe extern "system" fn setup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<WindowState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;

    let mut deferred: Option<DeferredAction> = None;
    let res = match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let mut needs_recreate = false;
            if let Ok(mut st) = cell.try_borrow_mut() {
                needs_recreate = st.paint_now();
            }
            let _ = EndPaint(hwnd, &ps);
            if needs_recreate {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if wparam.0 as u32 == SIZE_MINIMIZED {
                    st.minimized = true;
                    st.renderer.discard_device_resources();
                    st.sync_timers();
                } else {
                    st.minimized = false;
                    let w = (lparam.0 & 0xFFFF) as u32;
                    let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                    if w > 0 && h > 0 {
                        st.px_w = w;
                        st.px_h = h;
                        let scale = (st.dpi / 96.0).max(1.0);
                        st.width_dip = w as f32 / scale;
                        st.height_dip = h as f32 / scale;
                        st.renderer.resize(w, h);
                    }
                    st.sync_timers();
                    st.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            let suggested = *(lparam.0 as *const RECT);
            if let Ok(mut st) = cell.try_borrow_mut() {
                let dpi = new_dpi.max(96) as f32;
                st.dpi = dpi;
                st.renderer.set_dpi(dpi);
                st.pending = Some(DeferredAction::MoveResize(suggested));
                deferred = st.pending.take();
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
                let nh = st.hit_test(x, y);
                if nh != st.hovered {
                    st.hovered = nh;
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
                let hit = st.hit_test(x, y);
                if hit == Some(WizardAction::TitleDrag) {
                    st.pending = Some(DeferredAction::TitleDrag);
                    deferred = st.pending.take();
                } else {
                    st.pressed = hit;
                    st.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                let was_pressed = st.pressed.take();
                let cur_hit = st.hit_test(x, y);
                if let Some(act) = was_pressed {
                    if cur_hit == Some(act) {
                        st.handle_action(act);
                        deferred = st.pending.take();
                    }
                }
                st.invalidate();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                if st.log_area_rect.is_some() && !st.model.log_lines.is_empty() {
                    let max_s = st
                        .model
                        .log_lines
                        .len()
                        .saturating_sub(st.log_max_visible.max(1));
                    let cur = st.model.log_scroll.min(max_s);
                    if delta > 0 {
                        st.model.log_scroll = cur.saturating_sub(2);
                    } else {
                        st.model.log_scroll = (cur + 2).min(max_s);
                    }
                    st.invalidate();
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let vk = wparam.0 as u16;
                if vk == VK_RETURN.0 {
                    match st.model.screen {
                        WizardScreen::Install | WizardScreen::Maintenance => {
                            st.handle_action(WizardAction::StartPrimary);
                        }
                        WizardScreen::Progress if st.model.uac_cancelled => {
                            st.handle_action(WizardAction::RetryOperation);
                        }
                        WizardScreen::Error => {
                            st.handle_action(WizardAction::RetryOperation);
                        }
                        WizardScreen::Done => {
                            let can_launch = matches!(
                                st.model.done_variant,
                                DoneVariant::Installed
                                    | DoneVariant::UpdatedHotUi
                                    | DoneVariant::UpdatedFull
                            );
                            st.handle_action(if can_launch {
                                WizardAction::LaunchAndClose
                            } else {
                                WizardAction::FinishClose
                            });
                        }
                        _ => {}
                    }
                    deferred = st.pending.take();
                } else if vk == VK_ESCAPE.0 && (!st.worker_running || st.model.uac_cancelled) {
                    if st.model.screen == WizardScreen::UninstallConfirm {
                        st.handle_action(WizardAction::CancelUninstall);
                    } else {
                        st.handle_action(WizardAction::WinClose);
                    }
                    deferred = st.pending.take();
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                match wparam.0 {
                    TIMER_ANIM => {
                        let dt = st.last_anim_tick.elapsed().as_secs_f32();
                        st.last_anim_tick = Instant::now();
                        if st.model.tick_anim(dt) {
                            st.invalidate();
                        }
                        st.sync_timers();
                    }
                    TIMER_FLASH => {
                        let _ = KillTimer(hwnd, TIMER_FLASH);
                        st.model.copy_log_flash = false;
                        st.invalidate();
                    }
                    TIMER_COUNTDOWN => {
                        if let Some(sec) = st.model.auto_launch_countdown {
                            if sec <= 1 {
                                let _ = KillTimer(hwnd, TIMER_COUNTDOWN);
                                st.model.auto_launch_countdown = None;
                                st.pending = Some(DeferredAction::LaunchAppAndClose(
                                    st.model.base_dir.clone(),
                                ));
                                deferred = st.pending.take();
                            } else {
                                st.model.auto_launch_countdown = Some(sec - 1);
                                st.invalidate();
                            }
                        } else {
                            let _ = KillTimer(hwnd, TIMER_COUNTDOWN);
                        }
                    }
                    TIMER_AUTO_START => {
                        let _ = KillTimer(hwnd, TIMER_AUTO_START);
                        if !st.worker_running && !st.model.preview_mode {
                            st.start_operation(OperationKind::UpdateOnline);
                        }
                    }
                    TIMER_AUTO_EXIT => {
                        let _ = KillTimer(hwnd, TIMER_AUTO_EXIT);
                        st.pending = Some(DeferredAction::DestroySelf);
                        deferred = st.pending.take();
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_APP_WORKER => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.process_worker_messages();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if !st.worker_running || st.model.uac_cancelled {
                    st.pending = Some(DeferredAction::DestroySelf);
                    deferred = st.pending.take();
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_ANIM);
            let _ = KillTimer(hwnd, TIMER_FLASH);
            let _ = KillTimer(hwnd, TIMER_COUNTDOWN);
            let _ = KillTimer(hwnd, TIMER_AUTO_EXIT);
            let _ = KillTimer(hwnd, TIMER_AUTO_START);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    };

    if deferred.is_some() {
        run_deferred(hwnd, cell, deferred);
    }
    res
}

pub fn run_wizard_window(model: WizardModel, cfg: WindowLaunchConfig) -> Result<i32, String> {
    let started_at = Instant::now();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW: {e}"))?
        .into();

    let class_w = to_wide_nul("UnityMeshSetup_D2D_Window");
    let title_w = to_wide_nul(model.window_title());

    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(setup_wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: PCWSTR(class_w.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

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
    let init_h = WIN_HEIGHT_DIP as i32;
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

    // Native Win11 rounded corners (zero blur/Acrylic overhead)
    let corner_pref = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&corner_pref) as u32,
        );
    }

    // Embedded app.ico resource ID 1 (G25: without_provenance(1), never dangling::<u16>())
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

    let renderer = SetupRenderer::new(dpi)?;
    let (tx, rx) = mpsc::channel();

    let state = Box::new(RefCell::new(WindowState {
        hwnd,
        renderer,
        model,
        tx,
        rx,
        dpi,
        width_dip: px_w as f32 / scale,
        height_dip: px_h as f32 / scale,
        px_w,
        px_h,
        minimized: false,
        worker_running: false,
        hits: Vec::new(),
        log_area_rect: None,
        log_max_visible: 6,
        hovered: None,
        pressed: None,
        mouse_tracking: false,
        anim_timer_running: false,
        last_anim_tick: Instant::now(),
        started_at,
        first_frame_logged: false,
        perf_log: cfg.perf_log,
        pending: None,
        final_exit_code: 0,
    }));

    unsafe {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            state.as_ref() as *const RefCell<WindowState> as isize,
        );
        if cfg.auto_start_update {
            let _ = SetTimer(hwnd, TIMER_AUTO_START, 120, None);
        }
        if let Some(ms) = cfg.auto_exit_ms {
            let _ = SetTimer(hwnd, TIMER_AUTO_EXIT, ms.max(50), None);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
    }

    {
        if let Ok(mut st) = state.try_borrow_mut() {
            st.sync_timers();
        }
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0).0 } > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let exit_code = state.borrow().final_exit_code;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    Ok(exit_code)
}

fn copy_clipboard_text(text: &str) -> Result<(), String> {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * 2;
    for attempt in 0..8 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(25));
        }
        if unsafe { OpenClipboard(HWND::default()) }.is_err() {
            continue;
        }
        let mut transferred = false;
        if let Ok(h) = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) } {
            let ptr = unsafe { GlobalLock(h) };
            if !ptr.is_null() {
                unsafe {
                    std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr as *mut u16, utf16.len());
                    let _ = GlobalUnlock(h);
                    let _ = EmptyClipboard();
                    if SetClipboardData(CF_UNICODETEXT, HANDLE(h.0)).is_ok() {
                        transferred = true;
                    }
                }
            }
            if !transferred {
                unsafe {
                    let _ = GlobalFree(HGLOBAL(h.0));
                }
            }
        }
        unsafe {
            let _ = CloseClipboard();
        }
        if transferred {
            return Ok(());
        }
    }
    Err("Не удалось открыть буфер обмена".to_string())
}

#[allow(dead_code)]
fn _keep_path_import(_: &Path) {}
