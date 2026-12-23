//! Temas do DogTerm: mesma base (claro/escuro) e mesmos acentos do Dog Browser.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn hex(v: u32) -> Self {
        Self {
            r: (v >> 16) as u8,
            g: (v >> 8) as u8,
            b: v as u8,
        }
    }

    /// Mistura linear entre duas cores (t = 0 devolve `self`).
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb {
            r: f(self.r, other.r),
            g: f(self.g, other.g),
            b: f(self.b, other.b),
        }
    }

    pub fn to_linear(self) -> [f32; 4] {
        let c = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        [c(self.r), c(self.g), c(self.b), 1.0]
    }

    /// Contraste entre duas cores pela fórmula da WCAG: de 1 (iguais) a 21.
    pub fn contrast(self, other: Rgb) -> f32 {
        let luminance = |c: Rgb| {
            let [r, g, b, _] = c.to_linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(self), luminance(other));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Aproxima a cor do preto ou do branco só o bastante para o texto ter
    /// contraste `min` sobre `bg`. Cores já legíveis ficam como estão.
    pub fn legible_on(self, bg: Rgb, min: f32) -> Rgb {
        if self.contrast(bg) >= min {
            return self;
        }
        let (black, white) = (Rgb::hex(0x000000), Rgb::hex(0xFFFFFF));
        let target = if white.contrast(bg) > black.contrast(bg) {
            white
        } else {
            black
        };
        (1..=20)
            .map(|i| self.mix(target, i as f32 / 20.0))
            .find(|c| c.contrast(bg) >= min)
            .unwrap_or(target)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub struct Accent {
    pub id: &'static str,
    pub name: &'static str,
    pub light: Rgb,
    pub dark: Rgb,
}

/// Os mesmos seis acentos do Dog Browser (Appearance.cs).
pub const ACCENTS: [Accent; 6] = [
    Accent {
        id: "caramelo",
        name: "Caramelo",
        light: Rgb::hex(0xA35A22),
        dark: Rgb::hex(0xE7A465),
    },
    Accent {
        id: "oceano",
        name: "Oceano",
        light: Rgb::hex(0x2463C7),
        dark: Rgb::hex(0x7DAEF5),
    },
    Accent {
        id: "floresta",
        name: "Floresta",
        light: Rgb::hex(0x23754F),
        dark: Rgb::hex(0x6CCB9C),
    },
    Accent {
        id: "lavanda",
        name: "Lavanda",
        light: Rgb::hex(0x6C4BC0),
        dark: Rgb::hex(0xB39AF0),
    },
    Accent {
        id: "cereja",
        name: "Cereja",
        light: Rgb::hex(0xB83A52),
        dark: Rgb::hex(0xF28AA0),
    },
    Accent {
        id: "grafite",
        name: "Grafite",
        light: Rgb::hex(0x4E5563),
        dark: Rgb::hex(0xAEB5C2),
    },
];

pub fn accent_by_id(id: &str) -> Accent {
    ACCENTS
        .iter()
        .copied()
        .find(|a| a.id.eq_ignore_ascii_case(id))
        .unwrap_or(ACCENTS[0])
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // chrome/muted/accent serão usados pelas abas (fase 1b)
pub struct Theme {
    pub mode: Mode,
    pub accent: Accent,
    pub background: Rgb,
    pub foreground: Rgb,
    pub chrome: Rgb,
    pub muted: Rgb,
    pub cursor: Rgb,
    /// Destaque da barra lateral.
    pub highlight: Rgb,
    pub selection: Rgb,
    /// 256 cores: 16 ANSI + cubo 6x6x6 + 24 tons de cinza.
    pub palette: [Rgb; 256],
}

impl Theme {
    pub fn new(mode: Mode, accent: Accent) -> Self {
        let (background, foreground, chrome, muted, ansi) = match mode {
            Mode::Dark => (
                Rgb::hex(0x151517),
                Rgb::hex(0xEDEDEB),
                Rgb::hex(0x202024),
                Rgb::hex(0xA1A19C),
                [
                    0x2A2A2E, 0xE5737A, 0x8FCB86, 0xE7C26A, 0x7DAEF5, 0xC79BE8, 0x6CC6C2, 0xD8D8D4,
                    0x5E5E62, 0xF2959B, 0xA9DDA1, 0xF0D48E, 0x9DC3F8, 0xDAB8F2, 0x8EDAD6, 0xFFFFFF,
                ],
            ),
            Mode::Light => (
                Rgb::hex(0xFFFFFF),
                Rgb::hex(0x1B1B1A),
                Rgb::hex(0xEFF1F4),
                Rgb::hex(0x62625E),
                [
                    0x1B1B1A, 0xB8333E, 0x2F7A3A, 0x8A6200, 0x2463C7, 0x7A3FB0, 0x0F7C7A, 0xD6D6D2,
                    0x62625E, 0xD1404C, 0x3A9448, 0xA87900, 0x3B7BE0, 0x9353CC, 0x14968F, 0xF4F4F2,
                ],
            ),
        };
        let accent_color = match mode {
            Mode::Dark => accent.dark,
            Mode::Light => accent.light,
        };

        let mut palette = [Rgb::hex(0); 256];
        for (i, v) in ansi.iter().enumerate() {
            palette[i] = Rgb::hex(*v);
        }
        let steps = [0u8, 95, 135, 175, 215, 255];
        for r in 0..6 {
            for g in 0..6 {
                for b in 0..6 {
                    palette[16 + r * 36 + g * 6 + b] = Rgb {
                        r: steps[r],
                        g: steps[g],
                        b: steps[b],
                    };
                }
            }
        }
        for i in 0..24 {
            let v = 8 + i as u8 * 10;
            palette[232 + i] = Rgb { r: v, g: v, b: v };
        }

        Self {
            mode,
            accent,
            background,
            foreground,
            chrome,
            muted,
            cursor: accent_color,
            highlight: accent_color,
            selection: background.mix(accent_color, 0.35),
            palette,
        }
    }
}

impl Theme {
    pub fn window_theme(&self) -> winit::window::Theme {
        match self.mode {
            Mode::Dark => winit::window::Theme::Dark,
            Mode::Light => winit::window::Theme::Light,
        }
    }

    /// Cores de um `colors.toml` do Omarchy.
    pub fn from_omarchy(text: &str) -> Result<Self, String> {
        let table: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
        let get = |key: &str| -> Option<Rgb> {
            let hex = table.get(key)?.as_str()?.trim_start_matches('#');
            (hex.len() == 6)
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
                .map(Rgb::hex)
        };
        let need = |key: &str| get(key).ok_or_else(|| format!("falta a cor {key}"));
        let background = need("background")?;
        let foreground = need("foreground")?;
        let luma = |c: Rgb| 3 * c.r as u32 + 6 * c.g as u32 + c.b as u32;
        let mode = if luma(background) > luma(foreground) {
            Mode::Light
        } else {
            Mode::Dark
        };
        let mut theme = Self::new(mode, ACCENTS[0]);
        for (i, color) in theme.palette.iter_mut().take(16).enumerate() {
            *color = need(&format!("color{i}"))?;
        }
        theme.background = background;
        theme.foreground = foreground;
        theme.chrome = background.mix(foreground, 0.06);
        theme.muted = foreground.mix(background, 0.4);
        theme.cursor = get("cursor").unwrap_or(foreground);
        theme.highlight = get("accent").unwrap_or(theme.palette[4]);
        theme.selection = background.mix(theme.highlight, 0.35);
        Ok(theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_accent_falls_back_to_caramelo() {
        assert_eq!(accent_by_id("nope").id, "caramelo");
        assert_eq!(accent_by_id("FLORESTA").id, "floresta");
    }

    #[test]
    fn omarchy_colors() {
        let mut text = String::from(
            "background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n",
        );
        assert!(Theme::from_omarchy(&text).is_err());
        for i in 0..16 {
            text.push_str(&format!("color{i} = \"#0000{i:02x}\"\n"));
        }
        let t = Theme::from_omarchy(&text).unwrap();
        assert_eq!(t.mode, Mode::Dark);
        assert_eq!(t.background, Rgb::hex(0x1A1B26));
        assert_eq!(t.cursor, t.foreground);
        assert_eq!(t.highlight, Rgb::hex(0x7AA2F7));
        assert_eq!(t.palette[15], Rgb::hex(0x00000F));
        assert_eq!(t.palette[231], Rgb::hex(0xFFFFFF));
    }

    #[test]
    fn every_ansi_color_is_legible_in_every_theme() {
        for mode in [Mode::Light, Mode::Dark] {
            let t = Theme::new(mode, ACCENTS[0]);
            for (i, c) in t.palette.iter().enumerate() {
                let ratio = c.legible_on(t.background, 4.5).contrast(t.background);
                assert!(ratio >= 4.5, "{mode:?} cor {i}: {ratio}");
            }
        }
    }

    #[test]
    fn legible_colors_are_untouched() {
        let blue = Rgb::hex(0x2463C7);
        assert_eq!(blue.legible_on(Rgb::hex(0xFFFFFF), 3.0), blue);
    }

    #[test]
    fn palette_cube_and_grays() {
        let t = Theme::new(Mode::Dark, ACCENTS[0]);
        assert_eq!(t.palette[16], Rgb::hex(0x000000));
        assert_eq!(t.palette[231], Rgb::hex(0xFFFFFF));
        assert_eq!(t.palette[232], Rgb { r: 8, g: 8, b: 8 });
        assert_eq!(t.cursor, Rgb::hex(0xE7A465));
    }
}
