#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Red,
    Green,
    Blue,
    Purple,
    Gray,
}

impl Tone {
    pub const ALL: [Tone; 5] = [
        Tone::Red,
        Tone::Green,
        Tone::Blue,
        Tone::Purple,
        Tone::Gray,
    ];

    pub fn name_ru(self) -> &'static str {
        match self {
            Tone::Red => "Красный",
            Tone::Green => "Зелёный",
            Tone::Blue => "Синий",
            Tone::Purple => "Фиолетовый",
            Tone::Gray => "Серый",
        }
    }

    pub fn dot_color(self) -> Color {
        match self {
            Tone::Red => Color::rgb(0xE8, 0x45, 0x56),
            Tone::Green => Color::rgb(0x2F, 0xB3, 0x6D),
            Tone::Blue => Color::rgb(0x3B, 0x82, 0xF6),
            Tone::Purple => Color::rgb(0x8B, 0x5C, 0xF6),
            Tone::Gray => Color::rgb(0x9C, 0xA3, 0xAF),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.r, self.g, self.b, self.a)
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Self {
            r: (self.r as f32 * inv + other.r as f32 * t).round() as u8,
            g: (self.g as f32 * inv + other.g as f32 * t).round() as u8,
            b: (self.b as f32 * inv + other.b as f32 * t).round() as u8,
            a: (self.a as f32 * inv + other.a as f32 * t).round() as u8,
        }
    }
}

/// Complete Material 3 Expressive surface & accent palette.
/// Strictly matte rounded surfaces (no heavy blur / no liquid glass).
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Color,
    pub bg_border: Color,
    pub surface: Color,
    pub surface_alt: Color,
    pub surface_active: Color,
    pub primary: Color,
    pub primary_soft: Color,
    pub on_primary: Color,
    pub text: Color,
    pub text_muted: Color,
    pub track: Color,
    pub decor: Color,
    pub menu_bg: Color,
    pub danger: Color,
    pub is_dark: bool,
}

