use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use unitymesh_core::client_helpers::{CaptureStatusResult, CapturedDomainRow};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetWindowLongPtrW, KillTimer, PostMessageW, SetTimer, SetWindowLongPtrW,
    EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, EN_UPDATE, EN_VSCROLL, GWLP_USERDATA, WM_CAPTURECHANGED,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SIZE, WM_TIMER,
};

use super::shell::{
    create_dark_edit, create_edit_hfont, create_frameless_modal, dip_from_lparam, draw_btn,
    draw_card, draw_input_frame, draw_pill, draw_text, draw_thin_scrollbar, ensure_mouse_tracking,
    fill_round_rect, get_edit_text, handle_fallback_paint, hit_test_list, invalidate_hwnd,
    query_edit_scroll_metrics, run_deferred_shell_ops, run_modal_loop, scrollbar_pos_for_thumb_y,
    scrollbar_thumb_rect, set_hand_cursor, stroke_round_rect, to_d2d_rect, BtnTone,
    DeferredShellOp, DialogD2d, EditSpec, HitRect, ModalWindowCtx, PreviewConfig,
    TIMER_PREVIEW_EXIT, WM_DLG_ASYNC, WM_DLG_EDIT_SCROLL, WM_DLG_ENTER, WM_DLG_ESCAPE,
};
use super::{parse_domain_tokens, DomainRulesResult};
use crate::daemon_client::DaemonClient;
use crate::theme::{
    RectF, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_HOVER, COL_BG_INPUT,
    COL_BORDER_SUBTLE, COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};

const TIMER_CAPTURE: usize = 701;
const DLG_W_DIP: f32 = 540.0;
const DLG_H_DIP: f32 = 656.0;

const ID_DIRECT_EDIT: usize = 230;
const ID_PROXY_EDIT: usize = 231;

const DIRECT_BOX_RECT: RectF = RectF::new(28.0, 356.0, 484.0, 94.0);
const PROXY_BOX_RECT: RectF = RectF::new(28.0, 486.0, 484.0, 94.0);
const CAP_LIST_RECT: RectF = RectF::new(28.0, 214.0, 382.0, 86.0);
const CAP_ROW_H: f32 = 26.0;

