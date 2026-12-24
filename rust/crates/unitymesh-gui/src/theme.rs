pub use unitymesh_core::theme_tokens::{
    clamp01, ease_in_out_cubic, ease_in_out_quint, ease_out_cubic, ease_out_quint, lerp_f64, RectF,
    COL_AMBER, COL_AMBER_BG, COL_AMBER_BORDER, COL_AMBER_LIGHT, COL_BG_CARD, COL_BG_CARD_ALT,
    COL_BG_HOVER, COL_BG_INPUT, COL_BG_MAP, COL_BG_NAV, COL_BG_NAV_PILL, COL_BG_POPOVER,
    COL_BG_ROOT, COL_BORDER_BTN, COL_BORDER_HAIR, COL_BORDER_NAV_PILL, COL_BORDER_POPOVER,
    COL_BORDER_SUBTLE, COL_DANGER, COL_DANGER_BG, COL_DANGER_BORDER, COL_MAP_GRID,
    COL_MAP_LAND_FILL, COL_MAP_LAND_STROKE, COL_MAP_SEA_FILL, COL_SAGE, COL_SAGE_BG,
    COL_SAGE_BORDER, COL_SAGE_LIGHT, COL_SAGE_RING_BG, COL_TEXT_DIM, COL_TEXT_MUTED,
    COL_TEXT_PRIMARY, COL_TEXT_SECONDARY,
};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

/// Preserved bottom Settings note string (verified by workspace hygiene tests).
pub const SETTINGS_EASTER_EGG_NOTE: &str = "Арина иди нахуй";

pub const WIN_WIDTH_DIP: f32 = 396.0;
pub const WIN_HEIGHT_DIP: f32 = 636.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorRgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl ColorRgba {
    pub const fn from_argb(argb: u32) -> Self {
        let a = ((argb >> 24) & 0xFF) as f32 / 255.0;
        let r = ((argb >> 16) & 0xFF) as f32 / 255.0;
        let g = ((argb >> 8) & 0xFF) as f32 / 255.0;
        let b = (argb & 0xFF) as f32 / 255.0;
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let u = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * u,
            g: self.g + (other.g - self.g) * u,
            b: self.b + (other.b - self.b) * u,
            a: self.a + (other.a - self.a) * u,
        }
    }

    pub const fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }

    pub fn to_colorref(self) -> u32 {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        r | (g << 8) | (b << 16)
    }
}
