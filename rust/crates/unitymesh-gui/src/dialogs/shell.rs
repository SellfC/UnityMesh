use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, GetDC, GetMonitorInfoW,
    GetTextMetricsW, InvalidateRect, MonitorFromWindow, ReleaseDC, ScreenToClient, SelectObject,
    SetBkColor, SetTextColor, UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, HBRUSH, HDC, HFONT, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TEXTMETRICW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, ReleaseCapture, SetActiveWindow,
    SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE,
    VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics,
    GetWindowRect, IsChild, IsWindow, IsWindowVisible, KillTimer, LoadCursorW, LoadImageW,
    MoveWindow, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    SystemParametersInfoW, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, GWLP_USERDATA, HMENU, HTCAPTION, IDC_ARROW,
    IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_NULL, WM_SETFONT, WM_SETICON, WM_USER, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::theme::{
    ColorRgba, RectF, COL_AMBER, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD,
    COL_BG_CARD_ALT, COL_BG_HOVER, COL_BG_INPUT, COL_BG_POPOVER, COL_BG_ROOT, COL_BORDER_BTN,
    COL_BORDER_HAIR, COL_BORDER_POPOVER, COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG,
    COL_DANGER_BORDER, COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_TEXT_DIM,
    COL_TEXT_MUTED, COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use crate::win_helpers::to_wide_nul;

pub const WM_DLG_ASYNC: u32 = WM_USER + 200;
pub const WM_DLG_ESCAPE: u32 = WM_USER + 201;
pub const WM_DLG_ENTER: u32 = WM_USER + 202;
pub const WM_DLG_EDIT_SCROLL: u32 = WM_USER + 203;
pub const TIMER_PREVIEW_EXIT: usize = 799;

pub const EM_SETSEL_MSG: u32 = 0x00B1;
pub const EM_GETRECT_MSG: u32 = 0x00B2;
pub const EM_LINESCROLL_MSG: u32 = 0x00B6;
pub const EM_GETLINECOUNT_MSG: u32 = 0x00BA;
pub const EM_GETFIRSTVISIBLELINE_MSG: u32 = 0x00CE;
pub const EM_SETCUEBANNER_MSG: u32 = 0x1501;
const MK_LBUTTON_FLAG: usize = 0x0001;

pub const HEADER_HEIGHT_DIP: f32 = 44.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnTone {
    Primary,
    Secondary,
    Danger,
    Amber,
    ChipActive,
    ChipInactive,
    Ghost,
}

#[derive(Debug, Clone, Copy)]
pub struct HitRect<A: Copy + PartialEq> {
    pub rect: RectF,
    pub action: A,
    pub enabled: bool,
}

pub fn hit_test_list<A: Copy + PartialEq>(
    hits: &[HitRect<A>],
    x: f32,
    y: f32,
) -> Option<(A, bool)> {
    for h in hits.iter().rev() {
        if h.rect.contains(x, y) {
            return Some((h.action, h.enabled));
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub struct EditSpec {
    pub hwnd: HWND,
    pub outer_rect: RectF,
    pub multiline: bool,
    pub left_inset: f32,
}

impl EditSpec {
    pub fn inner_px_rect(&self, dpi: f32, line_h_px: i32) -> (i32, i32, i32, i32) {
        let scale = (dpi / 96.0).max(1.0);
        let lh = line_h_px.max(12);
        let outer_top = (self.outer_rect.y * scale).round() as i32;
        let outer_h = (self.outer_rect.h * scale).round() as i32;
        if self.multiline {
            let x = ((self.outer_rect.x + self.left_inset) * scale).round() as i32;
            let w = ((self.outer_rect.w - self.left_inset - 14.0).max(20.0) * scale).round() as i32;
            let avail_h = ((self.outer_rect.h - 12.0).max(18.0) * scale).round() as i32;
            // Snap multiline EDIT height to an exact multiple of tmHeight so Windows never paints
            // a half-clipped partial line of text at the bottom edge at any DPI.
            let whole_lines = (avail_h / lh).max(1);
            let h = whole_lines * lh;
            let y = outer_top + ((outer_h - h) / 2).max(2);
            (x, y, w, h)
        } else {
            let x = ((self.outer_rect.x + self.left_inset) * scale).round() as i32;
            let w = ((self.outer_rect.w - self.left_inset - 12.0).max(20.0) * scale).round() as i32;
            let h = (lh + 2).min((outer_h - 4).max(lh));
            let y = outer_top + ((outer_h - h) / 2).max(2);
            (x, y, w, h)
        }
    }

    pub fn scrollbar_track_dip(&self) -> RectF {
        RectF::new(
            self.outer_rect.right() - 11.0,
            self.outer_rect.y + 5.0,
            8.0,
            (self.outer_rect.h - 10.0).max(10.0),
        )
    }
}

pub enum DeferredShellOp {
    TitleDrag,
    MoveResize(RECT),
    SetEditText(HWND, String),
    SetEditsVisible(Vec<(HWND, bool)>),
    FocusEdit(HWND),
    FocusDialog,
    ScrollEditLines(HWND, isize),
    SetMouseCapture(bool),
    RepositionEdits {
        specs: Vec<EditSpec>,
        dpi: f32,
        new_font: HFONT,
        old_font_to_delete: HFONT,
    },
}

pub unsafe fn run_deferred_shell_ops(hwnd: HWND, ops: Vec<DeferredShellOp>) {
    for op in ops {
        match op {
            DeferredShellOp::TitleDrag => {
                let _ = ReleaseCapture();
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
            DeferredShellOp::MoveResize(rc) => {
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
            DeferredShellOp::SetEditText(hw, txt) => {
                if !hw.0.is_null() && IsWindow(hw).as_bool() {
                    let w = to_wide_nul(&txt);
                    let _ = SetWindowTextW(hw, PCWSTR(w.as_ptr()));
                }
            }
            DeferredShellOp::SetEditsVisible(items) => {
                let focused = GetFocus();
                for (hw, vis) in items {
                    if !hw.0.is_null() && IsWindow(hw).as_bool() {
                        // Never leave keyboard focus at NULL when hiding the focused child EDIT
                        // (otherwise Esc/Tab stop reaching the modal dialog message loop).
                        if !vis && focused == hw {
                            let _ = SetFocus(hwnd);
                        }
                        let _ = ShowWindow(hw, if vis { SW_SHOW } else { SW_HIDE });
                    }
                }
            }
            DeferredShellOp::FocusEdit(hw) => {
                if !hw.0.is_null() && IsWindow(hw).as_bool() && IsWindowVisible(hw).as_bool() {
                    let _ = SetFocus(hw);
                }
            }
            DeferredShellOp::FocusDialog => {
                if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
                    let _ = SetFocus(hwnd);
                }
            }
            DeferredShellOp::ScrollEditLines(hw, delta) => {
                if delta != 0 && !hw.0.is_null() && IsWindow(hw).as_bool() {
                    SendMessageW(hw, EM_LINESCROLL_MSG, WPARAM(0), LPARAM(delta));
                }
            }
            DeferredShellOp::SetMouseCapture(cap) => {
                if cap {
                    let _ = SetCapture(hwnd);
                } else {
                    let _ = ReleaseCapture();
                }
            }
            DeferredShellOp::RepositionEdits {
                specs,
                dpi,
                new_font,
                old_font_to_delete,
            } => {
                let line_h_px = measure_hfont_line_height_px(hwnd, new_font, dpi);
                for sp in specs {
                    if !sp.hwnd.0.is_null() && IsWindow(sp.hwnd).as_bool() {
                        if !new_font.0.is_null() {
                            SendMessageW(
                                sp.hwnd,
                                WM_SETFONT,
                                WPARAM(new_font.0 as usize),
                                LPARAM(0),
                            );
                        }
                        let (x, y, w, h) = sp.inner_px_rect(dpi, line_h_px);
                        let _ = MoveWindow(sp.hwnd, x, y, w, h, true);
                    }
                }
                // Delete the old HFONT strictly AFTER every child EDIT holds `new_font`.
                if !old_font_to_delete.0.is_null() && old_font_to_delete != new_font {
                    let _ = DeleteObject(old_font_to_delete);
                }
            }
        }
    }
}

/// Lock-free outer context stored in `GWLP_USERDATA` for every modal dialog.
/// Keeping `done`, `edit_bg_brush`, and `timer_ids` outside `RefCell<S>` guarantees:
/// - `WM_CLOSE` / `WM_DESTROY` ALWAYS terminate the modal loop and stop timers even under re-entrancy.
/// - `WM_CTLCOLOREDIT` ALWAYS paints dark input colors without touching `RefCell`.
pub struct ModalWindowCtx<S> {
    pub state: RefCell<S>,
    pub done: Arc<AtomicBool>,
    pub edit_bg_brush: HBRUSH,
    pub edit_font: RefCell<HFONT>,
    pub timer_ids: &'static [usize],
}

impl<S> ModalWindowCtx<S> {
    pub fn new(state: S, done: Arc<AtomicBool>, dpi: f32, timer_ids: &'static [usize]) -> Self {
        Self::new_with_font(state, done, create_edit_hfont(dpi), timer_ids)
    }

    pub fn new_with_font(
        state: S,
        done: Arc<AtomicBool>,
        edit_font: HFONT,
        timer_ids: &'static [usize],
    ) -> Self {
        let edit_bg_brush =
            unsafe { CreateSolidBrush(COLORREF(ColorRgba::from_argb(COL_BG_INPUT).to_colorref())) };
        Self {
            state: RefCell::new(state),
            done,
            edit_bg_brush,
            edit_font: RefCell::new(edit_font),
            timer_ids,
        }
    }

    pub fn signal_done(&self, hwnd: HWND) {
        self.done.store(true, Ordering::Release);
        unsafe {
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        }
    }

    pub fn kill_all_timers(&self, hwnd: HWND) {
        unsafe {
            for &id in self.timer_ids {
                let _ = KillTimer(hwnd, id);
            }
            let _ = KillTimer(hwnd, TIMER_PREVIEW_EXIT);
        }
    }

    pub fn handle_ctlcolor_edit(&self, wparam: WPARAM) -> LRESULT {
        let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
        unsafe {
            SetTextColor(
                hdc,
                COLORREF(ColorRgba::from_argb(COL_TEXT_PRIMARY).to_colorref()),
            );
            SetBkColor(
                hdc,
                COLORREF(ColorRgba::from_argb(COL_BG_INPUT).to_colorref()),
            );
        }
        LRESULT(self.edit_bg_brush.0 as isize)
    }

    /// Creates a DPI-scaled edit HFONT and swaps it into `self.edit_font`, returning
    /// `(new_font, old_font)`. Caller MUST pass `old_font` to `DeferredShellOp::RepositionEdits`
    /// so it is only deleted AFTER all child EDIT controls receive `WM_SETFONT(new_font)`.
    pub fn replace_font_for_dpi(&self, dpi: f32) -> (HFONT, HFONT) {
        let new_font = create_edit_hfont(dpi);
        if let Ok(mut guard) = self.edit_font.try_borrow_mut() {
            let old = *guard;
            *guard = new_font;
            (new_font, old)
        } else {
            if !new_font.0.is_null() {
                unsafe {
                    let _ = DeleteObject(new_font);
                }
            }
            (HFONT::default(), HFONT::default())
        }
    }

    pub fn current_font(&self) -> HFONT {
        self.edit_font.try_borrow().map(|f| *f).unwrap_or_default()
    }
}

impl<S> Drop for ModalWindowCtx<S> {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_bg_brush.0.is_null() {
                let _ = DeleteObject(self.edit_bg_brush);
            }
            if let Ok(mut f) = self.edit_font.try_borrow_mut() {
                if !f.0.is_null() {
                    let _ = DeleteObject(*f);
                    *f = HFONT::default();
                }
            }
        }
    }
}

pub fn create_edit_hfont(dpi: f32) -> HFONT {
    let scale = (dpi / 96.0).max(1.0);
    // Match DirectWrite `body` (11.8–12.0 DIP): negative GDI lfHeight is em-height in device px.
    let h = -(12.2 * scale).round() as i32;
    let face = to_wide_nul("Segoe UI");
    unsafe {
        CreateFontW(
            h,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face.as_ptr()),
        )
    }
}

pub fn measure_hfont_line_height_px(hwnd: HWND, font: HFONT, dpi: f32) -> i32 {
    let scale = (dpi / 96.0).max(1.0);
    let fallback = (16.0 * scale).round().max(12.0) as i32;
    unsafe {
        let hdc = GetDC(hwnd);
        if hdc.is_invalid() || hdc.0.is_null() {
            return fallback;
        }
        let old = if !font.0.is_null() {
            Some(SelectObject(hdc, font))
        } else {
            None
        };
        let mut tm = TEXTMETRICW::default();
        let ok = GetTextMetricsW(hdc, &mut tm).as_bool();
        if let Some(prev) = old {
            SelectObject(hdc, prev);
        }
        let _ = ReleaseDC(hwnd, hdc);
        if ok && tm.tmHeight > 0 {
            tm.tmHeight
        } else {
            fallback
        }
    }
}

/// RAII guard that disables the owner window while a modal is active and guarantees
/// re-enabling and restoring activation even on early return or unwind.
pub struct OwnerEnableGuard {
    owner: HWND,
    active: bool,
}

impl OwnerEnableGuard {
    pub fn new(owner: HWND) -> Self {
        let valid =
            !owner.is_invalid() && !owner.0.is_null() && unsafe { IsWindow(owner).as_bool() };
        if valid {
            unsafe {
                let _ = EnableWindow(owner, false);
            }
        }
        Self {
            owner,
            active: valid,
        }
    }

    pub fn restore(&mut self) {
        if self.active {
            self.active = false;
            unsafe {
                if IsWindow(self.owner).as_bool() {
                    let _ = EnableWindow(self.owner, true);
                    let _ = SetActiveWindow(self.owner);
                    let _ = SetForegroundWindow(self.owner);
                }
            }
        }
    }
}

impl Drop for OwnerEnableGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

pub struct PreviewConfig {
    pub auto_exit_ms: Option<u32>,
    pub perf_log: Option<PathBuf>,
}

pub fn create_frameless_modal(
    owner: HWND,
    class_name: &str,
    title: &str,
    width_dip: f32,
    height_dip: f32,
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) -> Result<(HWND, f32, u32, u32), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW: {e}"))?
        .into();
    let cls_w = to_wide_nul(class_name);
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        hbrBackground: HBRUSH::default(),
        lpszClassName: PCWSTR(cls_w.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let owner_valid =
        !owner.is_invalid() && !owner.0.is_null() && unsafe { IsWindow(owner).as_bool() };
    let initial_dpi = if owner_valid {
        unsafe { GetDpiForWindow(owner) }.max(96) as f32
    } else {
        96.0
    };
    let init_scale = initial_dpi / 96.0;
    let init_w = (width_dip * init_scale).round() as i32;
    let init_h = (height_dip * init_scale).round() as i32;

    let title_w = to_wide_nul(title);
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_SYSMENU | WS_CLIPCHILDREN,
            0,
            0,
            init_w,
            init_h,
            if owner_valid { owner } else { HWND::default() },
            None,
            hinst,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW modal: {e}"))?;

    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
    let scale = dpi / 96.0;
    let work = monitor_work_area(if owner_valid { owner } else { hwnd });
    let max_w = (work.right - work.left - 24).max(320);
    let max_h = (work.bottom - work.top - 24).max(260);
    let w_px = ((width_dip * scale).round() as i32).min(max_w);
    let h_px = ((height_dip * scale).round() as i32).min(max_h);

    let mut owner_rc = RECT::default();
    let (x, y) = if owner_valid && unsafe { GetWindowRect(owner, &mut owner_rc).is_ok() } {
        let cx = owner_rc.left + ((owner_rc.right - owner_rc.left) - w_px) / 2;
        let cy = owner_rc.top + ((owner_rc.bottom - owner_rc.top) - h_px) / 2;
        (
            cx.clamp(work.left + 12, (work.right - w_px - 12).max(work.left + 12)),
            cy.clamp(work.top + 12, (work.bottom - h_px - 12).max(work.top + 12)),
        )
    } else {
        let cx = work.left + ((work.right - work.left) - w_px) / 2;
        let cy = work.top + ((work.bottom - work.top) - h_px) / 2;
        (cx, cy)
    };

    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w_px, h_px, SWP_NOZORDER | SWP_NOACTIVATE);
    }

    let corner_pref = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&corner_pref) as u32,
        );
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

    Ok((hwnd, dpi, px_w, px_h))
}

