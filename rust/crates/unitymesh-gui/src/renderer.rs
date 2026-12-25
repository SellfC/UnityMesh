use std::time::Instant;

use unitymesh_core::client_helpers::{format_bytes, format_speed, format_uptime, is_vpn_interface};
use unitymesh_core::models::{AppEntry, SubscriptionView};
use windows::core::PCWSTR;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1PathGeometry, ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_BRUSH_PROPERTIES,
    D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::daemon_client::GuiStatus;
use crate::map::{
    geo_to_canonical_world, map_world_height, quad_sub_arc_segment, MapState, MapVisualMode,
    Point2, COAST_LAND_RINGS, MAP_WORLD_WIDTH, SEA_CUTOUT_RINGS,
};
use crate::theme::{
    clamp01, ease_out_cubic, ease_out_quint, lerp_f64, ColorRgba, RectF, COL_AMBER, COL_AMBER_BG,
    COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD, COL_BG_CARD_ALT, COL_BG_HOVER, COL_BG_MAP,
    COL_BG_NAV, COL_BG_NAV_PILL, COL_BG_POPOVER, COL_BG_ROOT, COL_BORDER_BTN, COL_BORDER_HAIR,
    COL_BORDER_NAV_PILL, COL_BORDER_POPOVER, COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG,
    COL_DANGER_BORDER, COL_MAP_GRID, COL_MAP_LAND_FILL, COL_MAP_LAND_STROKE, COL_MAP_SEA_FILL,
    COL_SAGE, COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_SAGE_RING_BG, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY, COL_TEXT_SECONDARY, SETTINGS_EASTER_EGG_NOTE,
};
use crate::win_helpers::to_wide_nul;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    TitleDrag,
    VersionBadge,
    WinMinimize,
    WinClose,
    StartServiceUac,
    MapRefreshGeo,
    PowerToggle,
    ChannelPopoverBtn,
    ToggleFullVpn,
    ToggleBypassRu,
    DiagIp,
    Reconnect,
    AppsRescan,
    AppsAdd,
    AppLaunch(usize),
    AppDiag(usize),
    AppToggle(usize),
    AppRemove(usize),
    SettingsDomains,
    SettingsSubs,
    ToggleAutostart,
    ToggleMinToTray,
    ToggleHotkey,
    ToolLeakCheck,
    ToolGeodata,
    ToolCopyProxy,
    ToolCopyReport,
    ToolOpenLogs,
    ToolUpdate,
    ToolRepairService,
    ToolUninstall,
    SelectTab(u8),
    PopoverBackdrop,
    PopoverItem(usize),
}

#[derive(Debug, Clone)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: UiAction,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct PopoverRow {
    pub mark: String,
    pub label: String,
    pub right_tag: String,
    pub accent_hex: u32,
    pub selected: bool,
    pub separator_before: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverKind {
    Channel,
    CopyProxy,
}

pub struct PopoverState {
    pub visible: bool,
    pub kind: PopoverKind,
    pub opens_upward: bool,
    pub anchor_rect: RectF,
    pub rows: Vec<PopoverRow>,
    pub scroll_y: f32,
    pub anim_active: bool,
    pub anim_opening: bool,
    pub anim_start: Instant,
    pub opacity: f32,
    pub offset_y: f32,
}

impl Default for PopoverState {
    fn default() -> Self {
        Self {
            visible: false,
            kind: PopoverKind::Channel,
            opens_upward: false,
            anchor_rect: RectF::default(),
            rows: Vec::new(),
            scroll_y: 0.0,
            anim_active: false,
            anim_opening: false,
            anim_start: Instant::now(),
            opacity: 0.0,
            offset_y: 0.0,
        }
    }
}

/// Finite UI micro-animations (tab sliding pill spring, popover fade/slide, smooth update progress).
pub struct UiAnimState {
    pub tab_pill_x: f64,
    pub tab_pill_vel: f64,
    pub tab_pill_target: f64,
    pub tab_pill_active: bool,
    pub tab_last_tick: Instant,

    pub update_prog_cur: f64,
    pub update_prog_target: f64,
    pub update_prog_active: bool,
}

impl Default for UiAnimState {
    fn default() -> Self {
        Self {
            tab_pill_x: 0.0,
            tab_pill_vel: 0.0,
            tab_pill_target: 0.0,
            tab_pill_active: false,
            tab_last_tick: Instant::now(),
            update_prog_cur: 0.0,
            update_prog_target: 0.0,
            update_prog_active: false,
        }
    }
}

impl UiAnimState {
    pub fn is_animating(&self, pop: &PopoverState) -> bool {
        self.tab_pill_active || self.update_prog_active || pop.anim_active
    }

    pub fn set_tab_target(&mut self, target_x: f64, animate: bool) {
        self.tab_pill_target = target_x;
        if animate {
            self.tab_last_tick = Instant::now();
            self.tab_pill_active = true;
        } else {
            self.tab_pill_active = false;
            self.tab_pill_x = target_x;
            self.tab_pill_vel = 0.0;
        }
    }

    pub fn tick(&mut self, pop: &mut PopoverState, now: Instant) -> bool {
        let dt = now
            .saturating_duration_since(self.tab_last_tick)
            .as_secs_f64()
            .clamp(0.001, 0.032);
        self.tab_last_tick = now;

        let mut dirty = false;

        if self.tab_pill_active {
            dirty = true;
            let mut rem = dt;
            while rem > 0.0001 {
                let step = rem.min(0.012);
                let force =
                    470.0 * (self.tab_pill_target - self.tab_pill_x) - 34.0 * self.tab_pill_vel;
                self.tab_pill_vel += force * step;
                self.tab_pill_x += self.tab_pill_vel * step;
                rem -= step;
            }
            if (self.tab_pill_target - self.tab_pill_x).abs() < 0.12
                && self.tab_pill_vel.abs() < 1.2
            {
                self.tab_pill_x = self.tab_pill_target;
                self.tab_pill_vel = 0.0;
                self.tab_pill_active = false;
            }
        }

        if self.update_prog_active {
            dirty = true;
            let diff = self.update_prog_target - self.update_prog_cur;
            self.update_prog_cur += diff * (dt * 10.5).min(1.0);
            if diff.abs() < 0.15 {
                self.update_prog_cur = self.update_prog_target;
                self.update_prog_active = false;
            }
        }

        if pop.anim_active {
            dirty = true;
            let elapsed = now.saturating_duration_since(pop.anim_start).as_secs_f64() * 1000.0;
            let dur = if pop.anim_opening { 220.0 } else { 150.0 };
            let t = clamp01(elapsed / dur);
            let e = if pop.anim_opening {
                ease_out_quint(t)
            } else {
                ease_out_cubic(t)
            };
            let start_off = if pop.opens_upward { 10.0 } else { -10.0 };
            if pop.anim_opening {
                pop.opacity = ease_out_cubic(clamp01(t / 0.72)) as f32;
                pop.offset_y = lerp_f64(start_off, 0.0, e) as f32;
            } else {
                pop.opacity = (1.0 - e) as f32;
                pop.offset_y = lerp_f64(0.0, start_off * 0.65, e) as f32;
            }
            if t >= 1.0 {
                pop.anim_active = false;
                if !pop.anim_opening {
                    pop.visible = false;
                    pop.opacity = 0.0;
                    pop.rows.clear();
                } else {
                    pop.opacity = 1.0;
                    pop.offset_y = 0.0;
                }
            }
        }

        dirty
    }
}

/// Complete read-only view snapshot rendered by `D2dRenderer::paint`.
pub struct RenderView<'a> {
    pub width: f32,
    pub height: f32,
    pub active_tab: u8,
    pub app_version: &'a str,
    pub available_update_ver: &'a str,
    pub status: &'a GuiStatus,
    pub subs: &'a [SubscriptionView],
    pub map: &'a MapState,
    pub ui_anim: &'a UiAnimState,
    pub popover: &'a PopoverState,
    pub action_in_flight: bool,
    pub action_title: &'a str,
    pub action_sub: &'a str,
    pub autostart_checked: bool,
    pub minimize_to_tray: bool,
    pub hotkey_enabled: bool,
    pub diag_text: &'a str,
    pub diag_color: u32,
    pub speed_down_bps: f64,
    pub speed_up_bps: f64,
    pub total_traffic_bytes: i64,
    pub silent_update_visible: bool,
    pub silent_update_text: &'a str,
    pub copy_proxy_flash: bool,
    pub copy_report_flash: bool,
    pub update_uptodate_flash: bool,
    pub apps_scroll_y: f32,
    pub settings_scroll_y: f32,
    pub hovered: Option<UiAction>,
    pub pressed: Option<UiAction>,
}

pub struct PaintOutput {
    pub hits: Vec<HitRegion>,
    pub apps_max_scroll: f32,
    pub settings_max_scroll: f32,
    pub popover_max_scroll: f32,
    pub channel_btn_rect: RectF,
    pub copy_proxy_btn_rect: RectF,
    pub needs_recreate: bool,
}

struct TextFormats {
    title: IDWriteTextFormat,
    heading: IDWriteTextFormat,
    body: IDWriteTextFormat,
    body_med: IDWriteTextFormat,
    body_semi: IDWriteTextFormat,
    body_center: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_med: IDWriteTextFormat,
    small_semi: IDWriteTextFormat,
    small_center: IDWriteTextFormat,
    small_right: IDWriteTextFormat,
    tiny_semi_center: IDWriteTextFormat,
    metric_val: IDWriteTextFormat,
    metric_speed: IDWriteTextFormat,
}

pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    map_fade_brush: Option<ID2D1LinearGradientBrush>,
    round_stroke: ID2D1StrokeStyle,
    grid_geom: ID2D1PathGeometry,
    land_geom: ID2D1PathGeometry,
    sea_geom: ID2D1PathGeometry,
    formats: TextFormats,
    dpi: f32,
}

