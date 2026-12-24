use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use unitymesh_core::client_helpers::{
    detect_app_mode, resolve_gui_preset_domains, AppDiagResult, CaptureStatusResult,
    GeodataUpdateResult, LeakCheckResult,
};
use unitymesh_core::models::{AppEntry, SubscriptionView};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, RoundRect,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DEFAULT_QUALITY, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER,
    FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, PS_SOLID,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetTimer,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, BS_OWNERDRAW, CBN_SELCHANGE,
    CBS_DROPDOWNLIST, CBS_HASSTRINGS, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL,
    EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, GWLP_USERDATA,
    IDCANCEL, IDC_ARROW, LBN_DBLCLK, LBS_EXTENDEDSEL, LBS_NOTIFY, LB_ADDSTRING, LB_GETCURSEL,
    LB_GETSELCOUNT, LB_GETSELITEMS, LB_RESETCONTENT, MSG, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DRAWITEM, WM_ERASEBKGND, WM_SETFONT, WM_TIMER, WM_USER, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

use crate::daemon_client::DaemonClient;
use crate::theme::{
    ColorRgba, COL_BG_CARD, COL_BG_HOVER, COL_BG_INPUT, COL_BG_ROOT, COL_BORDER_BTN, COL_DANGER,
    COL_DANGER_BG, COL_DANGER_BORDER, COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT,
    COL_TEXT_DIM, COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use crate::win_helpers::{
    discover_candidate_apps, infer_display_name, launch_app_process, open_file_dialog_exe,
    to_wide_nul, try_graceful_close_browser_session1, DiscoveredApp,
};

const WM_DLG_ASYNC: u32 = WM_USER + 200;
const TIMER_CAPTURE: usize = 701;
const TIMER_GEODATA: usize = 702;

#[derive(Debug, Clone)]
pub struct AddAppResult {
    pub name: String,
    pub exe: String,
    pub mode: String,
    pub domains: String,
}

#[derive(Debug, Clone)]
pub struct DomainRulesResult {
    pub direct_text: String,
    pub proxy_text: String,
}

#[derive(Debug, Clone)]
pub struct SubscriptionsDialogResult {
    pub subscriptions: Option<Vec<SubscriptionView>>,
    pub profile_changed: bool,
}

struct DarkResources {
    dpi: u32,
    bg_root: HBRUSH,
    bg_input: HBRUSH,
    bg_card: HBRUSH,
    font: HFONT,
    font_bold: HFONT,
}

impl DarkResources {
    fn new(dpi: u32) -> Self {
        let dpi = dpi.max(96);
        let scale = (dpi as f32) / 96.0;
        let h = -(14.5 * scale).round() as i32;
        let face = to_wide_nul("Segoe UI");
        unsafe {
            let bg_root =
                CreateSolidBrush(COLORREF(ColorRgba::from_argb(COL_BG_ROOT).to_colorref()));
            let bg_input =
                CreateSolidBrush(COLORREF(ColorRgba::from_argb(COL_BG_INPUT).to_colorref()));
            let bg_card =
                CreateSolidBrush(COLORREF(ColorRgba::from_argb(COL_BG_CARD).to_colorref()));
            let font = CreateFontW(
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
                DEFAULT_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(face.as_ptr()),
            );
            let font_bold = CreateFontW(
                h,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                DEFAULT_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(face.as_ptr()),
            );
            Self {
                dpi,
                bg_root,
                bg_input,
                bg_card,
                font,
                font_bold,
            }
        }
    }

    fn handle_erase_bkgnd(&self, hwnd: HWND, wparam: WPARAM) -> LRESULT {
        let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
        let mut rc = RECT::default();
        unsafe {
            if GetClientRect(hwnd, &mut rc).is_ok() {
                FillRect(hdc, &rc, self.bg_root);
            }
        }
        LRESULT(1)
    }

    fn handle_draw_item(
        &self,
        lparam: LPARAM,
        primary_ids: &[usize],
        danger_ids: &[usize],
    ) -> LRESULT {
        let dis_ptr = lparam.0 as *const DRAWITEMSTRUCT;
        if dis_ptr.is_null() {
            return LRESULT(0);
        }
        let dis = unsafe { &*dis_ptr };
        let hdc = dis.hDC;
        let id = dis.CtlID as usize;
        let selected = (dis.itemState.0 & ODS_SELECTED.0) != 0;
        let disabled = (dis.itemState.0 & ODS_DISABLED.0) != 0;
        let focused = (dis.itemState.0 & ODS_FOCUS.0) != 0;

        let is_primary = primary_ids.contains(&id);
        let is_danger = danger_ids.contains(&id);

        let (bg_hex, bd_hex, fg_hex) = if disabled {
            (0xFF1A1D21, 0xFF262A30, COL_TEXT_DIM)
        } else if is_danger {
            (
                if selected { 0xFF342424 } else { COL_DANGER_BG },
                if focused {
                    COL_DANGER
                } else {
                    COL_DANGER_BORDER
                },
                COL_DANGER,
            )
        } else if is_primary {
            (
                if selected { 0xFF28382F } else { COL_SAGE_BG },
                if focused { COL_SAGE } else { COL_SAGE_BORDER },
                COL_SAGE_LIGHT,
            )
        } else {
            (
                if selected { COL_BG_HOVER } else { COL_BG_CARD },
                if focused { COL_SAGE } else { COL_BORDER_BTN },
                COL_TEXT_PRIMARY,
            )
        };

        let mut rc = dis.rcItem;
        let rad = s_dip(7, self.dpi);
        unsafe {
            // Paint corners with dialog ground color first so rounded corners stay clean
            FillRect(hdc, &rc, self.bg_root);

            let fill_br = CreateSolidBrush(COLORREF(ColorRgba::from_argb(bg_hex).to_colorref()));
            let pen = CreatePen(
                PS_SOLID,
                1,
                COLORREF(ColorRgba::from_argb(bd_hex).to_colorref()),
            );
            let old_br = SelectObject(hdc, fill_br);
            let old_pen = SelectObject(hdc, pen);
            let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, rad, rad);
            SelectObject(hdc, old_br);
            SelectObject(hdc, old_pen);
            let _ = DeleteObject(fill_br);
            let _ = DeleteObject(pen);

            let label = get_hwnd_text(dis.hwndItem);
            if !label.is_empty() {
                let mut wide: Vec<u16> = label.encode_utf16().collect();
                let old_font = SelectObject(
                    hdc,
                    if is_primary {
                        self.font_bold
                    } else {
                        self.font
                    },
                );
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(ColorRgba::from_argb(fg_hex).to_colorref()));
                let pad = s_dip(4, self.dpi);
                rc.left += pad;
                rc.right -= pad;
                let _ = DrawTextW(
                    hdc,
                    &mut wide,
                    &mut rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(hdc, old_font);
            }
        }
        LRESULT(1)
    }

    fn handle_ctlcolor(&self, msg: u32, wparam: WPARAM) -> LRESULT {
        let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
        unsafe {
            match msg {
                WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                    SetTextColor(
                        hdc,
                        COLORREF(ColorRgba::from_argb(COL_TEXT_PRIMARY).to_colorref()),
                    );
                    SetBkColor(
                        hdc,
                        COLORREF(ColorRgba::from_argb(COL_BG_INPUT).to_colorref()),
                    );
                    LRESULT(self.bg_input.0 as isize)
                }
                WM_CTLCOLORBTN => {
                    SetTextColor(
                        hdc,
                        COLORREF(ColorRgba::from_argb(COL_TEXT_PRIMARY).to_colorref()),
                    );
                    SetBkColor(
                        hdc,
                        COLORREF(ColorRgba::from_argb(COL_BG_CARD).to_colorref()),
                    );
                    LRESULT(self.bg_card.0 as isize)
                }
                _ => {
                    SetTextColor(
                        hdc,
                        COLORREF(ColorRgba::from_argb(COL_TEXT_SECONDARY).to_colorref()),
                    );
                    SetBkColor(
                        hdc,
                        COLORREF(ColorRgba::from_argb(COL_BG_ROOT).to_colorref()),
                    );
                    LRESULT(self.bg_root.0 as isize)
                }
            }
        }
    }
}

impl Drop for DarkResources {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.bg_root);
            let _ = DeleteObject(self.bg_input);
            let _ = DeleteObject(self.bg_card);
            let _ = DeleteObject(self.font);
            let _ = DeleteObject(self.font_bold);
        }
    }
}

fn enable_dark_titlebar(hwnd: HWND) {
    let val: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &val as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn s_dip(v: i32, dpi: u32) -> i32 {
    ((v as f32) * (dpi.max(96) as f32 / 96.0)).round() as i32
}

fn get_hwnd_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 2];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn set_hwnd_text(hwnd: HWND, text: &str) {
    let w = to_wide_nul(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

fn set_ctrl_font(hwnd: HWND, font: HFONT) {
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    }
}

#[allow(clippy::too_many_arguments)]
fn create_child(
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
    dpi: u32,
) -> HWND {
    let cls_w = to_wide_nul(class);
    let txt_w = to_wide_nul(text);
    let hw = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(txt_w.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                WS_CHILD.0 | WS_VISIBLE.0 | style,
            ),
            s_dip(x, dpi),
            s_dip(y, dpi),
            s_dip(w, dpi),
            s_dip(h, dpi),
            parent,
            windows::Win32::UI::WindowsAndMessaging::HMENU(id as *mut core::ffi::c_void),
            None,
            None,
        )
    }
    .unwrap_or_default();
    set_ctrl_font(hw, font);
    hw
}