impl Palette {
    pub fn from(tone: Tone, dark: bool) -> Self {
        if dark {
            match tone {
                Tone::Red => Self {
                    bg: Color::rgb(0x1E, 0x10, 0x13),
                    bg_border: Color::rgb(0x52, 0x2B, 0x33),
                    surface: Color::rgb(0x2E, 0x18, 0x1D),
                    surface_alt: Color::rgb(0x3D, 0x20, 0x27),
                    surface_active: Color::rgb(0x58, 0x26, 0x31),
                    primary: Color::rgb(0xE8, 0x45, 0x56),
                    primary_soft: Color::rgb(0xF3, 0xB8, 0xBF),
                    on_primary: Color::rgb(0x24, 0x0A, 0x0F),
                    text: Color::rgb(0xFF, 0xEC, 0xEE),
                    text_muted: Color::rgb(0xC9, 0x9C, 0xA3),
                    track: Color::rgb(0x4A, 0x2A, 0x31),
                    decor: Color::rgba(0xF3, 0xB8, 0xBF, 55),
                    menu_bg: Color::rgb(0x26, 0x14, 0x18),
                    danger: Color::rgb(0xFF, 0x5E, 0x6C),
                    is_dark: true,
                },
                Tone::Green => Self {
                    bg: Color::rgb(0x0E, 0x1A, 0x14),
                    bg_border: Color::rgb(0x24, 0x4A, 0x38),
                    surface: Color::rgb(0x16, 0x28, 0x20),
                    surface_alt: Color::rgb(0x1E, 0x36, 0x2B),
                    surface_active: Color::rgb(0x23, 0x4A, 0x38),
                    primary: Color::rgb(0x2F, 0xB3, 0x6D),
                    primary_soft: Color::rgb(0xAE, 0xE5, 0xC4),
                    on_primary: Color::rgb(0x06, 0x21, 0x13),
                    text: Color::rgb(0xE8, 0xFA, 0xEF),
                    text_muted: Color::rgb(0x95, 0xC4, 0xA8),
                    track: Color::rgb(0x23, 0x40, 0x32),
                    decor: Color::rgba(0xAE, 0xE5, 0xC4, 52),
                    menu_bg: Color::rgb(0x13, 0x22, 0x1B),
                    danger: Color::rgb(0xF0, 0x6B, 0x74),
                    is_dark: true,
                },
                Tone::Blue => Self {
                    bg: Color::rgb(0x0E, 0x15, 0x22),
                    bg_border: Color::rgb(0x26, 0x3E, 0x63),
                    surface: Color::rgb(0x17, 0x22, 0x36),
                    surface_alt: Color::rgb(0x20, 0x2F, 0x49),
                    surface_active: Color::rgb(0x27, 0x40, 0x6A),
                    primary: Color::rgb(0x3B, 0x82, 0xF6),
                    primary_soft: Color::rgb(0xB5, 0xD4, 0xFE),
                    on_primary: Color::rgb(0x07, 0x1B, 0x3B),
                    text: Color::rgb(0xEA, 0xF2, 0xFF),
                    text_muted: Color::rgb(0x96, 0xB2, 0xDB),
                    track: Color::rgb(0x26, 0x38, 0x54),
                    decor: Color::rgba(0xB5, 0xD4, 0xFE, 52),
                    menu_bg: Color::rgb(0x13, 0x1C, 0x2C),
                    danger: Color::rgb(0xF2, 0x68, 0x74),
                    is_dark: true,
                },
                Tone::Purple => Self {
                    bg: Color::rgb(0x17, 0x10, 0x24),
                    bg_border: Color::rgb(0x41, 0x2D, 0x63),
                    surface: Color::rgb(0x23, 0x19, 0x36),
                    surface_alt: Color::rgb(0x2F, 0x22, 0x48),
                    surface_active: Color::rgb(0x43, 0x2D, 0x6C),
                    primary: Color::rgb(0x96, 0x69, 0xF7),
                    primary_soft: Color::rgb(0xD4, 0xC0, 0xFF),
                    on_primary: Color::rgb(0x1A, 0x0A, 0x38),
                    text: Color::rgb(0xF4, 0xED, 0xFF),
                    text_muted: Color::rgb(0xB8, 0xA0, 0xDC),
                    track: Color::rgb(0x39, 0x29, 0x54),
                    decor: Color::rgba(0xD4, 0xC0, 0xFF, 52),
                    menu_bg: Color::rgb(0x1D, 0x14, 0x2E),
                    danger: Color::rgb(0xF2, 0x6B, 0x7A),
                    is_dark: true,
                },
                Tone::Gray => Self {
                    bg: Color::rgb(0x16, 0x16, 0x18),
                    bg_border: Color::rgb(0x3A, 0x3A, 0x40),
                    surface: Color::rgb(0x23, 0x23, 0x26),
                    surface_alt: Color::rgb(0x2E, 0x2E, 0x33),
                    surface_active: Color::rgb(0x42, 0x42, 0x49),
                    primary: Color::rgb(0xD4, 0xD4, 0xDC),
                    primary_soft: Color::rgb(0xB4, 0xB4, 0xBE),
                    on_primary: Color::rgb(0x14, 0x14, 0x16),
                    text: Color::rgb(0xF4, 0xF4, 0xF6),
                    text_muted: Color::rgb(0xA6, 0xA6, 0xB0),
                    track: Color::rgb(0x3A, 0x3A, 0x40),
                    decor: Color::rgba(0xDC, 0xDC, 0xE2, 42),
                    menu_bg: Color::rgb(0x1D, 0x1D, 0x20),
                    danger: Color::rgb(0xE8, 0x66, 0x72),
                    is_dark: true,
                },
            }
        } else {
            match tone {
                Tone::Red => Self {
                    bg: Color::rgb(0xFD, 0xE8, 0xEB),
                    bg_border: Color::rgb(0xDF, 0xA6, 0xAE),
                    surface: Color::rgb(0xF8, 0xD2, 0xD7),
                    surface_alt: Color::rgb(0xF2, 0xBC, 0xC4),
                    surface_active: Color::rgb(0xE8, 0x45, 0x56),
                    primary: Color::rgb(0xDA, 0x3B, 0x4C),
                    primary_soft: Color::rgb(0xEE, 0x9C, 0xA6),
                    on_primary: Color::rgb(0xFF, 0xF5, 0xF6),
                    text: Color::rgb(0x36, 0x14, 0x1A),
                    text_muted: Color::rgb(0x78, 0x42, 0x4B),
                    track: Color::rgb(0xE6, 0xB5, 0xBC),
                    decor: Color::rgba(0xDA, 0x3B, 0x4C, 38),
                    menu_bg: Color::rgb(0xFF, 0xF1, 0xF3),
                    danger: Color::rgb(0xC9, 0x2A, 0x3B),
                    is_dark: false,
                },
                Tone::Green => Self {
                    bg: Color::rgb(0xE6, 0xF6, 0xEC),
                    bg_border: Color::rgb(0x9C, 0xD1, 0xB1),
                    surface: Color::rgb(0xCE, 0xEC, 0xDA),
                    surface_alt: Color::rgb(0xB6, 0xE1, 0xC7),
                    surface_active: Color::rgb(0x28, 0x9E, 0x5E),
                    primary: Color::rgb(0x1F, 0x8F, 0x52),
                    primary_soft: Color::rgb(0x90, 0xD4, 0xAB),
                    on_primary: Color::rgb(0xF3, 0xFD, 0xF7),
                    text: Color::rgb(0x0E, 0x2E, 0x1C),
                    text_muted: Color::rgb(0x3B, 0x6A, 0x4F),
                    track: Color::rgb(0xB2, 0xD9, 0xC2),
                    decor: Color::rgba(0x1F, 0x8F, 0x52, 36),
                    menu_bg: Color::rgb(0xF1, 0xFA, 0xF4),
                    danger: Color::rgb(0xC9, 0x38, 0x44),
                    is_dark: false,
                },
                Tone::Blue => Self {
                    bg: Color::rgb(0xE8, 0xF0, 0xFE),
                    bg_border: Color::rgb(0xA6, 0xC2, 0xF0),
                    surface: Color::rgb(0xD3, 0xE3, 0xFD),
                    surface_alt: Color::rgb(0xBD, 0xD4, 0xFB),
                    surface_active: Color::rgb(0x2B, 0x6C, 0xD9),
                    primary: Color::rgb(0x25, 0x63, 0xEB),
                    primary_soft: Color::rgb(0x9B, 0xBF, 0xFA),
                    on_primary: Color::rgb(0xF3, 0xF7, 0xFF),
                    text: Color::rgb(0x10, 0x23, 0x45),
                    text_muted: Color::rgb(0x41, 0x5E, 0x8A),
                    track: Color::rgb(0xB8, 0xCE, 0xF2),
                    decor: Color::rgba(0x25, 0x63, 0xEB, 36),
                    menu_bg: Color::rgb(0xF2, 0xF6, 0xFF),
                    danger: Color::rgb(0xC9, 0x38, 0x44),
                    is_dark: false,
                },
                Tone::Purple => Self {
                    bg: Color::rgb(0xF1, 0xEA, 0xFE),
                    bg_border: Color::rgb(0xC4, 0xAE, 0xEB),
                    surface: Color::rgb(0xE3, 0xD5, 0xFC),
                    surface_alt: Color::rgb(0xD4, 0xBE, 0xFA),
                    surface_active: Color::rgb(0x7C, 0x4D, 0xDF),
                    primary: Color::rgb(0x6F, 0x3F, 0xD4),
                    primary_soft: Color::rgb(0xBD, 0xA2, 0xF5),
                    on_primary: Color::rgb(0xF8, 0xF5, 0xFF),
                    text: Color::rgb(0x24, 0x12, 0x45),
                    text_muted: Color::rgb(0x5B, 0x44, 0x87),
                    track: Color::rgb(0xCE, 0xBC, 0xEE),
                    decor: Color::rgba(0x6F, 0x3F, 0xD4, 36),
                    menu_bg: Color::rgb(0xF7, 0xF2, 0xFF),
                    danger: Color::rgb(0xC9, 0x38, 0x44),
                    is_dark: false,
                },
                Tone::Gray => Self {
                    bg: Color::rgb(0xF1, 0xF1, 0xF4),
                    bg_border: Color::rgb(0xC5, 0xC5, 0xCD),
                    surface: Color::rgb(0xE3, 0xE3, 0xE8),
                    surface_alt: Color::rgb(0xD4, 0xD4, 0xDC),
                    surface_active: Color::rgb(0x3F, 0x3F, 0x46),
                    primary: Color::rgb(0x3A, 0x3A, 0x42),
                    primary_soft: Color::rgb(0xA6, 0xA6, 0xB2),
                    on_primary: Color::rgb(0xF8, 0xF8, 0xFA),
                    text: Color::rgb(0x18, 0x18, 0x1C),
                    text_muted: Color::rgb(0x58, 0x58, 0x62),
                    track: Color::rgb(0xCC, 0xCC, 0xD4),
                    decor: Color::rgba(0x3A, 0x3A, 0x42, 32),
                    menu_bg: Color::rgb(0xF8, 0xF8, 0xFA),
                    danger: Color::rgb(0xC4, 0x34, 0x40),
                    is_dark: false,
                },
            }
        }
    }
}