fn monitor_work_area(hwnd: HWND) -> RECT {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_invalid() && !hmon.0.is_null() {
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool()
                && mi.rcWork.right > mi.rcWork.left
                && mi.rcWork.bottom > mi.rcWork.top
            {
                return mi.rcWork;
            }
        }
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        if work.right > work.left && work.bottom > work.top {
            work
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN).max(800),
                bottom: GetSystemMetrics(SM_CYSCREEN).max(600),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn create_dark_edit(
    parent: HWND,
    spec_outer: RectF,
    initial_text: &str,
    placeholder: &str,
    multiline: bool,
    left_inset: f32,
    id: usize,
    font: HFONT,
    dpi: f32,
) -> (HWND, EditSpec) {
    let mut style = WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0;
    if multiline {
        style |= ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | ES_WANTRETURN as u32;
    } else {
        style |= ES_AUTOHSCROLL as u32;
    }
    let spec = EditSpec {
        hwnd: HWND::default(),
        outer_rect: spec_outer,
        multiline,
        left_inset,
    };
    let line_h_px = measure_hfont_line_height_px(parent, font, dpi);
    let (ix, iy, iw, ih) = spec.inner_px_rect(dpi, line_h_px);
    let cls_w = to_wide_nul("EDIT");
    let txt_w = to_wide_nul(initial_text);
    let hw = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(txt_w.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style),
            ix,
            iy,
            iw,
            ih,
            parent,
            HMENU(id as *mut core::ffi::c_void),
            None,
            None,
        )
    }
    .unwrap_or_default();
    if !hw.0.is_null() {
        unsafe {
            SendMessageW(hw, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            if !multiline && !placeholder.is_empty() {
                let cue = to_wide_nul(placeholder);
                SendMessageW(
                    hw,
                    EM_SETCUEBANNER_MSG,
                    WPARAM(1),
                    LPARAM(cue.as_ptr() as isize),
                );
            }
        }
    }
    (hw, EditSpec { hwnd: hw, ..spec })
}

