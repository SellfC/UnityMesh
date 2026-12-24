//! Shared «Тихая картография» color palette, geometry, and easing tokens
//! used by both `unitymesh-gui` and `unitymesh-setup`.

/// Matte charcoal + muted sage + warm off-white color palette.
pub const COL_BG_ROOT: u32 = 0xFF181A1D;
pub const COL_BG_MAP: u32 = 0xFF141619;
pub const COL_BG_NAV: u32 = 0xFF15171A;
pub const COL_BG_CARD: u32 = 0xFF202327;
pub const COL_BG_CARD_ALT: u32 = 0xFF22262D;
pub const COL_BG_INPUT: u32 = 0xFF141619;
pub const COL_BG_HOVER: u32 = 0xFF262A30;
pub const COL_BG_POPOVER: u32 = 0xFF1B1E24;
pub const COL_BG_NAV_PILL: u32 = 0xFF20242B;

pub const COL_BORDER_SUBTLE: u32 = 0xFF282B30;
pub const COL_BORDER_HAIR: u32 = 0xFF23262B;
pub const COL_BORDER_BTN: u32 = 0xFF2E333B;
pub const COL_BORDER_NAV_PILL: u32 = 0xFF303641;
pub const COL_BORDER_POPOVER: u32 = 0xFF323842;

pub const COL_TEXT_PRIMARY: u32 = 0xFFDEDAD2;
pub const COL_TEXT_SECONDARY: u32 = 0xFF8E9299;
pub const COL_TEXT_MUTED: u32 = 0xFF6E7278;
pub const COL_TEXT_DIM: u32 = 0xFF5C6370;

pub const COL_SAGE: u32 = 0xFF7C9E89;
pub const COL_SAGE_LIGHT: u32 = 0xFFA8C4B2;
pub const COL_SAGE_BG: u32 = 0xFF202B25;
pub const COL_SAGE_BORDER: u32 = 0xFF3B5244;
pub const COL_SAGE_RING_BG: u32 = 0xFF1E2722;

pub const COL_AMBER: u32 = 0xFFC2A679;
pub const COL_AMBER_LIGHT: u32 = 0xFFD8C3A0;
pub const COL_AMBER_BG: u32 = 0xFF262018;
pub const COL_AMBER_BORDER: u32 = 0xFF544632;

pub const COL_DANGER: u32 = 0xFFD4A19C;
pub const COL_DANGER_BG: u32 = 0xFF281D1D;
pub const COL_DANGER_BORDER: u32 = 0xFF523634;

pub const COL_MAP_GRID: u32 = 0xFF1C1F24;
pub const COL_MAP_LAND_FILL: u32 = 0xFF1E2228;
pub const COL_MAP_LAND_STROKE: u32 = 0xFF2B3038;
pub const COL_MAP_SEA_FILL: u32 = 0xFF141619;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbaF {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaF {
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

    pub fn to_colorref(self) -> u32 {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        r | (g << 8) | (b << 16)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = self.right().min(other.right());
        let y2 = self.bottom().min(other.bottom());
        if x2 > x1 && y2 > y1 {
            Some(Self::new(x1, y1, x2 - x1, y2 - y1))
        } else {
            None
        }
    }
}

pub fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

pub fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn ease_out_cubic(t: f64) -> f64 {
    let u = 1.0 - clamp01(t);
    1.0 - u * u * u
}

pub fn ease_in_out_cubic(t: f64) -> f64 {
    let t = clamp01(t);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn ease_out_quint(t: f64) -> f64 {
    let u = 1.0 - clamp01(t);
    1.0 - u * u * u * u * u
}

pub fn ease_in_out_quint(t: f64) -> f64 {
    let t = clamp01(t);
    if t < 0.5 {
        16.0 * t * t * t * t * t
    } else {
        let u = -2.0 * t + 2.0;
        1.0 - (u * u * u * u * u) * 0.5
    }
}