#[allow(clippy::too_many_arguments)]
fn create_button(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
    dpi: u32,
) -> HWND {
    create_child(
        parent,
        "BUTTON",
        text,
        BS_OWNERDRAW as u32 | WS_TABSTOP.0,
        x,
        y,
        w,
        h,
        id,
        font,
        dpi,
    )
}

#[allow(clippy::too_many_arguments)]
fn create_modal_window(
    owner: HWND,
    class_name: &str,
    title: &str,
    client_width_dip: i32,
    client_height_dip: i32,
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    dpi: u32,
) -> Result<HWND, String> {
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("GetModuleHandleW: {e}"))?
        .into();
    let cls_w = to_wide_nul(class_name);
    // Never bind a temporary HBRUSH to WNDCLASSW.hbrBackground: dialogs paint their own
    // background in WM_ERASEBKGND so re-opening a dialog never touches a deleted GDI handle.
    let wc = WNDCLASSW {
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

    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let ex_style = WS_EX_DLGMODALFRAME;
    let mut adj = RECT {
        left: 0,
        top: 0,
        right: s_dip(client_width_dip, dpi),
        bottom: s_dip(client_height_dip, dpi),
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut adj, style, false, ex_style, dpi.max(96));
    }
    let w_px = (adj.right - adj.left).max(s_dip(client_width_dip, dpi));
    let h_px = (adj.bottom - adj.top).max(s_dip(client_height_dip, dpi));

    let mut rc = RECT::default();
    let (x, y) = if !owner.is_invalid() && unsafe { GetWindowRect(owner, &mut rc).is_ok() } {
        let ox = rc.left + ((rc.right - rc.left) - w_px) / 2;
        let oy = rc.top + ((rc.bottom - rc.top) - h_px) / 2;
        (ox.max(20), oy.max(20))
    } else {
        (160, 120)
    };

    let title_w = to_wide_nul(title);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            style,
            x,
            y,
            w_px,
            h_px,
            owner,
            None,
            hinst,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW modal: {e}"))?;
    enable_dark_titlebar(hwnd);
    Ok(hwnd)
}

