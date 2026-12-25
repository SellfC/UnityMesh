use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use unitymesh_core::models::{SubNodeView, SubscriptionView};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetWindowLongPtrW, KillTimer, PostMessageW, SetWindowLongPtrW, EN_CHANGE,
    EN_KILLFOCUS, EN_SETFOCUS, GWLP_USERDATA, WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SIZE, WM_TIMER,
};

use super::shell::{
    create_dark_edit, create_edit_hfont, create_frameless_modal, dip_from_lparam, draw_btn,
    draw_card, draw_dropdown_popup, draw_dropdown_trigger, draw_input_frame, draw_pill,
    draw_search_icon, draw_text, draw_thin_scrollbar, ensure_mouse_tracking, fill_round_rect,
    get_edit_text, handle_fallback_paint, hit_test_list, invalidate_hwnd, is_ctrl_down,
    is_shift_down, run_deferred_shell_ops, run_modal_loop, scrollbar_pos_for_thumb_y,
    scrollbar_thumb_rect, set_hand_cursor, stroke_round_rect, to_d2d_rect, BtnTone,
    DeferredShellOp, DialogD2d, EditSpec, HitRect, ModalWindowCtx, PreviewConfig,
    TIMER_PREVIEW_EXIT, WM_DLG_ASYNC, WM_DLG_ENTER, WM_DLG_ESCAPE,
};
use super::SubscriptionsDialogResult;
use crate::daemon_client::DaemonClient;
use crate::theme::{
    RectF, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD_ALT, COL_BG_HOVER,
    COL_BG_INPUT, COL_BORDER_SUBTLE, COL_DANGER, COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER,
    COL_SAGE_LIGHT, COL_TEXT_DIM, COL_TEXT_MUTED, COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};

const DLG_W_DIP: f32 = 660.0;
const DLG_H_DIP: f32 = 560.0;

const ID_URL_EDIT: usize = 301;
const ID_SEARCH_EDIT: usize = 308;