const DOMAIN_PRESETS: &[(&str, &str)] = &[
    (
        "YouTube",
        "youtube.com, youtu.be, googlevideo.com, ytimg.com, ggpht.com",
    ),
    (
        "Discord",
        "discord.com, discord.gg, discordapp.com, discordapp.net, discord.media, discordcdn.com",
    ),
    (
        "AI",
        "chatgpt.com, openai.com, oaistatic.com, oaiusercontent.com, claude.ai, anthropic.com, cursor.com, cursor.sh, gemini.google.com",
    ),
    (
        "Стриминг",
        "twitch.tv, ttvnw.net, jtvnw.net, netflix.com, nflxvideo.net, spotify.com, scdn.co",
    ),
    (
        "Игры",
        "steampowered.com, steamcommunity.com, steamcontent.com, epicgames.com, ea.com, battle.net, riotgames.com",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DomAct {
    TitleDrag,
    Close,
    TargetProxy,
    TargetDirect,
    Preset(usize),
    CaptureToggle,
    CaptureRow(usize),
    CaptureScrollTrack,
    CaptureAddVpn,
    CaptureAddDir,
    DirectBoxFrame,
    DirectScrollTrack,
    ProxyBoxFrame,
    ProxyScrollTrack,
    Cancel,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ScrollDrag {
    CapList { grab_offset: f32, thumb_h: f32 },
    DirectEdit { grab_offset: f32, thumb_h: f32 },
    ProxyEdit { grab_offset: f32, thumb_h: f32 },
}

enum CapAsyncMsg {
    StartResult {
        gen: u64,
        ok: bool,
    },
    PollResult {
        gen: u64,
        res: Option<CaptureStatusResult>,
    },
}

struct DomainDlgState {
    hwnd: HWND,
    d2d: DialogD2d,
    client: Option<Arc<DaemonClient>>,
    dpi: f32,
    px_w: u32,
    px_h: u32,
    w_dip: f32,
    h_dip: f32,

    target_proxy: bool,
    direct_spec: EditSpec,
    proxy_spec: EditSpec,
    direct_focused: bool,
    proxy_focused: bool,
    direct_tokens_cache: HashSet<String>,
    proxy_tokens_cache: HashSet<String>,

    capturing: bool,
    capture_remaining: i64,
    capture_poll_in_flight: bool,
    capture_gen: u64,
    capture_fail_streak: u8,
    cap_status: String,
    captured: Vec<CapturedDomainRow>,
    selected_cap_idx: Option<usize>,
    cap_scroll_y: f32,
    cap_max_scroll: f32,

    hits: Vec<HitRect<DomAct>>,
    hovered: Option<DomAct>,
    pressed: Option<DomAct>,
    mouse_tracking: bool,
    scroll_drag: Option<ScrollDrag>,
    suppress_en_change: bool,

    rx: mpsc::Receiver<CapAsyncMsg>,
    tx: mpsc::Sender<CapAsyncMsg>,
    result: Option<DomainRulesResult>,
}

impl DomainDlgState {
    fn sync_token_caches(&mut self) {
        self.direct_tokens_cache = parse_domain_tokens(&get_edit_text(self.direct_spec.hwnd))
            .into_iter()
            .collect();
        self.proxy_tokens_cache = parse_domain_tokens(&get_edit_text(self.proxy_spec.hwnd))
            .into_iter()
            .collect();
    }

    fn is_preset_active(&self, csv: &str) -> bool {
        let preset = parse_domain_tokens(csv);
        if preset.is_empty() {
            return false;
        }
        let set = if self.target_proxy {
            &self.proxy_tokens_cache
        } else {
            &self.direct_tokens_cache
        };
        preset.iter().all(|d| set.contains(d))
    }

    fn toggle_preset(&mut self, csv: &str, ops: &mut Vec<DeferredShellOp>) {
        let target_hw = if self.target_proxy {
            self.proxy_spec.hwnd
        } else {
            self.direct_spec.hwnd
        };
        let mut cur = parse_domain_tokens(&get_edit_text(target_hw));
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
        let joined = cur.join("\r\n");
        if self.target_proxy {
            self.proxy_tokens_cache = cur.into_iter().collect();
        } else {
            self.direct_tokens_cache = cur.into_iter().collect();
        }
        self.suppress_en_change = true;
        ops.push(DeferredShellOp::SetEditText(target_hw, joined));
    }

    fn add_captured_domain(&mut self, dom: &str, to_proxy: bool, ops: &mut Vec<DeferredShellOp>) {
        let (target_hw, other_hw) = if to_proxy {
            (self.proxy_spec.hwnd, self.direct_spec.hwnd)
        } else {
            (self.direct_spec.hwnd, self.proxy_spec.hwnd)
        };
        let mut cur = parse_domain_tokens(&get_edit_text(target_hw));
        if !cur.iter().any(|d| d.eq_ignore_ascii_case(dom)) {
            cur.push(dom.to_ascii_lowercase());
            let joined = cur.join("\r\n");
            self.suppress_en_change = true;
            ops.push(DeferredShellOp::SetEditText(target_hw, joined));
        }
        if to_proxy {
            self.proxy_tokens_cache = cur.into_iter().collect();
        } else {
            self.direct_tokens_cache = cur.into_iter().collect();
        }

        let mut oth = parse_domain_tokens(&get_edit_text(other_hw));
        let before = oth.len();
        oth.retain(|d| !d.eq_ignore_ascii_case(dom));
        if oth.len() != before {
            let joined = oth.join("\r\n");
            self.suppress_en_change = true;
            ops.push(DeferredShellOp::SetEditText(other_hw, joined));
        }
        if to_proxy {
            self.direct_tokens_cache = oth.into_iter().collect();
        } else {
            self.proxy_tokens_cache = oth.into_iter().collect();
        }
    }

    fn stop_capture_if_running(&mut self) {
        self.capture_gen = self.capture_gen.wrapping_add(1);
        self.capture_fail_streak = 0;
        self.capture_poll_in_flight = false;
        if self.capturing {
            self.capturing = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_CAPTURE);
            }
            if let Some(c) = self.client.clone() {
                let _ = thread::spawn(move || c.capture_stop());
            }
        }
    }

    fn paint_now(&mut self, edit_font: windows::Win32::Graphics::Gdi::HFONT) {
        let hovered = self.hovered;
        let pressed = self.pressed;
        let target_proxy = self.target_proxy;
        let capturing = self.capturing;
        let capture_remaining = self.capture_remaining;
        let cap_status = self.cap_status.clone();
        let captured = &self.captured;
        let selected_cap_idx = self.selected_cap_idx;
        let cap_scroll_y = self.cap_scroll_y;
        let direct_focused = self.direct_focused;
        let proxy_focused = self.proxy_focused;
        let direct_spec = self.direct_spec;
        let proxy_spec = self.proxy_spec;
        let dpi = self.dpi;
        let drag = self.scroll_drag;

        let preset_active: Vec<bool> = DOMAIN_PRESETS
            .iter()
            .map(|(_, csv)| self.is_preset_active(csv))
            .collect();

        let (dir_first, dir_vis, dir_tot) = query_edit_scroll_metrics(&direct_spec, dpi, edit_font);
        let (prx_first, prx_vis, prx_tot) = query_edit_scroll_metrics(&proxy_spec, dpi, edit_font);

        let mut new_cap_max_scroll = 0.0_f32;
        if let Ok(hits) = self.d2d.paint_window(
            self.hwnd,
            self.px_w,
            self.px_h,
            self.w_dip,
            self.h_dip,
            "Исключения доменов",
            None,
            COL_SAGE,
            DomAct::TitleDrag,
            DomAct::Close,
            hovered,
            pressed,
            |rt, brush, fmts, hits| {
                // Card 1: Quick presets
                draw_card(rt, brush, RectF::new(16.0, 56.0, 508.0, 84.0));
                draw_text(
                    rt,
                    brush,
                    &fmts.section,
                    "Быстрые пресеты",
                    RectF::new(28.0, 67.0, 210.0, 22.0),
                    COL_TEXT_PRIMARY,
                );

                // Segmented toggle container (266..512, w=246, h=28)
                let seg_bg = RectF::new(266.0, 64.0, 246.0, 28.0);
                fill_round_rect(rt, brush, seg_bg, 8.0, COL_BG_INPUT);
                stroke_round_rect(rt, brush, seg_bg, 8.0, COL_BORDER_SUBTLE, 1.0);
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(269.0, 67.0, 122.0, 22.0),
                    if target_proxy {
                        "\u{2713} Через VPN"
                    } else {
                        "Через VPN"
                    },
                    if target_proxy {
                        BtnTone::ChipActive
                    } else {
                        BtnTone::Ghost
                    },
                    DomAct::TargetProxy,
                    hovered,
                    pressed,
                    true,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(395.0, 67.0, 114.0, 22.0),
                    if !target_proxy {
                        "\u{2713} Напрямую"
                    } else {
                        "Напрямую"
                    },
                    if !target_proxy {
                        BtnTone::ChipActive
                    } else {
                        BtnTone::Ghost
                    },
                    DomAct::TargetDirect,
                    hovered,
                    pressed,
                    true,
                    hits,
                );

                // 5 Preset chips evenly spanning 28..512 (total 484 = 94+92+68+112+86 + 4*8)
                let chip_widths = [94.0_f32, 92.0, 68.0, 112.0, 86.0];
                let mut cx = 28.0_f32;
                for (i, (label, _)) in DOMAIN_PRESETS.iter().enumerate() {
                    let cw = chip_widths[i];
                    let active = preset_active[i];
                    let text = if active {
                        format!("\u{2713} {label}")
                    } else {
                        (*label).to_string()
                    };
                    draw_btn(
                        rt,
                        brush,
                        fmts,
                        RectF::new(cx, 102.0, cw, 28.0),
                        &text,
                        if active {
                            BtnTone::ChipActive
                        } else {
                            BtnTone::ChipInactive
                        },
                        DomAct::Preset(i),
                        hovered,
                        pressed,
                        true,
                        hits,
                    );
                    cx += cw + 8.0;
                }

                // Card 2: Live 30s capture
                draw_card(rt, brush, RectF::new(16.0, 152.0, 508.0, 160.0));
                draw_text(
                    rt,
                    brush,
                    &fmts.section,
                    "Живой захват доменов",
                    RectF::new(28.0, 163.0, 240.0, 22.0),
                    COL_TEXT_PRIMARY,
                );
                let cap_label = if capturing {
                    format!("\u{25A0} Стоп ({} с)", capture_remaining.max(0))
                } else {
                    "\u{25B6} Захват 30 с".to_string()
                };
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(374.0, 160.0, 138.0, 26.0),
                    &cap_label,
                    if capturing {
                        BtnTone::Amber
                    } else {
                        BtnTone::Primary
                    },
                    DomAct::CaptureToggle,
                    hovered,
                    pressed,
                    true,
                    hits,
                );
                draw_text(
                    rt,
                    brush,
                    &fmts.small,
                    &cap_status,
                    RectF::new(28.0, 190.0, 484.0, 18.0),
                    COL_TEXT_SECONDARY,
                );

                // D2D Captured domains list
                fill_round_rect(rt, brush, CAP_LIST_RECT, 8.0, COL_BG_INPUT);
                stroke_round_rect(rt, brush, CAP_LIST_RECT, 8.0, COL_BORDER_SUBTLE, 1.0);
                let inner = CAP_LIST_RECT.inset(4.0, 4.0);
                let content_h = (captured.len() as f32) * CAP_ROW_H;
                new_cap_max_scroll = (content_h - inner.h).max(0.0);
                let scroll = cap_scroll_y.clamp(0.0, new_cap_max_scroll);
                let has_sb = new_cap_max_scroll > 0.5;
                let row_w = if has_sb { inner.w - 10.0 } else { inner.w };

                unsafe {
                    rt.PushAxisAlignedClip(&to_d2d_rect(inner), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                if captured.is_empty() {
                    draw_text(
                        rt,
                        brush,
                        &fmts.small_center,
                        "Пойманные домены появятся здесь",
                        inner,
                        COL_TEXT_MUTED,
                    );
                } else {
                    for (i, row) in captured.iter().enumerate() {
                        let ry = inner.y + (i as f32) * CAP_ROW_H - scroll;
                        let rr = RectF::new(inner.x, ry, row_w, CAP_ROW_H - 2.0);
                        if rr.bottom() <= inner.y || rr.y >= inner.bottom() {
                            continue;
                        }
                        let is_sel = selected_cap_idx == Some(i);
                        let is_hov = hovered == Some(DomAct::CaptureRow(i));
                        if is_sel {
                            fill_round_rect(rt, brush, rr, 6.0, COL_SAGE_BG);
                            stroke_round_rect(rt, brush, rr, 6.0, COL_SAGE_BORDER, 1.0);
                        } else if is_hov {
                            fill_round_rect(rt, brush, rr, 6.0, COL_BG_HOVER);
                        }
                        let is_vpn = row.route.eq_ignore_ascii_case("proxy");
                        let pill_w = if is_vpn { 46.0 } else { 56.0 };
                        draw_text(
                            rt,
                            brush,
                            if is_sel { &fmts.body_med } else { &fmts.body },
                            &row.domain,
                            RectF::new(rr.x + 8.0, rr.y, (rr.w - pill_w - 20.0).max(40.0), rr.h),
                            if is_sel {
                                COL_SAGE_LIGHT
                            } else {
                                COL_TEXT_PRIMARY
                            },
                        );
                        let pr = RectF::new(rr.right() - pill_w - 6.0, rr.y + 3.0, pill_w, 18.0);
                        draw_pill(
                            rt,
                            brush,
                            &fmts.tiny_semi_center,
                            pr,
                            if is_vpn { "VPN" } else { "Прямо" },
                            if is_vpn { COL_SAGE_BG } else { COL_AMBER_BG },
                            if is_vpn {
                                COL_SAGE_BORDER
                            } else {
                                COL_AMBER_BORDER
                            },
                            if is_vpn {
                                COL_SAGE_LIGHT
                            } else {
                                COL_AMBER_LIGHT
                            },
                        );
                        if let Some(clipped) = rr.intersect(inner) {
                            hits.push(HitRect {
                                rect: clipped,
                                action: DomAct::CaptureRow(i),
                                enabled: true,
                            });
                        }
                    }
                }
                unsafe {
                    rt.PopAxisAlignedClip();
                }

                if has_sb {
                    let track = RectF::new(CAP_LIST_RECT.right() - 10.0, inner.y, 8.0, inner.h);
                    let dragging = matches!(drag, Some(ScrollDrag::CapList { .. }));
                    draw_thin_scrollbar(
                        rt,
                        brush,
                        track,
                        scroll,
                        inner.h,
                        content_h,
                        hovered == Some(DomAct::CaptureScrollTrack),
                        dragging,
                    );
                    hits.push(HitRect {
                        rect: track,
                        action: DomAct::CaptureScrollTrack,
                        enabled: true,
                    });
                }

                let has_sel = selected_cap_idx.is_some_and(|i| i < captured.len());
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(420.0, 214.0, 92.0, 39.0),
                    "+ VPN",
                    BtnTone::Primary,
                    DomAct::CaptureAddVpn,
                    hovered,
                    pressed,
                    has_sel,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(420.0, 261.0, 92.0, 39.0),
                    "+ Прямо",
                    BtnTone::Secondary,
                    DomAct::CaptureAddDir,
                    hovered,
                    pressed,
                    has_sel,
                    hits,
                );

                // Card 3: Manual domain lists
                draw_card(rt, brush, RectF::new(16.0, 324.0, 508.0, 272.0));
                draw_text(
                    rt,
                    brush,
                    &fmts.body_semi,
                    "Всегда напрямую (без VPN)",
                    RectF::new(28.0, 334.0, 310.0, 18.0),
                    COL_TEXT_PRIMARY,
                );
                draw_text(
                    rt,
                    brush,
                    &fmts.small_right,
                    "по одному в строке",
                    RectF::new(350.0, 334.0, 162.0, 18.0),
                    COL_TEXT_MUTED,
                );
                draw_input_frame(
                    rt,
                    brush,
                    DIRECT_BOX_RECT,
                    direct_focused,
                    hovered == Some(DomAct::DirectBoxFrame),
                );
                hits.push(HitRect {
                    rect: DIRECT_BOX_RECT,
                    action: DomAct::DirectBoxFrame,
                    enabled: true,
                });
                let dir_track = direct_spec.scrollbar_track_dip();
                if draw_thin_scrollbar(
                    rt,
                    brush,
                    dir_track,
                    dir_first as f32,
                    dir_vis as f32,
                    dir_tot as f32,
                    hovered == Some(DomAct::DirectScrollTrack),
                    matches!(drag, Some(ScrollDrag::DirectEdit { .. })),
                )
                .is_some()
                {
                    hits.push(HitRect {
                        rect: dir_track,
                        action: DomAct::DirectScrollTrack,
                        enabled: true,
                    });
                }

                draw_text(
                    rt,
                    brush,
                    &fmts.body_semi,
                    "Всегда через VPN (исключения из «Сайты РФ напрямую»)",
                    RectF::new(28.0, 462.0, 484.0, 20.0),
                    COL_TEXT_PRIMARY,
                );
                draw_input_frame(
                    rt,
                    brush,
                    PROXY_BOX_RECT,
                    proxy_focused,
                    hovered == Some(DomAct::ProxyBoxFrame),
                );
                hits.push(HitRect {
                    rect: PROXY_BOX_RECT,
                    action: DomAct::ProxyBoxFrame,
                    enabled: true,
                });
                let prx_track = proxy_spec.scrollbar_track_dip();
                if draw_thin_scrollbar(
                    rt,
                    brush,
                    prx_track,
                    prx_first as f32,
                    prx_vis as f32,
                    prx_tot as f32,
                    hovered == Some(DomAct::ProxyScrollTrack),
                    matches!(drag, Some(ScrollDrag::ProxyEdit { .. })),
                )
                .is_some()
                {
                    hits.push(HitRect {
                        rect: prx_track,
                        action: DomAct::ProxyScrollTrack,
                        enabled: true,
                    });
                }

                // Footer buttons
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(16.0, 608.0, 248.0, 34.0),
                    "Отмена",
                    BtnTone::Secondary,
                    DomAct::Cancel,
                    hovered,
                    pressed,
                    true,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(276.0, 608.0, 248.0, 34.0),
                    "Сохранить",
                    BtnTone::Primary,
                    DomAct::Save,
                    hovered,
                    pressed,
                    true,
                    hits,
                );
            },
        ) {
            self.hits = hits;
            self.cap_max_scroll = new_cap_max_scroll;
            self.cap_scroll_y = self.cap_scroll_y.clamp(0.0, new_cap_max_scroll);
        }
    }
}

