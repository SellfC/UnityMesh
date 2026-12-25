//! Native Direct2D + DirectWrite renderer for UnityMeshSetup («Тихая картография»).
//! Strictly on-demand painting — zero idle GPU/CPU usage, zero WebView2/blur overhead.

use std::f32::consts::PI;

use unitymesh_core::theme_tokens::{
    RectF, RgbaF, COL_AMBER, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD,
    COL_BG_HOVER, COL_BG_INPUT, COL_BG_POPOVER, COL_BG_ROOT, COL_BORDER_BTN, COL_BORDER_HAIR,
    COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG, COL_DANGER_BORDER, COL_SAGE, COL_SAGE_BG,
    COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_SAGE_RING_BG, COL_TEXT_DIM, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use windows::core::PCWSTR;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::acl::to_wide_nul;
use crate::gui::state::{
    DoneVariant, MaintenanceChoice, OperationKind, WizardAction, WizardModel, WizardScreen,
};
use crate::progress::StepState;

#[derive(Debug, Clone, Copy)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: WizardAction,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct PaintOutput {
    pub hits: Vec<HitRegion>,
    pub log_area_rect: Option<RectF>,
    pub log_max_visible: usize,
    pub needs_recreate: bool,
}

struct TextFormats {
    title: IDWriteTextFormat,
    hero_title: IDWriteTextFormat,
    hero_center: IDWriteTextFormat,
    section_cap: IDWriteTextFormat,
    body_med: IDWriteTextFormat,
    body_semi: IDWriteTextFormat,
    body_wrap: IDWriteTextFormat,
    body_wrap_center: IDWriteTextFormat,
    cta_center: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_med: IDWriteTextFormat,
    small_semi: IDWriteTextFormat,
    small_center: IDWriteTextFormat,
    small_right: IDWriteTextFormat,
    small_wrap: IDWriteTextFormat,
    mono_log: IDWriteTextFormat,
}

pub struct SetupRenderer {
    d2d_factory: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    round_stroke: ID2D1StrokeStyle,
    formats: TextFormats,
    dpi: f32,
}

fn to_d2d_color(c: RgbaF) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