fn create_text_format(
    dw: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    v_center: bool,
    ellipsis: bool,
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
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        if ellipsis {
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

fn build_world_geometries(
    factory: &ID2D1Factory,
) -> Result<(ID2D1PathGeometry, ID2D1PathGeometry, ID2D1PathGeometry), String> {
    let wh = map_world_height();

    // 1. Graticule 10-degree grid
    let grid_geom = unsafe { factory.CreatePathGeometry() }
        .map_err(|e| format!("CreatePathGeometry grid: {e}"))?;
    {
        let sink = unsafe { grid_geom.Open() }.map_err(|e| format!("grid Open: {e}"))?;
        let mut lon = -170.0;
        while lon <= 170.0 {
            let gx = (((lon + 180.0) / 360.0) * MAP_WORLD_WIDTH) as f32;
            unsafe {
                sink.BeginFigure(D2D_POINT_2F { x: gx, y: 0.0 }, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(D2D_POINT_2F {
                    x: gx,
                    y: wh as f32,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            lon += 10.0;
        }
        let mut lat = -50.0;
        while lat <= 75.0 {
            let gp = geo_to_canonical_world(lat, 0.0);
            if gp.y > 1.0 && gp.y < wh - 1.0 {
                unsafe {
                    sink.BeginFigure(
                        D2D_POINT_2F {
                            x: 0.0,
                            y: gp.y as f32,
                        },
                        D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    sink.AddLine(D2D_POINT_2F {
                        x: MAP_WORLD_WIDTH as f32,
                        y: gp.y as f32,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
            }
            lat += 10.0;
        }
        unsafe { sink.Close() }.map_err(|e| format!("grid Close: {e}"))?;
    }

    // 2. Land rings
    let land_geom = unsafe { factory.CreatePathGeometry() }
        .map_err(|e| format!("CreatePathGeometry land: {e}"))?;
    {
        let sink = unsafe { land_geom.Open() }.map_err(|e| format!("land Open: {e}"))?;
        for ring in COAST_LAND_RINGS {
            if ring.len() < 3 {
                continue;
            }
            let p0 = geo_to_canonical_world(ring[0].0, ring[0].1);
            unsafe {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: p0.x as f32,
                        y: p0.y as f32,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                for &(lat, lon) in &ring[1..] {
                    let pt = geo_to_canonical_world(lat, lon);
                    sink.AddLine(D2D_POINT_2F {
                        x: pt.x as f32,
                        y: pt.y as f32,
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        }
        unsafe { sink.Close() }.map_err(|e| format!("land Close: {e}"))?;
    }

    // 3. Sea cutouts (Black Sea/Azov, Caspian, Ladoga)
    let sea_geom = unsafe { factory.CreatePathGeometry() }
        .map_err(|e| format!("CreatePathGeometry sea: {e}"))?;
    {
        let sink = unsafe { sea_geom.Open() }.map_err(|e| format!("sea Open: {e}"))?;
        for ring in SEA_CUTOUT_RINGS {
            if ring.len() < 3 {
                continue;
            }
            let p0 = geo_to_canonical_world(ring[0].0, ring[0].1);
            unsafe {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: p0.x as f32,
                        y: p0.y as f32,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                for &(lat, lon) in &ring[1..] {
                    let pt = geo_to_canonical_world(lat, lon);
                    sink.AddLine(D2D_POINT_2F {
                        x: pt.x as f32,
                        y: pt.y as f32,
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        }
        unsafe { sink.Close() }.map_err(|e| format!("sea Close: {e}"))?;
    }

    Ok((grid_geom, land_geom, sea_geom))
}

impl D2dRenderer {
    pub fn new(dpi: f32) -> Result<Self, String> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?;

        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        let round_stroke = unsafe { d2d_factory.CreateStrokeStyle(&stroke_props, None) }
            .map_err(|e| format!("CreateStrokeStyle: {e}"))?;

        let (grid_geom, land_geom, sea_geom) = build_world_geometries(&d2d_factory)?;

        let formats = TextFormats {
            title: create_text_format(
                &dwrite_factory,
                13.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            heading: create_text_format(
                &dwrite_factory,
                14.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            body: create_text_format(
                &dwrite_factory,
                11.8,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            body_med: create_text_format(
                &dwrite_factory,
                11.8,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            body_semi: create_text_format(
                &dwrite_factory,
                12.2,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            body_center: create_text_format(
                &dwrite_factory,
                11.4,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                true,
            )?,
            small: create_text_format(
                &dwrite_factory,
                10.4,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            small_med: create_text_format(
                &dwrite_factory,
                10.5,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            small_semi: create_text_format(
                &dwrite_factory,
                10.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                true,
            )?,
            small_center: create_text_format(
                &dwrite_factory,
                10.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                true,
            )?,
            small_right: create_text_format(
                &dwrite_factory,
                10.2,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
                true,
            )?,
            tiny_semi_center: create_text_format(
                &dwrite_factory,
                8.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            metric_val: create_text_format(
                &dwrite_factory,
                12.6,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                true,
            )?,
            metric_speed: create_text_format(
                &dwrite_factory,
                10.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                true,
            )?,
        };

        Ok(Self {
            d2d_factory,
            rt: None,
            brush: None,
            map_fade_brush: None,
            round_stroke,
            grid_geom,
            land_geom,
            sea_geom,
            formats,
            dpi: dpi.max(96.0),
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
        self.map_fade_brush = None;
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

        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: ColorRgba::from_argb(0x00181A1D).to_d2d(),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: ColorRgba::from_argb(COL_BG_ROOT).to_d2d(),
            },
        ];
        let stop_col = unsafe {
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        }
        .map_err(|e| format!("CreateGradientStopCollection: {e}"))?;
        let grad_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
            endPoint: D2D_POINT_2F { x: 0.0, y: 32.0 },
        };
        let brush_props = D2D1_BRUSH_PROPERTIES {
            opacity: 1.0,
            transform: Matrix3x2::identity(),
        };
        let map_fade =
            unsafe { rt.CreateLinearGradientBrush(&grad_props, Some(&brush_props), &stop_col) }
                .map_err(|e| format!("CreateLinearGradientBrush: {e}"))?;

        self.rt = Some(rt);
        self.brush = Some(brush);
        self.map_fade_brush = Some(map_fade);
        Ok(())
    }

    pub fn paint(
        &mut self,
        hwnd: HWND,
        px_w: u32,
        px_h: u32,
        view: &RenderView<'_>,
    ) -> Result<PaintOutput, String> {
        self.ensure_target(hwnd, px_w, px_h)?;
        let Some(rt) = self.rt.clone() else {
            return Err("missing render target".into());
        };
        let Some(brush) = self.brush.clone() else {
            return Err("missing solid brush".into());
        };

        let mut hits: Vec<HitRegion> = Vec::with_capacity(48);
        let mut apps_max_scroll = 0.0_f32;
        let mut settings_max_scroll = 0.0_f32;
        let mut popover_max_scroll = 0.0_f32;
        let mut channel_btn_rect = RectF::default();
        let mut copy_proxy_btn_rect = RectF::default();

        let w = view.width.max(280.0);
        let h = view.height.max(400.0);

        unsafe {
            rt.BeginDraw();
            rt.SetTransform(&Matrix3x2::identity());
            rt.Clear(Some(&ColorRgba::from_argb(COL_BG_ROOT).to_d2d()));
        }

        // Subtle outer 1px window frame
        draw_rect_stroke(
            &rt,
            &brush,
            RectF::new(0.5, 0.5, w - 1.0, h - 1.0),
            COL_BORDER_SUBTLE,
            1.0,
        );

        // --- 1. TITLE BAR (0..38) ---
        let title_h = 38.0_f32;
        let mut y = title_h;
        hits.push(HitRegion {
            rect: RectF::new(0.0, 0.0, w - 76.0, title_h),
            action: UiAction::TitleDrag,
            enabled: true,
        });

        let (mesh_accent, mesh_top) = match view.map.visual_mode {
            MapVisualMode::On => (COL_SAGE, COL_SAGE_LIGHT),
            MapVisualMode::Starting | MapVisualMode::TransitionOn | MapVisualMode::Offline => {
                (COL_AMBER, COL_AMBER_LIGHT)
            }
            _ => (0xFF5E626A, COL_TEXT_SECONDARY),
        };
        self.draw_title_hex_logo(&rt, &brush, 16.0, 11.0, 16.0, mesh_accent, mesh_top);
        draw_text(
            &rt,
            &brush,
            &self.formats.title,
            "UnityMesh",
            RectF::new(39.0, 7.0, 96.0, 24.0),
            COL_TEXT_PRIMARY,
        );

        // Version / Available Update Badge
        let has_upd = !view.available_update_ver.is_empty();
        let ver_label = if has_upd {
            format!("\u{2191} v{}", view.available_update_ver)
        } else if !view.app_version.is_empty() {
            format!("v{}", view.app_version)
        } else {
            String::new()
        };
        if !ver_label.is_empty() {
            let vw = (ver_label.chars().count() as f32 * 6.4 + 14.0).clamp(44.0, 96.0);
            let vr = RectF::new(118.0, 10.0, vw, 19.0);
            let (bg, bd, fg) = if has_upd {
                (COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT)
            } else {
                (COL_BG_CARD, 0xFF2C3036, COL_TEXT_SECONDARY)
            };
            fill_round_rect(&rt, &brush, vr, 7.0, bg);
            stroke_round_rect(&rt, &brush, vr, 7.0, bd, 1.0);
            draw_text(&rt, &brush, &self.formats.small_center, &ver_label, vr, fg);
            if has_upd {
                hits.push(HitRegion {
                    rect: vr,
                    action: UiAction::VersionBadge,
                    enabled: true,
                });
            }
        }

        // Window Minimize & Close buttons
        let min_r = RectF::new(w - 68.0, 7.0, 28.0, 24.0);
        let cls_r = RectF::new(w - 38.0, 7.0, 28.0, 24.0);
        self.draw_icon_btn(
            &rt,
            &brush,
            min_r,
            "\u{2014}",
            COL_TEXT_SECONDARY,
            UiAction::WinMinimize,
            view,
            true,
        );
        self.draw_icon_btn(
            &rt,
            &brush,
            cls_r,
            "\u{2715}",
            COL_TEXT_SECONDARY,
            UiAction::WinClose,
            view,
            true,
        );
        hits.push(HitRegion {
            rect: min_r,
            action: UiAction::WinMinimize,
            enabled: true,
        });
        hits.push(HitRegion {
            rect: cls_r,
            action: UiAction::WinClose,
            enabled: true,
        });

        // --- 2. TOP BANNERS ---
        if !view.status.online {
            let br = RectF::new(16.0, y, w - 32.0, 34.0);
            fill_round_rect(&rt, &brush, br, 10.0, COL_AMBER_BG);
            stroke_round_rect(&rt, &brush, br, 10.0, COL_AMBER_BORDER, 1.0);
            draw_text(
                &rt,
                &brush,
                &self.formats.small_med,
                "Служба не запущена",
                RectF::new(br.x + 10.0, br.y, br.w - 126.0, br.h),
                COL_AMBER_LIGHT,
            );
            let btn_r = RectF::new(br.right() - 114.0, br.y + 5.0, 106.0, 24.0);
            self.draw_pill_btn(
                &rt,
                &brush,
                btn_r,
                "Запустить (UAC)",
                0xFF332A1E,
                0xFF6B573D,
                COL_AMBER_LIGHT,
                UiAction::StartServiceUac,
                view,
                true,
            );
            hits.push(HitRegion {
                rect: btn_r,
                action: UiAction::StartServiceUac,
                enabled: true,
            });
            y += 41.0;
        }

        if view.silent_update_visible {
            let ur = RectF::new(16.0, y, w - 32.0, 40.0);
            fill_round_rect(&rt, &brush, ur, 10.0, COL_BG_CARD);
            stroke_round_rect(&rt, &brush, ur, 10.0, 0xFF383D45, 1.0);
            draw_text(
                &rt,
                &brush,
                &self.formats.small_med,
                view.silent_update_text,
                RectF::new(ur.x + 10.0, ur.y + 5.0, ur.w - 56.0, 16.0),
                COL_TEXT_PRIMARY,
            );
            let pct = view.ui_anim.update_prog_cur.round().clamp(0.0, 100.0) as u32;
            draw_text(
                &rt,
                &brush,
                &self.formats.small_right,
                &format!("{pct}%"),
                RectF::new(ur.right() - 48.0, ur.y + 5.0, 38.0, 16.0),
                COL_SAGE_LIGHT,
            );
            let track = RectF::new(ur.x + 10.0, ur.y + 27.0, ur.w - 20.0, 5.0);
            fill_round_rect(&rt, &brush, track, 2.5, 0xFF282C32);
            let fw = track.w * (view.ui_anim.update_prog_cur.clamp(0.0, 100.0) as f32 / 100.0);
            if fw > 1.0 {
                fill_round_rect(
                    &rt,
                    &brush,
                    RectF::new(track.x, track.y, fw, track.h),
                    2.5,
                    COL_SAGE,
                );
            }
            y += 47.0;
        }

        // Bottom layout reservations: NavBar (44) + Footer (28)
        let nav_h = 44.0_f32;
        let footer_h = 27.0_f32;
        let content_top = y;
        let content_bottom = (h - nav_h - footer_h).max(content_top + 120.0);
        let content_rect = RectF::new(0.0, content_top, w, content_bottom - content_top);

        // --- 3. TAB CONTENT ---
        unsafe {
            rt.PushAxisAlignedClip(
                &to_d2d_rect(content_rect),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }
        match view.active_tab {
            0 => {
                channel_btn_rect = self.paint_home_tab(&rt, &brush, content_rect, view, &mut hits);
            }
            1 => {
                apps_max_scroll = self.paint_apps_tab(&rt, &brush, content_rect, view, &mut hits);
            }
            _ => {
                let (max_sc, cp_rect) =
                    self.paint_settings_tab(&rt, &brush, content_rect, view, &mut hits);
                settings_max_scroll = max_sc;
                copy_proxy_btn_rect = cp_rect;
            }
        }
        unsafe {
            rt.PopAxisAlignedClip();
        }

        // --- 4. SHARED FOOTER STATUS LINE ---
        let foot_y = content_bottom;
        draw_line(
            &rt,
            &brush,
            16.0,
            foot_y + 2.0,
            w - 16.0,
            foot_y + 2.0,
            0xFF24272C,
            1.0,
        );
        draw_text(
            &rt,
            &brush,
            &self.formats.small,
            view.diag_text,
            RectF::new(16.0, foot_y + 5.0, w - 32.0, 19.0),
            view.diag_color,
        );

        // --- 5. BOTTOM 3-TAB NAVIGATION BAR ---
        let nav_r = RectF::new(0.0, h - nav_h, w, nav_h);
        fill_rect(&rt, &brush, nav_r, COL_BG_NAV);
        draw_line(
            &rt,
            &brush,
            0.0,
            nav_r.y,
            w,
            nav_r.y,
            COL_BORDER_SUBTLE,
            1.0,
        );

        let nav_pad = 12.0_f32;
        let col_w = (w - nav_pad * 2.0) / 3.0;
        let pill_x = nav_pad + view.ui_anim.tab_pill_x as f32;
        let pill_r = RectF::new(pill_x + 4.0, nav_r.y + 4.0, col_w - 8.0, nav_h - 10.0);
        fill_round_rect(&rt, &brush, pill_r, 9.0, COL_BG_NAV_PILL);
        stroke_round_rect(&rt, &brush, pill_r, 9.0, COL_BORDER_NAV_PILL, 1.0);
        // Sage indicator bar
        fill_round_rect(
            &rt,
            &brush,
            RectF::new(pill_r.cx() - 14.0, pill_r.bottom() - 3.5, 28.0, 2.5),
            1.25,
            COL_SAGE,
        );

        let enabled_apps = view.status.status.apps.iter().filter(|a| a.enabled).count();
        let tab1_label = if enabled_apps > 0 {
            format!("Программы ({enabled_apps})")
        } else {
            "Программы".to_string()
        };
        let tab2_label = if !view.available_update_ver.is_empty() {
            "Настройки \u{2022}".to_string()
        } else {
            "Настройки".to_string()
        };
        let tab_labels = ["Туннель", tab1_label.as_str(), tab2_label.as_str()];
        for (idx, lbl) in tab_labels.iter().enumerate() {
            let tr = RectF::new(
                nav_pad + idx as f32 * col_w,
                nav_r.y + 2.0,
                col_w,
                nav_h - 6.0,
            );
            let is_act = view.active_tab as usize == idx;
            let is_hov = view.hovered == Some(UiAction::SelectTab(idx as u8));
            if is_hov && !is_act {
                fill_round_rect(&rt, &brush, tr.inset(4.0, 3.0), 8.0, 0x10FFFFFF);
            }
            let col = if is_act {
                COL_TEXT_PRIMARY
            } else {
                COL_TEXT_MUTED
            };
            let fmt = if is_act {
                &self.formats.small_center
            } else {
                &self.formats.body_center
            };
            draw_text(&rt, &brush, fmt, lbl, tr, col);
            hits.push(HitRegion {
                rect: tr,
                action: UiAction::SelectTab(idx as u8),
                enabled: true,
            });
        }

        // --- 6. IN-WINDOW ANIMATED POPOVER ---
        if view.popover.visible && view.popover.opacity > 0.01 {
            popover_max_scroll = self.paint_popover(&rt, &brush, w, h, view, &mut hits);
        }

        let end_res = unsafe { rt.EndDraw(None, None) };
        let mut needs_recreate = false;
        if let Err(e) = end_res {
            // D2DERR_RECREATE_TARGET (0x8899000C) -> recreate cleanly on immediate follow-up paint
            if e.code().0 as u32 == 0x8899_000C {
                self.discard_device_resources();
                needs_recreate = true;
            } else {
                return Err(format!("EndDraw: {e}"));
            }
        }

        Ok(PaintOutput {
            hits,
            apps_max_scroll,
            settings_max_scroll,
            popover_max_scroll,
            channel_btn_rect,
            copy_proxy_btn_rect,
            needs_recreate,
        })
    }

    fn paint_home_tab(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        area: RectF,
        view: &RenderView<'_>,
        hits: &mut Vec<HitRegion>,
    ) -> RectF {
        let map_h = 170.0_f32;
        let map_r = RectF::new(area.x, area.y, area.w, map_h);

        // 1. Cartographic Map Canvas
        self.paint_map(rt, brush, map_r, view);
        // Clickable top-left route header refreshes origin/dest geo
        hits.push(HitRegion {
            rect: RectF::new(map_r.x + 12.0, map_r.y + 6.0, 220.0, 34.0),
            action: UiAction::MapRefreshGeo,
            enabled: true,
        });

        // 2. Circular Matte Power Button seated on bottom seam of map
        let p_cx = area.cx();
        let p_cy = map_r.bottom() + 2.0;
        let p_rad = 27.0_f32;
        let controls_ready =
            view.status.online && !view.status.status.starting && !view.action_in_flight;

        // Confirmation pulse ring
        if view.map.power_pulse_opacity > 0.01 {
            let pr = p_rad * view.map.power_pulse_scale as f32;
            let pc = view
                .map
                .power_pulse_color
                .with_alpha(view.map.power_pulse_opacity as f32);
            stroke_ellipse_rgba(rt, brush, p_cx, p_cy, pr, pr, pc, 1.6);
        }

        // Connecting orbital arc
        if view.map.power_orbit_opacity > 0.01 {
            let op = view.map.power_orbit_opacity as f32;
            stroke_ellipse_rgba(
                rt,
                brush,
                p_cx,
                p_cy,
                31.0,
                31.0,
                ColorRgba::from_argb(0xFF282C33).with_alpha(op),
                1.2,
            );
            let ang_rad = (view.map.power_orbit_angle as f32).to_radians();
            self.draw_circle_arc(
                rt,
                brush,
                p_cx,
                p_cy,
                31.0,
                ang_rad,
                ang_rad + 1.35,
                ColorRgba::from_argb(COL_AMBER).with_alpha(op),
                2.1,
            );
            self.draw_circle_arc(
                rt,
                brush,
                p_cx,
                p_cy,
                31.0,
                ang_rad + std::f32::consts::PI,
                ang_rad + std::f32::consts::PI + 1.1,
                ColorRgba::from_argb(COL_AMBER).with_alpha(op * 0.28),
                1.3,
            );
        }

        let (ring_bg, ring_bd, icon_fg) = match view.map.visual_mode {
            MapVisualMode::On => (COL_SAGE_RING_BG, COL_SAGE, COL_SAGE_LIGHT),
            MapVisualMode::Starting | MapVisualMode::TransitionOn => {
                (0xFF26211A, COL_AMBER, COL_AMBER_LIGHT)
            }
            MapVisualMode::TransitionOff => (0xFF212429, 0xFF5A606A, 0xFFB8BCC4),
            MapVisualMode::Offline => (COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER),
            MapVisualMode::Off => (COL_BG_CARD, 0xFF3A3F47, COL_TEXT_SECONDARY),
        };
        let is_p_press = view.pressed == Some(UiAction::PowerToggle);
        let is_p_hov = view.hovered == Some(UiAction::PowerToggle);
        let p_scale = (view.map.power_detent_scale as f32) * if is_p_press { 0.94 } else { 1.0 };
        let r_draw = p_rad * p_scale;
        fill_ellipse(rt, brush, p_cx, p_cy, r_draw, r_draw, ring_bg);
        if is_p_hov && controls_ready {
            fill_ellipse_rgba(
                rt,
                brush,
                p_cx,
                p_cy,
                r_draw,
                r_draw,
                ColorRgba::from_argb(0x10FFFFFF),
            );
        }
        stroke_ellipse(rt, brush, p_cx, p_cy, r_draw, r_draw, ring_bd, 2.0);
        // Power icon glyph inside disc
        self.draw_power_glyph(rt, brush, p_cx, p_cy, 8.8 * p_scale, icon_fg);

        hits.push(HitRegion {
            rect: RectF::new(p_cx - 28.0, p_cy - 28.0, 56.0, 56.0),
            action: UiAction::PowerToggle,
            enabled: controls_ready,
        });

        // 3. Architectural Body below Map + Power Disc
        let bx = 18.0_f32;
        let bw = area.w - 36.0;
        let mut cy = map_r.bottom() + 34.0;

        // A. Status row + Ping pill + Channel quick selector
        let (dot_col, title_txt, title_col, sub_txt) = self.resolve_hero_strings(view);
        let right_cluster_w = 148.0_f32;
        let left_w = (bw - right_cluster_w - 6.0).max(120.0);

        fill_ellipse(rt, brush, bx + 4.0, cy + 9.0, 3.8, 3.8, dot_col);
        draw_text(
            rt,
            brush,
            &self.formats.heading,
            &title_txt,
            RectF::new(bx + 14.0, cy - 1.0, left_w - 14.0, 20.0),
            title_col,
        );
        draw_text(
            rt,
            brush,
            &self.formats.small,
            &sub_txt,
            RectF::new(bx, cy + 20.0, left_w, 16.0),
            COL_TEXT_SECONDARY,
        );

        // Ping pill
        let ping_val = if !view.status.online
            || view.status.status.starting
            || !view.status.status.vpn_enabled
        {
            if view.action_in_flight {
                "...".to_string()
            } else {
                "\u{2014}".to_string()
            }
        } else if view.status.status.latency_ms > 0 {
            format!("{} мс", view.status.status.latency_ms)
        } else {
            "\u{2014}".to_string()
        };
        let ping_fg = if view.action_in_flight {
            COL_AMBER_LIGHT
        } else if view.status.online
            && view.status.status.vpn_enabled
            && view.status.status.latency_ms > 0
        {
            if view.status.status.latency_ms <= 220 {
                COL_SAGE_LIGHT
            } else {
                COL_AMBER
            }
        } else {
            COL_TEXT_MUTED
        };
        let ping_bd = if view.status.online && view.status.status.vpn_enabled {
            COL_SAGE_BORDER
        } else {
            COL_BORDER_SUBTLE
        };
        let ping_r = RectF::new(bx + bw - right_cluster_w, cy + 5.0, 52.0, 24.0);
        fill_round_rect(rt, brush, ping_r, 8.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, ping_r, 8.0, ping_bd, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.small_center,
            &ping_val,
            ping_r,
            ping_fg,
        );

        // Channel selector pill
        let ch_label = format_preferred_profile_short(view.status, view.subs);
        let ch_r = RectF::new(ping_r.right() + 6.0, cy + 5.0, right_cluster_w - 58.0, 24.0);
        self.draw_pill_btn(
            rt,
            brush,
            ch_r,
            &ch_label,
            COL_BG_CARD,
            COL_BORDER_BTN,
            COL_TEXT_PRIMARY,
            UiAction::ChannelPopoverBtn,
            view,
            controls_ready,
        );
        hits.push(HitRegion {
            rect: ch_r,
            action: UiAction::ChannelPopoverBtn,
            enabled: controls_ready,
        });

        cy += 44.0;
        draw_line(rt, brush, bx, cy, bx + bw, cy, 0xFF26292E, 1.0);
        cy += 8.0;

        // B. 3-Column Borderless Telemetry Strip (СКОРОСТЬ | ТРАФИК | ВРЕМЯ)
        let strip_h = 42.0_f32;
        let c1_w = bw * 0.38;
        let c2_w = bw * 0.31;
        let c3_w = bw - c1_w - c2_w;

        // Col 1: СКОРОСТЬ
        draw_text(
            rt,
            brush,
            &self.formats.tiny_semi_center,
            "СКОРОСТЬ",
            RectF::new(bx, cy, c1_w, 12.0),
            COL_TEXT_MUTED,
        );
        let spd_active = view.status.online && view.status.status.vpn_enabled;
        let spd_down = if spd_active {
            format_speed(view.speed_down_bps)
        } else {
            "0 Кбит/с".to_string()
        };
        let spd_up = if spd_active {
            format_speed(view.speed_up_bps)
        } else {
            "0 Кбит/с".to_string()
        };
        let spd_col = if !spd_active {
            COL_TEXT_MUTED
        } else if view.speed_down_bps + view.speed_up_bps > 4096.0 {
            COL_SAGE_LIGHT
        } else {
            COL_TEXT_PRIMARY
        };
        draw_text(
            rt,
            brush,
            &self.formats.metric_speed,
            &format!("\u{2193} {spd_down}"),
            RectF::new(bx, cy + 13.0, c1_w, 13.0),
            spd_col,
        );
        draw_text(
            rt,
            brush,
            &self.formats.metric_speed,
            &format!("\u{2191} {spd_up}"),
            RectF::new(bx, cy + 26.0, c1_w, 13.0),
            spd_col,
        );

        draw_line(
            rt,
            brush,
            bx + c1_w,
            cy + 4.0,
            bx + c1_w,
            cy + strip_h - 4.0,
            0xFF24272C,
            1.0,
        );

        // Col 2: ТРАФИК
        draw_text(
            rt,
            brush,
            &self.formats.tiny_semi_center,
            "ТРАФИК",
            RectF::new(bx + c1_w, cy, c2_w, 12.0),
            COL_TEXT_MUTED,
        );
        let tot_txt = if spd_active {
            format_bytes(view.total_traffic_bytes)
        } else {
            "0 МБ".to_string()
        };
        draw_text(
            rt,
            brush,
            &self.formats.metric_val,
            &tot_txt,
            RectF::new(bx + c1_w, cy + 15.0, c2_w, 22.0),
            COL_TEXT_PRIMARY,
        );

        draw_line(
            rt,
            brush,
            bx + c1_w + c2_w,
            cy + 4.0,
            bx + c1_w + c2_w,
            cy + strip_h - 4.0,
            0xFF24272C,
            1.0,
        );

        // Col 3: ВРЕМЯ
        draw_text(
            rt,
            brush,
            &self.formats.tiny_semi_center,
            "ВРЕМЯ",
            RectF::new(bx + c1_w + c2_w, cy, c3_w, 12.0),
            COL_TEXT_MUTED,
        );
        let (up_txt, up_col) = if !view.status.online {
            ("Нет связи".to_string(), COL_AMBER)
        } else if view.action_in_flight {
            ("...".to_string(), COL_AMBER_LIGHT)
        } else if view.status.status.starting {
            ("Запуск...".to_string(), COL_AMBER_LIGHT)
        } else if view.status.status.vpn_enabled {
            (
                format_uptime(view.status.status.uptime_sec),
                COL_TEXT_PRIMARY,
            )
        } else {
            ("Остановлен".to_string(), COL_TEXT_SECONDARY)
        };
        draw_text(
            rt,
            brush,
            &self.formats.metric_val,
            &up_txt,
            RectF::new(bx + c1_w + c2_w, cy + 15.0, c3_w, 22.0),
            up_col,
        );

        cy += strip_h + 7.0;
        draw_line(rt, brush, bx, cy, bx + bw, cy, 0xFF26292E, 1.0);
        cy += 1.0;

        // C. Routing Controls
        let row_h = 34.0_f32;
        // Row 1: Полный VPN
        draw_text(
            rt,
            brush,
            &self.formats.body,
            "Полный VPN (все приложения)",
            RectF::new(bx, cy, bw - 50.0, row_h),
            COL_TEXT_PRIMARY,
        );
        let sw_full = RectF::new(bx + bw - 40.0, cy + 6.0, 40.0, 22.0);
        self.draw_switch(
            rt,
            brush,
            sw_full,
            view.status.status.full_vpn,
            controls_ready,
            view.hovered == Some(UiAction::ToggleFullVpn),
        );
        hits.push(HitRegion {
            rect: sw_full,
            action: UiAction::ToggleFullVpn,
            enabled: controls_ready,
        });

        cy += row_h;
        draw_line(rt, brush, bx, cy, bx + bw, cy, COL_BORDER_HAIR, 1.0);

        // Row 2: Сайты РФ напрямую
        draw_text(
            rt,
            brush,
            &self.formats.body,
            "Сайты РФ напрямую",
            RectF::new(bx, cy, bw - 50.0, row_h),
            COL_TEXT_PRIMARY,
        );
        let sw_ru = RectF::new(bx + bw - 40.0, cy + 6.0, 40.0, 22.0);
        self.draw_switch(
            rt,
            brush,
            sw_ru,
            view.status.status.bypass_ru,
            controls_ready,
            view.hovered == Some(UiAction::ToggleBypassRu),
        );
        hits.push(HitRegion {
            rect: sw_ru,
            action: UiAction::ToggleBypassRu,
            enabled: controls_ready,
        });

        cy += row_h;
        draw_line(rt, brush, bx, cy, bx + bw, cy, COL_BORDER_HAIR, 1.0);

        // Row 3: Игры напрямую badge
        let games_lbl = if view.status.status.full_vpn {
            "Все приложения"
        } else {
            "Игры напрямую"
        };
        draw_text(
            rt,
            brush,
            &self.formats.small_med,
            games_lbl,
            RectF::new(bx, cy, 130.0, row_h),
            COL_TEXT_SECONDARY,
        );
        let (badge_txt, badge_bg, badge_fg) = resolve_games_badge(view.status);
        let badge_w = (badge_txt.chars().count() as f32 * 6.3 + 18.0).clamp(80.0, bw - 125.0);
        let badge_r = RectF::new(bx + bw - badge_w, cy + 7.0, badge_w, 20.0);
        fill_round_rect(rt, brush, badge_r, 7.0, badge_bg);
        draw_text(
            rt,
            brush,
            &self.formats.small_center,
            &badge_txt,
            badge_r,
            badge_fg,
        );

        cy += row_h + 6.0;

        // D. Primary Action Row (Проверить IP | Переподключить)
        let btn_w = (bw - 8.0) * 0.5;
        let btn_h = 33.0_f32;
        let diag_r = RectF::new(bx, cy, btn_w, btn_h);
        let reconn_r = RectF::new(bx + btn_w + 8.0, cy, btn_w, btn_h);
        self.draw_pill_btn(
            rt,
            brush,
            diag_r,
            "Проверить IP",
            COL_BG_CARD,
            COL_BORDER_BTN,
            COL_TEXT_PRIMARY,
            UiAction::DiagIp,
            view,
            true,
        );
        self.draw_pill_btn(
            rt,
            brush,
            reconn_r,
            "Переподключить",
            COL_BG_CARD,
            COL_BORDER_BTN,
            COL_TEXT_PRIMARY,
            UiAction::Reconnect,
            view,
            controls_ready,
        );
        hits.push(HitRegion {
            rect: diag_r,
            action: UiAction::DiagIp,
            enabled: true,
        });
        hits.push(HitRegion {
            rect: reconn_r,
            action: UiAction::Reconnect,
            enabled: controls_ready,
        });

        ch_r
    }

    fn paint_map(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        map_r: RectF,
        view: &RenderView<'_>,
    ) {
        fill_rect(rt, brush, map_r, COL_BG_MAP);
        draw_line(
            rt,
            brush,
            map_r.x,
            map_r.y + 0.5,
            map_r.right(),
            map_r.y + 0.5,
            COL_BORDER_HAIR,
            1.0,
        );
        draw_line(
            rt,
            brush,
            map_r.x,
            map_r.bottom() - 0.5,
            map_r.right(),
            map_r.bottom() - 0.5,
            COL_BORDER_HAIR,
            1.0,
        );

        unsafe {
            rt.PushAxisAlignedClip(&to_d2d_rect(map_r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let m = view.map;
        let w = map_r.w as f64;
        let h = map_r.h as f64;
        let scale = m.cam_log_scale.exp().max(0.05);
        let tx = map_r.x as f64 + w * 0.5 - m.cam_cx * scale;
        let ty = map_r.y as f64 + h * 0.5 - m.cam_cy * scale;
        let stroke_comp = scale.clamp(0.18, 4.5) as f32;

        // Draw cached world geometries with single Matrix3x2 transform (0 heap allocations!)
        let xform = Matrix3x2 {
            M11: scale as f32,
            M12: 0.0,
            M21: 0.0,
            M22: scale as f32,
            M31: tx as f32,
            M32: ty as f32,
        };
        unsafe {
            rt.SetTransform(&xform);
            brush.SetColor(&ColorRgba::from_argb(COL_MAP_GRID).to_d2d());
            rt.DrawGeometry(&self.grid_geom, brush, 0.55 / stroke_comp, None);

            brush.SetColor(&ColorRgba::from_argb(COL_MAP_LAND_FILL).to_d2d());
            rt.FillGeometry(&self.land_geom, brush, None);
            brush.SetColor(&ColorRgba::from_argb(COL_MAP_LAND_STROKE).to_d2d());
            rt.DrawGeometry(&self.land_geom, brush, 0.85 / stroke_comp, None);

            brush.SetColor(&ColorRgba::from_argb(COL_MAP_SEA_FILL).to_d2d());
            rt.FillGeometry(&self.sea_geom, brush, None);
            brush.SetColor(&ColorRgba::from_argb(COL_MAP_LAND_STROKE).to_d2d());
            rt.DrawGeometry(&self.sea_geom, brush, 0.85 / stroke_comp, None);

            rt.SetTransform(&Matrix3x2::identity());
        }

        // Route projection & quadratic Bezier arc
        let w_orig = geo_to_canonical_world(m.origin_lat, m.origin_lon);
        let w_dest = geo_to_canonical_world(m.disp_dest_lat, m.disp_dest_lon);
        let p_orig = Point2::new(w_orig.x * scale + tx, w_orig.y * scale + ty);
        let p_dest = Point2::new(w_dest.x * scale + tx, w_dest.y * scale + ty);

        let dx = p_dest.x - p_orig.x;
        let dy = p_dest.y - p_orig.y;
        let dist = (dx * dx + dy * dy).sqrt();
        let lift = (dist * 0.24).clamp(16.0, 42.0);
        let (mut nx, mut ny) = (-dy, dx);
        let n_len = (nx * nx + ny * ny).sqrt();
        if n_len > 0.001 {
            nx /= n_len;
            ny /= n_len;
            if ny > 0.0 {
                nx = -nx;
                ny = -ny;
            }
        } else {
            nx = 0.0;
            ny = -1.0;
        }
        let ctrl = Point2::new(
            (p_orig.x + p_dest.x) * 0.5 + nx * lift,
            ((p_orig.y + p_dest.y) * 0.5 + ny * lift).max(map_r.y as f64 + 8.0),
        );

        let is_on = m.visual_mode == MapVisualMode::On;
        let is_trans = matches!(
            m.visual_mode,
            MapVisualMode::Starting | MapVisualMode::TransitionOn
        );
        let arc_u = clamp01(m.arc_progress);
        let head_col = m.color_current.lerp(
            ColorRgba::from_argb(0xFFEFECE4),
            if is_on { 0.52 } else { 0.40 },
        );

        if arc_u > 0.005 {
            let (s0, sc0, e0) = quad_sub_arc_segment(p_orig, ctrl, p_dest, 0.0, arc_u);
            let glow_col = m
                .color_current
                .with_alpha((42.0 / 255.0) * (arc_u as f32) * if is_on { 1.0 } else { 0.65 });
            self.draw_quad_bezier(rt, brush, s0, sc0, e0, glow_col, 6.0);
            let main_col = m.color_current.with_alpha(if is_on {
                1.0
            } else if is_trans {
                0.90
            } else {
                0.72
            });
            self.draw_quad_bezier(
                rt,
                brush,
                s0,
                sc0,
                e0,
                main_col,
                if is_on { 1.85 } else { 1.5 },
            );

            // Traveling comet pulse or leading arc tip
            let traveling = m.pulse_head_u >= 0.0;
            let comet_u1 = if traveling {
                clamp01(m.pulse_head_u)
            } else {
                arc_u
            };
            let comet_span = if traveling { 0.22 } else { 0.16 };
            let comet_u0 = (comet_u1 - comet_span).max(0.0);
            let tip_alpha = if traveling {
                clamp01((comet_u1 / 0.12).min((1.0 - comet_u1) / 0.14))
            } else {
                clamp01((arc_u / 0.10).min((1.0 - arc_u) / 0.12))
            } as f32;

            if comet_u1 > 0.02 && tip_alpha > 0.01 {
                let (hs, hc, tip) = quad_sub_arc_segment(p_orig, ctrl, p_dest, comet_u0, comet_u1);
                self.draw_quad_bezier(
                    rt,
                    brush,
                    hs,
                    hc,
                    tip,
                    head_col.with_alpha(tip_alpha * if traveling { 0.85 } else { 0.95 }),
                    2.4,
                );
                let halo_r = 9.0 * (0.85 + 0.25 * tip_alpha);
                fill_ellipse_rgba(
                    rt,
                    brush,
                    tip.x as f32,
                    tip.y as f32,
                    halo_r,
                    halo_r,
                    m.color_current.with_alpha(tip_alpha * 0.26),
                );
                let dot_r = 2.6 * (0.85 + 0.25 * tip_alpha);
                fill_ellipse_rgba(
                    rt,
                    brush,
                    tip.x as f32,
                    tip.y as f32,
                    dot_r,
                    dot_r,
                    head_col.with_alpha(tip_alpha),
                );
            }
        }

        // Origin halo & dot
        let z = clamp01(m.camera_zoom);
        let orig_halo_a = clamp01(1.0 - z * 1.45) as f32;
        if orig_halo_a > 0.01 {
            let hr = 8.5 * (0.82 + 0.26 * (1.0 - z as f32));
            fill_ellipse_rgba(
                rt,
                brush,
                p_orig.x as f32,
                p_orig.y as f32,
                hr,
                hr,
                ColorRgba::from_argb(COL_TEXT_PRIMARY).with_alpha(orig_halo_a * 0.16),
            );
        }
        fill_ellipse(
            rt,
            brush,
            p_orig.x as f32,
            p_orig.y as f32,
            3.2,
            3.2,
            if is_on { COL_TEXT_PRIMARY } else { 0xFFB8B4AC },
        );

        // Destination halo, dot & ripples
        let (dest_fade, dest_halo_a) = if m.switch_active {
            let df = if m.switch_swapped {
                clamp01((m.arc_progress - 0.50) / 0.42)
            } else {
                clamp01((m.arc_progress - 0.12) / 0.55)
            };
            let dh = if m.switch_swapped {
                clamp01((m.arc_progress - 0.72) / 0.28)
            } else {
                df
            };
            (df as f32, dh as f32)
        } else {
            let df = clamp01((z - 0.74) / 0.24) as f32;
            let dh = if is_on {
                clamp01((arc_u - 0.72) / 0.28) as f32
            } else if is_trans {
                clamp01((arc_u - 0.50) / 0.50) as f32
            } else {
                0.0
            };
            (df, dh)
        };

        if dest_fade > 0.01 {
            if dest_halo_a > 0.01 {
                let d_col = if is_on { COL_SAGE } else { COL_AMBER };
                let hr = 8.5 * (0.72 + 0.34 * dest_halo_a);
                fill_ellipse_rgba(
                    rt,
                    brush,
                    p_dest.x as f32,
                    p_dest.y as f32,
                    hr,
                    hr,
                    ColorRgba::from_argb(d_col).with_alpha(dest_halo_a * dest_fade * 0.22),
                );
            }
            let dot_col = if is_on {
                COL_SAGE_LIGHT
            } else if is_trans {
                COL_AMBER_LIGHT
            } else {
                COL_TEXT_MUTED
            };
            let pop = 1.0
                + if m.ripple_active && m.ripple_on_dest {
                    0.22 * (clamp01(m.ripple_progress * 1.8) * std::f64::consts::PI).sin() as f32
                } else {
                    0.0
                };
            fill_ellipse_rgba(
                rt,
                brush,
                p_dest.x as f32,
                p_dest.y as f32,
                3.6 * pop,
                3.6 * pop,
                ColorRgba::from_argb(dot_col).with_alpha(dest_fade),
            );
        }

        // Arrival / departure double ripple rings
        if m.ripple_active {
            let (rx, ry, c1, c2, alpha_mul) = if m.ripple_on_dest {
                (
                    p_dest.x as f32,
                    p_dest.y as f32,
                    COL_SAGE,
                    COL_SAGE_LIGHT,
                    dest_fade,
                )
            } else {
                (
                    p_orig.x as f32,
                    p_orig.y as f32,
                    COL_TEXT_PRIMARY,
                    0xFFB8B4AC,
                    1.0,
                )
            };
            let rp1 = ease_out_quint(m.ripple_progress);
            let r1 = lerp_f64(3.8, 16.5, rp1) as f32;
            let a1 = (0.58 * (1.0 - m.ripple_progress)) as f32 * alpha_mul;
            if a1 > 0.01 {
                stroke_ellipse_rgba(
                    rt,
                    brush,
                    rx,
                    ry,
                    r1,
                    r1,
                    ColorRgba::from_argb(c1).with_alpha(a1),
                    1.3,
                );
            }
            if m.ripple_progress > 0.18 {
                let t2 = clamp01((m.ripple_progress - 0.18) / 0.82);
                let rp2 = ease_out_quint(t2);
                let r2 = lerp_f64(3.8, 14.0, rp2) as f32;
                let a2 = (0.36 * (1.0 - t2)) as f32 * alpha_mul;
                if a2 > 0.01 {
                    stroke_ellipse_rgba(
                        rt,
                        brush,
                        rx,
                        ry,
                        r2,
                        r2,
                        ColorRgba::from_argb(c2).with_alpha(a2),
                        1.0,
                    );
                }
            }
        }

        // City Labels
        let orig_lw = (m.origin_city.chars().count() as f32 * 6.0 + 8.0).clamp(44.0, 128.0);
        let mut ox = p_orig.x as f32 + 9.0;
        if ox + orig_lw > map_r.right() - 24.0 {
            ox = p_orig.x as f32 - orig_lw - 9.0;
        }
        ox = ox.clamp(map_r.x + 14.0, map_r.right() - orig_lw - 14.0);
        let mut oy = p_orig.y as f32 - 7.0;
        if oy > map_r.bottom() - 38.0 && ox < map_r.cx() + 44.0 && ox + orig_lw > map_r.cx() - 44.0
        {
            oy = map_r.bottom() - 42.0;
        }
        oy = oy.clamp(map_r.y + 34.0, map_r.bottom() - 20.0);
        draw_text(
            rt,
            brush,
            &self.formats.small_med,
            &m.origin_city,
            RectF::new(ox, oy, orig_lw, 15.0),
            if is_on { 0xFFC8C4BC } else { COL_TEXT_PRIMARY },
        );

        if dest_fade > 0.05 {
            let dest_lw = (m.disp_dest_city.chars().count() as f32 * 6.2 + 8.0).clamp(44.0, 128.0);
            let mut lx = if p_dest.x as f32 + 12.0 + dest_lw > map_r.right() - 18.0 {
                p_dest.x as f32 - dest_lw - 10.0
            } else {
                p_dest.x as f32 + 12.0
            };
            lx = lx.clamp(map_r.x + 14.0, map_r.right() - dest_lw - 14.0);
            let ly = (p_dest.y as f32 - 12.0).clamp(map_r.y + 28.0, map_r.bottom() - 44.0);
            let col = ColorRgba::from_argb(if is_on { COL_TEXT_PRIMARY } else { 0xFF9AA0A8 })
                .with_alpha(dest_fade);
            draw_text_rgba(
                rt,
                brush,
                &self.formats.small_semi,
                &m.disp_dest_city,
                RectF::new(lx, ly, dest_lw, 15.0),
                col,
            );
        }

        // Top-left live route overlay
        let header_txt = if m.target_show_route || z > 0.45 {
            format!("{} \u{2192} {}", m.origin_city, m.disp_dest_city)
        } else {
            m.origin_city.clone()
        };
        draw_text(
            rt,
            brush,
            &self.formats.small_semi,
            &header_txt,
            RectF::new(map_r.x + 16.0, map_r.y + 9.0, map_r.w - 32.0, 15.0),
            COL_TEXT_PRIMARY,
        );
        let ip_txt = if m.origin_ip.is_empty() {
            "Прямой маршрут".to_string()
        } else {
            format!("Без VPN: {}", m.origin_ip)
        };
        draw_text(
            rt,
            brush,
            &self.formats.small,
            &ip_txt,
            RectF::new(map_r.x + 16.0, map_r.y + 24.0, map_r.w - 32.0, 14.0),
            0xFF7E838C,
        );

        // Subtle 32px bottom fade into #181A1D ground
        if let Some(fade_b) = &self.map_fade_brush {
            let fy = map_r.bottom() - 32.0;
            unsafe {
                fade_b.SetStartPoint(D2D_POINT_2F { x: 0.0, y: fy });
                fade_b.SetEndPoint(D2D_POINT_2F {
                    x: 0.0,
                    y: map_r.bottom(),
                });
                rt.FillRectangle(&to_d2d_rect(RectF::new(map_r.x, fy, map_r.w, 32.0)), fade_b);
            }
        }

        unsafe {
            rt.PopAxisAlignedClip();
        }
    }

    fn paint_apps_tab(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        area: RectF,
        view: &RenderView<'_>,
        hits: &mut Vec<HitRegion>,
    ) -> f32 {
        let pad_x = 16.0_f32;
        let inner_w = area.w - pad_x * 2.0;
        let hdr_y = area.y + 4.0;
        let controls_ready =
            view.status.online && !view.status.status.starting && !view.action_in_flight;

        // Header: Через VPN + count pill + ↻ Найти + + Добавить
        draw_text(
            rt,
            brush,
            &self.formats.body_semi,
            "Через VPN",
            RectF::new(pad_x, hdr_y, 82.0, 26.0),
            COL_TEXT_PRIMARY,
        );
        let en_cnt = view.status.status.apps.iter().filter(|a| a.enabled).count();
        let cnt_lbl = if view.status.online {
            format!("{en_cnt} вкл.")
        } else {
            "0".to_string()
        };
        let pill_r = RectF::new(pad_x + 80.0, hdr_y + 3.0, 52.0, 20.0);
        fill_round_rect(rt, brush, pill_r, 8.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, pill_r, 8.0, 0xFF2C3036, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.small_center,
            &cnt_lbl,
            pill_r,
            COL_TEXT_SECONDARY,
        );

        let add_r = RectF::new(pad_x + inner_w - 92.0, hdr_y, 92.0, 26.0);
        let rescan_r = RectF::new(add_r.x - 82.0, hdr_y, 76.0, 26.0);
        self.draw_pill_btn(
            rt,
            brush,
            rescan_r,
            "\u{21BB} Найти",
            COL_BG_CARD,
            COL_BORDER_BTN,
            COL_TEXT_PRIMARY,
            UiAction::AppsRescan,
            view,
            controls_ready,
        );
        self.draw_pill_btn(
            rt,
            brush,
            add_r,
            "+ Добавить",
            COL_SAGE_BG,
            COL_SAGE_BORDER,
            COL_SAGE_LIGHT,
            UiAction::AppsAdd,
            view,
            controls_ready,
        );
        hits.push(HitRegion {
            rect: rescan_r,
            action: UiAction::AppsRescan,
            enabled: controls_ready,
        });
        hits.push(HitRegion {
            rect: add_r,
            action: UiAction::AppsAdd,
            enabled: controls_ready,
        });

        // Matte list card
        let card_r = RectF::new(
            pad_x,
            hdr_y + 34.0,
            inner_w,
            (area.bottom() - (hdr_y + 40.0)).max(80.0),
        );
        fill_round_rect(rt, brush, card_r, 12.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, card_r, 12.0, COL_BORDER_SUBTLE, 1.0);

        let list_clip = card_r.inset(6.0, 6.0);
        unsafe {
            rt.PushAxisAlignedClip(&to_d2d_rect(list_clip), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let apps = &view.status.status.apps;
        if !view.status.online || apps.is_empty() {
            let msg = if view.status.online {
                "Список программ пуст"
            } else {
                "Служба не запущена"
            };
            draw_text(
                rt,
                brush,
                &self.formats.body,
                msg,
                RectF::new(
                    list_clip.x + 6.0,
                    list_clip.y + 6.0,
                    list_clip.w - 12.0,
                    24.0,
                ),
                COL_TEXT_MUTED,
            );
            unsafe {
                rt.PopAxisAlignedClip();
            }
            return 0.0;
        }

        let row_h = 48.0_f32;
        let total_h = apps.len() as f32 * row_h;
        let max_scroll = (total_h - list_clip.h).max(0.0);
        let scroll = view.apps_scroll_y.clamp(0.0, max_scroll);
        let scrollbar_w = if max_scroll > 0.5 { 8.0 } else { 0.0 };
        let row_w = list_clip.w - scrollbar_w;

        for (i, app) in apps.iter().enumerate() {
            let ry = list_clip.y + i as f32 * row_h - scroll;
            if ry + row_h < list_clip.y || ry > list_clip.bottom() {
                continue;
            }
            if i > 0 {
                draw_line(
                    rt,
                    brush,
                    list_clip.x + 4.0,
                    ry,
                    list_clip.x + row_w - 4.0,
                    ry,
                    COL_BORDER_SUBTLE,
                    1.0,
                );
            }

            // Status dot
            let dot_col = if !view.status.status.vpn_enabled || !app.enabled {
                0xFF4A4E57
            } else if matches!(
                app.mode.as_str(),
                "discord_tun" | "serein_tun" | "telegram_tun"
            ) {
                if view.status.status.tun_up && view.status.status.nrpt_active {
                    COL_SAGE
                } else {
                    COL_AMBER
                }
            } else {
                COL_SAGE
            };
            fill_ellipse(
                rt,
                brush,
                list_clip.x + 10.0,
                ry + row_h * 0.5,
                3.8,
                3.8,
                dot_col,
            );

            // Right controls cluster
            let mut rx = list_clip.x + row_w - 4.0;
            if !app.builtin {
                rx -= 26.0;
                let del_r = RectF::new(rx, ry + 11.0, 24.0, 26.0);
                self.draw_icon_btn(
                    rt,
                    brush,
                    del_r,
                    "\u{2715}",
                    0xFFC98A84,
                    UiAction::AppRemove(i),
                    view,
                    controls_ready,
                );
                if let Some(cr) = del_r.intersect(list_clip) {
                    hits.push(HitRegion {
                        rect: cr,
                        action: UiAction::AppRemove(i),
                        enabled: controls_ready,
                    });
                }
                rx -= 3.0;
            }

            rx -= 40.0;
            let sw_r = RectF::new(rx, ry + 13.0, 40.0, 22.0);
            self.draw_switch(
                rt,
                brush,
                sw_r,
                app.enabled,
                controls_ready,
                view.hovered == Some(UiAction::AppToggle(i)),
            );
            if let Some(cr) = sw_r.intersect(list_clip) {
                hits.push(HitRegion {
                    rect: cr,
                    action: UiAction::AppToggle(i),
                    enabled: controls_ready,
                });
            }
            rx -= 4.0;

            rx -= 24.0;
            let q_r = RectF::new(rx, ry + 11.0, 24.0, 26.0);
            self.draw_icon_btn(
                rt,
                brush,
                q_r,
                "?",
                COL_TEXT_SECONDARY,
                UiAction::AppDiag(i),
                view,
                view.status.online,
            );
            if let Some(cr) = q_r.intersect(list_clip) {
                hits.push(HitRegion {
                    rect: cr,
                    action: UiAction::AppDiag(i),
                    enabled: view.status.online,
                });
            }
            rx -= 2.0;

            if !app.builtin && app.mode != "chromium_policy" && app.mode != "gecko" {
                rx -= 24.0;
                let play_r = RectF::new(rx, ry + 11.0, 24.0, 26.0);
                self.draw_icon_btn(
                    rt,
                    brush,
                    play_r,
                    "\u{25B6}",
                    COL_SAGE_LIGHT,
                    UiAction::AppLaunch(i),
                    view,
                    true,
                );
                if let Some(cr) = play_r.intersect(list_clip) {
                    hits.push(HitRegion {
                        rect: cr,
                        action: UiAction::AppLaunch(i),
                        enabled: true,
                    });
                }
                rx -= 4.0;
            }

            // App name & subtitle
            let text_x = list_clip.x + 22.0;
            let text_w = (rx - text_x - 4.0).max(40.0);
            draw_text(
                rt,
                brush,
                &self.formats.body_med,
                &app.name,
                RectF::new(text_x, ry + 6.0, text_w, 18.0),
                if app.enabled {
                    COL_TEXT_PRIMARY
                } else {
                    COL_TEXT_MUTED
                },
            );
            let sub = format_app_subtitle(app, view.status);
            draw_text(
                rt,
                brush,
                &self.formats.small,
                &sub,
                RectF::new(text_x, ry + 25.0, text_w, 16.0),
                COL_TEXT_SECONDARY,
            );
        }

        // Slim custom scrollbar
        if max_scroll > 0.5 {
            let thumb_h = ((list_clip.h / total_h) * list_clip.h).clamp(24.0, list_clip.h);
            let thumb_y = list_clip.y + (scroll / max_scroll) * (list_clip.h - thumb_h);
            fill_round_rect(
                rt,
                brush,
                RectF::new(list_clip.right() - 5.0, thumb_y, 4.5, thumb_h),
                2.25,
                0xFF353B45,
            );
        }

        unsafe {
            rt.PopAxisAlignedClip();
        }
        max_scroll
    }

    fn paint_settings_tab(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        area: RectF,
        view: &RenderView<'_>,
        hits: &mut Vec<HitRegion>,
    ) -> (f32, RectF) {
        let pad_x = 16.0_f32;
        let inner_w = area.w - pad_x * 2.0;
        let controls_ready =
            view.status.online && !view.status.status.starting && !view.action_in_flight;

        // Calculate total virtual height: settings card (230) + gap (8) + tools card (180) + note (28)
        let settings_card_h = 228.0_f32;
        let tools_card_h = 176.0_f32;
        let total_h = 4.0 + settings_card_h + 8.0 + tools_card_h + 30.0;
        let max_scroll = (total_h - area.h).max(0.0);
        let scroll = view.settings_scroll_y.clamp(0.0, max_scroll);
        let mut y = area.y + 4.0 - scroll;

        unsafe {
            rt.PushAxisAlignedClip(&to_d2d_rect(area), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let hits_start = hits.len();

        // Card 1: Settings
        let card1 = RectF::new(pad_x, y, inner_w, settings_card_h);
        fill_round_rect(rt, brush, card1, 12.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, card1, 12.0, COL_BORDER_SUBTLE, 1.0);

        let rx = card1.x + 12.0;
        let rw = card1.w - 24.0;
        let row_h = 44.0_f32;
        let mut ry = card1.y + 4.0;

        // Row 1: Domain rules
        let dom_cnt = view.status.status.custom_direct_domains.len()
            + view.status.status.custom_proxy_domains.len();
        let dom_btn_lbl = if dom_cnt > 0 {
            format!("Настроить ({dom_cnt})")
        } else {
            "Настроить".to_string()
        };
        let dom_btn_r = RectF::new(rx + rw - 104.0, ry + 8.0, 104.0, 28.0);
        self.draw_settings_label_row(
            rt,
            brush,
            rx,
            ry,
            rw - 110.0,
            "Исключения доменов",
            "Свои сайты напрямую или через VPN",
        );
        self.draw_pill_btn(
            rt,
            brush,
            dom_btn_r,
            &dom_btn_lbl,
            0xFF272B31,
            0xFF353A42,
            COL_TEXT_PRIMARY,
            UiAction::SettingsDomains,
            view,
            controls_ready,
        );
        hits.push(HitRegion {
            rect: dom_btn_r,
            action: UiAction::SettingsDomains,
            enabled: controls_ready,
        });

        ry += row_h;
        draw_line(rt, brush, rx, ry, rx + rw, ry, COL_BORDER_SUBTLE, 1.0);

        // Row 2: Subscriptions
        let subs_btn_lbl = if view.status.status.subscriptions_count > 0 {
            format!("Открыть ({})", view.status.status.subscriptions_count)
        } else {
            "Настроить".to_string()
        };
        let subs_btn_r = RectF::new(rx + rw - 104.0, ry + 8.0, 104.0, 28.0);
        self.draw_settings_label_row(
            rt,
            brush,
            rx,
            ry,
            rw - 110.0,
            "Подписки VPN",
            "VLESS / Trojan / VMess / Hy2",
        );
        self.draw_pill_btn(
            rt,
            brush,
            subs_btn_r,
            &subs_btn_lbl,
            0xFF272B31,
            0xFF353A42,
            COL_TEXT_PRIMARY,
            UiAction::SettingsSubs,
            view,
            controls_ready,
        );
        hits.push(HitRegion {
            rect: subs_btn_r,
            action: UiAction::SettingsSubs,
            enabled: controls_ready,
        });

        ry += row_h;
        draw_line(rt, brush, rx, ry, rx + rw, ry, COL_BORDER_SUBTLE, 1.0);

        // Row 3: Autostart
        let sw_auto = RectF::new(rx + rw - 40.0, ry + 11.0, 40.0, 22.0);
        self.draw_settings_label_row(
            rt,
            brush,
            rx,
            ry,
            rw - 50.0,
            "Автозагрузка с Windows",
            "Старт в трей и VPN при входе",
        );
        self.draw_switch(
            rt,
            brush,
            sw_auto,
            view.autostart_checked,
            true,
            view.hovered == Some(UiAction::ToggleAutostart),
        );
        hits.push(HitRegion {
            rect: sw_auto,
            action: UiAction::ToggleAutostart,
            enabled: true,
        });

        ry += row_h;
        draw_line(rt, brush, rx, ry, rx + rw, ry, COL_BORDER_SUBTLE, 1.0);

        // Row 4: Minimize to tray
        let sw_tray = RectF::new(rx + rw - 40.0, ry + 11.0, 40.0, 22.0);
        self.draw_settings_label_row(
            rt,
            brush,
            rx,
            ry,
            rw - 50.0,
            "Сворачивать в трей",
            "Оставлять иконку рядом с часами",
        );
        self.draw_switch(
            rt,
            brush,
            sw_tray,
            view.minimize_to_tray,
            true,
            view.hovered == Some(UiAction::ToggleMinToTray),
        );
        hits.push(HitRegion {
            rect: sw_tray,
            action: UiAction::ToggleMinToTray,
            enabled: true,
        });

        ry += row_h;
        draw_line(rt, brush, rx, ry, rx + rw, ry, COL_BORDER_SUBTLE, 1.0);

        // Row 5: Hotkey
        let sw_hk = RectF::new(rx + rw - 40.0, ry + 11.0, 40.0, 22.0);
        self.draw_settings_label_row(
            rt,
            brush,
            rx,
            ry,
            rw - 50.0,
            "Горячая клавиша",
            "Ctrl+Alt+V \u{2014} вкл/выкл VPN",
        );
        self.draw_switch(
            rt,
            brush,
            sw_hk,
            view.hotkey_enabled,
            true,
            view.hovered == Some(UiAction::ToggleHotkey),
        );
        hits.push(HitRegion {
            rect: sw_hk,
            action: UiAction::ToggleHotkey,
            enabled: true,
        });

        y += settings_card_h + 8.0;

        // Card 2: Tools (2x4 grid)
        let card2 = RectF::new(pad_x, y, inner_w, tools_card_h);
        fill_round_rect(rt, brush, card2, 12.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, card2, 12.0, COL_BORDER_SUBTLE, 1.0);

        draw_text(
            rt,
            brush,
            &self.formats.small_semi,
            "Инструменты",
            RectF::new(card2.x + 12.0, card2.y + 8.0, card2.w - 24.0, 16.0),
            COL_TEXT_SECONDARY,
        );

        let gx = card2.x + 12.0;
        let gy = card2.y + 30.0;
        let col_gap = 7.0_f32;
        let row_gap = 6.0_f32;
        let bw = (card2.w - 24.0 - col_gap) * 0.5;
        let bh = 29.0_f32;

        let proxy_lbl = if view.copy_proxy_flash {
            "\u{2713} Скопировано"
        } else {
            "Прокси \u{25BE}"
        };
        let report_lbl = if view.copy_report_flash {
            "\u{2713} Скопировано"
        } else {
            "Скопировать отчёт"
        };
        let has_upd = !view.available_update_ver.is_empty();
        let upd_lbl = if view.update_uptodate_flash {
            "\u{2713} Актуальна".to_string()
        } else if has_upd {
            format!("Обновить v{}", view.available_update_ver)
        } else {
            "Обновить".to_string()
        };

        type ToolTileSpec<'a> = (usize, usize, &'a str, UiAction, u32, u32, u32, bool);
        let tools: [ToolTileSpec<'_>; 8] = [
            (
                0,
                0,
                "IP и утечки",
                UiAction::ToolLeakCheck,
                COL_BG_CARD,
                COL_BORDER_BTN,
                COL_TEXT_PRIMARY,
                controls_ready,
            ),
            (
                0,
                1,
                "Базы РФ",
                UiAction::ToolGeodata,
                COL_BG_CARD,
                COL_BORDER_BTN,
                COL_TEXT_PRIMARY,
                controls_ready,
            ),
            (
                1,
                0,
                proxy_lbl,
                UiAction::ToolCopyProxy,
                COL_BG_CARD,
                COL_BORDER_BTN,
                if view.copy_proxy_flash {
                    COL_SAGE_LIGHT
                } else {
                    COL_TEXT_PRIMARY
                },
                true,
            ),
            (
                1,
                1,
                report_lbl,
                UiAction::ToolCopyReport,
                COL_BG_CARD,
                COL_BORDER_BTN,
                if view.copy_report_flash {
                    COL_SAGE_LIGHT
                } else {
                    COL_TEXT_PRIMARY
                },
                true,
            ),
            (
                2,
                0,
                "Открыть логи",
                UiAction::ToolOpenLogs,
                COL_BG_CARD,
                COL_BORDER_BTN,
                COL_TEXT_PRIMARY,
                true,
            ),
            (
                2,
                1,
                upd_lbl.as_str(),
                UiAction::ToolUpdate,
                if has_upd { COL_SAGE_BG } else { COL_BG_CARD },
                if has_upd {
                    COL_SAGE_BORDER
                } else {
                    COL_BORDER_BTN
                },
                if has_upd || view.update_uptodate_flash {
                    COL_SAGE_LIGHT
                } else {
                    COL_TEXT_PRIMARY
                },
                true,
            ),
            (
                3,
                0,
                "Починить службу",
                UiAction::ToolRepairService,
                COL_BG_CARD,
                COL_BORDER_BTN,
                COL_TEXT_PRIMARY,
                view.status.online && !view.action_in_flight,
            ),
            (
                3,
                1,
                "Удалить VPN",
                UiAction::ToolUninstall,
                COL_DANGER_BG,
                COL_DANGER_BORDER,
                COL_DANGER,
                true,
            ),
        ];

        let mut copy_proxy_r = RectF::default();
        for (row, col, label, action, bg, bd, fg, enabled) in tools {
            let r = RectF::new(
                gx + col as f32 * (bw + col_gap),
                gy + row as f32 * (bh + row_gap),
                bw,
                bh,
            );
            if action == UiAction::ToolCopyProxy {
                copy_proxy_r = r;
            }
            self.draw_pill_btn(rt, brush, r, label, bg, bd, fg, action, view, enabled);
            hits.push(HitRegion {
                rect: r,
                action,
                enabled,
            });
        }

        // Preserved bottom Settings note verbatim
        let note_y = y + tools_card_h + 7.0;
        draw_text(
            rt,
            brush,
            &self.formats.body_center,
            SETTINGS_EASTER_EGG_NOTE,
            RectF::new(pad_x, note_y, inner_w, 20.0),
            0xFF7E838C,
        );

        // Clip every settings hit region to the visible viewport so scrolled-out controls
        // can never intercept titlebar or footer tab clicks.
        let mut kept = Vec::with_capacity(hits.len() - hits_start);
        for mut h in hits.drain(hits_start..) {
            if let Some(cr) = h.rect.intersect(area) {
                h.rect = cr;
                kept.push(h);
            }
        }
        hits.extend(kept);

        if max_scroll > 0.5 {
            let thumb_h = ((area.h / total_h) * area.h).clamp(24.0, area.h);
            let thumb_y = area.y + (scroll / max_scroll) * (area.h - thumb_h);
            fill_round_rect(
                rt,
                brush,
                RectF::new(area.right() - 5.0, thumb_y, 4.5, thumb_h),
                2.25,
                0xFF353B45,
            );
        }
        unsafe {
            rt.PopAxisAlignedClip();
        }

        (max_scroll, copy_proxy_r)
    }

    fn paint_popover(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        view: &RenderView<'_>,
        hits: &mut Vec<HitRegion>,
    ) -> f32 {
        let pop = view.popover;
        let alpha = pop.opacity.clamp(0.0, 1.0);
        // Backdrop
        fill_rect_rgba(
            rt,
            brush,
            RectF::new(0.0, 0.0, w, h),
            ColorRgba::from_argb(0x660B0D10).with_alpha(0.42 * alpha),
        );
        hits.push(HitRegion {
            rect: RectF::new(0.0, 0.0, w, h),
            action: UiAction::PopoverBackdrop,
            enabled: true,
        });

        let row_h = 31.0_f32;
        let sep_h = 9.0_f32;
        let content_h: f32 = pop
            .rows
            .iter()
            .map(|r| row_h + if r.separator_before { sep_h } else { 0.0 })
            .sum();
        let max_pop_h = (h - 92.0).max(150.0);
        let card_h = (content_h + 12.0).min(max_pop_h);
        let card_w = 290.0_f32.min(w - 28.0);
        let left = pop.anchor_rect.x.clamp(14.0, w - card_w - 14.0);
        let base_top = if pop.opens_upward {
            (pop.anchor_rect.y - card_h - 6.0).clamp(36.0, h - card_h - 14.0)
        } else {
            (pop.anchor_rect.bottom() + 6.0).clamp(36.0, h - card_h - 48.0)
        };
        let card_r = RectF::new(left, base_top + pop.offset_y, card_w, card_h);

        fill_round_rect_rgba(
            rt,
            brush,
            card_r,
            14.0,
            ColorRgba::from_argb(COL_BG_POPOVER).with_alpha(alpha),
        );
        stroke_round_rect_rgba(
            rt,
            brush,
            card_r,
            14.0,
            ColorRgba::from_argb(COL_BORDER_POPOVER).with_alpha(alpha),
            1.0,
        );
        // Shield popover card padding/scrollbar from falling through to PopoverBackdrop.
        hits.push(HitRegion {
            rect: card_r,
            action: UiAction::PopoverBackdrop,
            enabled: false,
        });

        let inner = card_r.inset(6.0, 6.0);
        let max_scroll = (content_h - inner.h).max(0.0);
        let scroll = pop.scroll_y.clamp(0.0, max_scroll);
        let row_w = if max_scroll > 0.5 {
            inner.w - 7.0
        } else {
            inner.w
        };

        unsafe {
            rt.PushAxisAlignedClip(&to_d2d_rect(inner), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let mut ry = inner.y - scroll;
        for (i, row) in pop.rows.iter().enumerate() {
            if row.separator_before {
                draw_line_rgba(
                    rt,
                    brush,
                    inner.x + 6.0,
                    ry + 4.0,
                    inner.right() - 6.0,
                    ry + 4.0,
                    ColorRgba::from_argb(0xFF282D34).with_alpha(alpha),
                    1.0,
                );
                ry += sep_h;
            }
            let rr = RectF::new(inner.x, ry, row_w, row_h);
            let is_hov = view.hovered == Some(UiAction::PopoverItem(i));
            if is_hov {
                fill_round_rect_rgba(
                    rt,
                    brush,
                    rr,
                    9.0,
                    ColorRgba::from_argb(0xFF272C36).with_alpha(alpha),
                );
                stroke_round_rect_rgba(
                    rt,
                    brush,
                    rr,
                    9.0,
                    ColorRgba::from_argb(0xFF353C48).with_alpha(alpha),
                    1.0,
                );
            }

            let mark_col = ColorRgba::from_argb(if row.selected {
                COL_SAGE_LIGHT
            } else {
                COL_SAGE
            })
            .with_alpha(alpha);
            draw_text_rgba(
                rt,
                brush,
                &self.formats.small_center,
                &row.mark,
                RectF::new(rr.x + 4.0, rr.y, 18.0, rr.h),
                mark_col,
            );

            let tag_w = if row.right_tag.is_empty() {
                0.0
            } else {
                (row.right_tag.chars().count() as f32 * 5.8 + 14.0).clamp(38.0, 82.0)
            };
            let lbl_w = (rr.w - 28.0 - tag_w - 6.0).max(40.0);
            let lbl_fmt = if row.selected {
                &self.formats.body_med
            } else {
                &self.formats.body
            };
            draw_text_rgba(
                rt,
                brush,
                lbl_fmt,
                &row.label,
                RectF::new(rr.x + 24.0, rr.y, lbl_w, rr.h),
                ColorRgba::from_argb(row.accent_hex).with_alpha(alpha),
            );

            if tag_w > 0.0 {
                let tr = RectF::new(rr.right() - tag_w - 6.0, rr.y + 6.0, tag_w, 19.0);
                fill_round_rect_rgba(
                    rt,
                    brush,
                    tr,
                    6.0,
                    ColorRgba::from_argb(COL_BG_CARD_ALT).with_alpha(alpha),
                );
                stroke_round_rect_rgba(
                    rt,
                    brush,
                    tr,
                    6.0,
                    ColorRgba::from_argb(0xFF2E343D).with_alpha(alpha),
                    1.0,
                );
                let tfg = if row.right_tag.contains('\u{2605}') {
                    COL_AMBER_LIGHT
                } else {
                    COL_TEXT_SECONDARY
                };
                draw_text_rgba(
                    rt,
                    brush,
                    &self.formats.small_center,
                    &row.right_tag,
                    tr,
                    ColorRgba::from_argb(tfg).with_alpha(alpha),
                );
            }

            if let Some(cr) = rr.intersect(inner) {
                hits.push(HitRegion {
                    rect: cr,
                    action: UiAction::PopoverItem(i),
                    enabled: true,
                });
            }
            ry += row_h;
        }

        if max_scroll > 0.5 {
            let thumb_h = ((inner.h / content_h) * inner.h).clamp(22.0, inner.h);
            let thumb_y = inner.y + (scroll / max_scroll) * (inner.h - thumb_h);
            fill_round_rect_rgba(
                rt,
                brush,
                RectF::new(inner.right() - 4.0, thumb_y, 3.5, thumb_h),
                1.75,
                ColorRgba::from_argb(0xFF3A414C).with_alpha(alpha),
            );
        }

        unsafe {
            rt.PopAxisAlignedClip();
        }
        max_scroll
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_label_row(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
    ) {
        draw_text(
            rt,
            brush,
            &self.formats.body_med,
            title,
            RectF::new(x, y + 4.0, w, 18.0),
            COL_TEXT_PRIMARY,
        );
        draw_text(
            rt,
            brush,
            &self.formats.small,
            sub,
            RectF::new(x, y + 22.0, w, 16.0),
            COL_TEXT_SECONDARY,
        );
    }

    fn draw_switch(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        checked: bool,
        enabled: bool,
        hovered: bool,
    ) {
        let a = if enabled { 1.0 } else { 0.45 };
        let track_bg = if checked { COL_SAGE } else { COL_BG_HOVER };
        let track_bd = if checked {
            0xFF8DAE99
        } else if hovered && enabled {
            0xFF4B5360
        } else {
            0xFF383D45
        };
        fill_round_rect_rgba(
            rt,
            brush,
            r,
            11.0,
            ColorRgba::from_argb(track_bg).with_alpha(a),
        );
        stroke_round_rect_rgba(
            rt,
            brush,
            r,
            11.0,
            ColorRgba::from_argb(track_bd).with_alpha(a),
            1.0,
        );
        let thumb_cx = if checked { r.x + 29.0 } else { r.x + 11.0 };
        fill_ellipse_rgba(
            rt,
            brush,
            thumb_cx,
            r.cy(),
            8.0,
            8.0,
            ColorRgba::from_argb(COL_TEXT_PRIMARY).with_alpha(a),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pill_btn(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        label: &str,
        bg: u32,
        bd: u32,
        fg: u32,
        action: UiAction,
        view: &RenderView<'_>,
        enabled: bool,
    ) {
        let is_hov = enabled && view.hovered == Some(action);
        let is_prs = enabled && view.pressed == Some(action);
        let draw_r = if is_prs { r.inset(1.0, 0.5) } else { r };
        let a = if enabled { 1.0 } else { 0.45 };

        fill_round_rect_rgba(
            rt,
            brush,
            draw_r,
            9.0,
            ColorRgba::from_argb(bg).with_alpha(a),
        );
        if is_hov {
            fill_round_rect_rgba(rt, brush, draw_r, 9.0, ColorRgba::from_argb(0x10FFFFFF));
        }
        stroke_round_rect_rgba(
            rt,
            brush,
            draw_r,
            9.0,
            ColorRgba::from_argb(bd).with_alpha(a),
            1.0,
        );
        draw_text_rgba(
            rt,
            brush,
            &self.formats.small_center,
            label,
            draw_r.inset(4.0, 0.0),
            ColorRgba::from_argb(fg).with_alpha(a),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_icon_btn(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        glyph: &str,
        fg: u32,
        action: UiAction,
        view: &RenderView<'_>,
        enabled: bool,
    ) {
        let is_hov = enabled && view.hovered == Some(action);
        let is_prs = enabled && view.pressed == Some(action);
        let draw_r = if is_prs { r.inset(1.0, 1.0) } else { r };
        if is_hov {
            fill_round_rect(rt, brush, draw_r, 7.0, 0xFF272B31);
        }
        let a = if enabled { 1.0 } else { 0.40 };
        draw_text_rgba(
            rt,
            brush,
            &self.formats.small_center,
            glyph,
            draw_r,
            ColorRgba::from_argb(fg).with_alpha(a),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_title_hex_logo(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        size: f32,
        accent: u32,
        top_node: u32,
    ) {
        let s = size / 80.0;
        let pt = |px: f32, py: f32| D2D_POINT_2F {
            x: x + px * s,
            y: y + py * s,
        };
        let pts = [
            pt(40.0, 12.0),
            pt(64.0, 26.0),
            pt(64.0, 54.0),
            pt(40.0, 68.0),
            pt(16.0, 54.0),
            pt(16.0, 26.0),
        ];
        let c = pt(40.0, 40.0);
        for i in 0..6 {
            let a = pts[i];
            let b = pts[(i + 1) % 6];
            draw_line(rt, brush, a.x, a.y, b.x, b.y, COL_TEXT_SECONDARY, 1.2);
        }
        draw_line(
            rt,
            brush,
            pts[5].x,
            pts[5].y,
            c.x,
            c.y,
            COL_TEXT_SECONDARY,
            1.15,
        );
        draw_line(
            rt,
            brush,
            pts[3].x,
            pts[3].y,
            c.x,
            c.y,
            COL_TEXT_SECONDARY,
            1.15,
        );
        for &idx in &[0usize, 2, 3, 4, 5] {
            fill_ellipse(
                rt,
                brush,
                pts[idx].x,
                pts[idx].y,
                1.0,
                1.0,
                COL_TEXT_PRIMARY,
            );
        }
        draw_line(rt, brush, c.x, c.y, pts[1].x, pts[1].y, accent, 1.5);
        fill_ellipse(rt, brush, c.x, c.y, 1.4, 1.4, accent);
        fill_ellipse(rt, brush, pts[1].x, pts[1].y, 1.7, 1.7, top_node);
    }

    fn draw_power_glyph(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        rad: f32,
        col: u32,
    ) {
        // Open ring from -55 deg to +235 deg (gap at top)
        let start = (-55.0_f32).to_radians();
        let end = (235.0_f32).to_radians();
        self.draw_circle_arc(
            rt,
            brush,
            cx,
            cy + 0.8,
            rad,
            start,
            end,
            ColorRgba::from_argb(col),
            2.1,
        );
        // Vertical stem at top
        unsafe {
            brush.SetColor(&ColorRgba::from_argb(col).to_d2d());
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx,
                    y: cy - rad - 1.2,
                },
                D2D_POINT_2F { x: cx, y: cy - 0.8 },
                brush,
                2.1,
                &self.round_stroke,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_circle_arc(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        rad: f32,
        start_rad: f32,
        end_rad: f32,
        color: ColorRgba,
        thickness: f32,
    ) {
        let Ok(geom) = (unsafe { self.d2d_factory.CreatePathGeometry() }) else {
            return;
        };
        let Ok(sink) = (unsafe { geom.Open() }) else {
            return;
        };
        let sx = cx + rad * start_rad.cos();
        let sy = cy + rad * start_rad.sin();
        let ex = cx + rad * end_rad.cos();
        let ey = cy + rad * end_rad.sin();
        let span = (end_rad - start_rad).rem_euclid(std::f32::consts::TAU);
        let arc_size = if span > std::f32::consts::PI {
            D2D1_ARC_SIZE_LARGE
        } else {
            D2D1_ARC_SIZE_SMALL
        };
        unsafe {
            sink.BeginFigure(D2D_POINT_2F { x: sx, y: sy }, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: D2D_POINT_2F { x: ex, y: ey },
                size: D2D_SIZE_F {
                    width: rad,
                    height: rad,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: arc_size,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                brush.SetColor(&color.to_d2d());
                rt.DrawGeometry(&geom, brush, thickness, &self.round_stroke);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_quad_bezier(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        p0: Point2,
        ctrl: Point2,
        p1: Point2,
        color: ColorRgba,
        thickness: f32,
    ) {
        let Ok(geom) = (unsafe { self.d2d_factory.CreatePathGeometry() }) else {
            return;
        };
        let Ok(sink) = (unsafe { geom.Open() }) else {
            return;
        };
        unsafe {
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: p0.x as f32,
                    y: p0.y as f32,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: D2D_POINT_2F {
                    x: ctrl.x as f32,
                    y: ctrl.y as f32,
                },
                point2: D2D_POINT_2F {
                    x: p1.x as f32,
                    y: p1.y as f32,
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                brush.SetColor(&color.to_d2d());
                rt.DrawGeometry(&geom, brush, thickness, &self.round_stroke);
            }
        }
    }

    fn resolve_hero_strings(&self, view: &RenderView<'_>) -> (u32, String, u32, String) {
        if !view.status.online {
            return (
                COL_AMBER,
                "Служба не запущена".to_string(),
                COL_AMBER_LIGHT,
                "Нажмите «Запустить (UAC)» выше".to_string(),
            );
        }
        if view.action_in_flight {
            return (
                COL_AMBER,
                view.action_title.to_string(),
                COL_AMBER_LIGHT,
                view.action_sub.to_string(),
            );
        }
        let st = &view.status.status;
        if st.starting {
            return (
                COL_AMBER,
                "Подключаемся...".to_string(),
                COL_AMBER_LIGHT,
                "Запуск службы и выбор быстрого канала...".to_string(),
            );
        }
        if st.vpn_enabled {
            let prof_label = if st.active_profile_label.is_empty() {
                "VPN-сервер"
            } else {
                st.active_profile_label.as_str()
            };
            let pin_tag = if !st.preferred_profile.is_empty() && st.preferred_profile != "auto" {
                if st.preferred_profile.starts_with("sub_auto_") {
                    " \u{2022} автоподбор"
                } else if st.preferred_profile == st.active_profile {
                    " \u{2022} закреплён"
                } else {
                    " \u{2022} резерв (аварийно)"
                }
            } else {
                ""
            };
            let sub = format!("{} \u{2022} {prof_label}{pin_tag}", view.map.disp_dest_city);
            return (COL_SAGE, "Подключено".to_string(), COL_TEXT_PRIMARY, sub);
        }
        (
            0xFF5E626A,
            "Отключено".to_string(),
            COL_TEXT_PRIMARY,
            "Xray и Sing-Box остановлены \u{2022} прямой режим".to_string(),
        )
    }
}

pub fn format_preferred_profile_short(gs: &GuiStatus, subs: &[SubscriptionView]) -> String {
    if !gs.online {
        return "\u{2014}".to_string();
    }
    let st = &gs.status;
    if st.subscriptions_count == 0 && st.total_nodes == 0 {
        return "Нет подписок \u{25BE}".to_string();
    }
    let pref = st.preferred_profile.as_str();
    if let Some(sub_id) = pref.strip_prefix("sub_auto_") {
        if let Some(s) = subs
            .iter()
            .find(|x| x.id == sub_id && !x.name.trim().is_empty())
        {
            let name = truncate_chars(s.name.trim(), 12);
            return format!("{name} \u{25BE}");
        }
        return "Подписка \u{25BE}".to_string();
    }
    if pref.starts_with("sub_") {
        let lbl = if st.active_profile_label.trim().is_empty() {
            "Сервер"
        } else {
            st.active_profile_label.trim()
        };
        return format!("{} \u{25BE}", truncate_chars(lbl, 12));
    }
    "Авто \u{25BE}".to_string()
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let taken: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{taken}\u{2026}")
    } else {
        taken
    }
}

pub fn format_app_subtitle(app: &AppEntry, gs: &GuiStatus) -> String {
    if !app.enabled {
        return "Отключено \u{2022} идёт напрямую".to_string();
    }
    let st = &gs.status;
    match app.mode.as_str() {
        "discord_tun" => {
            if !st.vpn_enabled {
                "Mini-TUN (VPN выключен)".to_string()
            } else if st.tun_up && st.nrpt_active {
                "Mini-TUN активен \u{2022} чат + голос UDP".to_string()
            } else {
                "Запуск Mini-TUN...".to_string()
            }
        }
        "serein_tun" => {
            if !st.vpn_enabled {
                "Mini-TUN (VPN выключен)".to_string()
            } else if st.tun_up && st.nrpt_active {
                "Mini-TUN + WebView2 \u{2022} чат + голос UDP".to_string()
            } else {
                "Запуск Mini-TUN...".to_string()
            }
        }
        "telegram_tun" => {
            if !st.vpn_enabled {
                "Mini-TUN (VPN выключен)".to_string()
            } else if st.tun_up && st.nrpt_active {
                "Mini-TUN + Mini Apps \u{2022} :10816".to_string()
            } else {
                "Запуск Mini-TUN...".to_string()
            }
        }
        other => {
            let dom_note = if app.domains.trim().is_empty() {
                ""
            } else {
                " + домены"
            };
            match other {
                "chromium_policy" | "gecko" => {
                    format!("Авто-прокси браузера \u{2022} :{0}{dom_note}", app.port)
                }
                "chromium_lnk" => {
                    format!("Авто-ярлык браузера \u{2022} :{0}{dom_note}", app.port)
                }
                "spotify" => format!("Встроенный прокси \u{2022} :{}", app.port),
                "chromium" => format!("Ярлыки + WebView2 \u{2022} :{0}{dom_note}", app.port),
                _ if app.domains.trim().is_empty() => {
                    format!("WebView2 + прокси \u{2022} :{}", app.port)
                }
                _ => format!("Mini-TUN + WebView2 \u{2022} :{}", app.port),
            }
        }
    }
}

fn resolve_games_badge(gs: &GuiStatus) -> (String, u32, u32) {
    if !gs.online {
        return ("Нет службы".to_string(), COL_BG_CARD, COL_TEXT_SECONDARY);
    }
    let st = &gs.status;
    if st.full_vpn {
        if st.vpn_enabled {
            return (
                "Через VPN \u{2022} Full TUN".to_string(),
                COL_SAGE_BG,
                COL_SAGE_LIGHT,
            );
        }
        return (
            "Полный VPN (выкл)".to_string(),
            COL_BG_CARD,
            COL_TEXT_SECONDARY,
        );
    }
    if st.default_route_iface.trim().is_empty() {
        return ("Нет маршрута".to_string(), 0xFF29231B, COL_AMBER_LIGHT);
    }
    if !is_vpn_interface(&st.default_route_iface) {
        return (
            format!("Напрямую \u{2022} {}", st.default_route_iface),
            COL_SAGE_BG,
            COL_SAGE_LIGHT,
        );
    }
    (
        format!("Маршрут: {}", st.default_route_iface),
        0xFF29231B,
        COL_AMBER_LIGHT,
    )
}

fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

fn fill_rect(rt: &ID2D1HwndRenderTarget, brush: &ID2D1SolidColorBrush, r: RectF, argb: u32) {
    fill_rect_rgba(rt, brush, r, ColorRgba::from_argb(argb));
}

fn fill_rect_rgba(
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

fn draw_rect_stroke(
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

fn fill_round_rect(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    argb: u32,
) {
    fill_round_rect_rgba(rt, brush, r, rad, ColorRgba::from_argb(argb));
}

fn fill_round_rect_rgba(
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

fn stroke_round_rect(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    argb: u32,
    width: f32,
) {
    stroke_round_rect_rgba(rt, brush, r, rad, ColorRgba::from_argb(argb), width);
}

fn stroke_round_rect_rgba(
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

fn fill_ellipse(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    argb: u32,
) {
    fill_ellipse_rgba(rt, brush, cx, cy, rx, ry, ColorRgba::from_argb(argb));
}

fn fill_ellipse_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    col: ColorRgba,
) {
    let e = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: rx,
        radiusY: ry,
    };
    unsafe {
        brush.SetColor(&col.to_d2d());
        rt.FillEllipse(&e, brush);
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_ellipse(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    argb: u32,
    width: f32,
) {
    stroke_ellipse_rgba(rt, brush, cx, cy, rx, ry, ColorRgba::from_argb(argb), width);
}

#[allow(clippy::too_many_arguments)]
fn stroke_ellipse_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    col: ColorRgba,
    width: f32,
) {
    let e = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: rx,
        radiusY: ry,
    };
    unsafe {
        brush.SetColor(&col.to_d2d());
        rt.DrawEllipse(&e, brush, width, None);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_line(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    argb: u32,
    width: f32,
) {
    draw_line_rgba(rt, brush, x1, y1, x2, y2, ColorRgba::from_argb(argb), width);
}

#[allow(clippy::too_many_arguments)]
fn draw_line_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    col: ColorRgba,
    width: f32,
) {
    unsafe {
        brush.SetColor(&col.to_d2d());
        rt.DrawLine(
            D2D_POINT_2F { x: x1, y: y1 },
            D2D_POINT_2F { x: x2, y: y2 },
            brush,
            width,
            None,
        );
    }
}

fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: RectF,
    argb: u32,
) {
    draw_text_rgba(rt, brush, fmt, text, rect, ColorRgba::from_argb(argb));
}

fn draw_text_rgba(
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