unsafe extern "system" fn domain_dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ModalWindowCtx<DomainDlgState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &*ptr;
    let mut ops: Vec<DeferredShellOp> = Vec::new();
    let mut close_now = false;

    let res = match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT => ctx.handle_ctlcolor_edit(wparam),
        WM_PAINT => {
            let font = ctx.current_font();
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.paint_now(font);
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
                // Reposition & re-font child EDITs BEFORE MoveResize/DeleteObject(old_font).
                ops.push(DeferredShellOp::RepositionEdits {
                    specs: vec![st.direct_spec, st.proxy_spec],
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
            let font = ctx.current_font();
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                ensure_mouse_tracking(hwnd, &mut st.mouse_tracking);
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                if let Some(drag) = st.scroll_drag {
                    match drag {
                        ScrollDrag::CapList {
                            grab_offset,
                            thumb_h,
                        } => {
                            let inner = CAP_LIST_RECT.inset(4.0, 4.0);
                            let track =
                                RectF::new(CAP_LIST_RECT.right() - 10.0, inner.y, 8.0, inner.h);
                            let content_h = (st.captured.len() as f32) * CAP_ROW_H;
                            st.cap_scroll_y = scrollbar_pos_for_thumb_y(
                                track,
                                thumb_h,
                                y - grab_offset,
                                inner.h,
                                content_h,
                            );
                            invalidate_hwnd(hwnd);
                        }
                        ScrollDrag::DirectEdit {
                            grab_offset,
                            thumb_h,
                        } => {
                            let (cur, vis, tot) =
                                query_edit_scroll_metrics(&st.direct_spec, st.dpi, font);
                            let track = st.direct_spec.scrollbar_track_dip();
                            let target = scrollbar_pos_for_thumb_y(
                                track,
                                thumb_h,
                                y - grab_offset,
                                vis as f32,
                                tot as f32,
                            )
                            .round() as usize;
                            let delta = target as isize - cur as isize;
                            if delta != 0 {
                                ops.push(DeferredShellOp::ScrollEditLines(
                                    st.direct_spec.hwnd,
                                    delta,
                                ));
                                invalidate_hwnd(hwnd);
                            }
                        }
                        ScrollDrag::ProxyEdit {
                            grab_offset,
                            thumb_h,
                        } => {
                            let (cur, vis, tot) =
                                query_edit_scroll_metrics(&st.proxy_spec, st.dpi, font);
                            let track = st.proxy_spec.scrollbar_track_dip();
                            let target = scrollbar_pos_for_thumb_y(
                                track,
                                thumb_h,
                                y - grab_offset,
                                vis as f32,
                                tot as f32,
                            )
                            .round() as usize;
                            let delta = target as isize - cur as isize;
                            if delta != 0 {
                                ops.push(DeferredShellOp::ScrollEditLines(
                                    st.proxy_spec.hwnd,
                                    delta,
                                ));
                                invalidate_hwnd(hwnd);
                            }
                        }
                    }
                } else {
                    let hit = hit_test_list(&st.hits, x, y);
                    let next_hov = hit.and_then(|(a, en)| if en { Some(a) } else { None });
                    let hand = matches!(
                        next_hov,
                        Some(a) if !matches!(
                            a,
                            DomAct::TitleDrag | DomAct::DirectBoxFrame | DomAct::ProxyBoxFrame
                        )
                    );
                    set_hand_cursor(hand);
                    if next_hov != st.hovered {
                        st.hovered = next_hov;
                        invalidate_hwnd(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.mouse_tracking = false;
                if st.scroll_drag.is_none() && (st.hovered.is_some() || st.pressed.is_some()) {
                    st.hovered = None;
                    st.pressed = None;
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if st.scroll_drag.take().is_some() {
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let font = ctx.current_font();
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                if let Some((act, en)) = hit_test_list(&st.hits, x, y) {
                    if act == DomAct::TitleDrag {
                        ops.push(DeferredShellOp::TitleDrag);
                    } else if act == DomAct::DirectBoxFrame {
                        ops.push(DeferredShellOp::FocusEdit(st.direct_spec.hwnd));
                    } else if act == DomAct::ProxyBoxFrame {
                        ops.push(DeferredShellOp::FocusEdit(st.proxy_spec.hwnd));
                    } else if act == DomAct::CaptureScrollTrack {
                        let inner = CAP_LIST_RECT.inset(4.0, 4.0);
                        let track = RectF::new(CAP_LIST_RECT.right() - 10.0, inner.y, 8.0, inner.h);
                        let content_h = (st.captured.len() as f32) * CAP_ROW_H;
                        if let Some(thumb) = scrollbar_thumb_rect(
                            track,
                            st.cap_scroll_y,
                            inner.h,
                            content_h,
                            true,
                            true,
                        ) {
                            let grab_offset = if y >= thumb.y && y <= thumb.bottom() {
                                y - thumb.y
                            } else {
                                let half = thumb.h * 0.5;
                                st.cap_scroll_y = scrollbar_pos_for_thumb_y(
                                    track,
                                    thumb.h,
                                    y - half,
                                    inner.h,
                                    content_h,
                                );
                                half
                            };
                            st.scroll_drag = Some(ScrollDrag::CapList {
                                grab_offset,
                                thumb_h: thumb.h,
                            });
                            ops.push(DeferredShellOp::SetMouseCapture(true));
                            invalidate_hwnd(hwnd);
                        }
                    } else if act == DomAct::DirectScrollTrack {
                        let (cur, vis, tot) =
                            query_edit_scroll_metrics(&st.direct_spec, st.dpi, font);
                        let track = st.direct_spec.scrollbar_track_dip();
                        if let Some(thumb) = scrollbar_thumb_rect(
                            track, cur as f32, vis as f32, tot as f32, true, true,
                        ) {
                            let grab_offset = if y >= thumb.y && y <= thumb.bottom() {
                                y - thumb.y
                            } else {
                                let half = thumb.h * 0.5;
                                let target = scrollbar_pos_for_thumb_y(
                                    track,
                                    thumb.h,
                                    y - half,
                                    vis as f32,
                                    tot as f32,
                                )
                                .round() as usize;
                                let delta = target as isize - cur as isize;
                                if delta != 0 {
                                    ops.push(DeferredShellOp::ScrollEditLines(
                                        st.direct_spec.hwnd,
                                        delta,
                                    ));
                                }
                                half
                            };
                            st.scroll_drag = Some(ScrollDrag::DirectEdit {
                                grab_offset,
                                thumb_h: thumb.h,
                            });
                            ops.push(DeferredShellOp::SetMouseCapture(true));
                            invalidate_hwnd(hwnd);
                        }
                    } else if act == DomAct::ProxyScrollTrack {
                        let (cur, vis, tot) =
                            query_edit_scroll_metrics(&st.proxy_spec, st.dpi, font);
                        let track = st.proxy_spec.scrollbar_track_dip();
                        if let Some(thumb) = scrollbar_thumb_rect(
                            track, cur as f32, vis as f32, tot as f32, true, true,
                        ) {
                            let grab_offset = if y >= thumb.y && y <= thumb.bottom() {
                                y - thumb.y
                            } else {
                                let half = thumb.h * 0.5;
                                let target = scrollbar_pos_for_thumb_y(
                                    track,
                                    thumb.h,
                                    y - half,
                                    vis as f32,
                                    tot as f32,
                                )
                                .round() as usize;
                                let delta = target as isize - cur as isize;
                                if delta != 0 {
                                    ops.push(DeferredShellOp::ScrollEditLines(
                                        st.proxy_spec.hwnd,
                                        delta,
                                    ));
                                }
                                half
                            };
                            st.scroll_drag = Some(ScrollDrag::ProxyEdit {
                                grab_offset,
                                thumb_h: thumb.h,
                            });
                            ops.push(DeferredShellOp::SetMouseCapture(true));
                            invalidate_hwnd(hwnd);
                        }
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
                if st.scroll_drag.take().is_some() {
                    ops.push(DeferredShellOp::SetMouseCapture(false));
                    invalidate_hwnd(hwnd);
                } else {
                    let (x, y) = dip_from_lparam(lparam, st.dpi);
                    let was = st.pressed.take();
                    if let Some(p_act) = was {
                        if let Some((cur, en)) = hit_test_list(&st.hits, x, y) {
                            if en && cur == p_act {
                                match cur {
                                    DomAct::Close | DomAct::Cancel => {
                                        st.stop_capture_if_running();
                                        close_now = true;
                                    }
                                    DomAct::TargetProxy => {
                                        st.target_proxy = true;
                                    }
                                    DomAct::TargetDirect => {
                                        st.target_proxy = false;
                                    }
                                    DomAct::Preset(idx) => {
                                        if let Some((_, csv)) = DOMAIN_PRESETS.get(idx) {
                                            st.toggle_preset(csv, &mut ops);
                                        }
                                    }
                                    DomAct::CaptureToggle => {
                                        if st.capturing {
                                            st.stop_capture_if_running();
                                            st.cap_status = "Захват остановлен.".to_string();
                                        } else if let Some(c) = st.client.clone() {
                                            st.capture_gen = st.capture_gen.wrapping_add(1);
                                            let gen = st.capture_gen;
                                            st.capture_fail_streak = 0;
                                            st.capture_poll_in_flight = false;
                                            st.capturing = true;
                                            st.capture_remaining = 30;
                                            st.cap_status =
                                                "Захват запущен — откройте сайт или программу..."
                                                    .to_string();
                                            let tx = st.tx.clone();
                                            let done_bg = Arc::clone(&ctx.done);
                                            let hw_raw = hwnd.0 as usize;
                                            let _ = thread::spawn(move || {
                                                let ok = c.capture_start();
                                                let _ =
                                                    tx.send(CapAsyncMsg::StartResult { gen, ok });
                                                if !done_bg.load(Ordering::Acquire) {
                                                    let _ = PostMessageW(
                                                        HWND(hw_raw as *mut core::ffi::c_void),
                                                        WM_DLG_ASYNC,
                                                        WPARAM(0),
                                                        LPARAM(0),
                                                    );
                                                }
                                            });
                                            let _ = SetTimer(hwnd, TIMER_CAPTURE, 1200, None);
                                        }
                                    }
                                    DomAct::CaptureRow(idx) => {
                                        st.selected_cap_idx = Some(idx);
                                    }
                                    DomAct::CaptureAddVpn | DomAct::CaptureAddDir => {
                                        if let Some(sel) = st.selected_cap_idx {
                                            if let Some(row) = st.captured.get(sel).cloned() {
                                                let to_vpn = cur == DomAct::CaptureAddVpn;
                                                st.add_captured_domain(
                                                    &row.domain,
                                                    to_vpn,
                                                    &mut ops,
                                                );
                                                st.cap_status = format!(
                                                    "Добавлено: {} \u{2192} {}",
                                                    row.domain,
                                                    if to_vpn {
                                                        "Через VPN"
                                                    } else {
                                                        "Напрямую"
                                                    }
                                                );
                                            }
                                        }
                                    }
                                    DomAct::Save => {
                                        st.stop_capture_if_running();
                                        st.result = Some(DomainRulesResult {
                                            direct_text: get_edit_text(st.direct_spec.hwnd),
                                            proxy_text: get_edit_text(st.proxy_spec.hwnd),
                                        });
                                        close_now = true;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        invalidate_hwnd(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                st.cap_scroll_y = (st.cap_scroll_y - delta * 28.0).clamp(0.0, st.cap_max_scroll);
                invalidate_hwnd(hwnd);
            }
            LRESULT(0)
        }
        WM_DLG_EDIT_SCROLL => {
            invalidate_hwnd(hwnd);
            LRESULT(0)
        }
        WM_DLG_ESCAPE => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.stop_capture_if_running();
            }
            close_now = true;
            LRESULT(0)
        }
        WM_DLG_ENTER => LRESULT(0),
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if id == ID_DIRECT_EDIT || id == ID_PROXY_EDIT {
                if let Ok(mut st) = ctx.state.try_borrow_mut() {
                    match code {
                        c if c == EN_SETFOCUS => {
                            if id == ID_DIRECT_EDIT {
                                st.direct_focused = true;
                            } else {
                                st.proxy_focused = true;
                            }
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_KILLFOCUS => {
                            if id == ID_DIRECT_EDIT {
                                st.direct_focused = false;
                            } else {
                                st.proxy_focused = false;
                            }
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_CHANGE => {
                            if !st.suppress_en_change {
                                st.sync_token_caches();
                            }
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_VSCROLL || c == EN_UPDATE => {
                            invalidate_hwnd(hwnd);
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_PREVIEW_EXIT {
                let _ = KillTimer(hwnd, TIMER_PREVIEW_EXIT);
                close_now = true;
            } else if wparam.0 == TIMER_CAPTURE {
                if let Ok(mut st) = ctx.state.try_borrow_mut() {
                    if st.capturing && !st.capture_poll_in_flight {
                        if let Some(c) = st.client.clone() {
                            st.capture_poll_in_flight = true;
                            let gen = st.capture_gen;
                            let tx = st.tx.clone();
                            let done_bg = Arc::clone(&ctx.done);
                            let hw_raw = hwnd.0 as usize;
                            let _ = thread::spawn(move || {
                                let res = c.capture_poll();
                                let _ = tx.send(CapAsyncMsg::PollResult { gen, res });
                                if !done_bg.load(Ordering::Acquire) {
                                    let _ = PostMessageW(
                                        HWND(hw_raw as *mut core::ffi::c_void),
                                        WM_DLG_ASYNC,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            });
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_DLG_ASYNC => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                while let Ok(msg_ev) = st.rx.try_recv() {
                    match msg_ev {
                        CapAsyncMsg::StartResult { gen, ok } => {
                            if gen != st.capture_gen || !st.capturing {
                                continue;
                            }
                            if !ok {
                                st.capturing = false;
                                st.capture_poll_in_flight = false;
                                let _ = KillTimer(hwnd, TIMER_CAPTURE);
                                st.cap_status =
                                    "Не удалось запустить захват (служба недоступна)".to_string();
                                invalidate_hwnd(hwnd);
                            }
                        }
                        CapAsyncMsg::PollResult { gen, res } => {
                            if gen != st.capture_gen {
                                continue;
                            }
                            st.capture_poll_in_flight = false;
                            if !st.capturing {
                                continue;
                            }
                            let Some(cap) = res else {
                                st.capture_fail_streak = st.capture_fail_streak.saturating_add(1);
                                if st.capture_fail_streak >= 2 {
                                    st.capturing = false;
                                    let _ = KillTimer(hwnd, TIMER_CAPTURE);
                                    st.cap_status =
                                        "Потеряна связь со службой — захват остановлен".to_string();
                                    invalidate_hwnd(hwnd);
                                }
                                continue;
                            };
                            st.capture_fail_streak = 0;
                            if cap.active {
                                st.capture_remaining = cap.remaining_sec;
                            } else {
                                st.capturing = false;
                                st.capture_remaining = 0;
                                let _ = KillTimer(hwnd, TIMER_CAPTURE);
                            }
                            let prev_dom = st
                                .selected_cap_idx
                                .and_then(|i| st.captured.get(i))
                                .map(|r| r.domain.clone());
                            st.captured = cap.items;
                            st.selected_cap_idx = prev_dom
                                .and_then(|d| st.captured.iter().position(|r| r.domain == d))
                                .or_else(|| {
                                    if st.captured.is_empty() {
                                        None
                                    } else {
                                        Some(0)
                                    }
                                });
                            st.cap_status = if st.captured.is_empty() {
                                if cap.active {
                                    "Слушаем обращения доменов...".to_string()
                                } else {
                                    "Захват завершён — новых доменов нет".to_string()
                                }
                            } else {
                                format!(
                                    "Поймано доменов: {} — выберите строку и нажмите + VPN / + Прямо",
                                    st.captured.len()
                                )
                            };
                            invalidate_hwnd(hwnd);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            ctx.kill_all_timers(hwnd);
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.stop_capture_if_running();
            }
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
    if close_now {
        ctx.kill_all_timers(hwnd);
        ctx.signal_done(hwnd);
    }
    res
}

pub fn show_domain_rules_dialog(
    owner: HWND,
    client: Arc<DaemonClient>,
    current_direct: &[String],
    current_proxy: &[String],
) -> Option<DomainRulesResult> {
    show_domain_rules_inner(
        owner,
        Some(client),
        current_direct,
        current_proxy,
        Vec::new(),
        None,
    )
}

pub fn run_domain_rules_preview(cfg: PreviewConfig) -> Result<(), String> {
    let direct: Vec<String> = [
        "vk.com",
        "gosuslugi.ru",
        "yandex.ru",
        "ozon.ru",
        "wildberries.ru",
        "sberbank.ru",
        "tbank.ru",
        "avito.ru",
        "kinopoisk.ru",
        "mail.ru",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let proxy: Vec<String> = [
        "youtube.com",
        "youtu.be",
        "googlevideo.com",
        "ytimg.com",
        "ggpht.com",
        "discord.com",
        "chatgpt.com",
        "claude.ai",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let captured = vec![
        CapturedDomainRow {
            domain: "googlevideo.com".into(),
            route: "proxy".into(),
            count: 14,
        },
        CapturedDomainRow {
            domain: "api.openai.com".into(),
            route: "proxy".into(),
            count: 7,
        },
        CapturedDomainRow {
            domain: "yastatic.net".into(),
            route: "direct".into(),
            count: 11,
        },
        CapturedDomainRow {
            domain: "discord.media".into(),
            route: "proxy".into(),
            count: 5,
        },
    ];
    let _ = show_domain_rules_inner(HWND::default(), None, &direct, &proxy, captured, Some(cfg));
    Ok(())
}

fn show_domain_rules_inner(
    owner: HWND,
    client: Option<Arc<DaemonClient>>,
    current_direct: &[String],
    current_proxy: &[String],
    preview_captured: Vec<CapturedDomainRow>,
    preview: Option<PreviewConfig>,
) -> Option<DomainRulesResult> {
    let Ok((dlg, dpi, px_w, px_h)) = create_frameless_modal(
        owner,
        "UM_DomainRulesDlg_D2D",
        "Исключения доменов",
        DLG_W_DIP,
        DLG_H_DIP,
        domain_dlg_wnd_proc,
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

    let scale = (dpi / 96.0).max(1.0);
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let edit_font = create_edit_hfont(dpi);

    let (_, direct_spec) = create_dark_edit(
        dlg,
        DIRECT_BOX_RECT,
        &current_direct.join("\r\n"),
        "",
        true,
        10.0,
        ID_DIRECT_EDIT,
        edit_font,
        dpi,
    );
    let (_, proxy_spec) = create_dark_edit(
        dlg,
        PROXY_BOX_RECT,
        &current_proxy.join("\r\n"),
        "",
        true,
        10.0,
        ID_PROXY_EDIT,
        edit_font,
        dpi,
    );

    let selected_cap_idx = if preview_captured.is_empty() {
        None
    } else {
        Some(0)
    };
    let cap_status = if preview_captured.is_empty() {
        "Нажмите «Захват 30 с», чтобы увидеть домены браузера и программ".to_string()
    } else {
        format!(
            "Поймано доменов: {} — выберите строку и нажмите + VPN / + Прямо",
            preview_captured.len()
        )
    };

    let state = DomainDlgState {
        hwnd: dlg,
        d2d,
        client,
        dpi,
        px_w,
        px_h,
        w_dip: px_w as f32 / scale,
        h_dip: px_h as f32 / scale,
        target_proxy: true,
        direct_spec,
        proxy_spec,
        direct_focused: false,
        proxy_focused: false,
        direct_tokens_cache: current_direct
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        proxy_tokens_cache: current_proxy
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        capturing: false,
        capture_remaining: 30,
        capture_poll_in_flight: false,
        capture_gen: 0,
        capture_fail_streak: 0,
        cap_status,
        captured: preview_captured,
        selected_cap_idx,
        cap_scroll_y: 0.0,
        cap_max_scroll: 0.0,
        hits: Vec::new(),
        hovered: None,
        pressed: None,
        mouse_tracking: false,
        scroll_drag: None,
        suppress_en_change: false,
        rx,
        tx,
        result: None,
    };

    let ctx = Box::new(ModalWindowCtx::new_with_font(
        state,
        Arc::clone(&done),
        edit_font,
        &[TIMER_CAPTURE],
    ));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            ctx.as_ref() as *const ModalWindowCtx<DomainDlgState> as isize,
        );
    }

    run_modal_loop(owner, dlg, &done, &[direct_spec, proxy_spec], auto_exit_ms);

    let res = {
        let mut inner = ctx.state.borrow_mut();
        inner.stop_capture_if_running();
        inner.result.take()
    };
    res
}
