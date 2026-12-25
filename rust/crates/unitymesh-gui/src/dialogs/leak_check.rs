use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use unitymesh_core::client_helpers::{GeodataUpdateResult, LeakCheckResult};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetWindowLongPtrW, KillTimer, PostMessageW, SetTimer, SetWindowLongPtrW,
    GWLP_USERDATA, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SIZE, WM_TIMER,
};

use super::shell::{
    create_frameless_modal, dip_from_lparam, draw_btn, draw_card, draw_line, draw_pill, draw_text,
    draw_tinted_card, ensure_mouse_tracking, handle_fallback_paint, hit_test_list, invalidate_hwnd,
    run_deferred_shell_ops, run_modal_loop, set_hand_cursor, BtnTone, DeferredShellOp, DialogD2d,
    HitRect, ModalWindowCtx, PreviewConfig, TIMER_PREVIEW_EXIT, WM_DLG_ASYNC, WM_DLG_ESCAPE,
};
use crate::daemon_client::DaemonClient;
use crate::theme::{
    RectF, COL_AMBER, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD,
    COL_BG_CARD_ALT, COL_BORDER_HAIR, COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG,
    COL_DANGER_BORDER, COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_TEXT_PRIMARY,
    COL_TEXT_SECONDARY,
};

const TIMER_GEODATA: usize = 702;
const DLG_W_DIP: f32 = 524.0;
const DLG_H_DIP: f32 = 388.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeakAct {
    TitleDrag,
    Close,
    UpdateGeodata,
    Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowBadgeTone {
    Ok,
    Warn,
    Danger,
    Muted,
}

struct LeakRow {
    label: &'static str,
    value: String,
    badge: String,
    tone: RowBadgeTone,
}

enum LeakAsyncMsg {
    Result(Option<LeakCheckResult>),
    GeoResult(Option<GeodataUpdateResult>),
}

struct LeakDlgState {
    hwnd: HWND,
    d2d: DialogD2d,
    client: Option<Arc<DaemonClient>>,
    dpi: f32,
    px_w: u32,
    px_h: u32,
    w_dip: f32,
    h_dip: f32,

    rows: [LeakRow; 5],
    note: String,
    note_tone: RowBadgeTone,
    busy: bool,
    geo_in_flight: bool,
    geo_ticks: u32,

    hits: Vec<HitRect<LeakAct>>,
    hovered: Option<LeakAct>,
    pressed: Option<LeakAct>,
    mouse_tracking: bool,

    tx: mpsc::Sender<LeakAsyncMsg>,
    rx: mpsc::Receiver<LeakAsyncMsg>,
    done: Arc<AtomicBool>,
}

impl LeakDlgState {
    fn default_checking_rows() -> [LeakRow; 5] {
        [
            LeakRow {
                label: "Внешний IP (через VPN)",
                value: "Проверяем...".into(),
                badge: "...".into(),
                tone: RowBadgeTone::Muted,
            },
            LeakRow {
                label: "Прямой IP (обход РФ)",
                value: "Проверяем...".into(),
                badge: "...".into(),
                tone: RowBadgeTone::Muted,
            },
            LeakRow {
                label: "Защита DNS (DoH)",
                value: "Проверяем...".into(),
                badge: "...".into(),
                tone: RowBadgeTone::Muted,
            },
            LeakRow {
                label: "Утечка IPv6",
                value: "Проверяем...".into(),
                badge: "...".into(),
                tone: RowBadgeTone::Muted,
            },
            LeakRow {
                label: "Базы РФ (geosite / geoip)",
                value: "Проверяем...".into(),
                badge: "...".into(),
                tone: RowBadgeTone::Muted,
            },
        ]
    }

    fn apply_result(&mut self, d: &LeakCheckResult) {
        let (vpn_val, vpn_badge, vpn_tone) = if !d.vpn_enabled {
            (
                "VPN выключен".to_string(),
                "Выкл".into(),
                RowBadgeTone::Muted,
            )
        } else if !d.vpn_ip.is_empty() {
            let v = if d.vpn_loc.is_empty() {
                d.vpn_ip.clone()
            } else {
                format!("{} ({})", d.vpn_ip, d.vpn_loc)
            };
            (v, "VPN OK".into(), RowBadgeTone::Ok)
        } else {
            (
                "Не определился".to_string(),
                "Ошибка".into(),
                RowBadgeTone::Danger,
            )
        };

        let (dir_val, dir_badge, dir_tone) = if d.vpn_enabled && d.full_vpn {
            (
                "Весь трафик через VPN".to_string(),
                "Full VPN".into(),
                RowBadgeTone::Ok,
            )
        } else if !d.direct_ip.is_empty() {
            (
                d.direct_ip.clone(),
                if d.split_ok {
                    "Сплит ОК".into()
                } else {
                    "Проверьте".into()
                },
                if d.split_ok {
                    RowBadgeTone::Ok
                } else {
                    RowBadgeTone::Warn
                },
            )
        } else {
            (
                "Не определился".to_string(),
                "Нет".into(),
                RowBadgeTone::Muted,
            )
        };

        let (doh_val, doh_badge, doh_tone) = if d.doh_ok {
            (
                "Xray + TUN DoH".to_string(),
                "Активна".into(),
                RowBadgeTone::Ok,
            )
        } else if d.vpn_enabled {
            (
                "Не подтверждена".to_string(),
                "Откл.".into(),
                RowBadgeTone::Danger,
            )
        } else {
            (
                "При включённом VPN".to_string(),
                "Выкл".into(),
                RowBadgeTone::Muted,
            )
        };

        let ipv6_val = if d.ipv6_note.is_empty() {
            "Утечек не обнаружено".to_string()
        } else {
            d.ipv6_note.clone()
        };
        let (ipv6_badge, ipv6_tone) = if d.ipv6_state == "warn" {
            ("Внимание".into(), RowBadgeTone::Warn)
        } else {
            ("OK".into(), RowBadgeTone::Ok)
        };

        let geo_val = format!("{} / {}", d.geosite_date, d.geoip_date);
        let (geo_badge, geo_tone) = if d.geodata_updating {
            ("Обновление".into(), RowBadgeTone::Warn)
        } else if d.geodata_result == "up_to_date" {
            ("Свежие".into(), RowBadgeTone::Ok)
        } else if d.geodata_result.starts_with("updated:") {
            ("Обновлены".into(), RowBadgeTone::Ok)
        } else {
            ("Локальные".into(), RowBadgeTone::Muted)
        };

        self.rows = [
            LeakRow {
                label: "Внешний IP (через VPN)",
                value: vpn_val,
                badge: vpn_badge,
                tone: vpn_tone,
            },
            LeakRow {
                label: "Прямой IP (обход РФ)",
                value: dir_val,
                badge: dir_badge,
                tone: dir_tone,
            },
            LeakRow {
                label: "Защита DNS (DoH)",
                value: doh_val,
                badge: doh_badge,
                tone: doh_tone,
            },
            LeakRow {
                label: "Утечка IPv6",
                value: ipv6_val,
                badge: ipv6_badge,
                tone: ipv6_tone,
            },
            LeakRow {
                label: "Базы РФ (geosite / geoip)",
                value: geo_val,
                badge: geo_badge,
                tone: geo_tone,
            },
        ];

        let route_ok = if d.full_vpn {
            !d.vpn_ip.is_empty()
        } else {
            d.split_ok
        };
        if d.vpn_enabled && route_ok && d.doh_ok && d.ipv6_state != "warn" {
            self.note_tone = RowBadgeTone::Ok;
            self.note = if d.full_vpn {
                format!(
                    "Полный VPN работает чисто: выход через {} без DNS/IPv6-утечек.",
                    d.vpn_ip
                )
            } else {
                format!(
                    "Сплит-туннель работает чисто: VPN {}, сайты РФ идут напрямую без утечек.",
                    d.vpn_ip
                )
            };
        } else if !d.vpn_enabled {
            self.note_tone = RowBadgeTone::Muted;
            self.note = "Включите VPN, чтобы проверить выходной IP туннеля и защиту DoH.".into();
        } else {
            self.note_tone = RowBadgeTone::Warn;
            self.note = "Проверка завершена — обратите внимание на выделенные пункты выше.".into();
        }
    }

    fn spawn_check(&mut self) {
        if self.busy {
            return;
        }
        let Some(c) = self.client.clone() else {
            return;
        };
        self.busy = true;
        self.note_tone = RowBadgeTone::Warn;
        self.note = "Проверяем VPN IP, прямой IP, DoH, IPv6 и даты баз РФ...".into();
        let tx = self.tx.clone();
        let done_bg = Arc::clone(&self.done);
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let r = c.check_leaks();
            let _ = tx.send(LeakAsyncMsg::Result(r));
            if !done_bg.load(Ordering::Acquire) {
                unsafe {
                    let _ = PostMessageW(
                        HWND(hw_raw as *mut core::ffi::c_void),
                        WM_DLG_ASYNC,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
    }

    fn paint_now(&mut self) {
        let hovered = self.hovered;
        let pressed = self.pressed;
        let rows = &self.rows;
        let note = &self.note;
        let note_tone = self.note_tone;
        let busy = self.busy;
        let geo_in_flight = self.geo_in_flight;
        let has_client = self.client.is_some();

        let accent = match note_tone {
            RowBadgeTone::Ok => COL_SAGE,
            RowBadgeTone::Warn => COL_AMBER,
            RowBadgeTone::Danger => COL_DANGER,
            RowBadgeTone::Muted => COL_SAGE,
        };

        if let Ok(hits) = self.d2d.paint_window(
            self.hwnd,
            self.px_w,
            self.px_h,
            self.w_dip,
            self.h_dip,
            "Проверка IP, утечек и баз РФ",
            None,
            accent,
            LeakAct::TitleDrag,
            LeakAct::Close,
            hovered,
            pressed,
            |rt, brush, fmts, hits| {
                // Card 1: 5 Key-Value rows
                draw_card(rt, brush, RectF::new(16.0, 56.0, 492.0, 198.0));
                let row_h = 37.0_f32;
                for (i, row) in rows.iter().enumerate() {
                    let ry = 63.0 + (i as f32) * row_h;
                    if i > 0 {
                        draw_line(rt, brush, 28.0, ry, 496.0, ry, COL_BORDER_HAIR, 1.0);
                    }
                    draw_text(
                        rt,
                        brush,
                        &fmts.body,
                        row.label,
                        RectF::new(28.0, ry + 2.0, 178.0, row_h - 4.0),
                        COL_TEXT_SECONDARY,
                    );
                    let badge_w = (fmts.measure_width(&fmts.tiny_semi_center, &row.badge, 96.0)
                        + 18.0)
                        .clamp(48.0, 96.0);
                    let val_x = 210.0_f32;
                    let val_w = (496.0 - badge_w - 8.0 - val_x).max(80.0);
                    draw_text(
                        rt,
                        brush,
                        &fmts.body_med,
                        &row.value,
                        RectF::new(val_x, ry + 2.0, val_w, row_h - 4.0),
                        COL_TEXT_PRIMARY,
                    );
                    let (bg, bd, fg) = tone_colors(row.tone);
                    draw_pill(
                        rt,
                        brush,
                        &fmts.tiny_semi_center,
                        RectF::new(496.0 - badge_w, ry + 8.0, badge_w, 20.0),
                        &row.badge,
                        bg,
                        bd,
                        fg,
                    );
                }

                // Card 2: Verdict banner with word wrap (fits up to 3 wrapped lines cleanly)
                let (nbg, nbd, nfg) = match note_tone {
                    RowBadgeTone::Ok => (COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT),
                    RowBadgeTone::Warn => (COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT),
                    RowBadgeTone::Danger => (COL_DANGER_BG, COL_DANGER_BORDER, COL_DANGER),
                    RowBadgeTone::Muted => (COL_BG_CARD, COL_BORDER_SUBTLE, COL_TEXT_SECONDARY),
                };
                draw_tinted_card(
                    rt,
                    brush,
                    RectF::new(16.0, 266.0, 492.0, 60.0),
                    nbg,
                    nbd,
                    10.0,
                );
                draw_text(
                    rt,
                    brush,
                    &fmts.body_wrap,
                    note,
                    RectF::new(28.0, 273.0, 468.0, 48.0),
                    nfg,
                );

                // Footer buttons (16..508, w=492 = 180 + 8 + 148 + 8 + 148)
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(16.0, 338.0, 180.0, 32.0),
                    "Обновить базы РФ",
                    BtnTone::Primary,
                    LeakAct::UpdateGeodata,
                    hovered,
                    pressed,
                    (!busy && !geo_in_flight) || !has_client,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(204.0, 338.0, 148.0, 32.0),
                    "\u{21BB} Повторить",
                    BtnTone::Secondary,
                    LeakAct::Retry,
                    hovered,
                    pressed,
                    !busy || !has_client,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(360.0, 338.0, 148.0, 32.0),
                    "Закрыть",
                    BtnTone::Secondary,
                    LeakAct::Close,
                    hovered,
                    pressed,
                    true,
                    hits,
                );
            },
        ) {
            self.hits = hits;
        }
    }
}

fn tone_colors(tone: RowBadgeTone) -> (u32, u32, u32) {
    match tone {
        RowBadgeTone::Ok => (COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT),
        RowBadgeTone::Warn => (COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT),
        RowBadgeTone::Danger => (COL_DANGER_BG, COL_DANGER_BORDER, COL_DANGER),
        RowBadgeTone::Muted => (COL_BG_CARD_ALT, COL_BORDER_SUBTLE, COL_TEXT_SECONDARY),
    }
}

unsafe extern "system" fn leak_dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ModalWindowCtx<LeakDlgState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &*ptr;
    let mut ops: Vec<DeferredShellOp> = Vec::new();
    let mut close_now = false;

    let res = match msg {
        WM_ERASEBKGND => LRESULT(1),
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
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                st.dpi = new_dpi;
                st.d2d.set_dpi(new_dpi);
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
                set_hand_cursor(matches!(next_hov, Some(a) if a != LeakAct::TitleDrag));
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
                    if act == LeakAct::TitleDrag {
                        ops.push(DeferredShellOp::TitleDrag);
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
                                LeakAct::Close => close_now = true,
                                LeakAct::Retry => st.spawn_check(),
                                LeakAct::UpdateGeodata if !st.geo_in_flight => {
                                    if let Some(c) = st.client.clone() {
                                        st.geo_in_flight = true;
                                        st.note_tone = RowBadgeTone::Warn;
                                        st.note = "Загружаем свежие базы geosite.dat и geoip.dat через VPN..."
                                            .into();
                                        let tx = st.tx.clone();
                                        let done_bg = Arc::clone(&ctx.done);
                                        let hw_raw = hwnd.0 as usize;
                                        let _ = thread::spawn(move || {
                                            let r = c.trigger_geodata_update();
                                            let _ = tx.send(LeakAsyncMsg::GeoResult(r));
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
                                LeakAct::TitleDrag | LeakAct::UpdateGeodata => {}
                            }
                        }
                    }
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DLG_ESCAPE => {
            close_now = true;
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_PREVIEW_EXIT {
                let _ = KillTimer(hwnd, TIMER_PREVIEW_EXIT);
                close_now = true;
            } else if wparam.0 == TIMER_GEODATA {
                if let Ok(mut st) = ctx.state.try_borrow_mut() {
                    st.geo_ticks += 1;
                    st.spawn_check();
                    if st.geo_ticks >= 6 {
                        let _ = KillTimer(hwnd, TIMER_GEODATA);
                    }
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DLG_ASYNC => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                while let Ok(ev) = st.rx.try_recv() {
                    match ev {
                        LeakAsyncMsg::Result(Some(d)) => {
                            st.busy = false;
                            st.apply_result(&d);
                            if !d.geodata_updating {
                                let _ = KillTimer(hwnd, TIMER_GEODATA);
                            }
                        }
                        LeakAsyncMsg::Result(None) => {
                            st.busy = false;
                            st.note_tone = RowBadgeTone::Danger;
                            st.note = "Служба не ответила на запрос проверки.".into();
                        }
                        LeakAsyncMsg::GeoResult(Some(g)) => {
                            st.geo_in_flight = false;
                            st.note_tone = if g.running {
                                RowBadgeTone::Ok
                            } else {
                                RowBadgeTone::Warn
                            };
                            st.note = if g.message.is_empty() {
                                "Запрос на обновление баз РФ отправлен.".into()
                            } else {
                                g.message
                            };
                            if g.running {
                                st.geo_ticks = 0;
                                let _ = SetTimer(hwnd, TIMER_GEODATA, 3500, None);
                            }
                        }
                        LeakAsyncMsg::GeoResult(None) => {
                            st.geo_in_flight = false;
                            st.note_tone = RowBadgeTone::Danger;
                            st.note = "Не удалось запустить обновление баз РФ.".into();
                        }
                    }
                }
                invalidate_hwnd(hwnd);
            }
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
    }
    if close_now {
        ctx.kill_all_timers(hwnd);
        ctx.signal_done(hwnd);
    }
    res
}

pub fn show_leak_check_dialog(owner: HWND, client: Arc<DaemonClient>) {
    show_leak_check_inner(owner, Some(client), None, None);
}

pub fn run_leak_check_preview(cfg: PreviewConfig) -> Result<(), String> {
    let sample = LeakCheckResult {
        vpn_enabled: true,
        full_vpn: false,
        vpn_ip: "185.199.108.42".into(),
        vpn_loc: "Хельсинки, FI".into(),
        direct_ip: "95.165.12.88".into(),
        split_ok: true,
        doh_ok: true,
        ipv6_state: "ok".into(),
        ipv6_note: "Утечек IPv6 не обнаружено".into(),
        geosite_date: "2026-12-20".into(),
        geoip_date: "2026-12-20".into(),
        geodata_updating: false,
        geodata_result: "up_to_date".into(),
    };
    show_leak_check_inner(HWND::default(), None, Some(sample), Some(cfg));
    Ok(())
}

fn show_leak_check_inner(
    owner: HWND,
    client: Option<Arc<DaemonClient>>,
    preview_data: Option<LeakCheckResult>,
    preview: Option<PreviewConfig>,
) {
    let Ok((dlg, dpi, px_w, px_h)) = create_frameless_modal(
        owner,
        "UM_LeakCheckDlg_D2D",
        "Проверка IP, утечек и баз РФ",
        DLG_W_DIP,
        DLG_H_DIP,
        leak_dlg_wnd_proc,
    ) else {
        return;
    };

    let auto_exit_ms = preview.as_ref().and_then(|p| p.auto_exit_ms);
    let perf_log = preview.and_then(|p| p.perf_log);
    let Ok(d2d) = DialogD2d::new(dpi, perf_log) else {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(dlg);
        }
        return;
    };

    let scale = (dpi / 96.0).max(1.0);
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let mut state = LeakDlgState {
        hwnd: dlg,
        d2d,
        client,
        dpi,
        px_w,
        px_h,
        w_dip: px_w as f32 / scale,
        h_dip: px_h as f32 / scale,
        rows: LeakDlgState::default_checking_rows(),
        note: "Выполняется живая проверка сплит-туннеля и утечек...".into(),
        note_tone: RowBadgeTone::Warn,
        busy: false,
        geo_in_flight: false,
        geo_ticks: 0,
        hits: Vec::new(),
        hovered: None,
        pressed: None,
        mouse_tracking: false,
        tx,
        rx,
        done: Arc::clone(&done),
    };
    if let Some(sample) = &preview_data {
        state.apply_result(sample);
    }

    let ctx = Box::new(ModalWindowCtx::new(
        state,
        Arc::clone(&done),
        dpi,
        &[TIMER_GEODATA],
    ));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            ctx.as_ref() as *const ModalWindowCtx<LeakDlgState> as isize,
        );
    }
    if preview_data.is_none() {
        if let Ok(mut st) = ctx.state.try_borrow_mut() {
            st.spawn_check();
        }
    }
    run_modal_loop(owner, dlg, &done, &[], auto_exit_ms);
}