pub fn get_edit_text(hwnd: HWND) -> String {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
            return String::new();
        }
        let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 2];
        let n = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

pub fn query_edit_scroll_metrics(spec: &EditSpec, dpi: f32, font: HFONT) -> (usize, usize, usize) {
    if !spec.multiline || spec.hwnd.0.is_null() {
        return (0, 1, 1);
    }
    unsafe {
        if !IsWindow(spec.hwnd).as_bool() {
            return (0, 1, 1);
        }
        let line_h_px = measure_hfont_line_height_px(spec.hwnd, font, dpi).max(12);
        let mut rc = RECT::default();
        SendMessageW(
            spec.hwnd,
            EM_GETRECT_MSG,
            WPARAM(0),
            LPARAM(&mut rc as *mut RECT as isize),
        );
        let mut rect_h = rc.bottom - rc.top;
        if rect_h <= 0 {
            let mut cr = RECT::default();
            if GetClientRect(spec.hwnd, &mut cr).is_ok() {
                rect_h = cr.bottom - cr.top;
            }
        }
        let vis_lines = if rect_h > 0 {
            (rect_h / line_h_px).max(1) as usize
        } else {
            let (_, _, _, ih) = spec.inner_px_rect(dpi, line_h_px);
            (ih / line_h_px).max(1) as usize
        };
        let first = SendMessageW(spec.hwnd, EM_GETFIRSTVISIBLELINE_MSG, WPARAM(0), LPARAM(0))
            .0
            .max(0) as usize;
        let total = SendMessageW(spec.hwnd, EM_GETLINECOUNT_MSG, WPARAM(0), LPARAM(0))
            .0
            .max(1) as usize;
        (first, vis_lines, total)
    }
}

pub fn dip_from_lparam(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(1.0);
    (x / scale, y / scale)
}

pub fn invalidate_hwnd(hwnd: HWND) {
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

pub fn ensure_mouse_tracking(hwnd: HWND, tracking: &mut bool) {
    if !*tracking {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
        *tracking = true;
    }
}

pub fn set_hand_cursor(hand: bool) {
    unsafe {
        if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
            SetCursor(cur);
        }
    }
}