fn create_text_format(
    dw: &IDWriteFactory,
    font_family: &str,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
    vcenter: bool,
    wrap: bool,
) -> Result<IDWriteTextFormat, String> {
    let font = to_wide_nul(font_family);
    let loc = to_wide_nul("ru-RU");
    let fmt = unsafe {
        dw.CreateTextFormat(
            PCWSTR(font.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(loc.as_ptr()),
        )
    }
    .map_err(|e| format!("CreateTextFormat: {e}"))?;

    unsafe {
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(if vcenter {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        });
        if wrap {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        } else {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(ellipsis) = dw.CreateEllipsisTrimmingSign(&fmt) {
                let _ = fmt.SetTrimming(&trim, &ellipsis);
            }
        }
    }
    Ok(fmt)
}

impl SetupRenderer {
    pub fn new(dpi: f32) -> Result<Self, String> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
            .map_err(|e| format!("DWriteCreateFactory: {e}"))?;

        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        let round_stroke = unsafe { d2d_factory.CreateStrokeStyle(&stroke_props, None) }
            .map_err(|e| format!("CreateStrokeStyle: {e}"))?;

        let formats = TextFormats {
            title: create_text_format(
                &dwrite,
                "Segoe UI",
                13.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            hero_title: create_text_format(
                &dwrite,
                "Segoe UI",
                16.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            hero_center: create_text_format(
                &dwrite,
                "Segoe UI",
                17.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            section_cap: create_text_format(
                &dwrite,
                "Segoe UI",
                9.2,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body_med: create_text_format(
                &dwrite,
                "Segoe UI",
                12.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body_semi: create_text_format(
                &dwrite,
                "Segoe UI",
                12.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            body_wrap: create_text_format(
                &dwrite,
                "Segoe UI",
                11.6,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
                true,
            )?,
            body_wrap_center: create_text_format(
                &dwrite,
                "Segoe UI",
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                true,
            )?,
            cta_center: create_text_format(
                &dwrite,
                "Segoe UI",
                12.6,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            small: create_text_format(
                &dwrite,
                "Segoe UI",
                10.6,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            small_med: create_text_format(
                &dwrite,
                "Segoe UI",
                10.6,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            small_semi: create_text_format(
                &dwrite,
                "Segoe UI",
                10.8,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
            small_center: create_text_format(
                &dwrite,
                "Segoe UI",
                10.6,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
                false,
            )?,
            small_right: create_text_format(
                &dwrite,
                "Segoe UI",
                10.6,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
                false,
            )?,
            small_wrap: create_text_format(
                &dwrite,
                "Segoe UI",
                10.6,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
                true,
            )?,
            mono_log: create_text_format(
                &dwrite,
                "Consolas",
                9.8,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                false,
            )?,
        };

        Ok(Self {
            d2d_factory,
            rt: None,
            brush: None,
            round_stroke,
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
            rt.CreateSolidColorBrush(&to_d2d_color(RgbaF::from_argb(COL_TEXT_PRIMARY)), None)
        }
        .map_err(|e| format!("CreateSolidColorBrush: {e}"))?;

        self.rt = Some(rt);
        self.brush = Some(brush);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        hwnd: HWND,
        px_w: u32,
        px_h: u32,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
    ) -> Result<PaintOutput, String> {
        self.ensure_target(hwnd, px_w, px_h)?;
        let Some(rt) = self.rt.clone() else {
            return Err("missing render target".into());
        };
        let Some(brush) = self.brush.clone() else {
            return Err("missing brush".into());
        };

        let mut hits = Vec::with_capacity(32);
        let mut log_info: Option<(RectF, usize)> = None;

        unsafe {
            rt.BeginDraw();
            rt.SetTransform(&Matrix3x2::identity());
            rt.Clear(Some(&to_d2d_color(RgbaF::from_argb(COL_BG_ROOT))));
        }

        // Subtle 1px outer frame
        draw_rect_stroke(
            &rt,
            &brush,
            RectF::new(0.5, 0.5, w - 1.0, h - 1.0),
            COL_BORDER_SUBTLE,
            1.0,
        );

        // --- TITLE BAR (0..42) ---
        self.paint_title_bar(&rt, &brush, w, model, hovered, pressed, &mut hits);

        // --- BODY + FOOTER BY SCREEN ---
        match model.screen {
            WizardScreen::Install => {
                self.paint_install_screen(&rt, &brush, w, h, model, hovered, pressed, &mut hits);
            }
            WizardScreen::Maintenance => {
                self.paint_maintenance_screen(
                    &rt, &brush, w, h, model, hovered, pressed, &mut hits,
                );
            }
            WizardScreen::UninstallConfirm => {
                self.paint_uninstall_confirm_screen(
                    &rt, &brush, w, h, model, hovered, pressed, &mut hits,
                );
            }
            WizardScreen::Progress => {
                log_info = self
                    .paint_progress_screen(&rt, &brush, w, h, model, hovered, pressed, &mut hits);
            }
            WizardScreen::Done => {
                log_info =
                    self.paint_done_screen(&rt, &brush, w, h, model, hovered, pressed, &mut hits);
            }
            WizardScreen::Error => {
                log_info =
                    self.paint_error_screen(&rt, &brush, w, h, model, hovered, pressed, &mut hits);
            }
        }

        let end_res = unsafe { rt.EndDraw(None, None) };
        let mut needs_recreate = false;
        if let Err(e) = end_res {
            if e.code().0 as u32 == 0x8899_000C {
                self.discard_device_resources();
                needs_recreate = true;
            } else {
                return Err(format!("EndDraw: {e}"));
            }
        }

        Ok(PaintOutput {
            hits,
            log_area_rect: log_info.map(|(r, _)| r),
            log_max_visible: log_info.map(|(_, v)| v).unwrap_or(6),
            needs_recreate,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_title_bar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) {
        let title_h = 42.0_f32;
        hits.push(HitRegion {
            rect: RectF::new(0.0, 0.0, w - 76.0, title_h),
            action: WizardAction::TitleDrag,
            enabled: true,
        });

        let (accent, top_node) = match model.screen {
            WizardScreen::UninstallConfirm => (COL_DANGER, 0xFFE6B8B3),
            WizardScreen::Error => (COL_DANGER, 0xFFE6B8B3),
            WizardScreen::Progress if model.waiting_uac || model.uac_cancelled => {
                (COL_AMBER, COL_AMBER_LIGHT)
            }
            WizardScreen::Progress if model.operation == OperationKind::Uninstall => {
                (COL_DANGER, 0xFFE6B8B3)
            }
            _ => (COL_SAGE, COL_SAGE_LIGHT),
        };

        self.draw_title_hex_logo(rt, brush, 16.0, 13.0, 16.0, accent, top_node);
        draw_text(
            rt,
            brush,
            &self.formats.title,
            "UnityMesh VPN",
            RectF::new(38.0, 9.0, 126.0, 24.0),
            COL_TEXT_PRIMARY,
        );

        let badge = match model.screen {
            WizardScreen::Install => match model.operation {
                OperationKind::InstallOnline => "Онлайн-установка",
                OperationKind::UpdateOnline => "Обновление",
                _ => "Установка",
            },
            WizardScreen::Maintenance => "Управление",
            WizardScreen::UninstallConfirm => "Удаление",
            WizardScreen::Progress => match model.operation {
                OperationKind::InstallOffline | OperationKind::InstallOnline => "Установка",
                OperationKind::UpdateOnline => "Обновление",
                OperationKind::Uninstall => "Удаление",
            },
            WizardScreen::Done => "Готово",
            WizardScreen::Error => "Ошибка",
        };
        let bw = (badge.chars().count() as f32 * 6.3 + 16.0).clamp(62.0, 136.0);
        let br = RectF::new(148.0, 11.0, bw, 20.0);
        fill_round_rect(rt, brush, br, 7.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, br, 7.0, COL_BORDER_SUBTLE, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.small_center,
            badge,
            br,
            COL_TEXT_SECONDARY,
        );

        let min_r = RectF::new(w - 68.0, 9.0, 28.0, 24.0);
        let cls_r = RectF::new(w - 36.0, 9.0, 28.0, 24.0);
        let can_close = model.screen != WizardScreen::Progress || model.uac_cancelled;

        self.draw_icon_btn(
            rt,
            brush,
            min_r,
            "\u{2014}",
            COL_TEXT_SECONDARY,
            0xFF272B31,
            WizardAction::WinMinimize,
            hovered,
            pressed,
            true,
        );
        self.draw_icon_btn(
            rt,
            brush,
            cls_r,
            "\u{2715}",
            if hovered == Some(WizardAction::WinClose) && can_close {
                COL_DANGER
            } else {
                COL_TEXT_SECONDARY
            },
            0xFF342424,
            WizardAction::WinClose,
            hovered,
            pressed,
            can_close,
        );
        hits.push(HitRegion {
            rect: min_r,
            action: WizardAction::WinMinimize,
            enabled: true,
        });
        hits.push(HitRegion {
            rect: cls_r,
            action: WizardAction::WinClose,
            enabled: can_close,
        });

        draw_line(
            rt,
            brush,
            1.0,
            title_h,
            w - 1.0,
            title_h,
            COL_BORDER_HAIR,
            1.0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_install_screen(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) {
        let pad = 20.0_f32;
        let cw = w - pad * 2.0;

        // Hero block
        let hero_y = 60.0_f32;
        let badge_sz = 52.0_f32;
        self.draw_shield_emblem(
            rt,
            brush,
            RectF::new(pad, hero_y, badge_sz, badge_sz),
            COL_SAGE_BG,
            COL_SAGE_BORDER,
            COL_SAGE,
            COL_SAGE_LIGHT,
            ShieldGlyph::Mesh,
        );

        let title = match model.operation {
            OperationKind::InstallOnline => "Онлайн-установка",
            OperationKind::UpdateOnline => "Обновление UnityMesh",
            _ => "Установка UnityMesh VPN",
        };
        let subtitle = match model.operation {
            OperationKind::InstallOnline | OperationKind::UpdateOnline => {
                format!("GitHub Releases: {}  •  SHA-256", model.repo)
            }
            _ => format!("Версия v{}  •  Локальный пакет", model.package_version),
        };
        let tx = pad + badge_sz + 14.0;
        let badge_w = 100.0_f32;
        let tw = w - tx - pad - badge_w - 10.0;
        draw_text(
            rt,
            brush,
            &self.formats.hero_title,
            title,
            RectF::new(tx, hero_y + 1.0, tw, 24.0),
            COL_TEXT_PRIMARY,
        );
        draw_text(
            rt,
            brush,
            &self.formats.small,
            &subtitle,
            RectF::new(tx, hero_y + 27.0, w - tx - pad, 20.0),
            COL_TEXT_SECONDARY,
        );

        // Compact UAC status badge on top-right
        self.draw_uac_badge(
            rt,
            brush,
            w - pad - badge_w,
            hero_y + 3.0,
            badge_w,
            model.is_elevated,
        );

        // Destination card
        let dest_r = RectF::new(pad, 128.0, cw, 58.0);
        fill_round_rect(rt, brush, dest_r, 10.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, dest_r, 10.0, COL_BORDER_SUBTLE, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.section_cap,
            "ПАПКА УСТАНОВКИ",
            RectF::new(dest_r.x + 14.0, dest_r.y + 8.0, 180.0, 14.0),
            COL_TEXT_MUTED,
        );
        draw_text(
            rt,
            brush,
            &self.formats.body_med,
            &model.base_dir.to_string_lossy(),
            RectF::new(dest_r.x + 14.0, dest_r.y + 25.0, cw - 28.0, 22.0),
            COL_TEXT_PRIMARY,
        );

        // Spacious Options Card (y = 200..344)
        if model.operation == OperationKind::UpdateOnline {
            let opt_r = RectF::new(pad, 200.0, cw, 96.0);
            fill_round_rect(rt, brush, opt_r, 10.0, COL_BG_CARD);
            stroke_round_rect(rt, brush, opt_r, 10.0, COL_BORDER_SUBTLE, 1.0);
            self.draw_switch_row(
                rt,
                brush,
                RectF::new(opt_r.x, opt_r.y, opt_r.w, 48.0),
                "Обновить ярлык на рабочем столе",
                None,
                model.options.desktop_shortcut,
                hovered == Some(WizardAction::ToggleDesktopShortcut),
                WizardAction::ToggleDesktopShortcut,
                hits,
            );
            draw_line(
                rt,
                brush,
                opt_r.x + 14.0,
                opt_r.y + 48.0,
                opt_r.right() - 14.0,
                opt_r.y + 48.0,
                COL_BORDER_HAIR,
                1.0,
            );
            self.draw_switch_row(
                rt,
                brush,
                RectF::new(opt_r.x, opt_r.y + 48.0, opt_r.w, 48.0),
                "Запустить UnityMesh VPN после обновления",
                None,
                model.options.launch_after,
                hovered == Some(WizardAction::ToggleLaunchAfter),
                WizardAction::ToggleLaunchAfter,
                hits,
            );
        } else {
            self.paint_options_card(
                rt,
                brush,
                RectF::new(pad, 200.0, cw, 144.0),
                model,
                hovered,
                false,
                hits,
            );
        }

        // Calm summary strip (y = 358..452)
        let info_r = RectF::new(pad, 358.0, cw, 94.0);
        fill_round_rect(rt, brush, info_r, 10.0, COL_BG_POPOVER);
        stroke_round_rect(rt, brush, info_r, 10.0, COL_BORDER_HAIR, 1.0);
        let (info_title, info_body) = if matches!(
            model.operation,
            OperationKind::InstallOnline | OperationKind::UpdateOnline
        ) {
            (
                "Публичные релизы GitHub — без токена",
                "Файлы загружаются напрямую из последнего публичного релиза по манифесту manifest.json и проверяются по SHA-256. Минорные обновления UI применяются горячо без разрыва VPN.",
            )
        } else {
            (
                "Что будет настроено автоматически",
                "Служба Windows UnityMeshVPN (LocalSystem), защищённые права доступа ACL, автоматическая маршрутизация браузеров, Discord (Mini-TUN), Telegram и Spotify. Игры и локальная сеть останутся напрямую.",
            )
        };
        draw_text(
            rt,
            brush,
            &self.formats.small_semi,
            info_title,
            RectF::new(info_r.x + 14.0, info_r.y + 12.0, info_r.w - 28.0, 18.0),
            COL_SAGE_LIGHT,
        );
        draw_text(
            rt,
            brush,
            &self.formats.small_wrap,
            info_body,
            RectF::new(info_r.x + 14.0, info_r.y + 34.0, info_r.w - 28.0, 52.0),
            COL_TEXT_SECONDARY,
        );

        // Footer bar
        self.paint_footer_frame(rt, brush, w, h);
        let cta_label = match model.operation {
            OperationKind::InstallOnline => "Скачать и установить UnityMesh VPN",
            OperationKind::UpdateOnline => "Проверить и обновить UnityMesh VPN",
            _ => "Установить UnityMesh VPN",
        };
        let cta_r = RectF::new(pad, h - 54.0, cw, 40.0);
        self.draw_cta_btn(
            rt,
            brush,
            cta_r,
            cta_label,
            BtnTone::Primary,
            WizardAction::StartPrimary,
            hovered,
            pressed,
            true,
        );
        hits.push(HitRegion {
            rect: cta_r,
            action: WizardAction::StartPrimary,
            enabled: true,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_maintenance_screen(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) {
        let pad = 20.0_f32;
        let cw = w - pad * 2.0;

        // Hero block (y = 58..118)
        self.draw_shield_emblem(
            rt,
            brush,
            RectF::new(pad, 58.0, 50.0, 50.0),
            COL_SAGE_BG,
            COL_SAGE_BORDER,
            COL_SAGE,
            COL_SAGE_LIGHT,
            ShieldGlyph::Mesh,
        );
        draw_text(
            rt,
            brush,
            &self.formats.hero_title,
            "UnityMesh VPN установлен",
            RectF::new(pad + 64.0, 58.0, 250.0, 24.0),
            COL_TEXT_PRIMARY,
        );

        let ver_text = if model.has_local_payload
            && !model.installed_version.is_empty()
            && model.installed_version != "0.0.0"
            && model.installed_version != model.package_version
        {
            format!(
                "v{}  →  v{}",
                model.installed_version, model.package_version
            )
        } else if !model.installed_version.is_empty() && model.installed_version != "0.0.0" {
            format!("Текущая версия v{}", model.installed_version)
        } else {
            format!("Версия пакета v{}", model.package_version)
        };
        let vw = (ver_text.chars().count() as f32 * 5.8 + 18.0).clamp(84.0, 200.0);
        let vr = RectF::new(pad + 64.0, 86.0, vw, 21.0);
        fill_round_rect(rt, brush, vr, 7.0, COL_SAGE_BG);
        stroke_round_rect(rt, brush, vr, 7.0, COL_SAGE_BORDER, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.small_center,
            &ver_text,
            vr,
            COL_SAGE_LIGHT,
        );

        self.draw_uac_badge(rt, brush, w - pad - 100.0, 60.0, 100.0, model.is_elevated);

        // Two Action Cards (y = 126..288)
        let upd_selected = model.maintenance_choice == MaintenanceChoice::UpdateOrReinstall;
        let del_selected = model.maintenance_choice == MaintenanceChoice::Uninstall;

        let upd_r = RectF::new(pad, 126.0, cw, 74.0);
        self.draw_choice_card(
            rt,
            brush,
            upd_r,
            if model.has_local_payload {
                "Обновить / Переустановить"
            } else {
                "Обновить с GitHub"
            },
            if model.has_local_payload {
                "Обновит службу и клиент из локального пакета, сохранив подписки и правила."
            } else {
                "Проверит релиз на GitHub и загрузит только изменённые файлы по SHA-256."
            },
            upd_selected,
            false,
            hovered == Some(WizardAction::SelectMaintUpdate),
        );
        hits.push(HitRegion {
            rect: upd_r,
            action: WizardAction::SelectMaintUpdate,
            enabled: true,
        });

        let del_r = RectF::new(pad, 210.0, cw, 74.0);
        self.draw_choice_card(
            rt,
            brush,
            del_r,
            "Удалить UnityMesh VPN",
            "Остановит службу, очистит Wintun, NRPT, политики браузеров, Spotify и папку.",
            del_selected,
            true,
            hovered == Some(WizardAction::SelectMaintUninstall),
        );
        hits.push(HitRegion {
            rect: del_r,
            action: WizardAction::SelectMaintUninstall,
            enabled: true,
        });

        // Contextual lower block (y = 298..456)
        if upd_selected {
            let opt_r = RectF::new(pad, 298.0, cw, 92.0);
            fill_round_rect(rt, brush, opt_r, 10.0, COL_BG_CARD);
            stroke_round_rect(rt, brush, opt_r, 10.0, COL_BORDER_SUBTLE, 1.0);

            self.draw_switch_row(
                rt,
                brush,
                RectF::new(opt_r.x, opt_r.y, opt_r.w, 46.0),
                "Обновить ярлык на рабочем столе",
                None,
                model.options.desktop_shortcut,
                hovered == Some(WizardAction::ToggleDesktopShortcut),
                WizardAction::ToggleDesktopShortcut,
                hits,
            );
            draw_line(
                rt,
                brush,
                opt_r.x + 14.0,
                opt_r.y + 46.0,
                opt_r.right() - 14.0,
                opt_r.y + 46.0,
                COL_BORDER_HAIR,
                1.0,
            );
            self.draw_switch_row(
                rt,
                brush,
                RectF::new(opt_r.x, opt_r.y + 46.0, opt_r.w, 46.0),
                "Запустить UnityMesh VPN после обновления",
                None,
                model.options.launch_after,
                hovered == Some(WizardAction::ToggleLaunchAfter),
                WizardAction::ToggleLaunchAfter,
                hits,
            );

            let path_r = RectF::new(pad, 402.0, cw, 48.0);
            fill_round_rect(rt, brush, path_r, 10.0, COL_BG_POPOVER);
            stroke_round_rect(rt, brush, path_r, 10.0, COL_BORDER_HAIR, 1.0);
            draw_text(
                rt,
                brush,
                &self.formats.small,
                &format!("Папка: {}", model.base_dir.display()),
                RectF::new(path_r.x + 14.0, path_r.y, path_r.w - 28.0, path_r.h),
                COL_TEXT_SECONDARY,
            );
        } else {
            let note_r = RectF::new(pad, 298.0, cw, 114.0);
            fill_round_rect(rt, brush, note_r, 10.0, COL_BG_POPOVER);
            stroke_round_rect(rt, brush, note_r, 10.0, COL_DANGER_BORDER, 1.0);
            draw_text(
                rt,
                brush,
                &self.formats.small_semi,
                "Безопасное полное удаление",
                RectF::new(note_r.x + 14.0, note_r.y + 14.0, note_r.w - 28.0, 18.0),
                COL_DANGER,
            );
            draw_text(
                rt,
                brush,
                &self.formats.small_wrap,
                "На следующем шаге вы увидите полный список компонентов, которые будут удалены, и сможете подтвердить операцию. Сторонние прокси и настройки браузеров не пострадают.",
                RectF::new(note_r.x + 14.0, note_r.y + 38.0, note_r.w - 28.0, 64.0),
                COL_TEXT_SECONDARY,
            );
        }

        // Footer
        self.paint_footer_frame(rt, brush, w, h);
        let cta_r = RectF::new(pad, h - 54.0, cw, 40.0);
        let (label, tone) = if del_selected {
            ("Перейти к удалению  →", BtnTone::Danger)
        } else if model.has_local_payload {
            ("Обновить / Переустановить", BtnTone::Primary)
        } else {
            ("Проверить и обновить с GitHub", BtnTone::Primary)
        };
        self.draw_cta_btn(
            rt,
            brush,
            cta_r,
            label,
            tone,
            WizardAction::StartPrimary,
            hovered,
            pressed,
            true,
        );
        hits.push(HitRegion {
            rect: cta_r,
            action: WizardAction::StartPrimary,
            enabled: true,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_uninstall_confirm_screen(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) {
        let pad = 20.0_f32;
        let cw = w - pad * 2.0;

        self.draw_shield_emblem(
            rt,
            brush,
            RectF::new(pad, 56.0, 50.0, 50.0),
            COL_DANGER_BG,
            COL_DANGER_BORDER,
            COL_DANGER,
            0xFFE6B8B3,
            ShieldGlyph::Cross,
        );
        draw_text(
            rt,
            brush,
            &self.formats.hero_title,
            "Удаление UnityMesh VPN",
            RectF::new(pad + 64.0, 57.0, cw - 64.0, 24.0),
            COL_TEXT_PRIMARY,
        );
        let sub = if !model.installed_version.is_empty() && model.installed_version != "0.0.0" {
            format!(
                "Версия v{}  •  Системные настройки сети будут восстановлены",
                model.installed_version
            )
        } else {
            "Все компоненты и системные политики будут аккуратно удалены".to_string()
        };
        draw_text(
            rt,
            brush,
            &self.formats.small,
            &sub,
            RectF::new(pad + 64.0, 84.0, cw - 64.0, 20.0),
            COL_TEXT_SECONDARY,
        );

        // Cleanup scope card (y = 122..376)
        let card = RectF::new(pad, 122.0, cw, 254.0);
        fill_round_rect(rt, brush, card, 10.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, card, 10.0, COL_BORDER_SUBTLE, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.section_cap,
            "ЧТО БУДЕТ ОЧИЩЕНО",
            RectF::new(card.x + 16.0, card.y + 12.0, card.w - 32.0, 16.0),
            COL_TEXT_MUTED,
        );

        let base_str = format!("Папка установки: {}", model.base_dir.display());
        let items: [&str; 6] = [
            "Служба Windows UnityMeshVPN и фоновые ядра (Xray, sing-box)",
            "Виртуальный адаптер Wintun (unitymesh-discord) и правила DNS NRPT",
            "Политики Chromium (Edge, Chrome, Brave, Vivaldi) и WebView2",
            "Настройки Gecko-браузеров (Firefox, Zen) и прокси Spotify",
            "Ярлыки Рабочего стола, меню Пуск, автозапуск и запись в Приложениях",
            &base_str,
        ];
        let mut iy = card.y + 38.0;
        for item in items {
            fill_ellipse(rt, brush, card.x + 22.0, iy + 12.0, 3.0, 3.0, COL_DANGER);
            draw_text(
                rt,
                brush,
                &self.formats.small,
                item,
                RectF::new(card.x + 34.0, iy, card.w - 48.0, 24.0),
                COL_TEXT_PRIMARY,
            );
            iy += 34.0;
        }

        // Reassurance strip (y = 390..456)
        let note = RectF::new(pad, 390.0, cw, 64.0);
        fill_round_rect(rt, brush, note, 10.0, COL_BG_POPOVER);
        stroke_round_rect(rt, brush, note, 10.0, COL_BORDER_HAIR, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.small_wrap,
            "Сторонние политики браузеров и пользовательские настройки не затрагиваются. После нажатия «Удалить полностью» Windows запросит права администратора (UAC).",
            RectF::new(note.x + 14.0, note.y + 12.0, note.w - 28.0, 44.0),
            COL_TEXT_SECONDARY,
        );

        // Footer
        self.paint_footer_frame(rt, brush, w, h);
        let cancel_r = RectF::new(pad, h - 54.0, 138.0, 40.0);
        let confirm_r = RectF::new(pad + 150.0, h - 54.0, cw - 150.0, 40.0);
        self.draw_cta_btn(
            rt,
            brush,
            cancel_r,
            "Отмена",
            BtnTone::Secondary,
            WizardAction::CancelUninstall,
            hovered,
            pressed,
            true,
        );
        self.draw_cta_btn(
            rt,
            brush,
            confirm_r,
            "Удалить полностью",
            BtnTone::Danger,
            WizardAction::ConfirmUninstall,
            hovered,
            pressed,
            true,
        );
        hits.push(HitRegion {
            rect: cancel_r,
            action: WizardAction::CancelUninstall,
            enabled: true,
        });
        hits.push(HitRegion {
            rect: confirm_r,
            action: WizardAction::ConfirmUninstall,
            enabled: true,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_progress_screen(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) -> Option<(RectF, usize)> {
        let pad = 20.0_f32;
        let cw = w - pad * 2.0;

        let op_title = match model.operation {
            OperationKind::InstallOffline => "Установка UnityMesh VPN".to_string(),
            OperationKind::InstallOnline => "Онлайн-установка UnityMesh VPN".to_string(),
            OperationKind::UpdateOnline => {
                if !model.installed_version.is_empty()
                    && model.installed_version != "0.0.0"
                    && !model.package_version.is_empty()
                    && model.installed_version != model.package_version
                {
                    format!(
                        "Обновление v{} → v{}",
                        model.installed_version, model.package_version
                    )
                } else {
                    "Обновление UnityMesh VPN".to_string()
                }
            }
            OperationKind::Uninstall => "Удаление UnityMesh VPN".to_string(),
        };

        draw_text(
            rt,
            brush,
            &self.formats.hero_title,
            &op_title,
            RectF::new(pad, 56.0, cw, 24.0),
            COL_TEXT_PRIMARY,
        );

        let status_col = if model.uac_cancelled || model.waiting_uac {
            COL_AMBER_LIGHT
        } else if model.operation == OperationKind::Uninstall {
            COL_DANGER
        } else {
            COL_SAGE_LIGHT
        };
        draw_text(
            rt,
            brush,
            &self.formats.small_med,
            &model.status_line,
            RectF::new(pad, 84.0, cw, 20.0),
            status_col,
        );

        // Progress caption + smooth bar (y = 112..148)
        let left_meta = if !model.transfer_line.is_empty() {
            model.transfer_line.clone()
        } else {
            let done_cnt = model
                .steps
                .iter()
                .filter(|s| s.state == StepState::Done)
                .count();
            let cur = (done_cnt + 1).min(model.steps.len().max(1));
            format!("Шаг {} из {}", cur, model.steps.len().max(1))
        };
        draw_text(
            rt,
            brush,
            &self.formats.small,
            &left_meta,
            RectF::new(pad, 110.0, cw - 60.0, 18.0),
            COL_TEXT_SECONDARY,
        );
        draw_text(
            rt,
            brush,
            &self.formats.small_right,
            &format!("{}%", model.progress_display.round() as u8),
            RectF::new(pad + cw - 56.0, 110.0, 56.0, 18.0),
            COL_TEXT_PRIMARY,
        );

        let bar_r = RectF::new(pad, 134.0, cw, 10.0);
        fill_round_rect(rt, brush, bar_r, 5.0, COL_BG_INPUT);
        stroke_round_rect(rt, brush, bar_r, 5.0, COL_BORDER_SUBTLE, 1.0);
        let fill_frac = (model.progress_display / 100.0).clamp(0.0, 1.0);
        let fill_w = (bar_r.w * fill_frac).max(if fill_frac > 0.01 { 10.0 } else { 0.0 });
        if fill_w > 0.5 {
            let bar_col = if model.uac_cancelled || model.waiting_uac {
                COL_AMBER
            } else if model.operation == OperationKind::Uninstall {
                COL_DANGER
            } else {
                COL_SAGE
            };
            fill_round_rect(
                rt,
                brush,
                RectF::new(bar_r.x, bar_r.y, fill_w.min(bar_r.w), bar_r.h),
                5.0,
                bar_col,
            );
        }

        // UAC cancelled banner (if applicable) vs Step Checklist
        let mut y_cursor = 156.0_f32;
        if model.uac_cancelled {
            let banner_h = if model.details_expanded { 46.0 } else { 54.0 };
            let uac_r = RectF::new(pad, y_cursor, cw, banner_h);
            fill_round_rect(rt, brush, uac_r, 10.0, COL_AMBER_BG);
            stroke_round_rect(rt, brush, uac_r, 10.0, COL_AMBER_BORDER, 1.0);
            draw_text(
                rt,
                brush,
                &self.formats.small_semi,
                "Запрос прав администратора отменён",
                RectF::new(
                    uac_r.x + 14.0,
                    uac_r.y + if model.details_expanded { 6.0 } else { 9.0 },
                    uac_r.w - 28.0,
                    16.0,
                ),
                COL_AMBER_LIGHT,
            );
            draw_text(
                rt,
                brush,
                &self.formats.small,
                "Нажмите «Повторить» и подтвердите окно UAC для завершения.",
                RectF::new(
                    uac_r.x + 14.0,
                    uac_r.y + if model.details_expanded { 24.0 } else { 28.0 },
                    uac_r.w - 28.0,
                    17.0,
                ),
                COL_TEXT_SECONDARY,
            );
            y_cursor += banner_h + if model.details_expanded { 8.0 } else { 10.0 };
        }

        let n = model.steps.len().max(1);
        let min_card_h = n as f32 * 25.0 + 16.0;
        let card_h = if model.details_expanded {
            (354.0 - y_cursor).max(min_card_h)
        } else {
            (414.0 - y_cursor).max(min_card_h)
        };
        let list_r = RectF::new(pad, y_cursor, cw, card_h);
        fill_round_rect(rt, brush, list_r, 10.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, list_r, 10.0, COL_BORDER_SUBTLE, 1.0);

        let row_h = ((list_r.h - 16.0) / n as f32).clamp(24.0, 56.0);
        let compact = row_h < 38.0;
        let icon_cx = list_r.x + 26.0;

        // Vertical timeline connector segments (completed segments turn sage)
        if n > 1 {
            for (idx, step) in model.steps.iter().enumerate().take(n - 1) {
                let y0 = list_r.y + 8.0 + (idx as f32 + 0.5) * row_h + 10.0;
                let y1 = list_r.y + 8.0 + ((idx + 1) as f32 + 0.5) * row_h - 10.0;
                if y1 > y0 {
                    let seg_col = if step.state == StepState::Done {
                        COL_SAGE_BORDER
                    } else {
                        COL_BORDER_SUBTLE
                    };
                    draw_line(rt, brush, icon_cx, y0, icon_cx, y1, seg_col, 1.6);
                }
            }
        }

        for (idx, step) in model.steps.iter().enumerate() {
            let ry = list_r.y + 8.0 + idx as f32 * row_h;
            let cy = ry + row_h * 0.5;
            self.draw_step_indicator(
                rt,
                brush,
                icon_cx,
                cy,
                step.state,
                model.spinner_angle,
                (model.waiting_uac || model.uac_cancelled) && step.state == StepState::Active,
                model.operation == OperationKind::Uninstall,
            );

            let title_col = match step.state {
                StepState::Pending => COL_TEXT_MUTED,
                StepState::Active => COL_TEXT_PRIMARY,
                StepState::Done => COL_TEXT_PRIMARY,
                StepState::Error => COL_DANGER,
            };
            if compact || step.subtitle.is_empty() {
                draw_text(
                    rt,
                    brush,
                    &self.formats.body_med,
                    step.title,
                    RectF::new(list_r.x + 48.0, ry, list_r.w - 62.0, row_h),
                    title_col,
                );
            } else {
                draw_text(
                    rt,
                    brush,
                    &self.formats.body_med,
                    step.title,
                    RectF::new(list_r.x + 48.0, ry + 5.0, list_r.w - 62.0, 20.0),
                    title_col,
                );
                let sub_col = if step.state == StepState::Error {
                    COL_DANGER
                } else {
                    COL_TEXT_SECONDARY
                };
                draw_text(
                    rt,
                    brush,
                    &self.formats.small,
                    &step.subtitle,
                    RectF::new(list_r.x + 48.0, ry + 25.0, list_r.w - 62.0, 18.0),
                    sub_col,
                );
            }
        }

        // Expandable "Подробности" section
        let det_y = list_r.bottom() + 10.0;
        let log_rect = self.paint_details_section(
            rt,
            brush,
            RectF::new(pad, det_y, cw, (h - 76.0 - det_y).max(26.0)),
            model,
            hovered,
            hits,
        );

        // Footer
        self.paint_footer_frame(rt, brush, w, h);
        if model.uac_cancelled {
            let back_r = RectF::new(pad, h - 54.0, 136.0, 40.0);
            let retry_r = RectF::new(pad + 148.0, h - 54.0, cw - 148.0, 40.0);
            self.draw_cta_btn(
                rt,
                brush,
                back_r,
                "Назад",
                BtnTone::Secondary,
                WizardAction::BackToStart,
                hovered,
                pressed,
                true,
            );
            self.draw_cta_btn(
                rt,
                brush,
                retry_r,
                "Повторить (UAC)",
                BtnTone::Primary,
                WizardAction::RetryOperation,
                hovered,
                pressed,
                true,
            );
            hits.push(HitRegion {
                rect: back_r,
                action: WizardAction::BackToStart,
                enabled: true,
            });
            hits.push(HitRegion {
                rect: retry_r,
                action: WizardAction::RetryOperation,
                enabled: true,
            });
        } else {
            let hint = if model.waiting_uac {
                "Подтвердите системный запрос UAC для продолжения..."
            } else {
                "Пожалуйста, подождите — операция выполняется автоматически..."
            };
            draw_text(
                rt,
                brush,
                &self.formats.small_center,
                hint,
                RectF::new(pad, h - 52.0, cw, 36.0),
                if model.waiting_uac {
                    COL_AMBER_LIGHT
                } else {
                    COL_TEXT_MUTED
                },
            );
        }

        log_rect
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_done_screen(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) -> Option<(RectF, usize)> {
        let pad = 20.0_f32;
        let cw = w - pad * 2.0;

        let emblem_sz = 64.0_f32;
        self.draw_shield_emblem(
            rt,
            brush,
            RectF::new((w - emblem_sz) * 0.5, 68.0, emblem_sz, emblem_sz),
            COL_SAGE_RING_BG,
            COL_SAGE_BORDER,
            COL_SAGE,
            COL_SAGE_LIGHT,
            ShieldGlyph::Check,
        );

        let title = match model.done_variant {
            DoneVariant::Installed => "UnityMesh VPN установлен",
            DoneVariant::UpdatedHotUi => "Обновление применено",
            DoneVariant::UpdatedFull => "Обновление завершено",
            DoneVariant::UpToDate => "Установлена актуальная версия",
            DoneVariant::Uninstalled => "UnityMesh VPN удалён",
        };
        draw_text(
            rt,
            brush,
            &self.formats.hero_center,
            title,
            RectF::new(pad, 146.0, cw, 28.0),
            COL_TEXT_PRIMARY,
        );

        let mut y = 182.0_f32;
        if !model.final_version.is_empty() && model.final_version != "0.0.0" {
            let vlabel = match model.done_variant {
                DoneVariant::UpdatedHotUi => {
                    format!("v{}  •  VPN не прерывался", model.final_version)
                }
                _ => format!("Версия v{}", model.final_version),
            };
            let vw = (vlabel.chars().count() as f32 * 6.5 + 22.0).clamp(112.0, 260.0);
            let vr = RectF::new((w - vw) * 0.5, y, vw, 24.0);
            fill_round_rect(rt, brush, vr, 8.0, COL_SAGE_BG);
            stroke_round_rect(rt, brush, vr, 8.0, COL_SAGE_BORDER, 1.0);
            draw_text(
                rt,
                brush,
                &self.formats.small_center,
                &vlabel,
                vr,
                COL_SAGE_LIGHT,
            );
            y += 38.0;
        } else {
            y += 12.0;
        }

        let summary_r = RectF::new(pad, y, cw, 92.0);
        fill_round_rect(rt, brush, summary_r, 10.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, summary_r, 10.0, COL_BORDER_SUBTLE, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.body_wrap_center,
            &model.final_summary,
            summary_r.inset(18.0, 12.0),
            COL_TEXT_SECONDARY,
        );

        let det_y = summary_r.bottom() + 14.0;
        let log_rect = if !model.log_lines.is_empty() {
            self.paint_details_section(
                rt,
                brush,
                RectF::new(pad, det_y, cw, (h - 76.0 - det_y).max(26.0)),
                model,
                hovered,
                hits,
            )
        } else {
            None
        };

        // Footer
        self.paint_footer_frame(rt, brush, w, h);
        let can_launch = matches!(
            model.done_variant,
            DoneVariant::Installed | DoneVariant::UpdatedHotUi | DoneVariant::UpdatedFull
        );
        if can_launch {
            let close_r = RectF::new(pad, h - 54.0, 126.0, 40.0);
            let open_r = RectF::new(pad + 138.0, h - 54.0, cw - 138.0, 40.0);
            let open_label = match model.auto_launch_countdown {
                Some(sec) if sec > 0 => format!("Открыть UnityMesh VPN ({sec} с)"),
                _ => "Открыть UnityMesh VPN".to_string(),
            };
            self.draw_cta_btn(
                rt,
                brush,
                close_r,
                "Закрыть",
                BtnTone::Secondary,
                WizardAction::FinishClose,
                hovered,
                pressed,
                true,
            );
            self.draw_cta_btn(
                rt,
                brush,
                open_r,
                &open_label,
                BtnTone::Primary,
                WizardAction::LaunchAndClose,
                hovered,
                pressed,
                true,
            );
            hits.push(HitRegion {
                rect: close_r,
                action: WizardAction::FinishClose,
                enabled: true,
            });
            hits.push(HitRegion {
                rect: open_r,
                action: WizardAction::LaunchAndClose,
                enabled: true,
            });
        } else {
            let done_r = RectF::new(pad, h - 54.0, cw, 40.0);
            self.draw_cta_btn(
                rt,
                brush,
                done_r,
                "Готово",
                BtnTone::Primary,
                WizardAction::FinishClose,
                hovered,
                pressed,
                true,
            );
            hits.push(HitRegion {
                rect: done_r,
                action: WizardAction::FinishClose,
                enabled: true,
            });
        }

        log_rect
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_error_screen(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) -> Option<(RectF, usize)> {
        let pad = 20.0_f32;
        let cw = w - pad * 2.0;

        let emblem_sz = 60.0_f32;
        self.draw_shield_emblem(
            rt,
            brush,
            RectF::new((w - emblem_sz) * 0.5, 62.0, emblem_sz, emblem_sz),
            COL_DANGER_BG,
            COL_DANGER_BORDER,
            COL_DANGER,
            0xFFE6B8B3,
            ShieldGlyph::Exclaim,
        );

        draw_text(
            rt,
            brush,
            &self.formats.hero_center,
            &model.error_title,
            RectF::new(pad, 136.0, cw, 28.0),
            COL_TEXT_PRIMARY,
        );

        let err_r = RectF::new(pad, 174.0, cw, 78.0);
        fill_round_rect(rt, brush, err_r, 10.0, COL_DANGER_BG);
        stroke_round_rect(rt, brush, err_r, 10.0, COL_DANGER_BORDER, 1.0);
        draw_text(
            rt,
            brush,
            &self.formats.body_wrap,
            &model.error_message,
            err_r.inset(16.0, 14.0),
            0xFFE6C2BE,
        );

        // Log details box (visible on Error)
        let log_top = 264.0_f32;
        draw_text(
            rt,
            brush,
            &self.formats.section_cap,
            "ЖУРНАЛ ОПЕРАЦИИ",
            RectF::new(pad + 2.0, log_top + 4.0, cw, 16.0),
            COL_TEXT_MUTED,
        );
        let box_r = RectF::new(pad, log_top + 28.0, cw, h - 76.0 - (log_top + 28.0));
        let max_vis = self.draw_log_box(rt, brush, box_r, model);

        // Footer: Copy Log | Retry | Close
        self.paint_footer_frame(rt, brush, w, h);
        let copy_r = RectF::new(pad, h - 54.0, 148.0, 40.0);
        let retry_r = RectF::new(pad + 158.0, h - 54.0, 142.0, 40.0);
        let close_r = RectF::new(pad + 310.0, h - 54.0, cw - 310.0, 40.0);

        self.draw_cta_btn(
            rt,
            brush,
            copy_r,
            if model.copy_log_flash {
                "Скопировано ✓"
            } else {
                "Скопировать лог"
            },
            if model.copy_log_flash {
                BtnTone::Primary
            } else {
                BtnTone::Secondary
            },
            WizardAction::CopyLog,
            hovered,
            pressed,
            true,
        );
        self.draw_cta_btn(
            rt,
            brush,
            retry_r,
            "Повторить",
            BtnTone::Primary,
            WizardAction::RetryOperation,
            hovered,
            pressed,
            true,
        );
        self.draw_cta_btn(
            rt,
            brush,
            close_r,
            "Закрыть",
            BtnTone::Secondary,
            WizardAction::FinishClose,
            hovered,
            pressed,
            true,
        );
        hits.push(HitRegion {
            rect: copy_r,
            action: WizardAction::CopyLog,
            enabled: true,
        });
        hits.push(HitRegion {
            rect: retry_r,
            action: WizardAction::RetryOperation,
            enabled: true,
        });
        hits.push(HitRegion {
            rect: close_r,
            action: WizardAction::FinishClose,
            enabled: true,
        });

        Some((box_r, max_vis))
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_options_card(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        compact: bool,
        hits: &mut Vec<HitRegion>,
    ) {
        fill_round_rect(rt, brush, r, 10.0, COL_BG_CARD);
        stroke_round_rect(rt, brush, r, 10.0, COL_BORDER_SUBTLE, 1.0);

        let rh = r.h / 3.0;
        let rows = [
            (
                "Ярлык на рабочем столе",
                if compact {
                    None
                } else {
                    Some("Создать значок UnityMesh VPN")
                },
                model.options.desktop_shortcut,
                WizardAction::ToggleDesktopShortcut,
            ),
            (
                "Автозапуск с Windows",
                if compact {
                    None
                } else {
                    Some("Запускать свёрнутым в системный трей")
                },
                model.options.autostart,
                WizardAction::ToggleAutostart,
            ),
            (
                "Запустить после установки",
                if compact {
                    None
                } else {
                    Some("Открыть клиент сразу после настройки")
                },
                model.options.launch_after,
                WizardAction::ToggleLaunchAfter,
            ),
        ];

        for (i, (title, sub, checked, action)) in rows.into_iter().enumerate() {
            let ry = r.y + i as f32 * rh;
            if i > 0 {
                draw_line(
                    rt,
                    brush,
                    r.x + 14.0,
                    ry,
                    r.right() - 14.0,
                    ry,
                    COL_BORDER_HAIR,
                    1.0,
                );
            }
            self.draw_switch_row(
                rt,
                brush,
                RectF::new(r.x, ry, r.w, rh),
                title,
                sub,
                checked,
                hovered == Some(action),
                action,
                hits,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_details_section(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        model: &WizardModel,
        hovered: Option<WizardAction>,
        hits: &mut Vec<HitRegion>,
    ) -> Option<(RectF, usize)> {
        let hdr_r = RectF::new(r.x, r.y, 136.0, 24.0);
        let is_hov = hovered == Some(WizardAction::ToggleDetails);
        if is_hov {
            fill_round_rect(rt, brush, hdr_r, 6.0, COL_BG_HOVER);
        }
        let label = if model.details_expanded {
            "▾  Подробности"
        } else {
            "▸  Подробности"
        };
        draw_text(
            rt,
            brush,
            &self.formats.small_semi,
            label,
            RectF::new(hdr_r.x + 6.0, hdr_r.y, hdr_r.w - 8.0, hdr_r.h),
            if is_hov {
                COL_TEXT_PRIMARY
            } else {
                COL_TEXT_SECONDARY
            },
        );
        hits.push(HitRegion {
            rect: hdr_r,
            action: WizardAction::ToggleDetails,
            enabled: true,
        });

        if model.details_expanded && r.h > 44.0 {
            let box_r = RectF::new(r.x, r.y + 28.0, r.w, r.h - 28.0);
            let max_vis = self.draw_log_box(rt, brush, box_r, model);
            Some((box_r, max_vis))
        } else {
            None
        }
    }

    fn draw_log_box(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        model: &WizardModel,
    ) -> usize {
        fill_round_rect(rt, brush, r, 8.0, COL_BG_INPUT);
        stroke_round_rect(rt, brush, r, 8.0, COL_BORDER_SUBTLE, 1.0);

        let line_h = 16.0_f32;
        let max_visible = ((r.h - 14.0) / line_h).floor().max(1.0) as usize;

        if model.log_lines.is_empty() {
            draw_text(
                rt,
                brush,
                &self.formats.small,
                "Ожидание событий...",
                r.inset(12.0, 8.0),
                COL_TEXT_DIM,
            );
            return max_visible;
        }

        let max_scroll = model.log_lines.len().saturating_sub(max_visible);
        let start = model.log_scroll.min(max_scroll);
        let end = (start + max_visible).min(model.log_lines.len());

        let mut ly = r.y + 7.0;
        for line in &model.log_lines[start..end] {
            draw_text(
                rt,
                brush,
                &self.formats.mono_log,
                line,
                RectF::new(r.x + 10.0, ly, r.w - 20.0, line_h),
                COL_TEXT_SECONDARY,
            );
            ly += line_h;
        }
        max_visible
    }

    fn paint_footer_frame(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        w: f32,
        h: f32,
    ) {
        let fy = h - 68.0;
        fill_rect(rt, brush, RectF::new(1.0, fy, w - 2.0, 67.0), 0xFF15171A);
        draw_line(rt, brush, 1.0, fy, w - 1.0, fy, COL_BORDER_HAIR, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_choice_card(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        title: &str,
        subtitle: &str,
        selected: bool,
        danger: bool,
        hovered: bool,
    ) {
        let (bg, bd, accent) = if selected {
            if danger {
                (COL_DANGER_BG, COL_DANGER_BORDER, COL_DANGER)
            } else {
                (COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT)
            }
        } else if hovered {
            (COL_BG_HOVER, COL_BORDER_BTN, COL_TEXT_PRIMARY)
        } else {
            (COL_BG_CARD, COL_BORDER_SUBTLE, COL_TEXT_SECONDARY)
        };

        fill_round_rect(rt, brush, r, 10.0, bg);
        stroke_round_rect(rt, brush, r, 10.0, bd, 1.0);

        // Radio indicator on right
        let rcx = r.right() - 24.0;
        let rcy = r.cy();
        stroke_ellipse(
            rt,
            brush,
            rcx,
            rcy,
            8.0,
            8.0,
            if selected { accent } else { COL_BORDER_BTN },
            1.5,
        );
        if selected {
            fill_ellipse(rt, brush, rcx, rcy, 4.0, 4.0, accent);
        }

        draw_text(
            rt,
            brush,
            &self.formats.body_semi,
            title,
            RectF::new(r.x + 16.0, r.y + 12.0, r.w - 56.0, 22.0),
            if selected { accent } else { COL_TEXT_PRIMARY },
        );
        draw_text(
            rt,
            brush,
            &self.formats.small_wrap,
            subtitle,
            RectF::new(r.x + 16.0, r.y + 36.0, r.w - 58.0, 32.0),
            COL_TEXT_SECONDARY,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_switch_row(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        title: &str,
        subtitle: Option<&str>,
        checked: bool,
        hovered: bool,
        action: WizardAction,
        hits: &mut Vec<HitRegion>,
    ) {
        if hovered {
            fill_round_rect_rgba(
                rt,
                brush,
                r.inset(3.0, 2.0),
                7.0,
                RgbaF::from_argb(0x0BFFFFFF),
            );
        }
        if let Some(sub) = subtitle {
            draw_text(
                rt,
                brush,
                &self.formats.body_med,
                title,
                RectF::new(r.x + 14.0, r.y + 6.0, r.w - 76.0, 20.0),
                COL_TEXT_PRIMARY,
            );
            draw_text(
                rt,
                brush,
                &self.formats.small,
                sub,
                RectF::new(r.x + 14.0, r.y + 25.0, r.w - 76.0, 17.0),
                COL_TEXT_MUTED,
            );
        } else {
            draw_text(
                rt,
                brush,
                &self.formats.body_med,
                title,
                RectF::new(r.x + 14.0, r.y, r.w - 76.0, r.h),
                COL_TEXT_PRIMARY,
            );
        }

        let sw = RectF::new(r.right() - 54.0, r.cy() - 11.0, 40.0, 22.0);
        self.draw_switch(rt, brush, sw, checked, hovered);
        hits.push(HitRegion {
            rect: r,
            action,
            enabled: true,
        });
    }

    fn draw_switch(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        checked: bool,
        hovered: bool,
    ) {
        let track_bg = if checked { COL_SAGE } else { COL_BG_HOVER };
        let track_bd = if checked {
            0xFF8DAE99
        } else if hovered {
            0xFF4B5360
        } else {
            0xFF383D45
        };
        fill_round_rect(rt, brush, r, 11.0, track_bg);
        stroke_round_rect(rt, brush, r, 11.0, track_bd, 1.0);
        let thumb_cx = if checked { r.x + 29.0 } else { r.x + 11.0 };
        fill_ellipse(rt, brush, thumb_cx, r.cy(), 8.0, 8.0, COL_TEXT_PRIMARY);
    }

    fn draw_uac_badge(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        x: f32,
        y: f32,
        w: f32,
        elevated: bool,
    ) {
        let r = RectF::new(x, y, w, 24.0);
        let (bg, bd, fg, txt) = if elevated {
            (COL_SAGE_BG, COL_SAGE_BORDER, COL_SAGE_LIGHT, "Админ ✓")
        } else {
            (COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, "Права UAC")
        };
        fill_round_rect(rt, brush, r, 7.0, bg);
        stroke_round_rect(rt, brush, r, 7.0, bd, 1.0);
        // Tiny shield dot on left
        fill_ellipse(rt, brush, r.x + 12.0, r.cy(), 3.2, 3.2, fg);
        draw_text(
            rt,
            brush,
            &self.formats.small_semi,
            txt,
            RectF::new(r.x + 20.0, r.y, r.w - 24.0, r.h),
            fg,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_step_indicator(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        state: StepState,
        angle_deg: f32,
        amber_uac: bool,
        is_uninstall: bool,
    ) {
        let rad = 9.5_f32;
        match state {
            StepState::Pending => {
                fill_ellipse(rt, brush, cx, cy, rad, rad, COL_BG_CARD);
                stroke_ellipse(rt, brush, cx, cy, rad, rad, 0xFF3A404A, 1.5);
            }
            StepState::Active => {
                let col = if amber_uac {
                    COL_AMBER
                } else if is_uninstall {
                    COL_DANGER
                } else {
                    COL_SAGE_LIGHT
                };
                fill_ellipse(rt, brush, cx, cy, rad, rad, COL_BG_CARD);
                stroke_ellipse(rt, brush, cx, cy, rad, rad, COL_BORDER_SUBTLE, 1.5);
                self.draw_circle_arc(rt, brush, cx, cy, rad, angle_deg, 240.0, col, 2.0);
                fill_ellipse(rt, brush, cx, cy, 2.6, 2.6, col);
            }
            StepState::Done => {
                fill_ellipse(rt, brush, cx, cy, rad, rad, COL_SAGE_BG);
                stroke_ellipse(rt, brush, cx, cy, rad, rad, COL_SAGE_BORDER, 1.2);
                // Crisp vector checkmark
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx - 4.0,
                    cy + 0.3,
                    cx - 1.0,
                    cy + 3.4,
                    COL_SAGE_LIGHT,
                    1.8,
                );
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx - 1.0,
                    cy + 3.4,
                    cx + 4.5,
                    cy - 3.2,
                    COL_SAGE_LIGHT,
                    1.8,
                );
            }
            StepState::Error => {
                fill_ellipse(rt, brush, cx, cy, rad, rad, COL_DANGER_BG);
                stroke_ellipse(rt, brush, cx, cy, rad, rad, COL_DANGER_BORDER, 1.2);
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx - 3.4,
                    cy - 3.4,
                    cx + 3.4,
                    cy + 3.4,
                    COL_DANGER,
                    1.8,
                );
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx + 3.4,
                    cy - 3.4,
                    cx - 3.4,
                    cy + 3.4,
                    COL_DANGER,
                    1.8,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_shield_emblem(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        bg: u32,
        bd: u32,
        stroke_col: u32,
        glyph_col: u32,
        glyph: ShieldGlyph,
    ) {
        let corner = (r.w * 0.24).clamp(10.0, 16.0);
        fill_round_rect(rt, brush, r, corner, bg);
        stroke_round_rect(rt, brush, r, corner, bd, 1.2);

        // Vector shield silhouette inside badge
        let cx = r.cx();
        let cy = r.cy();
        let sw = r.w * 0.44;
        let sh = r.h * 0.50;
        let top_y = cy - sh * 0.52;
        let mid_y = cy + sh * 0.04;
        let bot_y = cy + sh * 0.54;

        if let Ok(path) = unsafe { self.d2d_factory.CreatePathGeometry() } {
            if let Ok(sink) = unsafe { path.Open() } {
                unsafe {
                    sink.BeginFigure(D2D_POINT_2F { x: cx, y: top_y }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(D2D_POINT_2F {
                        x: cx + sw * 0.5,
                        y: top_y + sh * 0.16,
                    });
                    sink.AddLine(D2D_POINT_2F {
                        x: cx + sw * 0.46,
                        y: mid_y,
                    });
                    sink.AddLine(D2D_POINT_2F { x: cx, y: bot_y });
                    sink.AddLine(D2D_POINT_2F {
                        x: cx - sw * 0.46,
                        y: mid_y,
                    });
                    sink.AddLine(D2D_POINT_2F {
                        x: cx - sw * 0.5,
                        y: top_y + sh * 0.16,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    brush.SetColor(&to_d2d_color(RgbaF::from_argb(stroke_col).with_alpha(0.16)));
                    rt.FillGeometry(&path, brush, None);
                    brush.SetColor(&to_d2d_color(RgbaF::from_argb(stroke_col)));
                    rt.DrawGeometry(&path, brush, 1.6, &self.round_stroke);
                }
            }
        }

        match glyph {
            ShieldGlyph::Mesh => {
                fill_ellipse(rt, brush, cx, cy - 1.0, 2.8, 2.8, glyph_col);
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx,
                    cy - 1.0,
                    cx + sw * 0.24,
                    cy - sh * 0.2,
                    glyph_col,
                    1.3,
                );
            }
            ShieldGlyph::Check => {
                let s = r.w * 0.14;
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx - s * 0.9,
                    cy + s * 0.05,
                    cx - s * 0.18,
                    cy + s * 0.72,
                    glyph_col,
                    2.2,
                );
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx - s * 0.18,
                    cy + s * 0.72,
                    cx + s * 1.05,
                    cy - s * 0.65,
                    glyph_col,
                    2.2,
                );
            }
            ShieldGlyph::Cross => {
                let s = r.w * 0.11;
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx - s,
                    cy - s,
                    cx + s,
                    cy + s,
                    glyph_col,
                    2.0,
                );
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx + s,
                    cy - s,
                    cx - s,
                    cy + s,
                    glyph_col,
                    2.0,
                );
            }
            ShieldGlyph::Exclaim => {
                let s = r.w * 0.14;
                draw_line_styled(
                    rt,
                    brush,
                    &self.round_stroke,
                    cx,
                    cy - s * 0.85,
                    cx,
                    cy + s * 0.22,
                    glyph_col,
                    2.2,
                );
                fill_ellipse(rt, brush, cx, cy + s * 0.78, 1.6, 1.6, glyph_col);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cta_btn(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        label: &str,
        tone: BtnTone,
        action: WizardAction,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        enabled: bool,
    ) {
        let is_hov = enabled && hovered == Some(action);
        let is_prs = enabled && pressed == Some(action);
        let draw_r = if is_prs { r.inset(1.0, 0.8) } else { r };
        let a = if enabled { 1.0 } else { 0.42 };

        let (bg, bd, fg) = match tone {
            BtnTone::Primary => (0xFF26382E, 0xFF4D6B59, 0xFFE8F2EC),
            BtnTone::Secondary => (COL_BG_CARD, COL_BORDER_BTN, COL_TEXT_PRIMARY),
            BtnTone::Danger => (0xFF332020, 0xFF6B3F3C, 0xFFEBC3BE),
        };
        fill_round_rect_rgba(rt, brush, draw_r, 9.0, RgbaF::from_argb(bg).with_alpha(a));
        if is_hov {
            fill_round_rect_rgba(rt, brush, draw_r, 9.0, RgbaF::from_argb(0x14FFFFFF));
        }
        stroke_round_rect_rgba(
            rt,
            brush,
            draw_r,
            9.0,
            RgbaF::from_argb(bd).with_alpha(a),
            1.0,
        );
        draw_text_rgba(
            rt,
            brush,
            &self.formats.cta_center,
            label,
            draw_r.inset(8.0, 0.0),
            RgbaF::from_argb(fg).with_alpha(a),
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
        hover_bg: u32,
        action: WizardAction,
        hovered: Option<WizardAction>,
        pressed: Option<WizardAction>,
        enabled: bool,
    ) {
        let is_hov = enabled && hovered == Some(action);
        let is_prs = enabled && pressed == Some(action);
        let draw_r = if is_prs { r.inset(1.0, 1.0) } else { r };
        if is_hov {
            fill_round_rect(rt, brush, draw_r, 7.0, hover_bg);
        }
        let a = if enabled { 1.0 } else { 0.35 };
        draw_text_rgba(
            rt,
            brush,
            &self.formats.small_center,
            glyph,
            draw_r,
            RgbaF::from_argb(fg).with_alpha(a),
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

    #[allow(clippy::too_many_arguments)]
    fn draw_circle_arc(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        cx: f32,
        cy: f32,
        radius: f32,
        start_deg: f32,
        sweep_deg: f32,
        color: u32,
        width: f32,
    ) {
        let a0 = (start_deg - 90.0) * PI / 180.0;
        let a1 = (start_deg + sweep_deg - 90.0) * PI / 180.0;
        let p0 = D2D_POINT_2F {
            x: cx + radius * a0.cos(),
            y: cy + radius * a0.sin(),
        };
        let p1 = D2D_POINT_2F {
            x: cx + radius * a1.cos(),
            y: cy + radius * a1.sin(),
        };
        if let Ok(path) = unsafe { self.d2d_factory.CreatePathGeometry() } {
            if let Ok(sink) = unsafe { path.Open() } {
                unsafe {
                    sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: p1,
                        size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                            width: radius,
                            height: radius,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if sweep_deg.abs() > 180.0 {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
                    rt.DrawGeometry(&path, brush, width, &self.round_stroke);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ShieldGlyph {
    Mesh,
    Check,
    Cross,
    Exclaim,
}

#[derive(Clone, Copy)]
enum BtnTone {
    Primary,
    Secondary,
    Danger,
}

fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

fn fill_rect(rt: &ID2D1HwndRenderTarget, brush: &ID2D1SolidColorBrush, r: RectF, color: u32) {
    let dr = to_d2d_rect(r);
    unsafe {
        brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
        rt.FillRectangle(&dr, brush);
    }
}

fn draw_rect_stroke(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    color: u32,
    width: f32,
) {
    let dr = to_d2d_rect(r);
    unsafe {
        brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
        rt.DrawRectangle(&dr, brush, width, None);
    }
}

fn fill_round_rect(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    color: u32,
) {
    fill_round_rect_rgba(rt, brush, r, rad, RgbaF::from_argb(color));
}

fn fill_round_rect_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    color: RgbaF,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(r),
        radiusX: rad,
        radiusY: rad,
    };
    unsafe {
        brush.SetColor(&to_d2d_color(color));
        rt.FillRoundedRectangle(&rr, brush);
    }
}

fn stroke_round_rect(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    color: u32,
    width: f32,
) {
    stroke_round_rect_rgba(rt, brush, r, rad, RgbaF::from_argb(color), width);
}

fn stroke_round_rect_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    color: RgbaF,
    width: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(r),
        radiusX: rad,
        radiusY: rad,
    };
    unsafe {
        brush.SetColor(&to_d2d_color(color));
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
    color: u32,
) {
    let el = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: rx,
        radiusY: ry,
    };
    unsafe {
        brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
        rt.FillEllipse(&el, brush);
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
    color: u32,
    width: f32,
) {
    let el = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: rx,
        radiusY: ry,
    };
    unsafe {
        brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
        rt.DrawEllipse(&el, brush, width, None);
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
    color: u32,
    width: f32,
) {
    unsafe {
        brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
        rt.DrawLine(
            D2D_POINT_2F { x: x1, y: y1 },
            D2D_POINT_2F { x: x2, y: y2 },
            brush,
            width,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_line_styled(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: u32,
    width: f32,
) {
    unsafe {
        brush.SetColor(&to_d2d_color(RgbaF::from_argb(color)));
        rt.DrawLine(
            D2D_POINT_2F { x: x1, y: y1 },
            D2D_POINT_2F { x: x2, y: y2 },
            brush,
            width,
            stroke,
        );
    }
}

fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    text: &str,
    r: RectF,
    color: u32,
) {
    draw_text_rgba(rt, brush, fmt, text, r, RgbaF::from_argb(color));
}

fn draw_text_rgba(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    text: &str,
    r: RectF,
    color: RgbaF,
) {
    let w: Vec<u16> = text.encode_utf16().collect();
    if w.is_empty() {
        return;
    }
    let dr = to_d2d_rect(r);
    unsafe {
        brush.SetColor(&to_d2d_color(color));
        rt.DrawText(
            &w,
            fmt,
            &dr,
            brush,
            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}