fn run_modal_loop(owner: HWND, dlg: HWND, done_flag: &AtomicBool) {
    let has_owner = !owner.is_invalid() && !owner.0.is_null();
    if has_owner {
        unsafe {
            let _ = EnableWindow(owner, false);
        }
    }
    unsafe {
        let _ = ShowWindow(dlg, SW_SHOW);
    }
    let mut msg = MSG::default();
    let mut saw_quit: Option<i32> = None;
    while !done_flag.load(Ordering::Acquire) {
        let rc = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) };
        if rc.0 == 0 {
            saw_quit = Some(msg.wParam.0 as i32);
            break;
        }
        if rc.0 < 0 {
            break;
        }
        unsafe {
            if !IsDialogMessageW(dlg, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    if has_owner {
        unsafe {
            let _ = EnableWindow(owner, true);
            let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(owner);
        }
    }
    unsafe {
        SetWindowLongPtrW(dlg, GWLP_USERDATA, 0);
        if windows::Win32::UI::WindowsAndMessaging::IsWindow(dlg).as_bool() {
            let _ = DestroyWindow(dlg);
        }
    }
    if let Some(code) = saw_quit {
        unsafe {
            PostQuitMessage(code);
        }
    }
}

fn parse_domain_tokens(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tok in raw.split([',', ';', '\r', '\n', ' ', '\t']) {
        let d = tok.trim().to_ascii_lowercase();
        if !d.is_empty() && seen.insert(d.clone()) {
            out.push(d);
        }
    }
    out
}

// ============================================================================
// 1. AddAppDialog
// ============================================================================

struct AddAppState {
    res: DarkResources,
    discovered: Vec<DiscoveredApp>,
    combo: HWND,
    path_edit: HWND,
    name_edit: HWND,
    domains_edit: HWND,
    hint_lbl: HWND,
    err_lbl: HWND,
    last_auto_domains: String,
    last_scanned_exe: String,
    result: Option<AddAppResult>,
    done: Arc<AtomicBool>,
}

const ID_ADD_COMBO: usize = 101;
const ID_ADD_PATH: usize = 102;
const ID_ADD_BROWSE: usize = 103;
const ID_ADD_NAME: usize = 104;
const ID_ADD_DOMAINS: usize = 105;
const ID_ADD_OK: usize = 106;
const ID_ADD_CANCEL: usize = 107;

fn add_app_update_hint(st: &mut AddAppState, allow_scan: bool) {
    let exe = get_hwnd_text(st.path_edit).trim().to_string();
    let cur_dom = get_hwnd_text(st.domains_edit).trim().to_string();
    let do_scan = allow_scan && !st.last_scanned_exe.eq_ignore_ascii_case(&exe);
    if do_scan {
        st.last_scanned_exe = exe.clone();
    }
    let preset = resolve_gui_preset_domains(&exe, do_scan);
    if !preset.is_empty() && (cur_dom.is_empty() || cur_dom == st.last_auto_domains) {
        st.last_auto_domains = preset.to_string();
        set_hwnd_text(st.domains_edit, preset);
    } else if preset.is_empty()
        && cur_dom == st.last_auto_domains
        && !st.last_auto_domains.is_empty()
    {
        st.last_auto_domains.clear();
        set_hwnd_text(st.domains_edit, "");
    }

    let hint = if exe.is_empty() {
        "Выберите .exe — способ проксирования определится автоматически"
    } else {
        match detect_app_mode(&exe) {
            "serein_tun" | "discord_tun" => {
                "Режим: Mini-TUN + WebRTC/UDP (голос и демка экрана) — домены и маршруты настроятся автоматически."
            }
            "chromium_policy" => {
                "Режим: Авто-прокси браузера (политика Chromium) — работает автоматически при обычном запуске."
            }
            "chromium_lnk" => {
                "Режим: Авто-ярлык браузера — прокси автоматически пропишется в ярлыках (или запуск кнопкой ▶)."
            }
            "chromium" => {
                "Режим: Chromium / Electron — ярлыки, WebView2 и Mini-TUN настроятся автоматически."
            }
            "gecko" => {
                "Режим: Авто-прокси Firefox / Gecko — автоматическая настройка user.js на выделенный SOCKS5-порт."
            }
            _ => {
                "Режим: Авто-ярлык прокси + WebView2 + Mini-TUN — прокси-переменные и домены настроятся автоматически."
            }
        }
    };
    set_hwnd_text(st.hint_lbl, hint);
}

unsafe extern "system" fn add_app_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AddAppState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    let mut browse_requested = false;
    let res = {
        let Ok(mut st) = cell.try_borrow_mut() else {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        };
        match msg {
            WM_ERASEBKGND => st.res.handle_erase_bkgnd(hwnd, wparam),
            WM_DRAWITEM => st.res.handle_draw_item(lparam, &[ID_ADD_OK], &[]),
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
                st.res.handle_ctlcolor(msg, wparam)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                match (id, code) {
                    (ID_ADD_COMBO, c) if c == CBN_SELCHANGE => {
                        let sel = SendMessageW(st.combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                        if sel > 0 && ((sel - 1) as usize) < st.discovered.len() {
                            let d = st.discovered[(sel - 1) as usize].clone();
                            set_hwnd_text(st.path_edit, &d.exe_path);
                            set_hwnd_text(st.name_edit, &d.name);
                            add_app_update_hint(&mut st, true);
                        }
                    }
                    (ID_ADD_PATH, c) if c == EN_CHANGE => {
                        add_app_update_hint(&mut st, false);
                    }
                    (ID_ADD_BROWSE, 0) => {
                        browse_requested = true;
                    }
                    (ID_ADD_OK, 0) => {
                        let exe = get_hwnd_text(st.path_edit)
                            .trim()
                            .trim_matches('"')
                            .to_string();
                        if exe.is_empty() {
                            set_hwnd_text(st.err_lbl, "Укажите путь к .exe файлу программы.");
                            return LRESULT(0);
                        }
                        let mut name = get_hwnd_text(st.name_edit).trim().to_string();
                        if name.is_empty() {
                            name = infer_display_name(&exe);
                        }
                        let mode = detect_app_mode(&exe).to_string();
                        let mut domains = get_hwnd_text(st.domains_edit).trim().to_string();
                        if domains.is_empty() {
                            domains = resolve_gui_preset_domains(
                                &exe,
                                !st.last_scanned_exe.eq_ignore_ascii_case(&exe),
                            )
                            .to_string();
                        }
                        st.result = Some(AddAppResult {
                            name,
                            exe,
                            mode,
                            domains,
                        });
                        st.done.store(true, Ordering::Release);
                    }
                    (ID_ADD_CANCEL, 0) => {
                        st.done.store(true, Ordering::Release);
                    }
                    (x, 0) if x == IDCANCEL.0 as usize => {
                        st.done.store(true, Ordering::Release);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE | WM_DESTROY => {
                st.done.store(true, Ordering::Release);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    };
    if browse_requested {
        if let Some(path) = open_file_dialog_exe(hwnd) {
            if let Ok(mut st) = cell.try_borrow_mut() {
                set_hwnd_text(st.path_edit, &path);
                if get_hwnd_text(st.name_edit).trim().is_empty() {
                    set_hwnd_text(st.name_edit, &infer_display_name(&path));
                }
                add_app_update_hint(&mut st, true);
            }
        }
    }
    res
}

pub fn show_add_app_dialog(owner: HWND, existing_apps: &[AppEntry]) -> Option<AddAppResult> {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let res = DarkResources::new(dpi);
    let Ok(dlg) = create_modal_window(
        owner,
        "UM_AddAppDlg",
        "Добавить программу в VPN",
        444,
        336,
        add_app_wnd_proc,
        dpi,
    ) else {
        return None;
    };

    let discovered = discover_candidate_apps(existing_apps);
    let f = res.font;
    let fb = res.font_bold;

    create_child(
        dlg,
        "STATIC",
        "Быстрый выбор (запущенные и установленные)",
        0,
        16,
        12,
        412,
        18,
        0,
        fb,
        dpi,
    );
    let combo = create_child(
        dlg,
        "COMBOBOX",
        "",
        CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
        16,
        32,
        412,
        220,
        ID_ADD_COMBO,
        f,
        dpi,
    );
    let first = to_wide_nul("— Выберите из списка или укажите .exe ниже —");
    unsafe {
        SendMessageW(
            combo,
            CB_ADDSTRING,
            WPARAM(0),
            LPARAM(first.as_ptr() as isize),
        );
    }
    for d in &discovered {
        let leaf = std::path::Path::new(&d.exe_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let item = to_wide_nul(&format!("{}  ({leaf})", d.name));
        unsafe {
            SendMessageW(
                combo,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(item.as_ptr() as isize),
            );
        }
    }
    unsafe {
        SendMessageW(combo, CB_SETCURSEL, WPARAM(0), LPARAM(0));
    }

    create_child(
        dlg,
        "STATIC",
        "Путь к программе (.exe)",
        0,
        16,
        66,
        412,
        18,
        0,
        fb,
        dpi,
    );
    let path_edit = create_child(
        dlg,
        "EDIT",
        "",
        WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0,
        16,
        86,
        318,
        25,
        ID_ADD_PATH,
        f,
        dpi,
    );
    create_button(dlg, "Обзор...", 342, 85, 86, 27, ID_ADD_BROWSE, f, dpi);

    create_child(dlg, "STATIC", "Название", 0, 16, 120, 412, 18, 0, fb, dpi);
    let name_edit = create_child(
        dlg,
        "EDIT",
        "",
        WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0,
        16,
        140,
        412,
        25,
        ID_ADD_NAME,
        f,
        dpi,
    );

    create_child(
        dlg,
        "STATIC",
        "Домены для Mini-TUN (необязательно, через запятую)",
        0,
        16,
        174,
        412,
        18,
        0,
        fb,
        dpi,
    );
    let domains_edit = create_child(
        dlg,
        "EDIT",
        "",
        WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0,
        16,
        194,
        412,
        25,
        ID_ADD_DOMAINS,
        f,
        dpi,
    );
    let hint_lbl = create_child(
        dlg,
        "STATIC",
        "Выберите .exe — способ проксирования определится автоматически",
        0,
        16,
        226,
        412,
        36,
        0,
        f,
        dpi,
    );
    let err_lbl = create_child(dlg, "STATIC", "", 0, 16, 264, 412, 18, 0, f, dpi);

    create_button(dlg, "Отмена", 16, 290, 200, 30, ID_ADD_CANCEL, f, dpi);
    create_button(dlg, "Добавить в VPN", 228, 290, 200, 30, ID_ADD_OK, fb, dpi);

    let done_flag = Arc::new(AtomicBool::new(false));
    let state = Box::new(RefCell::new(AddAppState {
        res,
        discovered,
        combo,
        path_edit,
        name_edit,
        domains_edit,
        hint_lbl,
        err_lbl,
        last_auto_domains: String::new(),
        last_scanned_exe: String::new(),
        result: None,
        done: Arc::clone(&done_flag),
    }));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            state.as_ref() as *const RefCell<AddAppState> as isize,
        );
    }
    run_modal_loop(owner, dlg, &done_flag);
    state.into_inner().result.take()
}

// ============================================================================
// 2. DomainRulesDialog (5 Presets + Live 30s Capture + Direct/Proxy lists)
// ============================================================================

const DOMAIN_PRESETS: &[(&str, &str)] = &[
    ("YouTube", "youtube.com, youtu.be, googlevideo.com, ytimg.com, ggpht.com"),
    ("Discord", "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com"),
    ("AI", "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, claude.ai, anthropic.com, cursor.com, cursor.sh, gemini.google.com"),
    ("Стриминг", "twitch.tv, ttvnw.net, jtvnw.net, netflix.com, nflxvideo.net, spotify.com, scdn.co"),
    ("Игры", "steampowered.com, steamcommunity.com, steamcontent.com, epicgames.com, ea.com, battle.net, riotgames.com"),
];

const ID_DOM_TGT_PROXY: usize = 201;
const ID_DOM_TGT_DIRECT: usize = 202;
const ID_DOM_PRESET_BASE: usize = 210;
const ID_DOM_CAP_TOGGLE: usize = 220;
const ID_DOM_CAP_LIST: usize = 221;
const ID_DOM_CAP_ADD_VPN: usize = 222;
const ID_DOM_CAP_ADD_DIR: usize = 223;
const ID_DOM_DIRECT_BOX: usize = 230;
const ID_DOM_PROXY_BOX: usize = 231;
const ID_DOM_SAVE: usize = 232;
const ID_DOM_CANCEL: usize = 233;

struct DomainDlgState {
    res: DarkResources,
    client: Arc<DaemonClient>,
    target_proxy: bool,
    tgt_proxy_btn: HWND,
    tgt_direct_btn: HWND,
    cap_btn: HWND,
    cap_list: HWND,
    cap_status: HWND,
    direct_box: HWND,
    proxy_box: HWND,
    capturing: bool,
    capture_poll_in_flight: bool,
    captured_domains: Vec<String>,
    rx: mpsc::Receiver<Option<CaptureStatusResult>>,
    tx: mpsc::Sender<Option<CaptureStatusResult>>,
    result: Option<DomainRulesResult>,
    done: Arc<AtomicBool>,
}

fn toggle_preset_domains(st: &DomainDlgState, csv: &str) {
    let target = if st.target_proxy {
        st.proxy_box
    } else {
        st.direct_box
    };
    let mut cur = parse_domain_tokens(&get_hwnd_text(target));
    let preset = parse_domain_tokens(csv);
    let cur_set: HashSet<String> = cur.iter().cloned().collect();
    let all_in = !preset.is_empty() && preset.iter().all(|d| cur_set.contains(d));
    if all_in {
        let rem: HashSet<String> = preset.into_iter().collect();
        cur.retain(|d| !rem.contains(d));
    } else {
        let mut s = cur_set;
        for d in preset {
            if s.insert(d.clone()) {
                cur.push(d);
            }
        }
    }
    set_hwnd_text(target, &cur.join("\r\n"));
}

fn add_captured_domain(st: &DomainDlgState, dom: &str, to_proxy: bool) {
    let (target, other) = if to_proxy {
        (st.proxy_box, st.direct_box)
    } else {
        (st.direct_box, st.proxy_box)
    };
    let mut cur = parse_domain_tokens(&get_hwnd_text(target));
    if !cur.iter().any(|d| d.eq_ignore_ascii_case(dom)) {
        cur.push(dom.to_ascii_lowercase());
        set_hwnd_text(target, &cur.join("\r\n"));
    }
    let mut oth = parse_domain_tokens(&get_hwnd_text(other));
    let before = oth.len();
    oth.retain(|d| !d.eq_ignore_ascii_case(dom));
    if oth.len() != before {
        set_hwnd_text(other, &oth.join("\r\n"));
    }
}

unsafe extern "system" fn domain_dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<DomainDlgState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    let Ok(mut st_guard) = cell.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let st: &mut DomainDlgState = &mut st_guard;
    match msg {
        WM_ERASEBKGND => st.res.handle_erase_bkgnd(hwnd, wparam),
        WM_DRAWITEM => st
            .res
            .handle_draw_item(lparam, &[ID_DOM_SAVE, ID_DOM_CAP_ADD_VPN], &[]),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            st.res.handle_ctlcolor(msg, wparam)
        }
        WM_TIMER if wparam.0 == TIMER_CAPTURE => {
            if st.capturing && !st.capture_poll_in_flight {
                st.capture_poll_in_flight = true;
                let c = st.client.clone();
                let tx = st.tx.clone();
                let hw_raw = hwnd.0 as usize;
                let _ = thread::spawn(move || {
                    let res = c.capture_poll();
                    let _ = tx.send(res);
                    let _ = PostMessageW(
                        HWND(hw_raw as *mut core::ffi::c_void),
                        WM_DLG_ASYNC,
                        WPARAM(0),
                        LPARAM(0),
                    );
                });
            }
            LRESULT(0)
        }
        WM_DLG_ASYNC => {
            while let Ok(opt_cap) = st.rx.try_recv() {
                st.capture_poll_in_flight = false;
                let Some(cap) = opt_cap else {
                    continue;
                };
                if cap.active {
                    set_hwnd_text(
                        st.cap_btn,
                        &format!("\u{23F9} Стоп ({} с)", cap.remaining_sec),
                    );
                } else {
                    st.capturing = false;
                    let _ = KillTimer(hwnd, TIMER_CAPTURE);
                    set_hwnd_text(st.cap_btn, "\u{25B6} Захват 30 с");
                }
                SendMessageW(st.cap_list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
                st.captured_domains.clear();
                if cap.items.is_empty() {
                    set_hwnd_text(
                        st.cap_status,
                        if cap.active {
                            "Слушаем обращения доменов..."
                        } else {
                            "Захват завершён — новых доменов нет"
                        },
                    );
                } else {
                    set_hwnd_text(
                        st.cap_status,
                        &format!(
                            "Поймано доменов: {} (выберите и нажмите + VPN / + Прямо)",
                            cap.items.len()
                        ),
                    );
                    for row in cap.items {
                        let rt = if row.route.eq_ignore_ascii_case("proxy") {
                            "VPN"
                        } else {
                            "Прямо"
                        };
                        let label = to_wide_nul(&format!("{}   [{rt}]", row.domain));
                        st.captured_domains.push(row.domain);
                        SendMessageW(
                            st.cap_list,
                            LB_ADDSTRING,
                            WPARAM(0),
                            LPARAM(label.as_ptr() as isize),
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if code == 0 {
                match id {
                    ID_DOM_TGT_PROXY => {
                        st.target_proxy = true;
                        set_hwnd_text(st.tgt_proxy_btn, "\u{2713} \u{2192} Через VPN");
                        set_hwnd_text(st.tgt_direct_btn, "\u{2192} Напрямую");
                    }
                    ID_DOM_TGT_DIRECT => {
                        st.target_proxy = false;
                        set_hwnd_text(st.tgt_proxy_btn, "\u{2192} Через VPN");
                        set_hwnd_text(st.tgt_direct_btn, "\u{2713} \u{2192} Напрямую");
                    }
                    x if (ID_DOM_PRESET_BASE..ID_DOM_PRESET_BASE + DOMAIN_PRESETS.len())
                        .contains(&x) =>
                    {
                        let idx = x - ID_DOM_PRESET_BASE;
                        toggle_preset_domains(st, DOMAIN_PRESETS[idx].1);
                    }
                    ID_DOM_CAP_TOGGLE => {
                        if st.capturing {
                            st.capturing = false;
                            let _ = KillTimer(hwnd, TIMER_CAPTURE);
                            set_hwnd_text(st.cap_btn, "\u{25B6} Захват 30 с");
                            let c = st.client.clone();
                            let _ = thread::spawn(move || c.capture_stop());
                        } else {
                            st.capturing = true;
                            set_hwnd_text(st.cap_btn, "\u{23F9} Стоп (30 с)");
                            set_hwnd_text(
                                st.cap_status,
                                "Захват запущен — откройте сайт или программу...",
                            );
                            let c = st.client.clone();
                            let _ = thread::spawn(move || {
                                let _ = c.capture_start();
                            });
                            let _ = SetTimer(hwnd, TIMER_CAPTURE, 1200, None);
                        }
                    }
                    ID_DOM_CAP_ADD_VPN | ID_DOM_CAP_ADD_DIR => {
                        let sel = SendMessageW(st.cap_list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                        if sel >= 0 && (sel as usize) < st.captured_domains.len() {
                            let dom = st.captured_domains[sel as usize].clone();
                            let to_vpn = id == ID_DOM_CAP_ADD_VPN;
                            add_captured_domain(st, &dom, to_vpn);
                            set_hwnd_text(
                                st.cap_status,
                                &format!(
                                    "Добавлено: {dom} \u{2192} {}",
                                    if to_vpn {
                                        "Через VPN"
                                    } else {
                                        "Напрямую"
                                    }
                                ),
                            );
                        }
                    }
                    ID_DOM_SAVE => {
                        if st.capturing {
                            let c = st.client.clone();
                            let _ = thread::spawn(move || c.capture_stop());
                        }
                        st.result = Some(DomainRulesResult {
                            direct_text: get_hwnd_text(st.direct_box),
                            proxy_text: get_hwnd_text(st.proxy_box),
                        });
                        st.done.store(true, Ordering::Release);
                    }
                    ID_DOM_CANCEL => {
                        if st.capturing {
                            let c = st.client.clone();
                            let _ = thread::spawn(move || c.capture_stop());
                        }
                        st.done.store(true, Ordering::Release);
                    }
                    x if x == IDCANCEL.0 as usize => {
                        if st.capturing {
                            let c = st.client.clone();
                            let _ = thread::spawn(move || c.capture_stop());
                        }
                        st.done.store(true, Ordering::Release);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_CAPTURE);
            if st.capturing {
                st.capturing = false;
                let c = st.client.clone();
                let _ = thread::spawn(move || c.capture_stop());
            }
            st.done.store(true, Ordering::Release);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn show_domain_rules_dialog(
    owner: HWND,
    client: Arc<DaemonClient>,
    current_direct: &[String],
    current_proxy: &[String],
) -> Option<DomainRulesResult> {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let res = DarkResources::new(dpi);
    let Ok(dlg) = create_modal_window(
        owner,
        "UM_DomainRulesDlg",
        "Исключения доменов",
        468,
        500,
        domain_dlg_wnd_proc,
        dpi,
    ) else {
        return None;
    };

    let f = res.font;
    let fb = res.font_bold;

    create_child(
        dlg,
        "STATIC",
        "Быстрые пресеты",
        0,
        16,
        12,
        160,
        20,
        0,
        fb,
        dpi,
    );
    let tgt_proxy_btn = create_button(
        dlg,
        "\u{2713} \u{2192} Через VPN",
        228,
        8,
        112,
        24,
        ID_DOM_TGT_PROXY,
        f,
        dpi,
    );
    let tgt_direct_btn = create_button(
        dlg,
        "\u{2192} Напрямую",
        346,
        8,
        106,
        24,
        ID_DOM_TGT_DIRECT,
        f,
        dpi,
    );

    let mut px = 16;
    for (i, (label, _)) in DOMAIN_PRESETS.iter().enumerate() {
        let bw = if *label == "Стриминг" {
            86
        } else if *label == "AI" {
            52
        } else {
            76
        };
        create_button(dlg, label, px, 38, bw, 24, ID_DOM_PRESET_BASE + i, f, dpi);
        px += bw + 6;
    }

    // Live 30s Capture
    create_child(
        dlg,
        "STATIC",
        "Живой захват доменов",
        0,
        16,
        74,
        210,
        20,
        0,
        fb,
        dpi,
    );
    let cap_btn = create_button(
        dlg,
        "\u{25B6} Захват 30 с",
        336,
        70,
        116,
        24,
        ID_DOM_CAP_TOGGLE,
        fb,
        dpi,
    );
    let cap_status = create_child(
        dlg,
        "STATIC",
        "Нажмите «Захват 30 с», чтобы увидеть домены браузера/программ",
        0,
        16,
        98,
        436,
        18,
        0,
        f,
        dpi,
    );
    let cap_list = create_child(
        dlg,
        "LISTBOX",
        "",
        WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32 | WS_TABSTOP.0,
        16,
        118,
        344,
        84,
        ID_DOM_CAP_LIST,
        f,
        dpi,
    );
    create_button(dlg, "+ VPN", 366, 118, 86, 28, ID_DOM_CAP_ADD_VPN, fb, dpi);
    create_button(dlg, "+ Прямо", 366, 152, 86, 28, ID_DOM_CAP_ADD_DIR, f, dpi);

    create_child(
        dlg,
        "STATIC",
        "Всегда напрямую (без VPN)",
        0,
        16,
        212,
        436,
        18,
        0,
        fb,
        dpi,
    );
    let direct_box = create_child(
        dlg,
        "EDIT",
        &current_direct.join("\r\n"),
        WS_BORDER.0
            | WS_VSCROLL.0
            | ES_MULTILINE as u32
            | ES_AUTOVSCROLL as u32
            | ES_WANTRETURN as u32
            | WS_TABSTOP.0,
        16,
        232,
        436,
        88,
        ID_DOM_DIRECT_BOX,
        f,
        dpi,
    );

    create_child(
        dlg,
        "STATIC",
        "Всегда через VPN (исключения из «Сайты РФ напрямую»)",
        0,
        16,
        328,
        436,
        18,
        0,
        fb,
        dpi,
    );
    let proxy_box = create_child(
        dlg,
        "EDIT",
        &current_proxy.join("\r\n"),
        WS_BORDER.0
            | WS_VSCROLL.0
            | ES_MULTILINE as u32
            | ES_AUTOVSCROLL as u32
            | ES_WANTRETURN as u32
            | WS_TABSTOP.0,
        16,
        348,
        436,
        88,
        ID_DOM_PROXY_BOX,
        f,
        dpi,
    );

    create_button(dlg, "Отмена", 16, 452, 214, 32, ID_DOM_CANCEL, f, dpi);
    create_button(dlg, "Сохранить", 238, 452, 214, 32, ID_DOM_SAVE, fb, dpi);

    let (tx, rx) = mpsc::channel();
    let done_flag = Arc::new(AtomicBool::new(false));
    let state = Box::new(RefCell::new(DomainDlgState {
        res,
        client,
        target_proxy: true,
        tgt_proxy_btn,
        tgt_direct_btn,
        cap_btn,
        cap_list,
        cap_status,
        direct_box,
        proxy_box,
        capturing: false,
        capture_poll_in_flight: false,
        captured_domains: Vec::new(),
        rx,
        tx,
        result: None,
        done: Arc::clone(&done_flag),
    }));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            state.as_ref() as *const RefCell<DomainDlgState> as isize,
        );
    }
    run_modal_loop(owner, dlg, &done_flag);
    state.into_inner().result.take()
}

// ============================================================================
// 3. SubscriptionsDialog
// ============================================================================

const ID_SUB_URL: usize = 301;
const ID_SUB_ADD: usize = 302;
const ID_SUB_COMBO: usize = 303;
const ID_SUB_REFRESH: usize = 304;
const ID_SUB_PROBE: usize = 305;
const ID_SUB_AUTO: usize = 306;
const ID_SUB_DEL: usize = 307;
const ID_SUB_SEARCH: usize = 308;
const ID_SUB_NODES: usize = 309;
const ID_SUB_PIN: usize = 310;
const ID_SUB_EXCL_SEL: usize = 311;
const ID_SUB_EXCL_RU: usize = 312;
const ID_SUB_RESTORE: usize = 313;
const ID_SUB_CLOSE: usize = 314;

enum SubAsyncMsg {
    SubsLoaded(Option<Vec<SubscriptionView>>, String),
    ProfileActivated(
        Option<Box<unitymesh_core::models::StatusResponse>>,
        String,
        String,
    ),
}

struct SubsDlgState {
    res: DarkResources,
    client: Arc<DaemonClient>,
    subs: Vec<SubscriptionView>,
    subs_loaded: bool,
    selected_sub_id: String,
    active_profile: String,
    preferred_profile: String,
    visible_node_ids: Vec<(String, String)>, // (id, key)
    profile_changed: bool,
    busy: bool,

    url_edit: HWND,
    sub_combo: HWND,
    meta_lbl: HWND,
    search_edit: HWND,
    nodes_list: HWND,
    del_ru_btn: HWND,
    restore_btn: HWND,
    status_lbl: HWND,

    tx: mpsc::Sender<SubAsyncMsg>,
    rx: mpsc::Receiver<SubAsyncMsg>,
    done: Arc<AtomicBool>,
}

fn rebuild_subs_ui(st: &mut SubsDlgState) {
    unsafe {
        SendMessageW(st.sub_combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
    }
    if st.subs.is_empty() {
        st.selected_sub_id.clear();
        set_hwnd_text(
            st.meta_lbl,
            "Нет подписок — вставьте ссылку выше и нажмите «+ Добавить».",
        );
        unsafe {
            SendMessageW(st.nodes_list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        }
        st.visible_node_ids.clear();
        set_hwnd_text(st.del_ru_btn, "Удалить РФ (0)");
        set_hwnd_text(st.restore_btn, "Вернуть скрытые (0)");
        return;
    }

    let mut sel_idx = 0usize;
    for (i, s) in st.subs.iter().enumerate() {
        if s.id == st.selected_sub_id {
            sel_idx = i;
        }
        let item = to_wide_nul(&format!("{} ({} серв.)", s.name, s.nodes.len()));
        unsafe {
            SendMessageW(
                st.sub_combo,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(item.as_ptr() as isize),
            );
        }
    }
    st.selected_sub_id = st.subs[sel_idx].id.clone();
    unsafe {
        SendMessageW(st.sub_combo, CB_SETCURSEL, WPARAM(sel_idx), LPARAM(0));
    }
    rebuild_subs_nodes_list(st);
}

fn rebuild_subs_nodes_list(st: &mut SubsDlgState) {
    unsafe {
        SendMessageW(st.nodes_list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
    }
    st.visible_node_ids.clear();
    let Some(cur) = st.subs.iter().find(|s| s.id == st.selected_sub_id) else {
        return;
    };

    let ru_cnt = cur.nodes.iter().filter(|n| n.is_ru).count();
    set_hwnd_text(st.del_ru_btn, &format!("Удалить РФ ({ru_cnt})"));
    set_hwnd_text(
        st.restore_btn,
        &format!("Вернуть скрытые ({})", cur.excluded_count),
    );

    let mode_tag = if st.preferred_profile == format!("sub_auto_{}", cur.id) {
        " • ★ Автоподбор"
    } else {
        ""
    };
    set_hwnd_text(
        st.meta_lbl,
        &format!(
            "{} — {} серв. • скрыто {} • {}{mode_tag}",
            cur.name,
            cur.nodes.len(),
            cur.excluded_count,
            cur.updated_at
        ),
    );

    let q = get_hwnd_text(st.search_edit).trim().to_lowercase();
    for n in &cur.nodes {
        if !q.is_empty()
            && !n.name.to_lowercase().contains(&q)
            && !n.country.to_lowercase().contains(&q)
            && !n.scheme.to_lowercase().contains(&q)
        {
            continue;
        }
        let proto = if n.scheme == "hysteria2" {
            "HY2".to_string()
        } else {
            n.scheme.to_ascii_uppercase()
        };
        let ru_mark = if n.is_ru { " [RU]" } else { "" };
        let rtt_str = if n.rtt_ms > 0 {
            format!(" — {} мс", n.rtt_ms)
        } else {
            String::new()
        };
        let act_mark = if st.preferred_profile == n.id {
            "★ [Вручную] "
        } else if st.active_profile == n.id {
            "✓ [Авто] "
        } else {
            ""
        };
        let row_txt = format!("{act_mark}{}  [{proto}]{ru_mark}{rtt_str}", n.name);
        let w = to_wide_nul(&row_txt);
        unsafe {
            SendMessageW(
                st.nodes_list,
                LB_ADDSTRING,
                WPARAM(0),
                LPARAM(w.as_ptr() as isize),
            );
        }
        st.visible_node_ids.push((n.id.clone(), n.key.clone()));
    }
}

fn spawn_subs_call(
    hwnd: HWND,
    st: &mut SubsDlgState,
    method: &'static str,
    path: &'static str,
    body: Option<String>,
    wait_msg: &str,
    ok_msg: String,
) {
    if st.busy {
        return;
    }
    st.busy = true;
    set_hwnd_text(st.status_lbl, wait_msg);
    let client = st.client.clone();
    let tx = st.tx.clone();
    let hw_raw = hwnd.0 as usize;
    let _ = thread::spawn(move || {
        let parsed = client
            .call_raw_json(method, path, body.as_deref(), 25000)
            .and_then(|raw| {
                serde_json::from_str::<unitymesh_core::models::SubscriptionsResponse>(&raw).ok()
            })
            .map(|r| r.subscriptions);
        let _ = tx.send(SubAsyncMsg::SubsLoaded(parsed, ok_msg));
        unsafe {
            let _ = PostMessageW(
                HWND(hw_raw as *mut core::ffi::c_void),
                WM_DLG_ASYNC,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn spawn_activate_profile(
    hwnd: HWND,
    st: &mut SubsDlgState,
    profile_id: String,
    wait_msg: &str,
    ok_msg: String,
) {
    if st.busy {
        return;
    }
    st.busy = true;
    set_hwnd_text(st.status_lbl, wait_msg);
    let client = st.client.clone();
    let tx = st.tx.clone();
    let hw_raw = hwnd.0 as usize;
    let body = serde_json::json!({ "profile": profile_id, "auto_connect": true }).to_string();
    let _ = thread::spawn(move || {
        let gs = client.post_status_action("/config/profile", Some(&body), 35000);
        let resp = if gs.online {
            Some(Box::new(gs.status))
        } else {
            None
        };
        let _ = tx.send(SubAsyncMsg::ProfileActivated(resp, profile_id, ok_msg));
        unsafe {
            let _ = PostMessageW(
                HWND(hw_raw as *mut core::ffi::c_void),
                WM_DLG_ASYNC,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

unsafe extern "system" fn subs_dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<SubsDlgState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    let Ok(mut st_guard) = cell.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let st: &mut SubsDlgState = &mut st_guard;
    match msg {
        WM_ERASEBKGND => st.res.handle_erase_bkgnd(hwnd, wparam),
        WM_DRAWITEM => st.res.handle_draw_item(
            lparam,
            &[ID_SUB_ADD, ID_SUB_AUTO, ID_SUB_PIN],
            &[ID_SUB_DEL],
        ),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            st.res.handle_ctlcolor(msg, wparam)
        }
        WM_DLG_ASYNC => {
            while let Ok(ev) = st.rx.try_recv() {
                st.busy = false;
                match ev {
                    SubAsyncMsg::SubsLoaded(Some(list), ok_msg) => {
                        st.subs = list;
                        st.subs_loaded = true;
                        rebuild_subs_ui(st);
                        set_hwnd_text(st.status_lbl, &ok_msg);
                    }
                    SubAsyncMsg::SubsLoaded(None, _) => {
                        set_hwnd_text(
                            st.status_lbl,
                            "Не удалось выполнить запрос (проверьте ссылку или сеть)",
                        );
                    }
                    SubAsyncMsg::ProfileActivated(Some(ds), pref, ok_msg) => {
                        st.preferred_profile = pref;
                        st.active_profile = ds.active_profile.clone();
                        st.profile_changed = true;
                        rebuild_subs_nodes_list(st);
                        set_hwnd_text(st.status_lbl, &ok_msg);
                    }
                    SubAsyncMsg::ProfileActivated(None, _, _) => {
                        set_hwnd_text(
                            st.status_lbl,
                            "Не удалось переключить сервер (превышен таймаут)",
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match (id, code) {
                (ID_SUB_COMBO, c) if c == CBN_SELCHANGE => {
                    let sel = SendMessageW(st.sub_combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                    if sel >= 0 && (sel as usize) < st.subs.len() {
                        st.selected_sub_id = st.subs[sel as usize].id.clone();
                        rebuild_subs_nodes_list(st);
                    }
                }
                (ID_SUB_SEARCH, c) if c == EN_CHANGE => {
                    rebuild_subs_nodes_list(st);
                }
                (ID_SUB_NODES, c) if c == LBN_DBLCLK => {
                    let count = SendMessageW(st.nodes_list, LB_GETSELCOUNT, WPARAM(0), LPARAM(0)).0;
                    if count > 0 {
                        let mut indices = vec![0i32; count as usize];
                        let got = SendMessageW(
                            st.nodes_list,
                            LB_GETSELITEMS,
                            WPARAM(indices.len()),
                            LPARAM(indices.as_mut_ptr() as isize),
                        )
                        .0;
                        if got > 0 {
                            let idx = indices[0] as usize;
                            if let Some((node_id, _)) = st.visible_node_ids.get(idx).cloned() {
                                spawn_activate_profile(
                                    hwnd,
                                    st,
                                    node_id,
                                    "Подключаем выбранный сервер...",
                                    "Сервер закреплён вручную".to_string(),
                                );
                            }
                        }
                    }
                }
                (ID_SUB_ADD, 0) => {
                    let url = get_hwnd_text(st.url_edit).trim().to_string();
                    if !(url.starts_with("http://") || url.starts_with("https://")) {
                        set_hwnd_text(
                            st.status_lbl,
                            "Введите корректную http:// или https:// ссылку подписки",
                        );
                        return LRESULT(0);
                    }
                    set_hwnd_text(st.url_edit, "");
                    let body = serde_json::json!({ "url": url }).to_string();
                    spawn_subs_call(
                        hwnd,
                        st,
                        "POST",
                        "/subscriptions/add",
                        Some(body),
                        "Загружаем и разбираем серверы подписки...",
                        "Подписка добавлена".to_string(),
                    );
                }
                (ID_SUB_REFRESH, 0) => {
                    if !st.selected_sub_id.is_empty() {
                        let body = serde_json::json!({ "id": st.selected_sub_id }).to_string();
                        spawn_subs_call(
                            hwnd,
                            st,
                            "POST",
                            "/subscriptions/refresh",
                            Some(body),
                            "Обновляем список серверов...",
                            "Список серверов обновлён".to_string(),
                        );
                    }
                }
                (ID_SUB_PROBE, 0) => {
                    if !st.selected_sub_id.is_empty() {
                        let body = serde_json::json!({ "sub_id": st.selected_sub_id }).to_string();
                        spawn_subs_call(
                            hwnd,
                            st,
                            "POST",
                            "/subscriptions/probe",
                            Some(body),
                            "Замеряем задержку до серверов...",
                            "Пинг серверов обновлён".to_string(),
                        );
                    }
                }
                (ID_SUB_AUTO, 0) => {
                    if !st.selected_sub_id.is_empty() {
                        let pid = format!("sub_auto_{}", st.selected_sub_id);
                        spawn_activate_profile(
                            hwnd,
                            st,
                            pid,
                            "Запускаем автоподбор быстрого сервера в подписке...",
                            "Автоподбор в подписке включён".to_string(),
                        );
                    }
                }
                (ID_SUB_DEL, 0) => {
                    if !st.selected_sub_id.is_empty() {
                        st.profile_changed = true;
                        let body = serde_json::json!({ "id": st.selected_sub_id }).to_string();
                        spawn_subs_call(
                            hwnd,
                            st,
                            "POST",
                            "/subscriptions/delete",
                            Some(body),
                            "Удаляем подписку...",
                            "Подписка удалена".to_string(),
                        );
                    }
                }
                (ID_SUB_PIN, 0) => {
                    let count = SendMessageW(st.nodes_list, LB_GETSELCOUNT, WPARAM(0), LPARAM(0)).0;
                    if count > 0 {
                        let mut indices = vec![0i32; count as usize];
                        let got = SendMessageW(
                            st.nodes_list,
                            LB_GETSELITEMS,
                            WPARAM(indices.len()),
                            LPARAM(indices.as_mut_ptr() as isize),
                        )
                        .0;
                        if got > 0 {
                            let idx = indices[0] as usize;
                            if let Some((node_id, _)) = st.visible_node_ids.get(idx).cloned() {
                                spawn_activate_profile(
                                    hwnd,
                                    st,
                                    node_id,
                                    "Подключаем выбранный сервер...",
                                    "Сервер закреплён вручную".to_string(),
                                );
                            }
                        }
                    }
                }
                (ID_SUB_EXCL_SEL, 0) => {
                    let count = SendMessageW(st.nodes_list, LB_GETSELCOUNT, WPARAM(0), LPARAM(0)).0;
                    if count > 0 && !st.selected_sub_id.is_empty() {
                        let mut indices = vec![0i32; count as usize];
                        let got = SendMessageW(
                            st.nodes_list,
                            LB_GETSELITEMS,
                            WPARAM(indices.len()),
                            LPARAM(indices.as_mut_ptr() as isize),
                        )
                        .0;
                        let keys: Vec<String> = indices[..got.max(0) as usize]
                            .iter()
                            .filter_map(|&idx| {
                                st.visible_node_ids
                                    .get(idx as usize)
                                    .map(|(_, k)| k.clone())
                            })
                            .collect();
                        if !keys.is_empty() {
                            st.profile_changed = true;
                            let n = keys.len();
                            let body = serde_json::json!({
                                "sub_id": st.selected_sub_id,
                                "keys": keys
                            })
                            .to_string();
                            spawn_subs_call(
                                hwnd,
                                st,
                                "POST",
                                "/subscriptions/nodes/exclude",
                                Some(body),
                                "Удаляем выбранные серверы...",
                                format!("Удалено серверов: {n}"),
                            );
                        }
                    }
                }
                (ID_SUB_EXCL_RU, 0) => {
                    if let Some(cur) = st.subs.iter().find(|s| s.id == st.selected_sub_id) {
                        let keys: Vec<String> = cur
                            .nodes
                            .iter()
                            .filter(|n| n.is_ru)
                            .map(|n| n.key.clone())
                            .collect();
                        if !keys.is_empty() {
                            st.profile_changed = true;
                            let n = keys.len();
                            let body = serde_json::json!({
                                "sub_id": st.selected_sub_id,
                                "keys": keys
                            })
                            .to_string();
                            spawn_subs_call(
                                hwnd,
                                st,
                                "POST",
                                "/subscriptions/nodes/exclude",
                                Some(body),
                                "Удаляем российские серверы...",
                                format!("Удалено серверов РФ: {n}"),
                            );
                        }
                    }
                }
                (ID_SUB_RESTORE, 0) => {
                    if !st.selected_sub_id.is_empty() {
                        let body = serde_json::json!({ "sub_id": st.selected_sub_id }).to_string();
                        spawn_subs_call(
                            hwnd,
                            st,
                            "POST",
                            "/subscriptions/nodes/restore",
                            Some(body),
                            "Возвращаем скрытые серверы...",
                            "Скрытые серверы восстановлены".to_string(),
                        );
                    }
                }
                (ID_SUB_CLOSE, 0) => {
                    st.done.store(true, Ordering::Release);
                }
                (x, 0) if x == IDCANCEL.0 as usize => {
                    st.done.store(true, Ordering::Release);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            st.done.store(true, Ordering::Release);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn show_subscriptions_dialog(
    owner: HWND,
    client: Arc<DaemonClient>,
    active_profile: &str,
    preferred_profile: &str,
) -> SubscriptionsDialogResult {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let res = DarkResources::new(dpi);
    let Ok(dlg) = create_modal_window(
        owner,
        "UM_SubscriptionsDlg",
        "Подписки VPN (VLESS / Trojan / VMess / Hy2)",
        584,
        468,
        subs_dlg_wnd_proc,
        dpi,
    ) else {
        return SubscriptionsDialogResult {
            subscriptions: None,
            profile_changed: false,
        };
    };

    let f = res.font;
    let fb = res.font_bold;

    create_child(
        dlg,
        "STATIC",
        "Подписки и скрытые серверы хранятся локально на вашем ПК.",
        0,
        16,
        10,
        552,
        18,
        0,
        f,
        dpi,
    );
    let url_edit = create_child(
        dlg,
        "EDIT",
        "",
        WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0,
        16,
        32,
        444,
        25,
        ID_SUB_URL,
        f,
        dpi,
    );
    create_button(dlg, "+ Добавить", 466, 31, 102, 27, ID_SUB_ADD, fb, dpi);

    let sub_combo = create_child(
        dlg,
        "COMBOBOX",
        "",
        CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
        16,
        66,
        220,
        200,
        ID_SUB_COMBO,
        f,
        dpi,
    );
    create_button(
        dlg,
        "\u{21BB} Обновить",
        242,
        65,
        86,
        26,
        ID_SUB_REFRESH,
        f,
        dpi,
    );
    create_button(dlg, "\u{26A1} Пинг", 332, 65, 68, 26, ID_SUB_PROBE, f, dpi);
    create_button(
        dlg,
        "\u{2605} Автоподбор",
        404,
        65,
        118,
        26,
        ID_SUB_AUTO,
        fb,
        dpi,
    );
    create_button(dlg, "\u{2715}", 526, 65, 42, 26, ID_SUB_DEL, f, dpi);

    let meta_lbl = create_child(
        dlg,
        "STATIC",
        "Загрузка подписок...",
        0,
        16,
        98,
        552,
        18,
        0,
        f,
        dpi,
    );
    let search_edit = create_child(
        dlg,
        "EDIT",
        "",
        WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0,
        16,
        120,
        552,
        24,
        ID_SUB_SEARCH,
        f,
        dpi,
    );

    let nodes_list = create_child(
        dlg,
        "LISTBOX",
        "",
        WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32 | LBS_EXTENDEDSEL as u32 | WS_TABSTOP.0,
        16,
        150,
        552,
        232,
        ID_SUB_NODES,
        f,
        dpi,
    );

    create_button(
        dlg,
        "Выбрать (закрепить)",
        16,
        390,
        144,
        28,
        ID_SUB_PIN,
        fb,
        dpi,
    );
    create_button(
        dlg,
        "Удалить выбранные",
        166,
        390,
        134,
        28,
        ID_SUB_EXCL_SEL,
        f,
        dpi,
    );
    let del_ru_btn = create_button(
        dlg,
        "Удалить РФ (0)",
        306,
        390,
        122,
        28,
        ID_SUB_EXCL_RU,
        f,
        dpi,
    );
    let restore_btn = create_button(
        dlg,
        "Вернуть скрытые (0)",
        434,
        390,
        134,
        28,
        ID_SUB_RESTORE,
        f,
        dpi,
    );

    let status_lbl = create_child(
        dlg,
        "STATIC",
        "Загружаем подписки...",
        0,
        16,
        428,
        444,
        22,
        0,
        f,
        dpi,
    );
    create_button(dlg, "Закрыть", 470, 424, 98, 28, ID_SUB_CLOSE, f, dpi);

    let (tx, rx) = mpsc::channel();
    let done_flag = Arc::new(AtomicBool::new(false));
    let state = Box::new(RefCell::new(SubsDlgState {
        res,
        client,
        subs: Vec::new(),
        subs_loaded: false,
        selected_sub_id: String::new(),
        active_profile: active_profile.to_string(),
        preferred_profile: preferred_profile.to_string(),
        visible_node_ids: Vec::new(),
        profile_changed: false,
        busy: false,
        url_edit,
        sub_combo,
        meta_lbl,
        search_edit,
        nodes_list,
        del_ru_btn,
        restore_btn,
        status_lbl,
        tx,
        rx,
        done: Arc::clone(&done_flag),
    }));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            state.as_ref() as *const RefCell<SubsDlgState> as isize,
        );
    }
    if let Ok(mut st) = state.try_borrow_mut() {
        spawn_subs_call(
            dlg,
            &mut st,
            "GET",
            "/subscriptions",
            None,
            "Загружаем подписки...",
            String::new(),
        );
    }
    run_modal_loop(owner, dlg, &done_flag);
    let inner = state.into_inner();
    SubscriptionsDialogResult {
        subscriptions: if inner.subs_loaded {
            Some(inner.subs)
        } else {
            None
        },
        profile_changed: inner.profile_changed,
    }
}

// ============================================================================
// 4. LeakCheckDialog
// ============================================================================

const ID_LEAK_GEO_UPD: usize = 401;
const ID_LEAK_RETRY: usize = 402;
const ID_LEAK_CLOSE: usize = 403;

enum LeakAsyncMsg {
    Result(Option<LeakCheckResult>),
    GeoResult(Option<GeodataUpdateResult>),
}

struct LeakDlgState {
    res: DarkResources,
    client: Arc<DaemonClient>,
    val_vpn_ip: HWND,
    val_dir_ip: HWND,
    val_doh: HWND,
    val_ipv6: HWND,
    val_geo: HWND,
    note_lbl: HWND,
    busy: bool,
    geo_ticks: u32,
    tx: mpsc::Sender<LeakAsyncMsg>,
    rx: mpsc::Receiver<LeakAsyncMsg>,
    done: Arc<AtomicBool>,
}

fn spawn_leak_check(hwnd: HWND, st: &mut LeakDlgState) {
    if st.busy {
        return;
    }
    st.busy = true;
    set_hwnd_text(
        st.note_lbl,
        "Проверяем VPN IP, прямой IP, DoH, IPv6 и даты баз РФ...",
    );
    let c = st.client.clone();
    let tx = st.tx.clone();
    let hw_raw = hwnd.0 as usize;
    let _ = thread::spawn(move || {
        let r = c.check_leaks();
        let _ = tx.send(LeakAsyncMsg::Result(r));
        unsafe {
            let _ = PostMessageW(
                HWND(hw_raw as *mut core::ffi::c_void),
                WM_DLG_ASYNC,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

unsafe extern "system" fn leak_dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<LeakDlgState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    let Ok(mut st_guard) = cell.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let st: &mut LeakDlgState = &mut st_guard;
    match msg {
        WM_ERASEBKGND => st.res.handle_erase_bkgnd(hwnd, wparam),
        WM_DRAWITEM => st.res.handle_draw_item(lparam, &[ID_LEAK_GEO_UPD], &[]),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            st.res.handle_ctlcolor(msg, wparam)
        }
        WM_TIMER if wparam.0 == TIMER_GEODATA => {
            st.geo_ticks += 1;
            spawn_leak_check(hwnd, st);
            if st.geo_ticks >= 6 {
                let _ = KillTimer(hwnd, TIMER_GEODATA);
            }
            LRESULT(0)
        }
        WM_DLG_ASYNC => {
            while let Ok(ev) = st.rx.try_recv() {
                match ev {
                    LeakAsyncMsg::Result(Some(d)) => {
                        st.busy = false;
                        let vpn_txt = if !d.vpn_enabled {
                            "VPN выключен".to_string()
                        } else if !d.vpn_ip.is_empty() {
                            if d.vpn_loc.is_empty() {
                                d.vpn_ip.clone()
                            } else {
                                format!("{} ({})", d.vpn_ip, d.vpn_loc)
                            }
                        } else {
                            "Не определился".to_string()
                        };
                        set_hwnd_text(st.val_vpn_ip, &vpn_txt);

                        let dir_txt = if d.vpn_enabled && d.full_vpn {
                            "Full VPN: весь трафик через VPN".to_string()
                        } else if !d.direct_ip.is_empty() {
                            if d.split_ok {
                                format!("{} (сплит ОК)", d.direct_ip)
                            } else {
                                d.direct_ip.clone()
                            }
                        } else {
                            "Не определился".to_string()
                        };
                        set_hwnd_text(st.val_dir_ip, &dir_txt);

                        let doh_txt = if d.doh_ok {
                            "Активна (Xray + TUN DoH)"
                        } else if d.vpn_enabled {
                            "Отключена"
                        } else {
                            "Только при включённом VPN"
                        };
                        set_hwnd_text(st.val_doh, doh_txt);
                        set_hwnd_text(
                            st.val_ipv6,
                            if d.ipv6_note.is_empty() {
                                "OK"
                            } else {
                                &d.ipv6_note
                            },
                        );

                        let mut geo = format!("{} / {}", d.geosite_date, d.geoip_date);
                        if d.geodata_updating {
                            geo.push_str(" (обновляется...)");
                        } else if d.geodata_result == "up_to_date" {
                            geo.push_str(" (свежие)");
                        } else if d.geodata_result.starts_with("updated:") {
                            geo.push_str(" (обновлены)");
                        }
                        set_hwnd_text(st.val_geo, &geo);
                        if !d.geodata_updating {
                            let _ = KillTimer(hwnd, TIMER_GEODATA);
                        }

                        let route_ok = if d.full_vpn {
                            !d.vpn_ip.is_empty()
                        } else {
                            d.split_ok
                        };
                        let note = if d.vpn_enabled
                            && route_ok
                            && d.doh_ok
                            && d.ipv6_state != "warn"
                        {
                            if d.full_vpn {
                                format!(
                                    "Полный VPN работает чисто: выход через {} без утечек.",
                                    d.vpn_ip
                                )
                            } else {
                                format!("Сплит-туннель работает чисто: VPN {}, сайты РФ напрямую без утечек.", d.vpn_ip)
                            }
                        } else if !d.vpn_enabled {
                            "Включите VPN, чтобы проверить выходной IP туннеля и DoH.".to_string()
                        } else {
                            "Проверка завершена — обратите внимание на пункты выше.".to_string()
                        };
                        set_hwnd_text(st.note_lbl, &note);
                    }
                    LeakAsyncMsg::Result(None) => {
                        st.busy = false;
                        set_hwnd_text(st.note_lbl, "Служба не ответила на запрос проверки.");
                    }
                    LeakAsyncMsg::GeoResult(Some(g)) => {
                        set_hwnd_text(
                            st.note_lbl,
                            if g.message.is_empty() {
                                "Запрос отправлен"
                            } else {
                                &g.message
                            },
                        );
                        if g.running {
                            st.geo_ticks = 0;
                            let _ = SetTimer(hwnd, TIMER_GEODATA, 3500, None);
                        }
                    }
                    LeakAsyncMsg::GeoResult(None) => {
                        set_hwnd_text(st.note_lbl, "Не удалось запустить обновление баз РФ.");
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if code == 0 {
                match id {
                    ID_LEAK_GEO_UPD => {
                        set_hwnd_text(
                            st.note_lbl,
                            "Загружаем свежие базы geosite.dat и geoip.dat через VPN...",
                        );
                        let c = st.client.clone();
                        let tx = st.tx.clone();
                        let hw_raw = hwnd.0 as usize;
                        let _ = thread::spawn(move || {
                            let r = c.trigger_geodata_update();
                            let _ = tx.send(LeakAsyncMsg::GeoResult(r));
                            let _ = PostMessageW(
                                HWND(hw_raw as *mut core::ffi::c_void),
                                WM_DLG_ASYNC,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        });
                    }
                    ID_LEAK_RETRY => spawn_leak_check(hwnd, st),
                    ID_LEAK_CLOSE => st.done.store(true, Ordering::Release),
                    x if x == IDCANCEL.0 as usize => st.done.store(true, Ordering::Release),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_GEODATA);
            st.done.store(true, Ordering::Release);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn show_leak_check_dialog(owner: HWND, client: Arc<DaemonClient>) {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let res = DarkResources::new(dpi);
    let Ok(dlg) = create_modal_window(
        owner,
        "UM_LeakCheckDlg",
        "Проверка IP, утечек и баз РФ",
        462,
        258,
        leak_dlg_wnd_proc,
        dpi,
    ) else {
        return;
    };

    let f = res.font;
    let fb = res.font_bold;

    let add_row = |y: i32, lbl: &str| -> HWND {
        create_child(dlg, "STATIC", lbl, 0, 16, y, 180, 22, 0, f, dpi);
        create_child(
            dlg,
            "STATIC",
            "Проверяем...",
            0,
            200,
            y,
            246,
            22,
            0,
            fb,
            dpi,
        )
    };
    let val_vpn_ip = add_row(16, "Внешний IP (через VPN):");
    let val_dir_ip = add_row(44, "Прямой IP (обход РФ):");
    let val_doh = add_row(72, "Защита DNS (DoH):");
    let val_ipv6 = add_row(100, "Утечка IPv6:");
    let val_geo = add_row(128, "Базы РФ (geosite / geoip):");

    let note_lbl = create_child(
        dlg,
        "STATIC",
        "Выполняется живая проверка сплит-туннеля и утечек...",
        0,
        16,
        164,
        430,
        36,
        0,
        f,
        dpi,
    );

    create_button(
        dlg,
        "Обновить базы РФ",
        16,
        212,
        162,
        30,
        ID_LEAK_GEO_UPD,
        fb,
        dpi,
    );
    create_button(dlg, "Повторить", 186, 212, 126, 30, ID_LEAK_RETRY, f, dpi);
    create_button(dlg, "Закрыть", 320, 212, 126, 30, ID_LEAK_CLOSE, f, dpi);

    let (tx, rx) = mpsc::channel();
    let done_flag = Arc::new(AtomicBool::new(false));
    let state = Box::new(RefCell::new(LeakDlgState {
        res,
        client,
        val_vpn_ip,
        val_dir_ip,
        val_doh,
        val_ipv6,
        val_geo,
        note_lbl,
        busy: false,
        geo_ticks: 0,
        tx,
        rx,
        done: Arc::clone(&done_flag),
    }));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            state.as_ref() as *const RefCell<LeakDlgState> as isize,
        );
    }
    if let Ok(mut st) = state.try_borrow_mut() {
        spawn_leak_check(dlg, &mut st);
    }
    run_modal_loop(owner, dlg, &done_flag);
}

// ============================================================================
// 5. AppDiagDialog (+ Graceful Session-1 close + AutoFix)
// ============================================================================

const ID_DIAG_FIX: usize = 501;
const ID_DIAG_REFRESH: usize = 502;
const ID_DIAG_CLOSE: usize = 503;

struct AppDiagState {
    res: DarkResources,
    client: Arc<DaemonClient>,
    app_id: String,
    app_exe: String,
    app_mode: String,
    badge_lbl: HWND,
    metrics_lbl: HWND,
    summary_lbl: HWND,
    hint_lbl: HWND,
    samples_lbl: HWND,
    fix_btn: HWND,
    busy: bool,
    autofix_ran: bool,
    tx: mpsc::Sender<Option<AppDiagResult>>,
    rx: mpsc::Receiver<Option<AppDiagResult>>,
    done: Arc<AtomicBool>,
}

fn apply_app_diag_ui(st: &AppDiagState, r: &AppDiagResult) {
    let badge = if !r.ok {
        "Служба недоступна"
    } else if r.status == "ok" {
        "\u{2713} Трафик идёт через VPN"
    } else if r.status == "warn" {
        "! Обнаружен прямой трафик в обход VPN"
    } else if r.status == "off" {
        "VPN выключен"
    } else {
        "Нет активных внешних соединений"
    };
    set_hwnd_text(st.badge_lbl, badge);
    set_hwnd_text(
        st.metrics_lbl,
        &format!(
            "Процессы: {}   |   Прокси: {}   |   Mini-TUN: {}   |   Напрямую: {}",
            r.pids, r.via_proxy, r.via_tun, r.direct
        ),
    );
    set_hwnd_text(
        st.summary_lbl,
        if r.summary.is_empty() {
            "Нет данных."
        } else {
            &r.summary
        },
    );
    set_hwnd_text(st.hint_lbl, &r.hint);
    let samp = if r.sample_direct.is_empty() {
        String::new()
    } else {
        format!("Прямые подключения: {}", r.sample_direct.join(", "))
    };
    set_hwnd_text(st.samples_lbl, &samp);
    let can_fix = r.ok && (r.status == "warn" || r.status == "off" || r.direct > 0);
    unsafe {
        let _ = EnableWindow(st.fix_btn, can_fix);
    }
}

unsafe extern "system" fn app_diag_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AppDiagState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    let Ok(mut st_guard) = cell.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let st: &mut AppDiagState = &mut st_guard;
    match msg {
        WM_ERASEBKGND => st.res.handle_erase_bkgnd(hwnd, wparam),
        WM_DRAWITEM => st.res.handle_draw_item(lparam, &[ID_DIAG_FIX], &[]),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            st.res.handle_ctlcolor(msg, wparam)
        }
        WM_DLG_ASYNC => {
            while let Ok(res) = st.rx.try_recv() {
                st.busy = false;
                if let Some(d) = res {
                    apply_app_diag_ui(st, &d);
                } else {
                    set_hwnd_text(
                        st.badge_lbl,
                        "Не удалось починить (служба не ответила или занята)",
                    );
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if code == 0 {
                match id {
                    ID_DIAG_FIX if !st.busy => {
                        st.busy = true;
                        st.autofix_ran = true;
                        set_hwnd_text(st.badge_lbl, "Чиним маршруты и перезапускаем программу...");
                        let c = st.client.clone();
                        let app_id = st.app_id.clone();
                        let app_exe = st.app_exe.clone();
                        let app_mode = st.app_mode.clone();
                        let tx = st.tx.clone();
                        let hw_raw = hwnd.0 as usize;
                        let _ = thread::spawn(move || {
                            try_graceful_close_browser_session1(&app_exe, &app_mode);
                            let fix = c.autofix_app(&app_id);
                            let after = if fix.ok {
                                if fix.relaunch
                                    && !fix.exe.is_empty()
                                    && std::path::Path::new(&fix.exe).is_file()
                                {
                                    let _ = launch_app_process(
                                        &fix.exe,
                                        &fix.mode,
                                        fix.port,
                                        fix.http_port,
                                    );
                                    thread::sleep(Duration::from_millis(2500));
                                }
                                Some(c.diagnose_app(&app_id))
                            } else {
                                None
                            };
                            let _ = tx.send(after);
                            let _ = PostMessageW(
                                HWND(hw_raw as *mut core::ffi::c_void),
                                WM_DLG_ASYNC,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        });
                    }
                    ID_DIAG_REFRESH if !st.busy => {
                        st.busy = true;
                        set_hwnd_text(st.badge_lbl, "Проверяем соединения...");
                        let c = st.client.clone();
                        let app_id = st.app_id.clone();
                        let tx = st.tx.clone();
                        let hw_raw = hwnd.0 as usize;
                        let _ = thread::spawn(move || {
                            let d = c.diagnose_app(&app_id);
                            let _ = tx.send(Some(d));
                            let _ = PostMessageW(
                                HWND(hw_raw as *mut core::ffi::c_void),
                                WM_DLG_ASYNC,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        });
                    }
                    ID_DIAG_CLOSE => st.done.store(true, Ordering::Release),
                    x if x == IDCANCEL.0 as usize => st.done.store(true, Ordering::Release),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            st.done.store(true, Ordering::Release);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn show_app_diag_dialog(
    owner: HWND,
    client: Arc<DaemonClient>,
    app_id: &str,
    app_exe: &str,
    app_mode: &str,
    initial: &AppDiagResult,
) -> bool {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let res = DarkResources::new(dpi);
    let title = if initial.app_name.is_empty() {
        "Диагностика программы".to_string()
    } else {
        format!("Проверка: {}", initial.app_name)
    };
    let Ok(dlg) = create_modal_window(
        owner,
        "UM_AppDiagDlg",
        &title,
        436,
        308,
        app_diag_wnd_proc,
        dpi,
    ) else {
        return false;
    };

    let f = res.font;
    let fb = res.font_bold;

    let badge_lbl = create_child(dlg, "STATIC", "", 0, 16, 14, 404, 24, 0, fb, dpi);
    let metrics_lbl = create_child(dlg, "STATIC", "", 0, 16, 44, 404, 22, 0, f, dpi);
    let summary_lbl = create_child(dlg, "STATIC", "", 0, 16, 74, 404, 42, 0, f, dpi);
    let hint_lbl = create_child(dlg, "STATIC", "", 0, 16, 122, 404, 54, 0, f, dpi);
    let samples_lbl = create_child(dlg, "STATIC", "", 0, 16, 182, 404, 34, 0, f, dpi);

    let fix_btn = create_button(
        dlg,
        "Починить и перезапустить через VPN",
        16,
        224,
        404,
        30,
        ID_DIAG_FIX,
        fb,
        dpi,
    );
    create_button(
        dlg,
        "\u{21BB} Повторить",
        16,
        262,
        198,
        30,
        ID_DIAG_REFRESH,
        f,
        dpi,
    );
    create_button(dlg, "Закрыть", 222, 262, 198, 30, ID_DIAG_CLOSE, fb, dpi);

    let (tx, rx) = mpsc::channel();
    let done_flag = Arc::new(AtomicBool::new(false));
    let state = Box::new(RefCell::new(AppDiagState {
        res,
        client,
        app_id: app_id.to_string(),
        app_exe: app_exe.to_string(),
        app_mode: app_mode.to_string(),
        badge_lbl,
        metrics_lbl,
        summary_lbl,
        hint_lbl,
        samples_lbl,
        fix_btn,
        busy: false,
        autofix_ran: false,
        tx,
        rx,
        done: Arc::clone(&done_flag),
    }));
    if let Ok(st) = state.try_borrow() {
        apply_app_diag_ui(&st, initial);
    }
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            state.as_ref() as *const RefCell<AppDiagState> as isize,
        );
    }
    run_modal_loop(owner, dlg, &done_flag);
    state.into_inner().autofix_ran
}