const URL_RECT: RectF = RectF::new(28.0, 86.0, 486.0, 32.0);
const SUB_DD_RECT: RectF = RectF::new(28.0, 128.0, 236.0, 30.0);
const SEARCH_RECT: RectF = RectF::new(28.0, 216.0, 604.0, 30.0);
const NODES_LIST_RECT: RectF = RectF::new(28.0, 254.0, 604.0, 190.0);
const NODE_ROW_H: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubAct {
    TitleDrag,
    Close,
    UrlFrame,
    AddSub,
    SubDropdownTrigger,
    SubDropdownBackdrop,
    SubDropdownItem(usize),
    Refresh,
    Probe,
    AutoSelect,
    DeleteSub,
    SearchFrame,
    NodeRow(usize),
    NodesScrollTrack,
    PinSelected,
    ExcludeSelected,
    ExcludeRu,
    RestoreExcluded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusTone {
    Ok,
    Busy,
    Error,
}

enum SubAsyncMsg {
    SubsLoaded {
        subs: Option<Vec<SubscriptionView>>,
        ok_msg: String,
        clear_url: bool,
        mutated: bool,
    },
    ProfileActivated(
        Option<Box<unitymesh_core::models::StatusResponse>>,
        String,
        String,
    ),
}

struct SubsDlgState {
    hwnd: HWND,
    d2d: DialogD2d,
    client: Option<Arc<DaemonClient>>,
    dpi: f32,
    px_w: u32,
    px_h: u32,
    w_dip: f32,
    h_dip: f32,

    subs: Vec<SubscriptionView>,
    subs_loaded: bool,
    selected_sub_id: String,
    active_profile: String,
    preferred_profile: String,
    profile_changed: bool,
    busy: bool,

    url_spec: EditSpec,
    search_spec: EditSpec,
    focused_id: usize,
    cached_url: String,
    search_query: String,

    dropdown_open: bool,
    dropdown_scroll: f32,
    dropdown_max_scroll: f32,

    visible_nodes: Vec<SubNodeView>,
    selected_indices: HashSet<usize>,
    anchor_idx: Option<usize>,
    list_scroll_y: f32,
    list_max_scroll: f32,
    list_scroll_drag: Option<(f32, f32)>,

    status_text: String,
    status_tone: StatusTone,

    hits: Vec<HitRect<SubAct>>,
    hovered: Option<SubAct>,
    pressed: Option<SubAct>,
    mouse_tracking: bool,

    tx: mpsc::Sender<SubAsyncMsg>,
    rx: mpsc::Receiver<SubAsyncMsg>,
    done: Arc<AtomicBool>,
}

impl SubsDlgState {
    fn current_sub(&self) -> Option<&SubscriptionView> {
        self.subs.iter().find(|s| s.id == self.selected_sub_id)
    }

    fn rebuild_selection_after_subs_update(&mut self) {
        let prev_id = self.selected_sub_id.clone();
        if self.subs.is_empty() {
            self.selected_sub_id.clear();
        } else if !self.subs.iter().any(|s| s.id == self.selected_sub_id) {
            self.selected_sub_id = self.subs[0].id.clone();
        }
        let preserve_scroll = prev_id == self.selected_sub_id && !prev_id.is_empty();
        self.rebuild_visible_nodes_inner(preserve_scroll);
    }

    fn rebuild_visible_nodes(&mut self) {
        self.rebuild_visible_nodes_inner(false);
    }

    fn rebuild_visible_nodes_inner(&mut self, preserve_scroll: bool) {
        self.visible_nodes.clear();
        self.selected_indices.clear();
        self.anchor_idx = None;
        let q = self.search_query.trim().to_lowercase();
        let Some(cur) = self.current_sub().cloned() else {
            self.list_scroll_y = 0.0;
            return;
        };
        for n in cur.nodes {
            if !q.is_empty()
                && !n.name.to_lowercase().contains(&q)
                && !n.country.to_lowercase().contains(&q)
                && !n.scheme.to_lowercase().contains(&q)
            {
                continue;
            }
            self.visible_nodes.push(n);
        }
        if !preserve_scroll {
            self.list_scroll_y = 0.0;
        }
    }

    fn set_dropdown_open(&mut self, open: bool, ops: &mut Vec<DeferredShellOp>) {
        if self.dropdown_open == open {
            return;
        }
        if open {
            self.cached_url = get_edit_text(self.url_spec.hwnd);
            self.search_query = get_edit_text(self.search_spec.hwnd);
        }
        self.dropdown_open = open;
        self.dropdown_scroll = 0.0;
        // Hide BOTH child EDITs while the dropdown backdrop covers the dialog so neither
        // punches through the dimmed overlay nor steals clicks/Tab focus.
        ops.push(DeferredShellOp::SetEditsVisible(vec![
            (self.url_spec.hwnd, !open),
            (self.search_spec.hwnd, !open),
        ]));
    }

    fn spawn_subs_call(
        &mut self,
        method: &'static str,
        path: &'static str,
        body: Option<String>,
        wait_msg: &str,
        ok_msg: String,
    ) {
        self.spawn_subs_call_opts(method, path, body, wait_msg, ok_msg, false, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_subs_call_opts(
        &mut self,
        method: &'static str,
        path: &'static str,
        body: Option<String>,
        wait_msg: &str,
        ok_msg: String,
        clear_url: bool,
        mutated: bool,
    ) {
        if self.busy {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.busy = true;
        self.status_text = wait_msg.to_string();
        self.status_tone = StatusTone::Busy;
        let tx = self.tx.clone();
        let done_bg = Arc::clone(&self.done);
        let hw_raw = self.hwnd.0 as usize;
        let _ = thread::spawn(move || {
            let parsed = client
                .call_raw_json(method, path, body.as_deref(), 25000)
                .and_then(|raw| {
                    serde_json::from_str::<unitymesh_core::models::SubscriptionsResponse>(&raw).ok()
                })
                .map(|r| r.subscriptions);
            let _ = tx.send(SubAsyncMsg::SubsLoaded {
                subs: parsed,
                ok_msg,
                clear_url,
                mutated,
            });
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

    fn spawn_activate_profile(&mut self, profile_id: String, wait_msg: &str, ok_msg: String) {
        if self.busy {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.busy = true;
        self.status_text = wait_msg.to_string();
        self.status_tone = StatusTone::Busy;
        let tx = self.tx.clone();
        let done_bg = Arc::clone(&self.done);
        let hw_raw = self.hwnd.0 as usize;
        let body = serde_json::json!({ "profile": profile_id, "auto_connect": true }).to_string();
        let _ = thread::spawn(move || {
            let gs = client.post_status_action("/config/profile", Some(&body), 35000);
            let resp = if gs.online {
                Some(Box::new(gs.status))
            } else {
                None
            };
            let _ = tx.send(SubAsyncMsg::ProfileActivated(resp, profile_id, ok_msg));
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

    fn trigger_add_sub(&mut self, _ops: &mut Vec<DeferredShellOp>) {
        if self.busy {
            return;
        }
        let url = get_edit_text(self.url_spec.hwnd).trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            self.status_text = "Введите корректную http:// или https:// ссылку подписки".into();
            self.status_tone = StatusTone::Error;
            return;
        }
        let body = serde_json::json!({ "url": url }).to_string();
        // Keep the URL input intact until the daemon confirms the subscription was added.
        self.spawn_subs_call_opts(
            "POST",
            "/subscriptions/add",
            Some(body),
            "Загружаем и разбираем серверы подписки...",
            "Подписка добавлена".to_string(),
            true,
            true,
        );
    }

    fn handle_node_click(&mut self, idx: usize) {
        if idx >= self.visible_nodes.len() {
            return;
        }
        if is_shift_down() {
            let anchor = self.anchor_idx.unwrap_or(idx);
            let (lo, hi) = if anchor <= idx {
                (anchor, idx)
            } else {
                (idx, anchor)
            };
            if !is_ctrl_down() {
                self.selected_indices.clear();
            }
            for i in lo..=hi {
                self.selected_indices.insert(i);
            }
        } else if is_ctrl_down() {
            if !self.selected_indices.remove(&idx) {
                self.selected_indices.insert(idx);
            }
            self.anchor_idx = Some(idx);
        } else {
            self.selected_indices.clear();
            self.selected_indices.insert(idx);
            self.anchor_idx = Some(idx);
        }
    }

    fn first_selected_node(&self) -> Option<SubNodeView> {
        let mut idxs: Vec<usize> = self.selected_indices.iter().copied().collect();
        idxs.sort_unstable();
        idxs.first()
            .and_then(|&i| self.visible_nodes.get(i))
            .cloned()
    }

    fn paint_now(&mut self) {
        let hovered = self.hovered;
        let pressed = self.pressed;
        let busy = self.busy;
        let dropdown_open = self.dropdown_open;
        let dropdown_scroll = self.dropdown_scroll;
        let focused_id = self.focused_id;
        let cached_url = &self.cached_url;
        let search_query = &self.search_query;
        let list_scroll_y = self.list_scroll_y;
        let list_drag = self.list_scroll_drag.is_some();
        let active_profile = &self.active_profile;
        let preferred_profile = &self.preferred_profile;
        let status_text = &self.status_text;
        let status_tone = self.status_tone;
        let win_w = self.w_dip;
        let win_h = self.h_dip;

        let sub_labels: Vec<String> = self
            .subs
            .iter()
            .map(|s| format!("{} ({} серв.)", s.name, s.nodes.len()))
            .collect();
        let sel_sub_idx = self.subs.iter().position(|s| s.id == self.selected_sub_id);
        let has_sub = sel_sub_idx.is_some();

        let (meta_text, ru_cnt, excluded_cnt) = if let Some(cur) = self.current_sub() {
            let ru = cur.nodes.iter().filter(|n| n.is_ru).count();
            let mode_tag = if preferred_profile == &format!("sub_auto_{}", cur.id) {
                " \u{2022} \u{2605} Автоподбор"
            } else {
                ""
            };
            (
                format!(
                    "{} — {} серв. \u{2022} скрыто {} \u{2022} {}{mode_tag}",
                    cur.name,
                    cur.nodes.len(),
                    cur.excluded_count,
                    cur.updated_at
                ),
                ru,
                cur.excluded_count,
            )
        } else if self.subs_loaded {
            (
                "Нет подписок — вставьте ссылку выше и нажмите «+ Добавить».".to_string(),
                0,
                0,
            )
        } else {
            ("Загрузка подписок...".to_string(), 0, 0)
        };

        let trigger_text = sel_sub_idx
            .and_then(|i| sub_labels.get(i))
            .map(String::as_str)
            .unwrap_or("Нет подписок");

        let visible_nodes = &self.visible_nodes;
        let selected_indices = &self.selected_indices;
        let has_sel_node = !selected_indices.is_empty();

        let mut next_list_max = self.list_max_scroll;
        let mut next_dd_max = self.dropdown_max_scroll;

        if let Ok(hits) = self.d2d.paint_window(
            self.hwnd,
            self.px_w,
            self.px_h,
            win_w,
            win_h,
            "Подписки VPN",
            Some("VLESS · Trojan · VMess · Hy2"),
            COL_SAGE,
            SubAct::TitleDrag,
            SubAct::Close,
            hovered,
            pressed,
            |rt, brush, fmts, hits| {
                // Card 1: Add + subscription controls
                draw_card(rt, brush, RectF::new(16.0, 56.0, 628.0, 114.0));
                draw_text(
                    rt,
                    brush,
                    &fmts.small,
                    "Подписки и скрытые серверы хранятся локально на вашем ПК.",
                    RectF::new(28.0, 64.0, 604.0, 16.0),
                    COL_TEXT_SECONDARY,
                );
                draw_input_frame(
                    rt,
                    brush,
                    URL_RECT,
                    focused_id == ID_URL_EDIT && !dropdown_open,
                    hovered == Some(SubAct::UrlFrame),
                );
                if dropdown_open {
                    let utxt = if cached_url.is_empty() {
                        "https://... ссылка на подписку VLESS / Trojan / VMess / Hy2"
                    } else {
                        cached_url.as_str()
                    };
                    draw_text(
                        rt,
                        brush,
                        &fmts.body,
                        utxt,
                        RectF::new(URL_RECT.x + 10.0, URL_RECT.y, URL_RECT.w - 20.0, URL_RECT.h),
                        if cached_url.is_empty() {
                            COL_TEXT_MUTED
                        } else {
                            COL_TEXT_PRIMARY
                        },
                    );
                }
                hits.push(HitRect {
                    rect: URL_RECT,
                    action: SubAct::UrlFrame,
                    enabled: !dropdown_open,
                });
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(522.0, 86.0, 110.0, 32.0),
                    "+ Добавить",
                    BtnTone::Primary,
                    SubAct::AddSub,
                    hovered,
                    pressed,
                    !busy && !dropdown_open,
                    hits,
                );

                // Row 2: subscription dropdown + 4 action buttons
                draw_dropdown_trigger(
                    rt,
                    brush,
                    fmts,
                    SUB_DD_RECT,
                    trigger_text,
                    !has_sub,
                    dropdown_open,
                    SubAct::SubDropdownTrigger,
                    hovered,
                    has_sub && !busy,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(272.0, 128.0, 96.0, 30.0),
                    "\u{21BB} Обновить",
                    BtnTone::Secondary,
                    SubAct::Refresh,
                    hovered,
                    pressed,
                    has_sub && !busy && !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(376.0, 128.0, 78.0, 30.0),
                    "\u{21C4} Пинг",
                    BtnTone::Secondary,
                    SubAct::Probe,
                    hovered,
                    pressed,
                    has_sub && !busy && !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(462.0, 128.0, 126.0, 30.0),
                    "\u{2605} Автоподбор",
                    BtnTone::Primary,
                    SubAct::AutoSelect,
                    hovered,
                    pressed,
                    has_sub && !busy && !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(596.0, 128.0, 36.0, 30.0),
                    "\u{2715}",
                    BtnTone::Danger,
                    SubAct::DeleteSub,
                    hovered,
                    pressed,
                    has_sub && !busy && !dropdown_open,
                    hits,
                );

                // Card 2: Server list + Search + Actions
                draw_card(rt, brush, RectF::new(16.0, 182.0, 628.0, 320.0));
                draw_text(
                    rt,
                    brush,
                    &fmts.small_med,
                    &meta_text,
                    RectF::new(28.0, 191.0, 604.0, 18.0),
                    COL_TEXT_SECONDARY,
                );

                // Search input
                draw_input_frame(
                    rt,
                    brush,
                    SEARCH_RECT,
                    focused_id == ID_SEARCH_EDIT && !dropdown_open,
                    hovered == Some(SubAct::SearchFrame),
                );
                draw_search_icon(
                    rt,
                    brush,
                    SEARCH_RECT.x + 14.0,
                    SEARCH_RECT.cy(),
                    COL_TEXT_MUTED,
                );
                if dropdown_open {
                    let stxt = if search_query.is_empty() {
                        "Поиск по названию, стране или протоколу..."
                    } else {
                        search_query.as_str()
                    };
                    draw_text(
                        rt,
                        brush,
                        &fmts.body,
                        stxt,
                        RectF::new(
                            SEARCH_RECT.x + 26.0,
                            SEARCH_RECT.y,
                            SEARCH_RECT.w - 36.0,
                            SEARCH_RECT.h,
                        ),
                        if search_query.is_empty() {
                            COL_TEXT_MUTED
                        } else {
                            COL_TEXT_PRIMARY
                        },
                    );
                }
                hits.push(HitRect {
                    rect: SEARCH_RECT,
                    action: SubAct::SearchFrame,
                    enabled: !dropdown_open,
                });

                // D2D Scrollable server list
                fill_round_rect(rt, brush, NODES_LIST_RECT, 8.0, COL_BG_INPUT);
                stroke_round_rect(rt, brush, NODES_LIST_RECT, 8.0, COL_BORDER_SUBTLE, 1.0);
                let inner = NODES_LIST_RECT.inset(5.0, 5.0);
                let content_h = (visible_nodes.len() as f32) * NODE_ROW_H;
                next_list_max = (content_h - inner.h).max(0.0);
                let scroll = list_scroll_y.clamp(0.0, next_list_max);
                let has_sb = next_list_max > 0.5;
                let row_w = if has_sb { inner.w - 10.0 } else { inner.w };

                unsafe {
                    rt.PushAxisAlignedClip(&to_d2d_rect(inner), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                if visible_nodes.is_empty() {
                    let empty_msg = if !has_sub {
                        "Добавьте подписку, чтобы увидеть доступные серверы"
                    } else if !search_query.trim().is_empty() {
                        "По запросу ничего не найдено"
                    } else {
                        "В этой подписке нет активных серверов"
                    };
                    draw_text(
                        rt,
                        brush,
                        &fmts.small_center,
                        empty_msg,
                        inner,
                        COL_TEXT_MUTED,
                    );
                } else {
                    for (i, n) in visible_nodes.iter().enumerate() {
                        let ry = inner.y + (i as f32) * NODE_ROW_H - scroll;
                        let rr = RectF::new(inner.x, ry, row_w, NODE_ROW_H - 2.0);
                        if rr.bottom() <= inner.y || rr.y >= inner.bottom() {
                            continue;
                        }
                        let is_sel = selected_indices.contains(&i);
                        let is_hov = !dropdown_open && hovered == Some(SubAct::NodeRow(i));
                        if is_sel {
                            fill_round_rect(rt, brush, rr, 6.0, COL_SAGE_BG);
                            stroke_round_rect(rt, brush, rr, 6.0, COL_SAGE_BORDER, 1.0);
                        } else if is_hov {
                            fill_round_rect(rt, brush, rr, 6.0, COL_BG_HOVER);
                        }

                        let mut left_x = rr.x + 8.0;
                        // Active / pinned badge on left
                        if preferred_profile == &n.id {
                            let pr = RectF::new(left_x, rr.y + 5.0, 74.0, 18.0);
                            draw_pill(
                                rt,
                                brush,
                                &fmts.tiny_semi_center,
                                pr,
                                "\u{2605} Вручную",
                                COL_AMBER_BG,
                                COL_AMBER_BORDER,
                                COL_AMBER_LIGHT,
                            );
                            left_x += 80.0;
                        } else if active_profile == &n.id {
                            let pr = RectF::new(left_x, rr.y + 5.0, 56.0, 18.0);
                            draw_pill(
                                rt,
                                brush,
                                &fmts.tiny_semi_center,
                                pr,
                                "\u{2713} Авто",
                                COL_SAGE_BG,
                                COL_SAGE_BORDER,
                                COL_SAGE_LIGHT,
                            );
                            left_x += 62.0;
                        }

                        // Right-aligned columns: RTT (58) + Proto badge + optional [RU]
                        let mut right_x = rr.right() - 8.0;
                        let rtt_w = 56.0_f32;
                        let (rtt_txt, rtt_col) = if n.rtt_ms > 0 {
                            let col = if n.rtt_ms < 100 {
                                COL_SAGE_LIGHT
                            } else if n.rtt_ms < 250 {
                                COL_AMBER_LIGHT
                            } else {
                                COL_DANGER
                            };
                            (format!("{} мс", n.rtt_ms), col)
                        } else {
                            ("\u{2014}".to_string(), COL_TEXT_DIM)
                        };
                        draw_text(
                            rt,
                            brush,
                            &fmts.small_right,
                            &rtt_txt,
                            RectF::new(right_x - rtt_w, rr.y, rtt_w, rr.h),
                            rtt_col,
                        );
                        right_x -= rtt_w + 8.0;

                        let proto = if n.scheme.eq_ignore_ascii_case("hysteria2") {
                            "HY2".to_string()
                        } else {
                            n.scheme.to_ascii_uppercase()
                        };
                        let proto_w = (proto.chars().count() as f32 * 6.0 + 14.0).clamp(36.0, 62.0);
                        draw_pill(
                            rt,
                            brush,
                            &fmts.tiny_semi_center,
                            RectF::new(right_x - proto_w, rr.y + 5.0, proto_w, 18.0),
                            &proto,
                            COL_BG_CARD_ALT,
                            COL_BORDER_SUBTLE,
                            COL_TEXT_SECONDARY,
                        );
                        right_x -= proto_w + 6.0;

                        if n.is_ru {
                            let ru_w = 30.0_f32;
                            draw_pill(
                                rt,
                                brush,
                                &fmts.tiny_semi_center,
                                RectF::new(right_x - ru_w, rr.y + 5.0, ru_w, 18.0),
                                "RU",
                                COL_AMBER_BG,
                                COL_AMBER_BORDER,
                                COL_AMBER_LIGHT,
                            );
                            right_x -= ru_w + 6.0;
                        }

                        let (iso_code, display_name) = split_leading_flag(&n.name, &n.country);
                        if let Some(code) = iso_code {
                            let cr = RectF::new(left_x, rr.y + 5.0, 26.0, 18.0);
                            draw_pill(
                                rt,
                                brush,
                                &fmts.tiny_semi_center,
                                cr,
                                &code,
                                COL_BG_CARD_ALT,
                                COL_BORDER_SUBTLE,
                                COL_TEXT_SECONDARY,
                            );
                            left_x += 32.0;
                        }

                        let name_w = (right_x - left_x - 4.0).max(40.0);
                        draw_text(
                            rt,
                            brush,
                            if is_sel { &fmts.body_med } else { &fmts.body },
                            display_name,
                            RectF::new(left_x, rr.y, name_w, rr.h),
                            if is_sel {
                                COL_SAGE_LIGHT
                            } else {
                                COL_TEXT_PRIMARY
                            },
                        );

                        if !dropdown_open {
                            if let Some(clipped) = rr.intersect(inner) {
                                hits.push(HitRect {
                                    rect: clipped,
                                    action: SubAct::NodeRow(i),
                                    enabled: !busy,
                                });
                            }
                        }
                    }
                }
                unsafe {
                    rt.PopAxisAlignedClip();
                }

                if has_sb {
                    let track = RectF::new(NODES_LIST_RECT.right() - 10.0, inner.y, 8.0, inner.h);
                    draw_thin_scrollbar(
                        rt,
                        brush,
                        track,
                        scroll,
                        inner.h,
                        content_h,
                        !dropdown_open && hovered == Some(SubAct::NodesScrollTrack),
                        list_drag,
                    );
                    if !dropdown_open {
                        hits.push(HitRect {
                            rect: track,
                            action: SubAct::NodesScrollTrack,
                            enabled: true,
                        });
                    }
                }

                // Action bar (28..632, w=604 = 114 + 8 + 156 + 8 + 136 + 8 + 174)
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(28.0, 460.0, 114.0, 30.0),
                    "Закрепить",
                    BtnTone::Primary,
                    SubAct::PinSelected,
                    hovered,
                    pressed,
                    has_sel_node && !busy && !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(150.0, 460.0, 156.0, 30.0),
                    "Скрыть выбранные",
                    BtnTone::Secondary,
                    SubAct::ExcludeSelected,
                    hovered,
                    pressed,
                    has_sel_node && has_sub && !busy && !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(314.0, 460.0, 136.0, 30.0),
                    &format!("Скрыть РФ ({ru_cnt})"),
                    BtnTone::Secondary,
                    SubAct::ExcludeRu,
                    hovered,
                    pressed,
                    ru_cnt > 0 && has_sub && !busy && !dropdown_open,
                    hits,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(458.0, 460.0, 174.0, 30.0),
                    &format!("Вернуть скрытые ({excluded_cnt})"),
                    BtnTone::Secondary,
                    SubAct::RestoreExcluded,
                    hovered,
                    pressed,
                    excluded_cnt > 0 && has_sub && !busy && !dropdown_open,
                    hits,
                );

                // Footer status + Close
                let st_col = match status_tone {
                    StatusTone::Ok => COL_SAGE_LIGHT,
                    StatusTone::Busy => COL_AMBER_LIGHT,
                    StatusTone::Error => COL_DANGER,
                };
                draw_text(
                    rt,
                    brush,
                    &fmts.small_med,
                    status_text,
                    RectF::new(16.0, 514.0, 516.0, 30.0),
                    st_col,
                );
                draw_btn(
                    rt,
                    brush,
                    fmts,
                    RectF::new(540.0, 514.0, 104.0, 30.0),
                    "Закрыть",
                    BtnTone::Secondary,
                    SubAct::Close,
                    hovered,
                    pressed,
                    !dropdown_open,
                    hits,
                );

                // Subscription dropdown overlay
                if dropdown_open {
                    let lay = draw_dropdown_popup(
                        rt,
                        brush,
                        fmts,
                        win_w,
                        win_h,
                        SUB_DD_RECT,
                        &sub_labels,
                        sel_sub_idx,
                        dropdown_scroll,
                        SubAct::SubDropdownBackdrop,
                        SubAct::SubDropdownItem,
                        hovered,
                        hits,
                    );
                    next_dd_max = lay.max_scroll;
                }
            },
        ) {
            self.hits = hits;
            self.list_max_scroll = next_list_max;
            self.list_scroll_y = self.list_scroll_y.clamp(0.0, next_list_max);
            self.dropdown_max_scroll = next_dd_max;
            self.dropdown_scroll = self.dropdown_scroll.clamp(0.0, next_dd_max);
        }
    }
}

unsafe extern "system" fn subs_dlg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ModalWindowCtx<SubsDlgState>;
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
                    specs: vec![st.url_spec, st.search_spec],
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
                if let Some((grab_offset, thumb_h)) = st.list_scroll_drag {
                    let inner = NODES_LIST_RECT.inset(5.0, 5.0);
                    let track = RectF::new(NODES_LIST_RECT.right() - 10.0, inner.y, 8.0, inner.h);
                    let content_h = (st.visible_nodes.len() as f32) * NODE_ROW_H;
                    st.list_scroll_y = scrollbar_pos_for_thumb_y(
                        track,
                        thumb_h,
                        y - grab_offset,
                        inner.h,
                        content_h,
                    );
                    invalidate_hwnd(hwnd);
                } else {
                    let hit = hit_test_list(&st.hits, x, y);
                    let next_hov = hit.and_then(|(a, en)| if en { Some(a) } else { None });
                    let hand = matches!(
                        next_hov,
                        Some(a) if !matches!(
                            a,
                            SubAct::TitleDrag
                                | SubAct::SubDropdownBackdrop
                                | SubAct::UrlFrame
                                | SubAct::SearchFrame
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
                if st.list_scroll_drag.is_none() && (st.hovered.is_some() || st.pressed.is_some()) {
                    st.hovered = None;
                    st.pressed = None;
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if st.list_scroll_drag.take().is_some() {
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                let (x, y) = dip_from_lparam(lparam, st.dpi);
                if let Some((act, en)) = hit_test_list(&st.hits, x, y) {
                    if act == SubAct::TitleDrag {
                        ops.push(DeferredShellOp::TitleDrag);
                    } else if act == SubAct::UrlFrame && !st.dropdown_open {
                        ops.push(DeferredShellOp::FocusEdit(st.url_spec.hwnd));
                    } else if act == SubAct::SearchFrame && !st.dropdown_open {
                        ops.push(DeferredShellOp::FocusEdit(st.search_spec.hwnd));
                    } else if act == SubAct::NodesScrollTrack {
                        let inner = NODES_LIST_RECT.inset(5.0, 5.0);
                        let track =
                            RectF::new(NODES_LIST_RECT.right() - 10.0, inner.y, 8.0, inner.h);
                        let content_h = (st.visible_nodes.len() as f32) * NODE_ROW_H;
                        if let Some(thumb) = scrollbar_thumb_rect(
                            track,
                            st.list_scroll_y,
                            inner.h,
                            content_h,
                            true,
                            true,
                        ) {
                            let grab_offset = if y >= thumb.y && y <= thumb.bottom() {
                                y - thumb.y
                            } else {
                                let half = thumb.h * 0.5;
                                st.list_scroll_y = scrollbar_pos_for_thumb_y(
                                    track,
                                    thumb.h,
                                    y - half,
                                    inner.h,
                                    content_h,
                                );
                                half
                            };
                            st.list_scroll_drag = Some((grab_offset, thumb.h));
                            ops.push(DeferredShellOp::SetMouseCapture(true));
                            invalidate_hwnd(hwnd);
                        }
                    } else if en {
                        if let SubAct::NodeRow(idx) = act {
                            st.handle_node_click(idx);
                            ops.push(DeferredShellOp::FocusDialog);
                            invalidate_hwnd(hwnd);
                        } else {
                            st.pressed = Some(act);
                            invalidate_hwnd(hwnd);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if !st.dropdown_open && !st.busy {
                    let (x, y) = dip_from_lparam(lparam, st.dpi);
                    if let Some((SubAct::NodeRow(idx), true)) = hit_test_list(&st.hits, x, y) {
                        if let Some(node) = st.visible_nodes.get(idx).cloned() {
                            st.selected_indices.clear();
                            st.selected_indices.insert(idx);
                            st.anchor_idx = Some(idx);
                            st.spawn_activate_profile(
                                node.id,
                                "Подключаем выбранный сервер...",
                                "Сервер закреплён вручную".to_string(),
                            );
                            invalidate_hwnd(hwnd);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if st.list_scroll_drag.take().is_some() {
                    ops.push(DeferredShellOp::SetMouseCapture(false));
                    invalidate_hwnd(hwnd);
                } else {
                    let (x, y) = dip_from_lparam(lparam, st.dpi);
                    if let Some(p_act) = st.pressed.take() {
                        if let Some((cur, en)) = hit_test_list(&st.hits, x, y) {
                            if en && cur == p_act {
                                match cur {
                                    SubAct::Close => close_now = true,
                                    SubAct::AddSub => st.trigger_add_sub(&mut ops),
                                    SubAct::SubDropdownTrigger => {
                                        let next = !st.dropdown_open;
                                        st.set_dropdown_open(next, &mut ops);
                                    }
                                    SubAct::SubDropdownBackdrop => {
                                        st.set_dropdown_open(false, &mut ops);
                                    }
                                    SubAct::SubDropdownItem(idx) => {
                                        st.set_dropdown_open(false, &mut ops);
                                        if let Some(s) = st.subs.get(idx) {
                                            st.selected_sub_id = s.id.clone();
                                            st.rebuild_visible_nodes();
                                        }
                                    }
                                    SubAct::Refresh => {
                                        if !st.selected_sub_id.is_empty() {
                                            let body =
                                                serde_json::json!({ "id": st.selected_sub_id })
                                                    .to_string();
                                            st.spawn_subs_call_opts(
                                                "POST",
                                                "/subscriptions/refresh",
                                                Some(body),
                                                "Обновляем список серверов...",
                                                "Список серверов обновлён".to_string(),
                                                false,
                                                true,
                                            );
                                        }
                                    }
                                    SubAct::Probe => {
                                        if !st.selected_sub_id.is_empty() {
                                            let body =
                                                serde_json::json!({ "sub_id": st.selected_sub_id })
                                                    .to_string();
                                            st.spawn_subs_call(
                                                "POST",
                                                "/subscriptions/probe",
                                                Some(body),
                                                "Замеряем задержку до серверов...",
                                                "Пинг серверов обновлён".to_string(),
                                            );
                                        }
                                    }
                                    SubAct::AutoSelect => {
                                        if !st.selected_sub_id.is_empty() {
                                            let pid = format!("sub_auto_{}", st.selected_sub_id);
                                            st.spawn_activate_profile(
                                                pid,
                                                "Запускаем автоподбор быстрого сервера...",
                                                "Автоподбор в подписке включён".to_string(),
                                            );
                                        }
                                    }
                                    SubAct::DeleteSub => {
                                        if !st.selected_sub_id.is_empty() {
                                            st.profile_changed = true;
                                            let body =
                                                serde_json::json!({ "id": st.selected_sub_id })
                                                    .to_string();
                                            st.spawn_subs_call(
                                                "POST",
                                                "/subscriptions/delete",
                                                Some(body),
                                                "Удаляем подписку...",
                                                "Подписка удалена".to_string(),
                                            );
                                        }
                                    }
                                    SubAct::PinSelected => {
                                        if let Some(node) = st.first_selected_node() {
                                            st.spawn_activate_profile(
                                                node.id,
                                                "Подключаем выбранный сервер...",
                                                "Сервер закреплён вручную".to_string(),
                                            );
                                        }
                                    }
                                    SubAct::ExcludeSelected => {
                                        if !st.selected_sub_id.is_empty() {
                                            let mut idxs: Vec<usize> =
                                                st.selected_indices.iter().copied().collect();
                                            idxs.sort_unstable();
                                            let keys: Vec<String> = idxs
                                                .iter()
                                                .filter_map(|&i| {
                                                    st.visible_nodes.get(i).map(|n| n.key.clone())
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
                                                st.spawn_subs_call(
                                                    "POST",
                                                    "/subscriptions/nodes/exclude",
                                                    Some(body),
                                                    "Скрываем выбранные серверы...",
                                                    format!("Скрыто серверов: {n}"),
                                                );
                                            }
                                        }
                                    }
                                    SubAct::ExcludeRu => {
                                        if let Some(cur) = st.current_sub() {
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
                                                st.spawn_subs_call(
                                                    "POST",
                                                    "/subscriptions/nodes/exclude",
                                                    Some(body),
                                                    "Скрываем российские серверы...",
                                                    format!("Скрыто серверов РФ: {n}"),
                                                );
                                            }
                                        }
                                    }
                                    SubAct::RestoreExcluded if !st.selected_sub_id.is_empty() => {
                                        let body =
                                            serde_json::json!({ "sub_id": st.selected_sub_id })
                                                .to_string();
                                        st.spawn_subs_call_opts(
                                            "POST",
                                            "/subscriptions/nodes/restore",
                                            Some(body),
                                            "Возвращаем скрытые серверы...",
                                            "Скрытые серверы восстановлены".to_string(),
                                            false,
                                            true,
                                        );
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
                if st.dropdown_open {
                    st.dropdown_scroll =
                        (st.dropdown_scroll - delta * 30.0).clamp(0.0, st.dropdown_max_scroll);
                } else {
                    st.list_scroll_y =
                        (st.list_scroll_y - delta * 36.0).clamp(0.0, st.list_max_scroll);
                }
                invalidate_hwnd(hwnd);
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
            let focused_hw = HWND(wparam.0 as *mut core::ffi::c_void);
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                if !st.dropdown_open && focused_hw == st.url_spec.hwnd {
                    st.trigger_add_sub(&mut ops);
                    invalidate_hwnd(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if id == ID_URL_EDIT || id == ID_SEARCH_EDIT {
                if let Ok(mut st) = ctx.state.try_borrow_mut() {
                    match code {
                        c if c == EN_SETFOCUS => {
                            if st.dropdown_open {
                                st.set_dropdown_open(false, &mut ops);
                            }
                            st.focused_id = id;
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_KILLFOCUS => {
                            if st.focused_id == id {
                                st.focused_id = 0;
                            }
                            invalidate_hwnd(hwnd);
                        }
                        c if c == EN_CHANGE && id == ID_SEARCH_EDIT => {
                            st.search_query = get_edit_text(st.search_spec.hwnd);
                            st.rebuild_visible_nodes();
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
        WM_DLG_ASYNC => {
            if let Ok(mut st) = ctx.state.try_borrow_mut() {
                while let Ok(ev) = st.rx.try_recv() {
                    st.busy = false;
                    match ev {
                        SubAsyncMsg::SubsLoaded {
                            subs: Some(list),
                            ok_msg,
                            clear_url,
                            mutated,
                        } => {
                            st.subs = list;
                            st.subs_loaded = true;
                            if mutated {
                                st.profile_changed = true;
                            }
                            if clear_url {
                                st.cached_url.clear();
                                ops.push(DeferredShellOp::SetEditText(
                                    st.url_spec.hwnd,
                                    String::new(),
                                ));
                            }
                            st.rebuild_selection_after_subs_update();
                            st.status_text = if ok_msg.is_empty() {
                                if let Some(cur) = st.current_sub() {
                                    format!(
                                        "Готово \u{2022} {} серверов в подписке",
                                        cur.nodes.len()
                                    )
                                } else {
                                    "Готово".to_string()
                                }
                            } else {
                                ok_msg
                            };
                            st.status_tone = StatusTone::Ok;
                        }
                        SubAsyncMsg::SubsLoaded { subs: None, .. } => {
                            st.status_text =
                                "Не удалось выполнить запрос (проверьте ссылку или сеть)".into();
                            st.status_tone = StatusTone::Error;
                        }
                        SubAsyncMsg::ProfileActivated(Some(ds), pref, ok_msg) => {
                            st.preferred_profile = pref;
                            st.active_profile = ds.active_profile;
                            st.profile_changed = true;
                            st.status_text = ok_msg;
                            st.status_tone = StatusTone::Ok;
                        }
                        SubAsyncMsg::ProfileActivated(None, _, _) => {
                            st.status_text =
                                "Не удалось переключить сервер (превышен таймаут)".into();
                            st.status_tone = StatusTone::Error;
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

pub fn show_subscriptions_dialog(
    owner: HWND,
    client: Arc<DaemonClient>,
    active_profile: &str,
    preferred_profile: &str,
) -> SubscriptionsDialogResult {
    show_subscriptions_inner(
        owner,
        Some(client),
        active_profile,
        preferred_profile,
        Vec::new(),
        None,
    )
}

pub fn run_subscriptions_preview(cfg: PreviewConfig) -> Result<(), String> {
    let mock_subs = vec![
        SubscriptionView {
            id: "sub_eu".into(),
            name: "Europe Premium".into(),
            url_masked: "https://example.invalid/***".into(),
            updated_at: "2026-12-25 14:20".into(),
            excluded_count: 3,
            total_count: 11,
            nodes: vec![
                SubNodeView {
                    id: "sub_eu_fi".into(),
                    key: "k1".into(),
                    name: "🇫🇮 Helsinki Fast-01".into(),
                    scheme: "vless".into(),
                    host: "fi.example.invalid".into(),
                    port: 443,
                    country: "FI".into(),
                    is_ru: false,
                    rtt_ms: 38,
                },
                SubNodeView {
                    id: "sub_eu_de".into(),
                    key: "k2".into(),
                    name: "🇩🇪 Frankfurt Reality-02".into(),
                    scheme: "vless".into(),
                    host: "de.example.invalid".into(),
                    port: 443,
                    country: "DE".into(),
                    is_ru: false,
                    rtt_ms: 54,
                },
                SubNodeView {
                    id: "sub_eu_nl".into(),
                    key: "k3".into(),
                    name: "🇳🇱 Amsterdam QUIC-03".into(),
                    scheme: "hysteria2".into(),
                    host: "nl.example.invalid".into(),
                    port: 443,
                    country: "NL".into(),
                    is_ru: false,
                    rtt_ms: 68,
                },
                SubNodeView {
                    id: "sub_eu_se".into(),
                    key: "k4".into(),
                    name: "🇸🇪 Stockholm Edge-04".into(),
                    scheme: "trojan".into(),
                    host: "se.example.invalid".into(),
                    port: 443,
                    country: "SE".into(),
                    is_ru: false,
                    rtt_ms: 142,
                },
                SubNodeView {
                    id: "sub_eu_ru1".into(),
                    key: "k5".into(),
                    name: "🇷🇺 Moscow Relay-01".into(),
                    scheme: "vless".into(),
                    host: "ru1.example.invalid".into(),
                    port: 443,
                    country: "RU".into(),
                    is_ru: true,
                    rtt_ms: 21,
                },
                SubNodeView {
                    id: "sub_eu_us".into(),
                    key: "k6".into(),
                    name: "🇺🇸 New York Global-05".into(),
                    scheme: "vmess".into(),
                    host: "us.example.invalid".into(),
                    port: 443,
                    country: "US".into(),
                    is_ru: false,
                    rtt_ms: 285,
                },
                SubNodeView {
                    id: "sub_eu_ru2".into(),
                    key: "k7".into(),
                    name: "🇷🇺 Saint-Petersburg Relay-02".into(),
                    scheme: "ss".into(),
                    host: "ru2.example.invalid".into(),
                    port: 8388,
                    country: "RU".into(),
                    is_ru: true,
                    rtt_ms: 29,
                },
                SubNodeView {
                    id: "sub_eu_ch".into(),
                    key: "k8".into(),
                    name: "🇨🇭 Zurich Privacy-06".into(),
                    scheme: "vless".into(),
                    host: "ch.example.invalid".into(),
                    port: 443,
                    country: "CH".into(),
                    is_ru: false,
                    rtt_ms: 0,
                },
            ],
        },
        SubscriptionView {
            id: "sub_bk".into(),
            name: "Backup Global".into(),
            url_masked: "https://example.invalid/***".into(),
            updated_at: "2026-12-24 22:10".into(),
            excluded_count: 0,
            total_count: 1,
            nodes: vec![SubNodeView {
                id: "sub_bk_lv".into(),
                key: "b1".into(),
                name: "🇱🇻 Riga Direct-01".into(),
                scheme: "vless".into(),
                host: "lv.example.invalid".into(),
                port: 443,
                country: "LV".into(),
                is_ru: false,
                rtt_ms: 47,
            }],
        },
    ];
    let _ = show_subscriptions_inner(
        HWND::default(),
        None,
        "sub_eu_fi",
        "sub_eu_de",
        mock_subs,
        Some(cfg),
    );
    Ok(())
}

fn show_subscriptions_inner(
    owner: HWND,
    client: Option<Arc<DaemonClient>>,
    active_profile: &str,
    preferred_profile: &str,
    preview_subs: Vec<SubscriptionView>,
    preview: Option<PreviewConfig>,
) -> SubscriptionsDialogResult {
    let Ok((dlg, dpi, px_w, px_h)) = create_frameless_modal(
        owner,
        "UM_SubscriptionsDlg_D2D",
        "Подписки VPN",
        DLG_W_DIP,
        DLG_H_DIP,
        subs_dlg_wnd_proc,
    ) else {
        return SubscriptionsDialogResult {
            subscriptions: None,
            profile_changed: false,
        };
    };

    let auto_exit_ms = preview.as_ref().and_then(|p| p.auto_exit_ms);
    let perf_log = preview.and_then(|p| p.perf_log);
    let Ok(d2d) = DialogD2d::new(dpi, perf_log) else {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(dlg);
        }
        return SubscriptionsDialogResult {
            subscriptions: None,
            profile_changed: false,
        };
    };

    let scale = (dpi / 96.0).max(1.0);
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let edit_font = create_edit_hfont(dpi);

    let (_, url_spec) = create_dark_edit(
        dlg,
        URL_RECT,
        "",
        "https://... ссылка на подписку VLESS / Trojan / VMess / Hy2",
        false,
        10.0,
        ID_URL_EDIT,
        edit_font,
        dpi,
    );
    let (_, search_spec) = create_dark_edit(
        dlg,
        SEARCH_RECT,
        "",
        "Поиск по названию, стране или протоколу...",
        false,
        28.0,
        ID_SEARCH_EDIT,
        edit_font,
        dpi,
    );

    let is_preview = !preview_subs.is_empty();
    let mut state = SubsDlgState {
        hwnd: dlg,
        d2d,
        client,
        dpi,
        px_w,
        px_h,
        w_dip: px_w as f32 / scale,
        h_dip: px_h as f32 / scale,
        subs: preview_subs,
        subs_loaded: is_preview,
        selected_sub_id: String::new(),
        active_profile: active_profile.to_string(),
        preferred_profile: preferred_profile.to_string(),
        profile_changed: false,
        busy: false,
        url_spec,
        search_spec,
        focused_id: 0,
        cached_url: String::new(),
        search_query: String::new(),
        dropdown_open: false,
        dropdown_scroll: 0.0,
        dropdown_max_scroll: 0.0,
        visible_nodes: Vec::new(),
        selected_indices: HashSet::new(),
        anchor_idx: None,
        list_scroll_y: 0.0,
        list_max_scroll: 0.0,
        list_scroll_drag: None,
        status_text: if is_preview {
            "Готово \u{2022} Двойной клик закрепляет сервер • Ctrl/Shift для мультивыбора".into()
        } else {
            "Загружаем подписки...".into()
        },
        status_tone: if is_preview {
            StatusTone::Ok
        } else {
            StatusTone::Busy
        },
        hits: Vec::new(),
        hovered: None,
        pressed: None,
        mouse_tracking: false,
        tx,
        rx,
        done: Arc::clone(&done),
    };
    if is_preview {
        state.rebuild_selection_after_subs_update();
        if !state.visible_nodes.is_empty() {
            state.selected_indices.insert(1);
            state.anchor_idx = Some(1);
        }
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
            ctx.as_ref() as *const ModalWindowCtx<SubsDlgState> as isize,
        );
    }

    if !is_preview {
        if let Ok(mut st) = ctx.state.try_borrow_mut() {
            st.spawn_subs_call(
                "GET",
                "/subscriptions",
                None,
                "Загружаем подписки...",
                String::new(),
            );
        }
    }

    run_modal_loop(owner, dlg, &done, &[url_spec, search_spec], auto_exit_ms);
    let mut inner = ctx.state.borrow_mut();
    SubscriptionsDialogResult {
        subscriptions: if inner.subs_loaded {
            Some(std::mem::take(&mut inner.subs))
        } else {
            None
        },
        profile_changed: inner.profile_changed,
    }
}

/// Strips a leading Regional Indicator flag emoji pair (which Windows DirectWrite renders
/// as misaligned small-caps glyphs) and returns a clean 2-letter uppercase ISO code + display name.
fn split_leading_flag<'a>(name: &'a str, country: &str) -> (Option<String>, &'a str) {
    let trimmed = name.trim_start();
    let mut chars = trimmed.chars();
    if let (Some(c1), Some(c2)) = (chars.next(), chars.next()) {
        let a = c1 as u32;
        let b = c2 as u32;
        if (0x1F1E6..=0x1F1FF).contains(&a) && (0x1F1E6..=0x1F1FF).contains(&b) {
            let l1 = (b'A' + (a - 0x1F1E6) as u8) as char;
            let l2 = (b'A' + (b - 0x1F1E6) as u8) as char;
            let code = if country.len() == 2 && country.bytes().all(|x| x.is_ascii_alphabetic()) {
                country.to_ascii_uppercase()
            } else {
                format!("{l1}{l2}")
            };
            let rest = chars.as_str().trim_start();
            return (Some(code), if rest.is_empty() { trimmed } else { rest });
        }
    }
    if country.len() == 2 && country.bytes().all(|x| x.is_ascii_alphabetic()) {
        return (Some(country.to_ascii_uppercase()), trimmed);
    }
    (None, trimmed)
}