pub fn is_shift_down() -> bool {
    unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn is_ctrl_down() -> bool {
    unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn handle_fallback_paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    unsafe {
        let _ = BeginPaint(hwnd, &mut ps);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// Runs a rock-solid modal message loop with:
/// - RAII `OwnerEnableGuard` (owner is ALWAYS re-enabled + activated strictly BEFORE `DestroyWindow(dlg)`)
/// - `IsWindow(dlg)` safety check in loop condition
/// - Unified `Esc`, `Tab`/`Shift+Tab`, `Enter`, `Ctrl+A`, and cursor-aware `WM_MOUSEWHEEL` routing
pub fn run_modal_loop(
    owner: HWND,
    dlg: HWND,
    done_flag: &AtomicBool,
    edits: &[EditSpec],
    preview_auto_exit_ms: Option<u32>,
) {
    let mut owner_guard = OwnerEnableGuard::new(owner);
    unsafe {
        if let Some(ms) = preview_auto_exit_ms {
            let _ = SetTimer(dlg, TIMER_PREVIEW_EXIT, ms.max(50), None);
        }
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = UpdateWindow(dlg);
        let _ = SetForegroundWindow(dlg);
    }

    let mut msg = MSG::default();
    let mut saw_quit: Option<i32> = None;
    let mut tracked_multiline: Vec<(HWND, isize)> = edits
        .iter()
        .filter(|e| e.multiline && !e.hwnd.0.is_null())
        .map(|e| (e.hwnd, 0))
        .collect();

    while !done_flag.load(Ordering::Acquire) && unsafe { IsWindow(dlg).as_bool() } {
        let rc = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) };
        if rc.0 == 0 {
            saw_quit = Some(msg.wParam.0 as i32);
            break;
        }
        if rc.0 < 0 {
            break;
        }

        let in_dlg = msg.hwnd == dlg || unsafe { IsChild(dlg, msg.hwnd).as_bool() };
        let check_edit_scroll = in_dlg
            && !tracked_multiline.is_empty()
            && (matches!(msg.message, WM_KEYDOWN | WM_KEYUP | WM_LBUTTONUP)
                || (msg.message == WM_MOUSEMOVE && (msg.wParam.0 & MK_LBUTTON_FLAG) != 0))
            && tracked_multiline.iter().any(|(hw, _)| *hw == msg.hwnd);

        if in_dlg {
            match msg.message {
                WM_KEYDOWN => {
                    let vk = msg.wParam.0 as u16;
                    if vk == VK_ESCAPE.0 {
                        unsafe {
                            SendMessageW(dlg, WM_DLG_ESCAPE, WPARAM(0), LPARAM(0));
                        }
                        continue;
                    }
                    if vk == VK_TAB.0 && !edits.is_empty() {
                        cycle_edit_focus(dlg, edits, is_shift_down());
                        continue;
                    }
                    if vk == VK_RETURN.0 {
                        let focused_multiline =
                            edits.iter().any(|e| e.hwnd == msg.hwnd && e.multiline);
                        if !focused_multiline {
                            unsafe {
                                SendMessageW(
                                    dlg,
                                    WM_DLG_ENTER,
                                    WPARAM(msg.hwnd.0 as usize),
                                    LPARAM(0),
                                );
                            }
                            continue;
                        }
                    }
                    if vk == 0x41 && is_ctrl_down() {
                        // Ctrl+A select all inside any child EDIT
                        if edits.iter().any(|e| e.hwnd == msg.hwnd) {
                            unsafe {
                                SendMessageW(msg.hwnd, EM_SETSEL_MSG, WPARAM(0), LPARAM(-1));
                            }
                            continue;
                        }
                    }
                }
                WM_MOUSEWHEEL => {
                    // Route mouse wheel by cursor position so D2D lists scroll even while an EDIT has focus,
                    // and multiline EDITs scroll cleanly with immediate D2D scrollbar sync!
                    let sx = (msg.lParam.0 & 0xFFFF) as i16 as i32;
                    let sy = ((msg.lParam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let mut pt = POINT { x: sx, y: sy };
                    let dpi = unsafe { GetDpiForWindow(dlg) }.max(96) as f32;
                    let scale = dpi / 96.0;
                    let over_multiline = if unsafe { ScreenToClient(dlg, &mut pt).as_bool() } {
                        let dx = pt.x as f32 / scale;
                        let dy = pt.y as f32 / scale;
                        edits
                            .iter()
                            .find(|e| {
                                e.multiline
                                    && e.outer_rect.contains(dx, dy)
                                    && unsafe { IsWindowVisible(e.hwnd).as_bool() }
                            })
                            .map(|e| e.hwnd)
                    } else {
                        None
                    };
                    if let Some(edit_hw) = over_multiline {
                        let delta = ((msg.wParam.0 >> 16) as i16) as isize;
                        let lines = if delta > 0 { -3 } else { 3 };
                        unsafe {
                            SendMessageW(edit_hw, EM_LINESCROLL_MSG, WPARAM(0), LPARAM(lines));
                            let cur = SendMessageW(
                                edit_hw,
                                EM_GETFIRSTVISIBLELINE_MSG,
                                WPARAM(0),
                                LPARAM(0),
                            )
                            .0;
                            if let Some(slot) =
                                tracked_multiline.iter_mut().find(|(hw, _)| *hw == edit_hw)
                            {
                                slot.1 = cur;
                            }
                            SendMessageW(dlg, WM_DLG_EDIT_SCROLL, WPARAM(0), LPARAM(0));
                        }
                        continue;
                    } else if msg.hwnd != dlg {
                        unsafe {
                            SendMessageW(dlg, WM_MOUSEWHEEL, msg.wParam, msg.lParam);
                        }
                        continue;
                    }
                }
                _ => {}
            }
        }

        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if check_edit_scroll {
            if let Some(slot) = tracked_multiline.iter_mut().find(|(hw, _)| *hw == msg.hwnd) {
                let cur = unsafe {
                    if IsWindow(msg.hwnd).as_bool() {
                        SendMessageW(msg.hwnd, EM_GETFIRSTVISIBLELINE_MSG, WPARAM(0), LPARAM(0)).0
                    } else {
                        slot.1
                    }
                };
                if cur != slot.1 {
                    slot.1 = cur;
                    unsafe {
                        if IsWindow(dlg).as_bool() {
                            SendMessageW(dlg, WM_DLG_EDIT_SCROLL, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
        }
    }

    // Re-enable and activate owner STRICTLY BEFORE destroying the owned modal HWND
    // so Windows returns foreground focus to our app instead of an unrelated background window.
    owner_guard.restore();

    unsafe {
        if IsWindow(dlg).as_bool() {
            SetWindowLongPtrW(dlg, GWLP_USERDATA, 0);
            let _ = DestroyWindow(dlg);
        }
    }
    if let Some(code) = saw_quit {
        unsafe {
            PostQuitMessage(code);
        }
    }
}

fn cycle_edit_focus(dlg: HWND, edits: &[EditSpec], reverse: bool) {
    let visible: Vec<HWND> = edits
        .iter()
        .map(|e| e.hwnd)
        .filter(|&hw| unsafe {
            !hw.0.is_null()
                && IsWindow(hw).as_bool()
                && IsWindowVisible(hw).as_bool()
                && IsWindowEnabled(hw).as_bool()
        })
        .collect();
    if visible.is_empty() {
        return;
    }
    let cur = unsafe { GetFocus() };
    let next = if let Some(idx) = visible.iter().position(|&hw| hw == cur) {
        if reverse {
            if idx == 0 {
                visible[visible.len() - 1]
            } else {
                visible[idx - 1]
            }
        } else {
            visible[(idx + 1) % visible.len()]
        }
    } else if reverse {
        visible[visible.len() - 1]
    } else {
        visible[0]
    };
    unsafe {
        let _ = SetFocus(next);
        if edits.iter().any(|e| e.hwnd == next && !e.multiline) {
            SendMessageW(next, EM_SETSEL_MSG, WPARAM(0), LPARAM(-1));
        }
    }
    invalidate_hwnd(dlg);
}

// ============================================================================
// Direct2D + DirectWrite shared renderer for all 5 modal dialogs
// ============================================================================

pub struct DialogTextFormats {
    pub dw: IDWriteFactory,
    pub title: IDWriteTextFormat,
    pub section: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub body_med: IDWriteTextFormat,
    pub body_semi: IDWriteTextFormat,
    pub body_wrap: IDWriteTextFormat,
    pub body_center: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub small_med: IDWriteTextFormat,
    pub small_semi: IDWriteTextFormat,
    pub small_wrap: IDWriteTextFormat,
    pub small_center: IDWriteTextFormat,
    pub small_right: IDWriteTextFormat,
    pub tiny_semi_center: IDWriteTextFormat,
    pub metric_val: IDWriteTextFormat,
}

impl DialogTextFormats {
    pub fn measure_width(&self, fmt: &IDWriteTextFormat, text: &str, max_w: f32) -> f32 {
        if text.is_empty() || max_w <= 1.0 {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.dw.CreateTextLayout(&wide, fmt, max_w, 40.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace.min(max_w);
                }
            }
        }
        (text.chars().count() as f32 * 6.5).min(max_w)
    }

    pub fn measure_height(&self, fmt: &IDWriteTextFormat, text: &str, max_w: f32) -> f32 {
        if text.is_empty() || max_w <= 1.0 {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.dw.CreateTextLayout(&wide, fmt, max_w, 400.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.height.ceil();
                }
            }
        }
        18.0
    }
}

pub struct DialogD2d {
    d2d_factory: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    pub fmts: DialogTextFormats,
    pub dpi: f32,
    started_at: Instant,
    first_frame_logged: bool,
    perf_log: Option<PathBuf>,
}

fn make_text_format(
    dw: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
    v_center: bool,
    wrap: bool,
) -> Result<IDWriteTextFormat, String> {
    let font_w = to_wide_nul("Segoe UI");
    let loc_w = to_wide_nul("ru-RU");
    unsafe {
        let fmt = dw
            .CreateTextFormat(
                PCWSTR(font_w.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(loc_w.as_ptr()),
            )
            .map_err(|e| format!("CreateTextFormat: {e}"))?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(if v_center {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        });
        let _ = fmt.SetWordWrapping(if wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        });
        if !wrap {
            if let Ok(trim_sign) = dw.CreateEllipsisTrimmingSign(&fmt) {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trim, &trim_sign);
            }
        }
        Ok(fmt)
    }
}

impl DialogD2d {
    pub fn new(dpi: f32, perf_log: Option<PathBuf>) -> Result<Self, String> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
            .map_err(|e| format!("DWriteCreateFactory: {e}"))?;

        let fmts = DialogTextFormats {
            dw: dw.clone(),
            title: make_text_format(
                &dw,
                13.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            section: make_text_format(
                &dw,
                12.2,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body: make_text_format(
                &dw,
                11.8,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body_med: make_text_format(
                &dw,
                11.8,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body_semi: make_text_format(
                &dw,
                11.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body_wrap: make_text_format(
                &dw,
                11.6,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
                true,
            )?,
            body_center: make_text_format(
                &dw,
                11.6,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            small: make_text_format(
                &dw,
                10.6,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            small_med: make_text_format(
                &dw,
                10.6,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            small_semi: make_text_format(
                &dw,
                10.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            small_wrap: make_text_format(
                &dw,
                10.8,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
                true,
            )?,
            small_center: make_text_format(
                &dw,
                10.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            small_right: make_text_format(
                &dw,
                10.4,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
                false,
            )?,
            tiny_semi_center: make_text_format(
                &dw,
                9.2,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            metric_val: make_text_format(
                &dw,
                18.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
        };

        Ok(Self {
            d2d_factory,
            rt: None,
            brush: None,
            fmts,
            dpi: dpi.max(96.0),
            started_at: Instant::now(),
            first_frame_logged: false,
            perf_log,
        })
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        self.dpi = dpi.max(96.0);
        if let Some(rt) = &self.rt {
            unsafe {
                rt.SetDpi(self.dpi, self.dpi);
            }
        }
    }

    pub fn resize(&mut self, px_w: u32, px_h: u32) {
        if px_w == 0 || px_h == 0 {
            return;
        }
        if let Some(rt) = &self.rt {
            let sz = D2D_SIZE_U {
                width: px_w,
                height: px_h,
            };
            unsafe {
                let _ = rt.Resize(&sz);
            }
        }
    }

    pub fn discard_device_resources(&mut self) {
        self.brush = None;
        self.rt = None;
    }

    fn ensure_target(&mut self, hwnd: HWND, px_w: u32, px_h: u32) -> Result<(), String> {
        if self.rt.is_some() {
            return Ok(());
        }
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi,
            dpiY: self.dpi,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: px_w.max(1),
                height: px_h.max(1),
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let rt = unsafe {
            self.d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)
        }
        .map_err(|e| format!("CreateHwndRenderTarget: {e}"))?;
        let brush = unsafe {
            rt.CreateSolidColorBrush(&ColorRgba::from_argb(COL_TEXT_PRIMARY).to_d2d(), None)
        }
        .map_err(|e| format!("CreateSolidColorBrush: {e}"))?;
        self.rt = Some(rt);
        self.brush = Some(brush);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_window<A, F>(
        &mut self,
        hwnd: HWND,
        px_w: u32,
        px_h: u32,
        w: f32,
        h: f32,
        title: &str,
        badge: Option<&str>,
        accent_hex: u32,
        title_drag_action: A,
        close_action: A,
        hovered: Option<A>,
        pressed: Option<A>,
        draw_body: F,
    ) -> Result<Vec<HitRect<A>>, String>
    where
        A: Copy + PartialEq,
        F: FnOnce(
            &ID2D1HwndRenderTarget,
            &ID2D1SolidColorBrush,
            &DialogTextFormats,
            &mut Vec<HitRect<A>>,
        ),
    {
        let mut ps = PAINTSTRUCT::default();
        unsafe {
            let _ = BeginPaint(hwnd, &mut ps);
        }

        let res = (|| -> Result<Vec<HitRect<A>>, String> {
            self.ensure_target(hwnd, px_w, px_h)?;
            let Some(rt) = self.rt.clone() else {
                return Err("missing render target".into());
            };
            let Some(brush) = self.brush.clone() else {
                return Err("missing brush".into());
            };

            let mut hits = Vec::with_capacity(48);
            unsafe {
                rt.BeginDraw();
                rt.SetTransform(&Matrix3x2::identity());
                rt.Clear(Some(&ColorRgba::from_argb(COL_BG_ROOT).to_d2d()));
            }

            // Crisp 1px outer frame
            draw_rect_stroke(
                &rt,
                &brush,
                RectF::new(0.5, 0.5, w - 1.0, h - 1.0),
                COL_BORDER_SUBTLE,
                1.0,
            );

            // Header (0..44 DIP)
            hits.push(HitRect {
                rect: RectF::new(0.0, 0.0, w - 44.0, HEADER_HEIGHT_DIP),
                action: title_drag_action,
                enabled: true,
            });
            draw_hex_logo(&rt, &brush, 16.0, 14.0, 16.0, accent_hex);

            let badge_w = badge.map_or(0.0, |b| {
                (self
                    .fmts
                    .measure_width(&self.fmts.tiny_semi_center, b, 200.0)
                    + 18.0)
                    .clamp(56.0, 204.0)
            });
            let title_max_w =
                (w - 40.0 - 48.0 - if badge_w > 0.0 { badge_w + 12.0 } else { 0.0 }).max(80.0);
            draw_text(
                &rt,
                &brush,
                &self.fmts.title,
                title,
                RectF::new(40.0, 9.0, title_max_w, 26.0),
                COL_TEXT_PRIMARY,
            );
            if let Some(btxt) = badge {
                let title_measured_w = self
                    .fmts
                    .measure_width(&self.fmts.title, title, title_max_w)
                    .min(title_max_w);
                let bx = (40.0 + title_measured_w + 10.0).min(w - 48.0 - badge_w);
                let br = RectF::new(bx, 12.0, badge_w, 20.0);
                fill_round_rect(&rt, &brush, br, 7.0, COL_BG_CARD);
                stroke_round_rect(&rt, &brush, br, 7.0, COL_BORDER_SUBTLE, 1.0);
                draw_text(
                    &rt,
                    &brush,
                    &self.fmts.tiny_semi_center,
                    btxt,
                    br,
                    COL_TEXT_SECONDARY,
                );
            }

            let cls_r = RectF::new(w - 38.0, 10.0, 28.0, 24.0);
            let cls_hov = hovered == Some(close_action);
            let cls_prs = pressed == Some(close_action);
            let cls_draw = if cls_prs {
                cls_r.inset(1.0, 1.0)
            } else {
                cls_r
            };
            if cls_hov {
                fill_round_rect(&rt, &brush, cls_draw, 7.0, 0xFF342424);
            }
            draw_text(
                &rt,
                &brush,
                &self.fmts.small_center,
                "\u{2715}",
                cls_draw,
                if cls_hov {
                    COL_DANGER
                } else {
                    COL_TEXT_SECONDARY
                },
            );
            hits.push(HitRect {
                rect: cls_r,
                action: close_action,
                enabled: true,
            });

            draw_line(
                &rt,
                &brush,
                1.0,
                HEADER_HEIGHT_DIP,
                w - 1.0,
                HEADER_HEIGHT_DIP,
                COL_BORDER_HAIR,
                1.0,
            );

            // Dialog-specific content
            draw_body(&rt, &brush, &self.fmts, &mut hits);

            let end_res = unsafe { rt.EndDraw(None, None) };
            if let Err(e) = end_res {
                if e.code().0 as u32 == 0x8899_000C {
                    self.discard_device_resources();
                    invalidate_hwnd(hwnd);
                } else {
                    return Err(format!("EndDraw: {e}"));
                }
            } else if !self.first_frame_logged {
                self.first_frame_logged = true;
                if let Some(p) = &self.perf_log {
                    let ms = self.started_at.elapsed().as_secs_f64() * 1000.0;
                    let _ = fs::write(p, format!("FIRST_FRAME_MS={ms:.2}\n"));
                }
            }

            Ok(hits)
        })();

        unsafe {
            let _ = EndPaint(hwnd, &ps);
        }
        res
    }
}

// ============================================================================
// Primitive Direct2D Drawing Helpers («Тихая картография»)
// ============================================================================

pub fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

pub fn fill_rect_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    col: ColorRgba,
) {
    unsafe {
        brush.SetColor(&col.to_d2d());
        rt.FillRectangle(&to_d2d_rect(r), brush);
    }
}

pub fn draw_rect_stroke(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    argb: u32,
    width: f32,
) {
    unsafe {
        brush.SetColor(&ColorRgba::from_argb(argb).to_d2d());
        rt.DrawRectangle(&to_d2d_rect(r), brush, width, None);
    }
}

pub fn fill_round_rect(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    argb: u32,
) {
    fill_round_rect_rgba(rt, brush, r, rad, ColorRgba::from_argb(argb));
}

pub fn fill_round_rect_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    col: ColorRgba,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(r),
        radiusX: rad,
        radiusY: rad,
    };
    unsafe {
        brush.SetColor(&col.to_d2d());
        rt.FillRoundedRectangle(&rr, brush);
    }
}

pub fn stroke_round_rect(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    argb: u32,
    width: f32,
) {
    stroke_round_rect_rgba(rt, brush, r, rad, ColorRgba::from_argb(argb), width);
}

pub fn stroke_round_rect_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    col: ColorRgba,
    width: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(r),
        radiusX: rad,
        radiusY: rad,
    };
    unsafe {
        brush.SetColor(&col.to_d2d());
        rt.DrawRoundedRectangle(&rr, brush, width, None);
    }
}

pub fn fill_ellipse(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    argb: u32,
) {
    let e = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: rx,
        radiusY: ry,
    };
    unsafe {
        brush.SetColor(&ColorRgba::from_argb(argb).to_d2d());
        rt.FillEllipse(&e, brush);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_line(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    argb: u32,
    width: f32,
) {
    unsafe {
        brush.SetColor(&ColorRgba::from_argb(argb).to_d2d());
        rt.DrawLine(
            D2D_POINT_2F { x: x1, y: y1 },
            D2D_POINT_2F { x: x2, y: y2 },
            brush,
            width,
            None,
        );
    }
}

pub fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: RectF,
    argb: u32,
) {
    draw_text_rgba(rt, brush, fmt, text, rect, ColorRgba::from_argb(argb));
}

pub fn draw_text_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: RectF,
    col: ColorRgba,
) {
    if text.is_empty() || rect.w <= 1.0 || rect.h <= 1.0 {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let d2d_col: D2D1_COLOR_F = col.to_d2d();
    unsafe {
        brush.SetColor(&d2d_col);
        rt.DrawText(
            &wide,
            fmt,
            &to_d2d_rect(rect),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

pub fn draw_card(rt: &ID2D1HwndRenderTarget, brush: &ID2D1SolidColorBrush, r: RectF) {
    fill_round_rect(rt, brush, r, 10.0, COL_BG_CARD);
    stroke_round_rect(rt, brush, r, 10.0, COL_BORDER_SUBTLE, 1.0);
}

pub fn draw_tinted_card(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    bg: u32,
    bd: u32,
    rad: f32,
) {
    fill_round_rect(rt, brush, r, rad, bg);
    stroke_round_rect(rt, brush, r, rad, bd, 1.0);
}

pub fn draw_input_frame(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    focused: bool,
    hovered: bool,
) {
    fill_round_rect(rt, brush, r, 8.0, COL_BG_INPUT);
    let bd = if focused {
        COL_SAGE
    } else if hovered {
        COL_BORDER_BTN
    } else {
        COL_BORDER_SUBTLE
    };
    stroke_round_rect(rt, brush, r, 8.0, bd, 1.0);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_btn<A: Copy + PartialEq>(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmts: &DialogTextFormats,
    r: RectF,
    label: &str,
    tone: BtnTone,
    action: A,
    hovered: Option<A>,
    pressed: Option<A>,
    enabled: bool,
    hits: &mut Vec<HitRect<A>>,
) {
    let is_hov = enabled && hovered == Some(action);
    let is_prs = enabled && pressed == Some(action);
    let draw_r = if is_prs { r.inset(0.8, 0.6) } else { r };
    let alpha = if enabled { 1.0 } else { 0.42 };

    let (bg, bd, fg, bold) = match tone {
        BtnTone::Primary => (
            if is_prs {
                0xFF1D2822
            } else if is_hov {
                0xFF27362E
            } else {
                COL_SAGE_BG
            },
            if is_hov { COL_SAGE } else { COL_SAGE_BORDER },
            COL_SAGE_LIGHT,
            true,
        ),
        BtnTone::Secondary => (
            if is_prs {
                0xFF1B1E24
            } else if is_hov {
                COL_BG_HOVER
            } else {
                COL_BG_CARD_ALT
            },
            if is_hov { 0xFF3E4550 } else { COL_BORDER_BTN },
            COL_TEXT_PRIMARY,
            false,
        ),
        BtnTone::Danger => (
            if is_prs {
                0xFF221818
            } else if is_hov {
                0xFF352323
            } else {
                COL_DANGER_BG
            },
            if is_hov {
                COL_DANGER
            } else {
                COL_DANGER_BORDER
            },
            COL_DANGER,
            false,
        ),
        BtnTone::Amber => (
            if is_prs {
                0xFF211B14
            } else if is_hov {
                0xFF30281D
            } else {
                COL_AMBER_BG
            },
            if is_hov { COL_AMBER } else { COL_AMBER_BORDER },
            COL_AMBER_LIGHT,
            true,
        ),
        BtnTone::ChipActive => (
            if is_hov { 0xFF26352D } else { COL_SAGE_BG },
            COL_SAGE,
            COL_SAGE_LIGHT,
            true,
        ),
        BtnTone::ChipInactive => (
            if is_hov { COL_BG_HOVER } else { 0xFF1A1D22 },
            if is_hov {
                0xFF3C424D
            } else {
                COL_BORDER_SUBTLE
            },
            if is_hov {
                COL_TEXT_PRIMARY
            } else {
                COL_TEXT_SECONDARY
            },
            false,
        ),
        BtnTone::Ghost => (
            if is_hov { COL_BG_HOVER } else { 0x00000000 },
            if is_hov {
                COL_BORDER_SUBTLE
            } else {
                0x00000000
            },
            if is_hov {
                COL_TEXT_PRIMARY
            } else {
                COL_TEXT_SECONDARY
            },
            false,
        ),
    };

    let rad = match tone {
        BtnTone::ChipActive | BtnTone::ChipInactive => 7.0,
        _ => 8.0,
    };

    if (bg >> 24) > 0 {
        fill_round_rect_rgba(
            rt,
            brush,
            draw_r,
            rad,
            ColorRgba::from_argb(bg).with_alpha(alpha),
        );
    }
    if (bd >> 24) > 0 {
        stroke_round_rect_rgba(
            rt,
            brush,
            draw_r,
            rad,
            ColorRgba::from_argb(bd).with_alpha(alpha),
            1.0,
        );
    }

    let fmt = if bold {
        &fmts.small_center
    } else {
        &fmts.body_center
    };
    draw_text_rgba(
        rt,
        brush,
        fmt,
        label,
        draw_r.inset(4.0, 0.0),
        ColorRgba::from_argb(fg).with_alpha(alpha),
    );
    hits.push(HitRect {
        rect: r,
        action,
        enabled,
    });
}

#[allow(clippy::too_many_arguments)]
pub fn draw_pill(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    r: RectF,
    label: &str,
    bg: u32,
    bd: u32,
    fg: u32,
) {
    fill_round_rect(rt, brush, r, 6.0, bg);
    stroke_round_rect(rt, brush, r, 6.0, bd, 1.0);
    draw_text(rt, brush, fmt, label, r.inset(3.0, 0.0), fg);
}

pub fn draw_search_icon(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    argb: u32,
) {
    let e = D2D1_ELLIPSE {
        point: D2D_POINT_2F {
            x: cx - 1.2,
            y: cy - 1.2,
        },
        radiusX: 4.1,
        radiusY: 4.1,
    };
    unsafe {
        brush.SetColor(&ColorRgba::from_argb(argb).to_d2d());
        rt.DrawEllipse(&e, brush, 1.35, None);
    }
    draw_line(
        rt,
        brush,
        cx + 1.8,
        cy + 1.8,
        cx + 5.2,
        cy + 5.2,
        argb,
        1.45,
    );
}

/// Computes the thin scrollbar thumb rect in DIPs, shared by both painting and hit/drag math.
pub fn scrollbar_thumb_rect(
    track: RectF,
    scroll_pos: f32,
    visible_span: f32,
    total_span: f32,
    hovered: bool,
    dragging: bool,
) -> Option<RectF> {
    if total_span <= visible_span + 0.5 || track.h <= 12.0 {
        return None;
    }
    let ratio = (visible_span / total_span).clamp(0.12, 1.0);
    let thumb_h = (track.h * ratio).clamp(20.0, track.h);
    let max_scroll = (total_span - visible_span).max(1.0);
    let frac = (scroll_pos / max_scroll).clamp(0.0, 1.0);
    let thumb_y = track.y + frac * (track.h - thumb_h);
    let thumb_w = if hovered || dragging { 5.0 } else { 4.0 };
    let thumb_x = track.right() - thumb_w - 1.5;
    Some(RectF::new(thumb_x, thumb_y, thumb_w, thumb_h))
}

/// Maps a desired thumb top Y coordinate inside `track` back to a scroll offset in `[0, max_scroll]`.
pub fn scrollbar_pos_for_thumb_y(
    track: RectF,
    thumb_h: f32,
    thumb_top_y: f32,
    visible_span: f32,
    total_span: f32,
) -> f32 {
    let max_scroll = (total_span - visible_span).max(0.0);
    if max_scroll <= 0.0 {
        return 0.0;
    }
    let travel = (track.h - thumb_h).max(1.0);
    let frac = ((thumb_top_y - track.y) / travel).clamp(0.0, 1.0);
    frac * max_scroll
}

/// Draws a thin rounded dark scrollbar thumb inside `track_rect` whenever `total > visible`.
/// Returns the painted thumb `RectF` in DIPs.
#[allow(clippy::too_many_arguments)]
pub fn draw_thin_scrollbar(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    track: RectF,
    scroll_pos: f32,
    visible_span: f32,
    total_span: f32,
    hovered: bool,
    dragging: bool,
) -> Option<RectF> {
    let thumb = scrollbar_thumb_rect(
        track,
        scroll_pos,
        visible_span,
        total_span,
        hovered,
        dragging,
    )?;
    let col = if dragging {
        COL_SAGE
    } else if hovered {
        0xFF565F6D
    } else {
        0xFF393F49
    };
    fill_round_rect(rt, brush, thumb, thumb.w * 0.5, col);
    Some(thumb)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_dropdown_trigger<A: Copy + PartialEq>(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmts: &DialogTextFormats,
    r: RectF,
    display_text: &str,
    is_placeholder: bool,
    open: bool,
    action: A,
    hovered: Option<A>,
    enabled: bool,
    hits: &mut Vec<HitRect<A>>,
) {
    let is_hov = enabled && hovered == Some(action);
    fill_round_rect(rt, brush, r, 8.0, COL_BG_INPUT);
    let bd = if open {
        COL_SAGE
    } else if is_hov {
        COL_BORDER_BTN
    } else {
        COL_BORDER_SUBTLE
    };
    stroke_round_rect(rt, brush, r, 8.0, bd, 1.0);

    let fg = if !enabled {
        COL_TEXT_DIM
    } else if is_placeholder {
        COL_TEXT_MUTED
    } else {
        COL_TEXT_PRIMARY
    };
    draw_text(
        rt,
        brush,
        &fmts.body,
        display_text,
        RectF::new(r.x + 10.0, r.y, (r.w - 34.0).max(20.0), r.h),
        fg,
    );
    draw_text(
        rt,
        brush,
        &fmts.small_center,
        if open { "\u{25B4}" } else { "\u{25BE}" },
        RectF::new(r.right() - 24.0, r.y, 18.0, r.h),
        if open {
            COL_SAGE_LIGHT
        } else {
            COL_TEXT_SECONDARY
        },
    );
    hits.push(HitRect {
        rect: r,
        action,
        enabled,
    });
}

pub struct DropdownPopupLayout {
    pub max_scroll: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_dropdown_popup<A, F>(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmts: &DialogTextFormats,
    win_w: f32,
    win_h: f32,
    trigger: RectF,
    items: &[String],
    selected_idx: Option<usize>,
    scroll_y: f32,
    backdrop_action: A,
    item_action: F,
    hovered: Option<A>,
    hits: &mut Vec<HitRect<A>>,
) -> DropdownPopupLayout
where
    A: Copy + PartialEq,
    F: Fn(usize) -> A,
{
    // Subtle dark backdrop so clicking outside closes dropdown
    fill_rect_rgba(
        rt,
        brush,
        RectF::new(
            1.0,
            HEADER_HEIGHT_DIP + 1.0,
            win_w - 2.0,
            win_h - HEADER_HEIGHT_DIP - 2.0,
        ),
        ColorRgba::from_argb(0x660B0D10).with_alpha(0.45),
    );
    hits.push(HitRect {
        rect: RectF::new(0.0, HEADER_HEIGHT_DIP, win_w, win_h - HEADER_HEIGHT_DIP),
        action: backdrop_action,
        enabled: true,
    });

    let row_h = 30.0_f32;
    let content_h = (items.len().max(1) as f32) * row_h;
    let avail_below = (win_h - trigger.bottom() - 16.0).max(90.0);
    let card_h = (content_h + 10.0).min(avail_below).min(220.0);
    let card_r = RectF::new(trigger.x, trigger.bottom() + 4.0, trigger.w, card_h);

    fill_round_rect(rt, brush, card_r, 10.0, COL_BG_POPOVER);
    stroke_round_rect(rt, brush, card_r, 10.0, COL_BORDER_POPOVER, 1.0);
    // Block clicks on popup padding/scrollbar from falling through to the backdrop dismiss rect.
    hits.push(HitRect {
        rect: card_r,
        action: backdrop_action,
        enabled: false,
    });

    let inner = card_r.inset(5.0, 5.0);
    let max_scroll = (content_h - inner.h).max(0.0);
    let scroll = scroll_y.clamp(0.0, max_scroll);
    let has_sb = max_scroll > 0.5;
    let row_w = if has_sb { inner.w - 9.0 } else { inner.w };

    unsafe {
        rt.PushAxisAlignedClip(&to_d2d_rect(inner), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    if items.is_empty() {
        draw_text(
            rt,
            brush,
            &fmts.small_center,
            "Список пуст",
            inner,
            COL_TEXT_MUTED,
        );
    } else {
        for (i, label) in items.iter().enumerate() {
            let ry = inner.y + (i as f32) * row_h - scroll;
            let rr = RectF::new(inner.x, ry, row_w, row_h - 2.0);
            if rr.bottom() <= inner.y || rr.y >= inner.bottom() {
                continue;
            }
            let act = item_action(i);
            let is_sel = selected_idx == Some(i);
            let is_hov = hovered == Some(act);
            if is_sel {
                fill_round_rect(rt, brush, rr, 7.0, COL_SAGE_BG);
                stroke_round_rect(rt, brush, rr, 7.0, COL_SAGE_BORDER, 1.0);
            } else if is_hov {
                fill_round_rect(rt, brush, rr, 7.0, COL_BG_HOVER);
            }
            draw_text(
                rt,
                brush,
                if is_sel { &fmts.body_med } else { &fmts.body },
                label,
                RectF::new(rr.x + 10.0, rr.y, (rr.w - 18.0).max(20.0), rr.h),
                if is_sel {
                    COL_SAGE_LIGHT
                } else {
                    COL_TEXT_PRIMARY
                },
            );
            if let Some(clipped) = rr.intersect(inner) {
                hits.push(HitRect {
                    rect: clipped,
                    action: act,
                    enabled: true,
                });
            }
        }
    }
    unsafe {
        rt.PopAxisAlignedClip();
    }

    if has_sb {
        let track = RectF::new(card_r.right() - 10.0, inner.y, 7.0, inner.h);
        draw_thin_scrollbar(rt, brush, track, scroll, inner.h, content_h, false, false);
    }

    DropdownPopupLayout { max_scroll }
}

fn draw_hex_logo(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    x: f32,
    y: f32,
    size: f32,
    accent: u32,
) {
    let cx = x + size * 0.5;
    let cy = y + size * 0.5;
    let r = size * 0.44;
    let pts: [(f32, f32); 6] = [
        (cx, cy - r),
        (cx + r * 0.866, cy - r * 0.5),
        (cx + r * 0.866, cy + r * 0.5),
        (cx, cy + r),
        (cx - r * 0.866, cy + r * 0.5),
        (cx - r * 0.866, cy - r * 0.5),
    ];
    for i in 0..6 {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % 6];
        draw_line(rt, brush, x1, y1, x2, y2, accent, 1.35);
    }
    fill_ellipse(rt, brush, cx, cy, 2.3, 2.3, accent);
}
