use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use unitymesh_core::client_helpers::AppDiagResult;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetWindowLongPtrW, KillTimer, PostMessageW, SetWindowLongPtrW, GWLP_USERDATA,
    WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_SIZE, WM_TIMER,
};

use super::shell::{
    create_frameless_modal, dip_from_lparam, draw_btn, draw_card, draw_line, draw_pill, draw_text,
    draw_tinted_card, ensure_mouse_tracking, fill_ellipse, handle_fallback_paint, hit_test_list,
    invalidate_hwnd, run_deferred_shell_ops, run_modal_loop, set_hand_cursor, BtnTone,
    DeferredShellOp, DialogD2d, HitRect, ModalWindowCtx, PreviewConfig, TIMER_PREVIEW_EXIT,
    WM_DLG_ASYNC, WM_DLG_ESCAPE,
};
use crate::daemon_client::DaemonClient;
use crate::theme::{
    RectF, COL_AMBER, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD,
    COL_BG_CARD_ALT, COL_BORDER_HAIR, COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG,
    COL_DANGER_BORDER, COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use crate::win_helpers::{launch_app_process, try_graceful_close_browser_session1};

const DLG_W_DIP: f32 = 500.0;
const DLG_H_DIP: f32 = 476.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiagAct {
    TitleDrag,
    Close,
    FixAndRestart,
    Refresh,
}

struct AppDiagState {
    hwnd: HWND,
    d2d: DialogD2d,
    client: Option<Arc<DaemonClient>>,
    dpi: f32,
    px_w: u32,
    px_h: u32,
    w_dip: f32,
    h_dip: f32,

    title: String,
    app_id: String,
    app_exe: String,
    app_mode: String,
    data: AppDiagResult,
    status_override: Option<String>,
    busy: bool,
    autofix_ran: bool,

    hits: Vec<HitRect<DiagAct>>,
    hovered: Option<DiagAct>,
    pressed: Option<DiagAct>,
    mouse_tracking: bool,

    tx: mpsc::Sender<Option<AppDiagResult>>,
    rx: mpsc::Receiver<Option<AppDiagResult>>,
}

impl AppDiagState {
    fn can_fix(&self) -> bool {
        !self.busy
            && self.data.ok
            && (self.data.status == "warn" || self.data.status == "off" || self.data.direct > 0)
    }

    fn mode_badge_label(&self) -> &'static str {
        match self.data.mode.as_str() {
            "chromium_policy" => "Chromium Policy",
            "chromium_lnk" => "Авто-ярлык",
            "chromium" => "Chromium",
            "gecko" => "Firefox / Gecko",
            "serein_tun" | "discord_tun" => "Mini-TUN",
            "proxy_env" => "Proxy Env",
            _ => "Авто",
        }
    }

    fn paint_now(&mut self) {
        let hovered = self.hovered;
        let pressed = self.pressed;
        let title = self.title.clone();
        let data = &self.data;
        let can_fix = self.can_fix();
        let busy = self.busy;
        let has_client = self.client.is_some();
        let mode_lbl = self.mode_badge_label();

        let (banner_text, banner_bg, banner_bd, banner_fg, accent) =
            if let Some(ov) = &self.status_override {
                (
                    ov.clone(),
                    COL_AMBER_BG,
                    COL_AMBER_BORDER,
                    COL_AMBER_LIGHT,
                    COL_AMBER,
                )
            } else if !data.ok {
                (
                    "Служба недоступна".to_string(),
                    COL_DANGER_BG,
                    COL_DANGER_BORDER,
                    COL_DANGER,
                    COL_DANGER,
                )
            } else if data.status == "ok" {
                (
                    "Трафик идёт через VPN".to_string(),
                    COL_SAGE_BG,
                    COL_SAGE_BORDER,
                    COL_SAGE_LIGHT,
                    COL_SAGE,
                )
            } else if data.status == "warn" {
                (
                    "Обнаружен прямой трафик в обход VPN".to_string(),
                    COL_AMBER_BG,
                    COL_AMBER_BORDER,
                    COL_AMBER_LIGHT,
                    COL_AMBER,
                )
            } else if data.status == "off" {
                (
                    "VPN выключен".to_string(),
                    COL_BG_CARD,
                    COL_BORDER_SUBTLE,
                    COL_TEXT_SECONDARY,
                    COL_TEXT_SECONDARY,
                )
            } else {
                (
                    "Нет активных внешних соединений".to_string(),
                    COL_BG_CARD,
                    COL_BORDER_SUBTLE,
                    COL_TEXT_PRIMARY,
                    COL_SAGE,
                )
            };

        if let Ok(hits) = self.d2d.paint_window(
            self.hwnd,
            self.px_w,
            self.px_h,
            self.w_dip,
            self.h_dip,
            &title,
            Some(mode_lbl),
            accent,
            DiagAct::TitleDrag,
            DiagAct::Close,
            hovered,
            pressed,
            |rt, brush, fmts, hits| {
                // Status badge banner
                let banner_r = RectF::new(16.0, 56.0, 468.0, 44.0);
                draw_tinted_card(rt, brush, banner_r, banner_bg, banner_bd, 10.0);
                fill_ellipse(rt, brush, 32.0, banner_r.cy(), 4.2, 4.2, accent);
                draw_text(
                    rt,
                    brush,
                    &fmts.section,
                    &banner_text,
                    RectF::new(46.0, banner_r.y, 424.0, banner_r.h),
                    banner_fg,
                );

                // 4 Metric tiles (16..484, w=468 = 4*111 + 3*8)
                let tiles: [(&str, usize, u32); 4] = [
                    ("Процессы", data.pids, COL_TEXT_PRIMARY),
                    (
                        "Прокси",
                        data.via_proxy,
                        if data.via_proxy > 0 {
                            COL_SAGE_LIGHT
                        } else {
                            COL_TEXT_SECONDARY
                        },
                    ),
                    (
                        "Mini-TUN",
                        data.via_tun,
                        if data.via_tun > 0 {
                            COL_SAGE_LIGHT
                        } else {
                            COL_TEXT_SECONDARY
                        },
                    ),
                    (
                        "Напрямую",
                        data.direct,
                        if data.direct > 0 {
                            COL_AMBER_LIGHT
                        } else {
                            COL_TEXT_MUTED
                        },
                    ),
                ];
                for (i, (lbl, val, col)) in tiles.iter().enumerate() {
                    let tx = 16.0 + (i as f32) * 119.0;
                    let tr = RectF::new(tx, 112.0, 111.0, 64.0);
                    if i == 3 && *val > 0 {
                        draw_tinted_card(rt, brush, tr, COL_AMBER_BG, COL_AMBER_BORDER, 10.0);
                    } else {
                        draw_card(rt, brush, tr);
                    }
                    draw_text(
                        rt,
                        brush,
                        &fmts.metric_val,
                        &val.to_string(),
                        RectF::new(tr.x, tr.y + 8.0, tr.w, 28.0),
                        *col,
                    );
                    draw_text(
                        rt,
                        brush,
                        &fmts.small_center,
                        lbl,
                        RectF::new(tr.x, tr.y + 39.0, tr.w, 18.0),
                        COL_TEXT_SECONDARY,
                    );
                }

                // Details card with exact DirectWrite-measured vertical spacing
                draw_card(rt, brush, RectF::new(16.0, 188.0, 468.0, 186.0));

                draw_text(
                    rt,
                    brush,
                    &fmts.small_semi,
                    "Вывод",
                    RectF::new(28.0, 198.0, 140.0, 16.0),
                    COL_TEXT_MUTED,
                );
                let summary_txt = if data.summary.is_empty() {
                    "Нет данных от службы."
                } else {
                    data.summary.as_str()
                };
                let summary_h = fmts
                    .measure_height(&fmts.body_wrap, summary_txt, 444.0)
                    .clamp(18.0, 48.0);
                draw_text(
                    rt,
                    brush,
                    &fmts.body_wrap,
                    summary_txt,
                    RectF::new(28.0, 216.0, 444.0, summary_h),
                    COL_TEXT_PRIMARY,
                );

                let div1_y = 216.0 + summary_h + 10.0;
                draw_line(rt, brush, 28.0, div1_y, 472.0, div1_y, COL_BORDER_HAIR, 1.0);
                draw_text(
                    rt,
                    brush,
                    &fmts.small_semi,
                    "Рекомендация",
                    RectF::new(28.0, div1_y + 8.0, 160.0, 16.0),
                    COL_TEXT_MUTED,
                );
                let hint_txt = if data.hint.is_empty() {
                    "Дополнительных действий не требуется."
                } else {
                    data.hint.as_str()
                };
                let max_hint_h = (318.0 - (div1_y + 26.0)).clamp(20.0, 48.0);
                let hint_h = fmts
                    .measure_height(&fmts.small_wrap, hint_txt, 444.0)
                    .clamp(18.0, max_hint_h);
                draw_text(
                    rt,
                    brush,
                    &fmts.small_wrap,
                    hint_txt,
                    RectF::new(28.0, div1_y + 26.0, 444.0, hint_h),
                    COL_TEXT_SECONDARY,
                );

                let div2_y = (div1_y + 26.0 + hint_h + 10.0).min(320.0);
                draw_line(rt, brush, 28.0, div2_y, 472.0, div2_y, COL_BORDER_HAIR, 1.0);
                draw_text(
                    rt,
                    brush,
                    &fmts.small_semi,
                    "Прямые подключения",
                    RectF::new(28.0, div2_y + 8.0, 200.0, 16.0),
                    COL_TEXT_MUTED,
                );
                let direct_y = div2_y + 27.0;
                if data.sample_direct.is_empty() {
                    draw_text(
                        rt,
                        brush,
                        &fmts.small,
                        "Прямых внешних подключений не обнаружено",
                        RectF::new(28.0, direct_y, 444.0, 18.0),
                        COL_TEXT_MUTED,
                    );
                } else {
                    let mut sx = 28.0_f32;
                    let mut drawn = 0usize;
                    for sample in &data.sample_direct {
                        let pw = (fmts.measure_width(&fmts.tiny_semi_center, sample, 180.0) + 18.0)
                            .clamp(68.0, 176.0);
                        let reserve = if drawn + 1 < data.sample_direct.len() {
                            42.0
                        } else {
                            0.0
                        };
                        if sx + pw + reserve > 472.0 {
                            break;
                        }
                        draw_pill(
                            rt,
                            brush,
                            &fmts.tiny_semi_center,
                            RectF::new(sx, direct_y, pw, 20.0),
                            sample,
                            COL_BG_CARD_ALT,
                            COL_AMBER_BORDER,
                            COL_AMBER_LIGHT,
                        );
                        sx += pw + 6.0;
                        drawn += 1;
                    }
                    let rem = data.sample_direct.len().saturating_sub(drawn);
                    if rem > 0 {
                        let more = format!("+{rem}");
                        let mw = (fmts.measure_width(&fmts.tiny_semi_center, &more, 48.0) + 14.0)
                            .clamp(30.0, 48.0);
                        if sx + mw <= 472.0 {
                            draw_pill(
                                rt,
                                brush,
                                &fmts.tiny_semi_center,
                                RectF::new(sx, direct_y, mw, 20.0),
                                &more,
                                COL_BG_CARD_ALT,
                                COL_BORDER_SUBTLE,
                                COL_TEXT_SECONDARY,
                            );
                        }
                    }
                }

                // Action Footer
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(16.0, 386.0, 468.0, 34.0),
                    "Починить и перезапустить через VPN",
                    BtnTone::Primary,
                    DiagAct::FixAndRestart,
                    hovered,
                    pressed,
                    can_fix,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(16.0, 428.0, 228.0, 32.0),
                    "\u{21BB} Повторить",
                    BtnTone::Secondary,
                    DiagAct::Refresh,
                    hovered,
                    pressed,
                    !busy || !has_client,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(256.0, 428.0, 228.0, 32.0),
                    "Закрыть",
                    BtnTone::Secondary,
                    DiagAct::Close,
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

unsafe extern "system" fn app_diag_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ModalWindowCtx<AppDiagState>;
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
                set_hand_cursor(matches!(next_hov, Some(a) if a != DiagAct::TitleDrag));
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
                    if act == DiagAct::TitleDrag {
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
                                DiagAct::Close => close_now = true,
                                DiagAct::FixAndRestart if !st.busy => {
                                    if let Some(c) = st.client.clone() {
                                        st.busy = true;
                                        st.autofix_ran = true;
                                        st.status_override = Some(
                                            "Чиним маршруты и перезапускаем программу...".into(),
                                        );
                                        let app_id = st.app_id.clone();
                                        let app_exe = st.app_exe.clone();
                                        let app_mode = st.app_mode.clone();
                                        let tx = st.tx.clone();
                                        let done_bg = Arc::clone(&ctx.done);
                                        let hw_raw = hwnd.0 as usize;
                                        let _ = thread::spawn(move || {
                                            try_graceful_close_browser_session1(
                                                &app_exe, &app_mode,
                                            );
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
                                DiagAct::Refresh if !st.busy => {
                                    if let Some(c) = st.client.clone() {
                                        st.busy = true;
                                        st.status_override = Some("Проверяем соединения...".into());
                                        let app_id = st.app_id.clone();
                                        let tx = st.tx.clone();
                                        let done_bg = Arc::clone(&ctx.done);
                                        let hw_raw = hwnd.0 as usize;
                                        let _ = thread::spawn(move || {
                                            let d = c.diagnose_app(&app_id);
                                            let _ = tx.send(Some(d));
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
                                _ => {}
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
        WM_TIMER if wparam.0 == TIMER_PREVIEW_EXIT => {
            let _ = KillTimer(hwnd, TIMER_PREVIEW_EXIT);
            close_now = true;
            LRESULT(0)
        }
        WM_DLG_ASYNC => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                while let Ok(res) = st.rx.try_recv() {
                    st.busy = false;
                    if let Some(d) = res {
                        st.data = d;
                        st.status_override = None;
                    } else {
                        st.status_override =
                            Some("Не удалось починить (служба не ответила или занята)".into());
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

pub fn show_app_diag_dialog(
    owner: HWND,
    client: Arc<DaemonClient>,
    app_id: &str,
    app_exe: &str,
    app_mode: &str,
    initial: &AppDiagResult,
) -> bool {
    show_app_diag_inner(
        owner,
        Some(client),
        app_id,
        app_exe,
        app_mode,
        initial,
        None,
    )
}

pub fn run_app_diag_preview(cfg: PreviewConfig) -> Result<(), String> {
    let sample = AppDiagResult {
        ok: true,
        status: "warn".into(),
        app_name: "Google Chrome".into(),
        mode: "chromium_policy".into(),
        port: 10808,
        pids: 6,
        via_proxy: 14,
        via_tun: 2,
        direct: 1,
        udp: 0,
        summary: "Большинство соединений идёт через VPN-прокси, но обнаружен 1 прямой сокет."
            .into(),
        hint: "Нажмите «Починить и перезапустить через VPN», чтобы закрыть старую сессию и применить политики."
            .into(),
        sample_direct: vec!["142.250.74.110:443".into(), "172.217.16.78:443".into()],
    };
    let _ = show_app_diag_inner(
        HWND::default(),
        None,
        "browser-chrome",
        "chrome.exe",
        "chromium_policy",
        &sample,
        Some(cfg),
    );
    Ok(())
}

fn show_app_diag_inner(
    owner: HWND,
    client: Option<Arc<DaemonClient>>,
    app_id: &str,
    app_exe: &str,
    app_mode: &str,
    initial: &AppDiagResult,
    preview: Option<PreviewConfig>,
) -> bool {
    let title = if initial.app_name.is_empty() {
        "Диагностика программы".to_string()
    } else {
        format!("Проверка: {}", initial.app_name)
    };
    let Ok((dlg, dpi, px_w, px_h)) = create_frameless_modal(
        owner,
        "UM_AppDiagDlg_D2D",
        &title,
        DLG_W_DIP,
        DLG_H_DIP,
        app_diag_wnd_proc,
    ) else {
        return false;
    };

    let auto_exit_ms = preview.as_ref().and_then(|p| p.auto_exit_ms);
    let perf_log = preview.and_then(|p| p.perf_log);
    let Ok(d2d) = DialogD2d::new(dpi, perf_log) else {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(dlg);
        }
        return false;
    };

    let scale = (dpi / 96.0).max(1.0);
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let state = AppDiagState {
        hwnd: dlg,
        d2d,
        client,
        dpi,
        px_w,
        px_h,
        w_dip: px_w as f32 / scale,
        h_dip: px_h as f32 / scale,
        title,
        app_id: app_id.to_string(),
        app_exe: app_exe.to_string(),
        app_mode: app_mode.to_string(),
        data: initial.clone(),
        status_override: None,
        busy: false,
        autofix_ran: false,
        hits: Vec::new(),
        hovered: None,
        pressed: None,
        mouse_tracking: false,
        tx,
        rx,
    };

    let ctx = Box::new(ModalWindowCtx::new(state, Arc::clone(&done), dpi, &[]));
    unsafe {
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            ctx.as_ref() as *const ModalWindowCtx<AppDiagState> as isize,
        );
    }
    run_modal_loop(owner, dlg, &done, &[], auto_exit_ms);
    let ran = ctx.state.borrow().autofix_ran;
    ran
}
