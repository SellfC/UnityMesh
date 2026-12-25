use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use unitymesh_core::client_helpers::{detect_app_mode, resolve_gui_preset_domains};
use unitymesh_core::models::AppEntry;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetWindowLongPtrW, KillTimer, SetWindowLongPtrW, EN_CHANGE, EN_KILLFOCUS,
    EN_SETFOCUS, GWLP_USERDATA, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SIZE,
    WM_TIMER,
};

use super::shell::{
    create_dark_edit, create_edit_hfont, create_frameless_modal, dip_from_lparam, draw_btn,
    draw_card, draw_dropdown_popup, draw_dropdown_trigger, draw_input_frame, draw_pill, draw_text,
    draw_tinted_card, ensure_mouse_tracking, get_edit_text, handle_fallback_paint, hit_test_list,
    invalidate_hwnd, run_deferred_shell_ops, run_modal_loop, set_hand_cursor, BtnTone,
    DeferredShellOp, DialogD2d, EditSpec, HitRect, ModalWindowCtx, PreviewConfig,
    TIMER_PREVIEW_EXIT, WM_DLG_ENTER, WM_DLG_ESCAPE,
};
use super::AddAppResult;
use crate::theme::{
    RectF, COL_BG_CARD, COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG, COL_DANGER_BORDER, COL_SAGE,
    COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use crate::win_helpers::{
    discover_candidate_apps, infer_display_name, open_file_dialog_exe, DiscoveredApp,
};

const DLG_W_DIP: f32 = 500.0;
const DLG_H_DIP: f32 = 464.0;

const ID_PATH_EDIT: usize = 102;
const ID_NAME_EDIT: usize = 104;
const ID_DOMAINS_EDIT: usize = 105;

const DROPDOWN_RECT: RectF = RectF::new(28.0, 88.0, 444.0, 32.0);
const PATH_RECT: RectF = RectF::new(28.0, 152.0, 342.0, 32.0);
const NAME_RECT: RectF = RectF::new(28.0, 216.0, 444.0, 30.0);
const DOMAINS_RECT: RectF = RectF::new(28.0, 276.0, 444.0, 30.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddAct {
    TitleDrag,
    Close,
    DropdownTrigger,
    DropdownBackdrop,
    DropdownItem(usize),
    PathFrame,
    Browse,
    NameFrame,
    DomainsFrame,
    Cancel,
    Submit,
}

struct AddAppState {
    hwnd: HWND,
    d2d: DialogD2d,
    dpi: f32,
    px_w: u32,
    px_h: u32,
    w_dip: f32,
    h_dip: f32,

    discovered: Vec<DiscoveredApp>,
    dropdown_labels: Vec<String>,
    selected_discovered: Option<usize>,
    dropdown_open: bool,
    dropdown_scroll: f32,
    dropdown_max_scroll: f32,

    path_spec: EditSpec,
    name_spec: EditSpec,
    domains_spec: EditSpec,
    focused_id: usize,
    cached_path: String,
    cached_name: String,
    cached_domains: String,

    last_auto_domains: String,
    last_scanned_exe: String,
    mode_badge: String,
    hint_text: String,
    error_text: String,

    hits: Vec<HitRect<AddAct>>,
    hovered: Option<AddAct>,
    pressed: Option<AddAct>,
    mouse_tracking: bool,
    suppress_en_change: bool,
    result: Option<AddAppResult>,
}

impl AddAppState {
    fn edit_visibility_op(&self, visible: bool) -> DeferredShellOp {
        DeferredShellOp::SetEditsVisible(vec![
            (self.path_spec.hwnd, visible),
            (self.name_spec.hwnd, visible),
            (self.domains_spec.hwnd, visible),
        ])
    }

    fn set_dropdown_open(&mut self, open: bool, ops: &mut Vec<DeferredShellOp>) {
        if self.dropdown_open == open {
            return;
        }
        if open {
            self.cached_path = get_edit_text(self.path_spec.hwnd);
            self.cached_name = get_edit_text(self.name_spec.hwnd);
            self.cached_domains = get_edit_text(self.domains_spec.hwnd);
        }
        self.dropdown_open = open;
        self.dropdown_scroll = 0.0;
        ops.push(self.edit_visibility_op(!open));
    }

    fn apply_exe_hint(
        &mut self,
        exe_raw: &str,
        cur_domains_raw: &str,
        allow_scan: bool,
        ops: &mut Vec<DeferredShellOp>,
    ) {
        let exe = exe_raw.trim().trim_matches('"');
        let cur_dom = cur_domains_raw.trim();
        let do_scan = allow_scan && !self.last_scanned_exe.eq_ignore_ascii_case(exe);
        if do_scan {
            self.last_scanned_exe = exe.to_string();
        }
        let preset = resolve_gui_preset_domains(exe, do_scan);
        if !preset.is_empty() && (cur_dom.is_empty() || cur_dom == self.last_auto_domains) {
            self.last_auto_domains = preset.to_string();
            self.cached_domains = preset.to_string();
            self.suppress_en_change = true;
            ops.push(DeferredShellOp::SetEditText(
                self.domains_spec.hwnd,
                preset.to_string(),
            ));
        } else if preset.is_empty()
            && cur_dom == self.last_auto_domains
            && !self.last_auto_domains.is_empty()
        {
            self.last_auto_domains.clear();
            self.cached_domains.clear();
            self.suppress_en_change = true;
            ops.push(DeferredShellOp::SetEditText(
                self.domains_spec.hwnd,
                String::new(),
            ));
        }

        if exe.is_empty() {
            self.mode_badge = "Автоопределение".into();
            self.hint_text =
                "Выберите .exe — способ проксирования и маршруты настроятся автоматически.".into();
        } else {
            let (badge, hint) = match detect_app_mode(exe) {
                "serein_tun" | "discord_tun" => (
                    "Mini-TUN + UDP",
                    "Голос, WebRTC и демка экрана пойдут через Mini-TUN — домены и маршруты настроятся автоматически.",
                ),
                "chromium_policy" => (
                    "Chromium Policy",
                    "Авто-прокси браузера через политику Chromium — работает автоматически при обычном запуске.",
                ),
                "chromium_lnk" => (
                    "Авто-ярлык",
                    "Прокси автоматически пропишется в ярлыках браузера (или запускайте через кнопку ▶).",
                ),
                "chromium" => (
                    "Chromium / Electron",
                    "Ярлыки, WebView2 и Mini-TUN настроятся автоматически при добавлении.",
                ),
                "gecko" => (
                    "Firefox / Gecko",
                    "Автоматическая настройка user.js на выделенный локальный SOCKS5-порт.",
                ),
                _ => (
                    "Авто-прокси + TUN",
                    "Ярлык прокси, WebView2 и домены Mini-TUN настроятся автоматически.",
                ),
            };
            self.mode_badge = badge.into();
            self.hint_text = hint.into();
        }
    }

    fn try_submit(&mut self) -> bool {
        let exe = get_edit_text(self.path_spec.hwnd)
            .trim()
            .trim_matches('"')
            .to_string();
        if exe.is_empty() {
            self.error_text = "Укажите путь к .exe файлу программы или выберите из списка.".into();
            return false;
        }
        if !std::path::Path::new(&exe).is_file() {
            self.error_text = "Файл .exe не найден по указанному пути.".into();
            return false;
        }
        self.error_text.clear();
        let mut name = get_edit_text(self.name_spec.hwnd).trim().to_string();
        if name.is_empty() {
            name = infer_display_name(&exe);
        }
        let mode = detect_app_mode(&exe).to_string();
        let mut domains = get_edit_text(self.domains_spec.hwnd).trim().to_string();
        if domains.is_empty() {
            domains =
                resolve_gui_preset_domains(&exe, !self.last_scanned_exe.eq_ignore_ascii_case(&exe))
                    .to_string();
        }
        self.result = Some(AddAppResult {
            name,
            exe,
            mode,
            domains,
        });
        true
    }

    fn paint_now(&mut self) {
        let hovered = self.hovered;
        let pressed = self.pressed;
        let dropdown_open = self.dropdown_open;
        let dropdown_labels = &self.dropdown_labels;
        let selected_discovered = self.selected_discovered;
        let dropdown_scroll = self.dropdown_scroll;
        let focused_id = self.focused_id;
        let cached_path = &self.cached_path;
        let cached_name = &self.cached_name;
        let cached_domains = &self.cached_domains;
        let mode_badge = &self.mode_badge;
        let hint_text = &self.hint_text;
        let error_text = &self.error_text;
        let has_exe =
            !cached_path.trim().is_empty() || !get_edit_text(self.path_spec.hwnd).trim().is_empty();
        let win_w = self.w_dip;
        let win_h = self.h_dip;

        let trigger_text = selected_discovered
            .and_then(|i| dropdown_labels.get(i))
            .map(String::as_str)
            .unwrap_or_else(|| {
                if dropdown_labels.is_empty() {
                    "Новых программ не найдено — укажите .exe ниже"
                } else {
                    "— Выберите из списка или укажите .exe ниже —"
                }
            });
        let is_placeholder = selected_discovered.is_none();

        let mut next_dd_max = self.dropdown_max_scroll;
        if let Ok(hits) = self.d2d.paint_window(
            self.hwnd,
            self.px_w,
            self.px_h,
            win_w,
            win_h,
            "Добавить программу в VPN",
            None,
            COL_SAGE,
            AddAct::TitleDrag,
            AddAct::Close,
            hovered,
            pressed,
            |rt, brush, fmts, hits| {
                // Card 1: Form inputs
                draw_card(rt, brush, RectF::new(16.0, 56.0, 468.0, 264.0));

                draw_text(
                    rt,
                    brush,
                    &fmts.body_semi,
                    "Быстрый выбор (запущенные и установленные)",
                    RectF::new(28.0, 66.0, 444.0, 18.0),
                    COL_TEXT_PRIMARY,
                );
                draw_dropdown_trigger(
                    rt,
                    brush,
                    fmts,
                    DROPDOWN_RECT,
                    trigger_text,
                    is_placeholder,
                    dropdown_open,
                    AddAct::DropdownTrigger,
                    hovered,
                    !dropdown_labels.is_empty(),
                    hits,
                );

                draw_text(
                    rt,
                    brush,
                    &fmts.body_semi,
                    "Путь к программе (.exe)",
                    RectF::new(28.0, 130.0, 444.0, 18.0),
                    COL_TEXT_PRIMARY,
                );
                draw_input_frame(
                    rt,
                    brush,
                    PATH_RECT,
                    focused_id == ID_PATH_EDIT && !dropdown_open,
                    hovered == Some(AddAct::PathFrame),
                );
                hits.push(HitRect {
                    rect: PATH_RECT,
                    action: AddAct::PathFrame,
                    enabled: !dropdown_open,
                });
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(378.0, 152.0, 94.0, 32.0),
                    "Обзор...",
                    BtnTone::Secondary,
                    AddAct::Browse,
                    hovered,
                    pressed,
                    !dropdown_open,
                    hits,
                );

                draw_text(
                    rt,
                    brush,
                    &fmts.body_semi,
                    "Название",
                    RectF::new(28.0, 194.0, 444.0, 18.0),
                    COL_TEXT_PRIMARY,
                );
                draw_input_frame(
                    rt,
                    brush,
                    NAME_RECT,
                    focused_id == ID_NAME_EDIT && !dropdown_open,
                    hovered == Some(AddAct::NameFrame),
                );
                hits.push(HitRect {
                    rect: NAME_RECT,
                    action: AddAct::NameFrame,
                    enabled: !dropdown_open,
                });

                draw_text(
                    rt,
                    brush,
                    &fmts.body_semi,
                    "Домены для Mini-TUN (необязательно, через запятую)",
                    RectF::new(28.0, 254.0, 444.0, 18.0),
                    COL_TEXT_PRIMARY,
                );
                draw_input_frame(
                    rt,
                    brush,
                    DOMAINS_RECT,
                    focused_id == ID_DOMAINS_EDIT && !dropdown_open,
                    hovered == Some(AddAct::DomainsFrame),
                );
                hits.push(HitRect {
                    rect: DOMAINS_RECT,
                    action: AddAct::DomainsFrame,
                    enabled: !dropdown_open,
                });

                // While dropdown hides child EDITs, paint their current values cleanly behind the backdrop
                if dropdown_open {
                    draw_text(
                        rt,
                        brush,
                        &fmts.body,
                        cached_path,
                        PATH_RECT.inset(10.0, 0.0),
                        COL_TEXT_PRIMARY,
                    );
                    draw_text(
                        rt,
                        brush,
                        &fmts.body,
                        cached_name,
                        NAME_RECT.inset(10.0, 0.0),
                        COL_TEXT_PRIMARY,
                    );
                    draw_text(
                        rt,
                        brush,
                        &fmts.body,
                        cached_domains,
                        DOMAINS_RECT.inset(10.0, 0.0),
                        COL_TEXT_PRIMARY,
                    );
                }

                // Card 2: Mode hint / validation error card
                let hint_card = RectF::new(16.0, 332.0, 468.0, 70.0);
                if !error_text.is_empty() {
                    draw_tinted_card(rt, brush, hint_card, COL_DANGER_BG, COL_DANGER_BORDER, 10.0);
                    draw_text(
                        rt,
                        brush,
                        &fmts.small_semi,
                        "Проверьте путь",
                        RectF::new(28.0, 341.0, 200.0, 16.0),
                        COL_DANGER,
                    );
                    draw_text(
                        rt,
                        brush,
                        &fmts.small_wrap,
                        error_text,
                        RectF::new(28.0, 360.0, 444.0, 34.0),
                        COL_DANGER,
                    );
                } else {
                    if has_exe {
                        draw_tinted_card(rt, brush, hint_card, COL_SAGE_BG, COL_SAGE_BORDER, 10.0);
                    } else {
                        draw_tinted_card(
                            rt,
                            brush,
                            hint_card,
                            COL_BG_CARD,
                            COL_BORDER_SUBTLE,
                            10.0,
                        );
                    }
                    let bw = (mode_badge.chars().count() as f32 * 6.0 + 18.0).clamp(76.0, 148.0);
                    draw_pill(
                        rt,
                        brush,
                        &fmts.tiny_semi_center,
                        RectF::new(28.0, 341.0, bw, 18.0),
                        mode_badge,
                        if has_exe { 0xFF19241E } else { 0xFF1A1D22 },
                        if has_exe {
                            COL_SAGE_BORDER
                        } else {
                            COL_BORDER_SUBTLE
                        },
                        if has_exe {
                            COL_SAGE_LIGHT
                        } else {
                            COL_TEXT_SECONDARY
                        },
                    );
                    draw_text(
                        rt,
                        brush,
                        &fmts.small_wrap,
                        hint_text,
                        RectF::new(28.0, 363.0, 444.0, 34.0),
                        if has_exe {
                            COL_TEXT_PRIMARY
                        } else {
                            COL_TEXT_SECONDARY
                        },
                    );
                }

                // Footer buttons
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(16.0, 414.0, 228.0, 34.0),
                    "Отмена",
                    BtnTone::Secondary,
                    AddAct::Cancel,
                    hovered,
                    pressed,
                    !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(256.0, 414.0, 228.0, 34.0),
                    "Добавить в VPN",
                    BtnTone::Primary,
                    AddAct::Submit,
                    hovered,
                    pressed,
                    !dropdown_open,
                    hits,
                );

                // Dropdown overlay (drawn last so it sits cleanly above everything)
                if dropdown_open {
                    let lay = draw_dropdown_popup(
                        rt,
                        brush,
                        fmts,
                        win_w,
                        win_h,
                        DROPDOWN_RECT,
                        dropdown_labels,
                        selected_discovered,
                        dropdown_scroll,
                        AddAct::DropdownBackdrop,
                        AddAct::DropdownItem,
                        hovered,
                        hits,
                    );
                    next_dd_max = lay.max_scroll;
                }
            },
        ) {
            self.hits = hits;
            self.dropdown_max_scroll = next_dd_max;
            self.dropdown_scroll = self.dropdown_scroll.clamp(0.0, next_dd_max);
        }
    }
}

unsafe extern "system" fn add_app_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ModalWindowCtx<AddAppState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &*ptr;
    let mut ops: Vec<DeferredShellOp> = Vec::new();
    let mut browse_requested = false;
    let mut close_now = false;

    let res = match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT => ctx.handle_ctlcolor_edit(wparam),
        WM_PAINT => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.paint_now();
            } else {
                handle_fallback_paint(hwnd);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let pw = (lparam.0 & 0xFFFF) as u32;
            let ph = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if pw > 0 && ph > 0 {
                if let Ok(mut st) = ctx.state.try_borrow_mut() {
                    st.px_w = pw;
                    st.px_h = ph;
                    let scale = (st.dpi / 96.0).max(1.0);
                    st.w_dip = pw as f32 / scale;
                    st.h_dip = ph as f32 / scale;
                    st.d2d.resize(pw, ph);
                }
                invalidate_hwnd(hwnd);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam.0 & 0xFFFF) as u32).max(96) as f32;
            let suggested = *(lparam.0 as *const RECT);
            let (new_font, old_font) = ctx.replace_font_for_dpi(new_dpi);
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.dpi = new_dpi;
                st.d2d.set_dpi(new_dpi);
                ops.push(DeferredShellOp::RepositionEdits {
                    specs: vec![st.path_spec, st.name_spec, st.domains_spec],
                    dpi: new_dpi,
                    new_font,
                    old_font_to_delete: old_font,
                });
                ops.push(DeferredShellOp::MoveResize(suggested));
            }
            invalidate_hwnd(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                ensure_mouse_tracking(hwnd, &mut st.mouse_tracking);
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                let hit = hit_test_list(&st.hits, x, y);
                let next_hov = hit.and_then(|(a, en)| if en { Some(a) } else { None });
                let hand = matches!(
                    next_hov,
                    Some(a) if !matches!(
                        a,
                        AddAct::TitleDrag
                            | AddAct::DropdownBackdrop
                            | AddAct::PathFrame
                            | AddAct::NameFrame
                            | AddAct::DomainsFrame
                    )
                );
                set_hand_cursor(hand);
                if next_hov != st.hovered {
                    st.hovered = next_hov;
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.mouse_tracking = false;
                if st.hovered.is_some() || st.pressed.is_some() {
                    st.hovered = None;
                    st.pressed = None;
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                if let Some((act, en)) = hit_test_list(&st.hits, x, y) {
                    if act == AddAct::TitleDrag {
                        ops.push(DeferredShellOp::TitleDrag);
                    } else if act == AddAct::PathFrame && !st.dropdown_open {
                        ops.push(DeferredShellOp::FocusEdit(st.path_spec.hwnd));
                    } else if act == AddAct::NameFrame && !st.dropdown_open {
                        ops.push(DeferredShellOp::FocusEdit(st.name_spec.hwnd));
                    } else if act == AddAct::DomainsFrame && !st.dropdown_open {
                        ops.push(DeferredShellOp::FocusEdit(st.domains_spec.hwnd));
                    } else if en {
                        st.pressed = Some(act);
                        invalidate_hwnd(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                if let Some(p_act) = st.pressed.take() {
                    if let Some((cur, en)) = hit_test_list(&st.hits, x, y) {
                        if en && cur == p_act {
                            match cur {
                                AddAct::Close | AddAct::Cancel => close_now = true,
                                AddAct::DropdownTrigger => {
                                    let next = !st.dropdown_open;
                                    st.set_dropdown_open(next, &mut ops);
                                }
                                AddAct::DropdownBackdrop => {
                                    st.set_dropdown_open(false, &mut ops);
                                }
                                AddAct::DropdownItem(idx) => {
                                    st.set_dropdown_open(false, &mut ops);
                                    if let Some(d) = st.discovered.get(idx).cloned() {
                                        st.selected_discovered = Some(idx);
                                        st.error_text.clear();
                                        st.cached_path = d.exe_path.clone();
                                        st.cached_name = d.name.clone();
                                        st.suppress_en_change = true;
                                        ops.push(DeferredShellOp::SetEditText(
                                            st.path_spec.hwnd,
                                            d.exe_path.clone(),
                                        ));
                                        ops.push(DeferredShellOp::SetEditText(
                                            st.name_spec.hwnd,
                                            d.name.clone(),
                                        ));
                                        let cur_dom = st.cached_domains.clone();
                                        st.apply_exe_hint(&d.exe_path, &cur_dom, true, &mut ops);
                                    }
                                }
                                AddAct::Browse => browse_requested = true,
                                AddAct::Submit => {
                                    if st.try_submit() {
                                        close_now = true;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if st.dropdown_open {
                    let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                    st.dropdown_scroll =
                        (st.dropdown_scroll - delta * 30.0).clamp(0.0, st.dropdown_max_scroll);
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DLG_ESCAPE => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if st.dropdown_open {
                    st.set_dropdown_open(false, &mut ops);
                    invalidate_hwnd(hwnd);
                } else {
                    close_now = true;
                }
            } else {
                close_now = true;
            }
            LRESULT(0)
        }
        WM_DLG_ENTER => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if !st.dropdown_open {
                    if st.try_submit() {
                        close_now = true;
                    }
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if matches!(id, ID_PATH_EDIT | ID_NAME_EDIT | ID_DOMAINS_EDIT) {
                if let Ok(mut st) = ctx.state.try_borrow_mut() {
                    match code {
                        c if c == EN_SETFOCUS => {
                            st.focused_id = id;
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_KILLFOCUS => {
                            if st.focused_id == id {
                                st.focused_id = 0;
                            }
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_CHANGE && id == ID_PATH_EDIT && !st.suppress_en_change => {
                            st.error_text.clear();
                            let exe = get_edit_text(st.path_spec.hwnd);
                            let dom = get_edit_text(st.domains_spec.hwnd);
                            st.cached_path = exe.clone();
                            st.selected_discovered = st
                                .discovered
                                .iter()
                                .position(|d| d.exe_path.eq_ignore_ascii_case(exe.trim()));
                            st.apply_exe_hint(&exe, &dom, false, &mut ops);
                            invalidate_hwnd(hwnd);
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_PREVIEW_EXIT => {
            let _ = KillTimer(hwnd, TIMER_PREVIEW_EXIT);
            close_now = true;
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            ctx.kill_all_timers(hwnd);
            ctx.signal_done(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    };

    if !ops.is_empty() {
        run_deferred_shell_ops(hwnd, ops);
        if let Ok(mut st) = ctx.state.try_borrow_mut() {
            st.suppress_en_change = false;
        }
    }
    if browse_requested {
        if let Some(path) = open_file_dialog_exe(hwnd) {
            let mut post_ops = Vec::new();
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.error_text.clear();
                st.cached_path = path.clone();
                st.selected_discovered = st
                    .discovered
                    .iter()
                    .position(|d| d.exe_path.eq_ignore_ascii_case(path.trim()));
                st.suppress_en_change = true;
                post_ops.push(DeferredShellOp::SetEditText(
                    st.path_spec.hwnd,
                    path.clone(),
                ));
                if get_edit_text(st.name_spec.hwnd).trim().is_empty() {
                    let inferred = infer_display_name(&path);
                    st.cached_name = inferred.clone();
                    post_ops.push(DeferredShellOp::SetEditText(st.name_spec.hwnd, inferred));
                }
                let cur_dom = get_edit_text(st.domains_spec.hwnd);
                st.apply_exe_hint(&path, &cur_dom, true, &mut post_ops);
            }
            if !post_ops.is_empty() {
                run_deferred_shell_ops(hwnd, post_ops);
            }
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.suppress_en_change = false;
            }
            invalidate_hwnd(hwnd);
        }
    }
    if close_now {
        ctx.kill_all_timers(hwnd);
        ctx.signal_done(hwnd);
    }
    res
}

pub fn show_add_app_dialog(owner: HWND, existing_apps: &[AppEntry]) -> Option<AddAppResult> {
    let discovered = discover_candidate_apps(existing_apps);
    show_add_app_inner(owner, discovered, "", "", "", None)
}

pub fn run_add_app_preview(cfg: PreviewConfig) -> Result<(), String> {
    let discovered = vec![
        DiscoveredApp {
            name: "Discord".into(),
            exe_path: r"C:\Users\User\AppData\Local\Discord\app-1.0.9165\Discord.exe".into(),
            mode: "discord_tun".into(),
        },
        DiscoveredApp {
            name: "Google Chrome".into(),
            exe_path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
            mode: "chromium_policy".into(),
        },
        DiscoveredApp {
            name: "Telegram Desktop".into(),
            exe_path: r"C:\Users\User\AppData\Roaming\Telegram Desktop\Telegram.exe".into(),
            mode: "proxy_env".into(),
        },
        DiscoveredApp {
            name: "Visual Studio Code".into(),
            exe_path: r"C:\Users\User\AppData\Local\Programs\Microsoft VS Code\Code.exe".into(),
            mode: "chromium".into(),
        },
    ];
    let _ = show_add_app_inner(
        HWND::default(),
        discovered,
        r"C:\Users\User\AppData\Local\Discord\app-1.0.9165\Discord.exe",
        "Discord",
        "discord.com, discord.gg, discordapp.com, discord.media",
        Some(cfg),
    );
    Ok(())
}

fn show_add_app_inner(
    owner: HWND,
    discovered: Vec<DiscoveredApp>,
    init_path: &str,
    init_name: &str,
    init_domains: &str,
    preview: Option<PreviewConfig>,
) -> Option<AddAppResult> {
    let Ok((dlg, dpi, px_w, px_h)) = create_frameless_modal(
        owner,
        "UM_AddAppDlg_D2D",
        "Добавить программу в VPN",
        DLG_W_DIP,
        DLG_H_DIP,
        add_app_wnd_proc,
    ) else {
        return None;
    };

    let auto_exit_ms = preview.as_ref().and_then(|p| p.auto_exit_ms);
    let perf_log = preview.and_then(|p| p.perf_log);
    let Ok(d2d) = DialogD2d::new(dpi, perf_log) else {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(dlg);
        }
        return None;
    };

    let dropdown_labels: Vec<String> = discovered
        .iter()
        .map(|d| {
            let leaf = std::path::Path::new(&d.exe_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if leaf.is_empty() {
                d.name.clone()
            } else {
                format!("{}  ({leaf})", d.name)
            }
        })
        .collect();

    let scale = (dpi / 96.0).max(1.0);
    let done = Arc::new(AtomicBool::new(false));
    let edit_font = create_edit_hfont(dpi);

    let (_, path_spec) = create_dark_edit(
        dlg,
        PATH_RECT,
        init_path,
        r"C:\Program Files\...\app.exe",
        false,
        10.0,
        ID_PATH_EDIT,
        edit_font,
        dpi,
    );
    let (_, name_spec) = create_dark_edit(
        dlg,
        NAME_RECT,
        init_name,
        "Определится автоматически по .exe",
        false,
        10.0,
        ID_NAME_EDIT,
        edit_font,
        dpi,
    );
    let (_, domains_spec) = create_dark_edit(
        dlg,
        DOMAINS_RECT,
        init_domains,
        "example.com, api.example.com",
        false,
        10.0,
        ID_DOMAINS_EDIT,
        edit_font,
        dpi,
    );

    let selected_discovered = if init_path.is_empty() {
        None
    } else {
        discovered
            .iter()
            .position(|d| d.exe_path.eq_ignore_ascii_case(init_path))
    };

    let mut state = AddAppState {
        hwnd: dlg,
        d2d,
        dpi,
        px_w,
        px_h,
        w_dip: px_w as f32 / scale,
        h_dip: px_h as f32 / scale,
        discovered,
        dropdown_labels,
        selected_discovered,
        dropdown_open: false,
        dropdown_scroll: 0.0,
        dropdown_max_scroll: 0.0,
        path_spec,
        name_spec,
        domains_spec,
        focused_id: 0,
        cached_path: init_path.to_string(),
        cached_name: init_name.to_string(),
        cached_domains: init_domains.to_string(),
        last_auto_domains: init_domains.to_string(),
        last_scanned_exe: init_path.to_string(),
        mode_badge: "Автоопределение".into(),
        hint_text: "Выберите .exe — способ проксирования и маршруты настроятся автоматически."
            .into(),
        error_text: String::new(),
        hits: Vec::new(),
        hovered: None,
        pressed: None,
        mouse_tracking: false,
        suppress_en_change: false,
        result: None,
    };
    let mut noop = Vec::new();
    if !init_path.is_empty() {
        state.apply_exe_hint(init_path, init_domains, false, &mut noop);
    }

    let ctx = Box::new(ModalWindowCtx::new_with_font(
        state,
        Arc::clone(&done),
        edit_font,
        &[],
    ));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            ctx.as_ref() as *const ModalWindowCtx<AddAppState> as isize,
        );
    }

    run_modal_loop(
        owner,
        dlg,
        &done,
        &[path_spec, name_spec, domains_spec],
        auto_exit_ms,
    );
    let res = ctx.state.borrow_mut().result.take();
    res
}
