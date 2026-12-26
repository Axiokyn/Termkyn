//! Colors of the interface (Dokyn's) and of the terminal: mixes the configuration with what the
//! desktop says.

use crate::color::Rgba;
use crate::config::{BgStyle, Config, OwnColors, Scheme, ThemeMode, WindowColors};
use crate::xdg;
use termkyn_vt::term::Theme;

/// What is read from the system once (and on reload).
#[derive(Clone, Debug, PartialEq)]
pub struct SystemLook {
    pub dark: bool,
    pub accent: Option<Rgba>,
}

impl SystemLook {
    pub fn detect() -> SystemLook {
        let kde = xdg::read_ini(&xdg::config_home().join("kdeglobals"));
        let mut dark = None;
        let mut accent = None;
        if let Some(g) = kde.get("General") {
            accent = g.get("AccentColor").and_then(|s| Rgba::parse_kde(s));
            if let Some(scheme) = g.get("ColorScheme") {
                dark = Some(scheme.to_lowercase().contains("dark"));
            }
        }
        if let Some(w) = kde.get("Colors:Window")
            && let Some(bg) = w.get("BackgroundNormal").and_then(|s| Rgba::parse_kde(s))
        {
            dark = Some(bg.luminance() < 0.2);
        }
        if accent.is_none() {
            accent =
                kde.get("Colors:Selection").and_then(|s| s.get("BackgroundNormal")).and_then(|s| Rgba::parse_kde(s));
        }
        let gtk = xdg::read_ini(&xdg::config_home().join("gtk-3.0/settings.ini"));
        if let Some(s) = gtk.get("Settings")
            && dark.is_none()
        {
            dark = s
                .get("gtk-application-prefer-dark-theme")
                .map(|v| v == "1" || v == "true")
                .or_else(|| s.get("gtk-theme-name").map(|t| t.to_lowercase().contains("dark")));
        }
        SystemLook { dark: dark.unwrap_or(true), accent }
    }
}

/// Palette resolved for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub accent: Rgba,
    pub on_accent: Rgba,
    /// Window background (opacity already applied) and its border.
    pub bg: Rgba,
    pub border: Rgba,
    /// Primary and secondary text.
    pub fg: Rgba,
    pub fg_dim: Rgba,
    /// Bold text without a color of its own.
    pub bold: Rgba,
    /// Background of the settings window, and of the menus and everything that floats. They follow
    /// the window's color.
    pub sheet: Rgba,
    pub panel: Rgba,
    pub panel_border: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub field: Rgba,
    pub separator: Rgba,
    pub shadow: Rgba,
    pub good: Rgba,
    pub bad: Rgba,
    pub warn: Rgba,
}

/// Minimum contrast for small text (WCAG AA).
const TEXT_CONTRAST: f32 = 4.5;

fn text_color(dark: bool) -> Rgba {
    if dark { Rgba::rgb8(0xf2, 0xf2, 0xf5) } else { Rgba::rgb8(0x1c, 0x1c, 0x21) }
}

/// Shifts `c` just enough to stand out from `bg`.
pub fn readable(c: Rgba, bg: Rgba, min: f32) -> Rgba {
    let bg = bg.with_alpha(1.0);
    let dark_bg = bg.is_dark();
    let mut c = c;
    for _ in 0..20 {
        if c.contrast(&bg) >= min {
            break;
        }
        c = if dark_bg { c.lighten(0.08) } else { c.darken(0.08) };
    }
    c
}

impl Palette {
    /// The accent, darkened or lightened just enough for text to be readable over `bg` (a light
    /// blue on white does not reach the minimum contrast).
    pub fn accent_text(&self, bg: Rgba) -> Rgba {
        readable(self.accent, bg, TEXT_CONTRAST)
    }

    /// The one for the settings window and the drawings: follows the theme, with any terminal
    /// background.
    pub fn resolve(cfg: &Config, sys: &SystemLook) -> Palette {
        Palette::with(cfg, sys, is_dark(cfg, sys))
    }

    /// The one for what goes over the terminal background: with a light background chosen by hand
    /// the text is dark even if the theme is dark.
    pub fn over_terminal(cfg: &Config, sys: &SystemLook) -> Palette {
        Palette::with(cfg, sys, background(cfg, sys).is_dark())
    }

    fn with(cfg: &Config, sys: &SystemLook, dark: bool) -> Palette {
        let g = &cfg.general;
        let accent = if g.accent_from_system { sys.accent.unwrap_or(g.accent) } else { g.accent };
        let on_accent = if accent.luminance() > 0.45 { Rgba::BLACK } else { Rgba::WHITE };
        let fg = text_color(dark);
        let line = if dark { Rgba::WHITE } else { Rgba::BLACK };
        let border = if cfg.look.border_accent {
            accent.with_alpha(cfg.look.border_opacity)
        } else {
            line.with_alpha(cfg.look.border_opacity * if dark { 0.5 } else { 0.35 })
        };
        let pick = |d: u32, l: u32| hex(if dark { d } else { l });
        let base = sheet_base(cfg, sys, dark);
        Palette {
            dark,
            accent,
            on_accent,
            bg: background(cfg, sys).with_alpha(cfg.look.bg_opacity),
            border,
            fg,
            fg_dim: fg.with_alpha(0.62),
            bold: bold(cfg, background(cfg, sys)),
            // (From pure white, a bit more: the cards on it are lighter.)
            sheet: match dark {
                true => base.lighten(0.013),
                false => base.darken(if base.luminance() > 0.94 { 0.04 } else { 0.01 }),
            },
            panel: base.lighten(if dark { 0.057 } else { 0.5 }),
            panel_border: line.with_alpha(if dark { 0.12 } else { 0.10 }),
            hover: fg.with_alpha(if dark { 0.10 } else { 0.07 }),
            pressed: fg.with_alpha(if dark { 0.16 } else { 0.12 }),
            field: if dark { base.darken(0.08).with_alpha(0.7) } else { Rgba::WHITE.with_alpha(0.8) },
            separator: fg.with_alpha(if dark { 0.16 } else { 0.14 }),
            shadow: Rgba::BLACK.with_alpha(if dark { 0.55 } else { 0.32 }),
            good: pick(0x4cc38a, 0x1f8f5c),
            bad: pick(0xff706b, 0xd32f2f),
            warn: pick(0xffb13b, 0xc77700),
        }
    }
}

pub fn hex(v: u32) -> Rgba {
    Rgba::rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn is_dark(cfg: &Config, sys: &SystemLook) -> bool {
    match cfg.general.theme_mode {
        ThemeMode::Auto => sys.dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

/// The terminal's background color, without opacity.
pub fn background(cfg: &Config, sys: &SystemLook) -> Rgba {
    let dark = is_dark(cfg, sys);
    let (d, l) = match cfg.look.window {
        WindowColors::Text => return hex(ready(cfg, dark).0.bg),
        WindowColors::Own => return if dark { cfg.look.bg_dark } else { cfg.look.bg_light },
        WindowColors::Breeze => (0x232627, 0xeff0f1),
        WindowColors::Contrast => (0x000000, 0xffffff),
        WindowColors::Graphite => (0x303030, 0xe0e1e4),
        WindowColors::Night => (0x10182f, 0xdde5fb),
        WindowColors::Frost => (0x2e3440, 0xe3ebf5),
        WindowColors::Ocean => (0x05262f, 0xdcf0f2),
        WindowColors::Forest => (0x0f2a1c, 0xe2f2e5),
        WindowColors::Grape => (0x2a1a3a, 0xf0e6fb),
        WindowColors::Earth => (0x332a20, 0xf8eed6),
    };
    hex(if dark { d } else { l })
}

/// The color the settings and the menus start from: the window's, unless one chosen by hand goes
/// against the theme or would leave their text hard to read.
fn sheet_base(cfg: &Config, sys: &SystemLook, dark: bool) -> Rgba {
    let own = background(cfg, sys).with_alpha(1.0);
    let mut c = if own.is_dark() == dark { own } else { hex(ready(cfg, dark).0.bg) };
    let fg = text_color(dark);
    for _ in 0..20 {
        if fg.contrast(&c) >= 9.0 {
            break;
        }
        c = if dark { c.darken(0.08) } else { c.lighten(0.08) };
    }
    c
}

/// The window background, from top to bottom: the layers that make up each style.
pub fn layers(cfg: &Config, pal: &Palette) -> Vec<[(f32, Rgba); 2]> {
    let bg = pal.bg;
    let flat = |c: Rgba| [(0.0, c), (1.0, c)];
    match cfg.look.background {
        BgStyle::Solid => vec![flat(bg)],
        // Glass: a soft glow at the top that fades downward.
        BgStyle::Glass => {
            let (hl, sh) = if pal.dark { (0.085, 0.16) } else { (0.45, 0.04) };
            vec![
                flat(bg),
                [(0.0, Rgba::WHITE.with_alpha(hl)), (0.55, Rgba::WHITE.with_alpha(0.0))],
                [(0.45, Rgba::BLACK.with_alpha(0.0)), (1.0, Rgba::BLACK.with_alpha(sh))],
            ]
        }
        // Frosted: an even veil with a touch of the accent.
        BgStyle::Acrylic => {
            let veil = if pal.dark { 0.1 } else { 0.2 };
            vec![flat(bg), flat(Rgba::WHITE.mix(pal.accent, 0.7).with_alpha(veil))]
        }
        BgStyle::Gradient => {
            let top = bg.mix(pal.accent.with_alpha(bg.a), if pal.dark { 0.30 } else { 0.24 });
            vec![[(0.0, top), (1.0, bg.darken(if pal.dark { 0.2 } else { 0.04 }))]]
        }
    }
}

/// The ready-made colors: the chosen ones, or the ones your own started from.
fn ready(cfg: &Config, dark: bool) -> (Colors, u32) {
    colors(if cfg.look.scheme == Scheme::Custom { cfg.own_colors.base } else { cfg.look.scheme }, dark)
}

/// Your own text colors (`OwnColors::inks`). The ones not changed by hand are still those of the
/// scheme they came from, so they follow light and dark.
pub fn own_inks(cfg: &Config, dark: bool) -> [Rgba; 8] {
    let o = &cfg.own_colors;
    let (now, other) = (OwnColors::of(o.base, dark).inks(), OwnColors::of(o.base, !dark).inks());
    let mut inks = o.inks();
    for (i, c) in inks.iter_mut().enumerate() {
        if *c == other[i] {
            *c = now[i];
        }
    }
    inks
}

/// The color of bold text without one of its own, over `bg`.
fn bold(cfg: &Config, bg: Rgba) -> Rgba {
    let dark = bg.is_dark();
    let c = if cfg.look.scheme == Scheme::Custom { own_inks(cfg, dark)[1] } else { hex(ready(cfg, dark).1) };
    readable(c, bg, INK_CONTRAST)
}

/// How much a text color has to stand out from a background it was not made for.
const INK_CONTRAST: f32 = 3.0;

/// The colors of a scheme: background, text and the usual 16.
pub struct Colors {
    pub bg: u32,
    pub fg: u32,
    pub c: [u32; 16],
}

/// The colors of a scheme, and the one for bold text.
pub fn colors(s: Scheme, dark: bool) -> (Colors, u32) {
    let (bg, fg, c) = match (s, dark) {
        (Scheme::Bright, true) => (
            0x171717,
            0xcacaca,
            [
                0x000000, 0xff615a, 0xb1e969, 0xebd99c, 0x5da9f6, 0xe86aff, 0x82fff7, 0xdedacf, 0x6c6c6c, 0xf58c80,
                0xddf88f, 0xeee5b2, 0xa5c7ff, 0xddaaff, 0xb7fff9, 0xffffff,
            ],
        ),
        (Scheme::Bright, false) => (
            0xf8f9fa,
            0x4d4d4c,
            [
                0x1f1f1f, 0xc82829, 0x647c00, 0x967000, 0x3b69a8, 0x8959a8, 0x2f8288, 0x8e908c, 0x70726e, 0xdb4545,
                0x718c00, 0xab8000, 0x4b7fc2, 0x9d6dbd, 0x36929a, 0x333332,
            ],
        ),
        (Scheme::Breeze, true) => (
            0x232627,
            0xfcfcfc,
            [
                0x3b4045, 0xf04848, 0x11d116, 0xf67400, 0x1d99f3, 0xb57bd0, 0x1abc9c, 0xe3e5e7, 0x7f8c8d, 0xff7b6e,
                0x1cdc9a, 0xfdbc4b, 0x3daee9, 0xcb9be0, 0x4fd6bd, 0xffffff,
            ],
        ),
        (Scheme::Breeze, false) => (
            0xeff0f1,
            0x232627,
            [
                0x232627, 0xbf2f26, 0x0c7f13, 0xad5200, 0x1b6fb5, 0x8440a3, 0x0d7461, 0x7f8c8d, 0x667375, 0xd8432f,
                0x1f8a2a, 0xbd6108, 0x2a7fc9, 0x9b52bb, 0x17826d, 0x31363b,
            ],
        ),
        (Scheme::Own | Scheme::Custom, true) => (
            0x1a1b21,
            0xe6e7ee,
            [
                0x3a3c47, 0xf2667a, 0x4cc38a, 0xf2b84b, 0x5b9dff, 0xb48cf7, 0x3cc2cf, 0xc9ccd8, 0x6b6f80, 0xff8c9b,
                0x73dba8, 0xffd07a, 0x8bbaff, 0xccb0ff, 0x74dce6, 0xffffff,
            ],
        ),
        (Scheme::Own | Scheme::Custom, false) => (
            0xf6f6fa,
            0x24262e,
            [
                0x24262e, 0xc9304a, 0x1f8555, 0x9a6700, 0x1f66d1, 0x7d46d6, 0x0e7c88, 0x8a8e9c, 0x5c6070, 0xe0485f,
                0x2b9c67, 0xb37a08, 0x3a7fe8, 0x9460e8, 0x1b95a2, 0x3a3d48,
            ],
        ),
        (Scheme::Night, true) => (
            0x1a1b26,
            0xc0caf5,
            [
                0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6, 0x565f89, 0xff899d,
                0xb3e285, 0xf2c47f, 0x93b5ff, 0xcdb2ff, 0x9bdcff, 0xd5dcf8,
            ],
        ),
        (Scheme::Night, false) => (
            0xe6e9f5,
            0x343b58,
            [
                0x343b58, 0xb3324c, 0x4d6b1f, 0x8f5e15, 0x2e5fc2, 0x7847bd, 0x166b84, 0x7d839e, 0x6a7087, 0xc94460,
                0x5d7f29, 0xa56f1e, 0x3f72db, 0x8b5ad0, 0x1f7f9b, 0x4a5270,
            ],
        ),
        (Scheme::Pastel, true) => (
            0x1e1e2e,
            0xcdd6f4,
            [
                0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de, 0x6c7086, 0xf7a3ba,
                0xbcebb8, 0xfbeac2, 0xa4c5fb, 0xf8d3ee, 0xaeeae0, 0xe2e8f9,
            ],
        ),
        (Scheme::Pastel, false) => (
            0xeff1f5,
            0x4c4f69,
            [
                0x4c4f69, 0xd20f39, 0x33821f, 0xa86508, 0x1e66f5, 0xb5489b, 0x147a80, 0x8c8fa1, 0x6c6f85, 0xe0304f,
                0x40962b, 0xbd7613, 0x3a7af7, 0xc65cad, 0x1b8f95, 0x5c5f77,
            ],
        ),
        (Scheme::Frost, true) => (
            0x2e3440,
            0xd8dee9,
            [
                0x4c566a, 0xcf707a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xd8dee9, 0x7b879d, 0xd98790,
                0xb5cc9f, 0xf0d6a2, 0x98b3ce, 0xc3a3bd, 0x9fcfdc, 0xeceff4,
            ],
        ),
        (Scheme::Frost, false) => (
            0xeceff4,
            0x2e3440,
            [
                0x2e3440, 0xac3f4b, 0x4c7239, 0x8c6416, 0x3f6797, 0x80527a, 0x2f7184, 0x7f8aa0, 0x5f6b82, 0xbf4f5b,
                0x5b8646, 0xa1761f, 0x4e79ad, 0x95648e, 0x3c8499, 0x434c5e,
            ],
        ),
        (Scheme::Earth, true) => (
            0x282828,
            0xebdbb2,
            [
                0x504945, 0xea6962, 0xa9b665, 0xd8a657, 0x7daea3, 0xd3869b, 0x89b482, 0xd4be98, 0x7c6f64, 0xf38079,
                0xbcc87c, 0xe6b86d, 0x93c1b7, 0xe09db0, 0x9dc696, 0xfbf1c7,
            ],
        ),
        (Scheme::Earth, false) => (
            0xfbf1c7,
            0x3c3836,
            [
                0x3c3836, 0xb0201a, 0x5f6b0c, 0x8f5d0c, 0x24626f, 0x8f3f71, 0x356b4c, 0x8f8272, 0x6f6459, 0xc4332c,
                0x727f12, 0xa66e14, 0x327885, 0xa65285, 0x447f5d, 0x504945,
            ],
        ),
        (Scheme::Neon, true) => (
            0x191a21,
            0xf8f8f2,
            [
                0x44475a, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xd6d7e0, 0x6272a4, 0xff6e6e,
                0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
            ],
        ),
        (Scheme::Neon, false) => (
            0xfdfdff,
            0x1f1f2b,
            [
                0x1f1f2b, 0xd81e3a, 0x087f3a, 0x8a6d00, 0x6a3fd1, 0xc2258a, 0x007a94, 0x83859a, 0x62657c, 0xee3350,
                0x0c9947, 0xa38200, 0x7f54e6, 0xd93d9f, 0x0891ae, 0x3b3c4f,
            ],
        ),
        (Scheme::Sun, true) => (
            0x002b36,
            0xa9b8b9,
            [
                0x1c4a55, 0xe8504d, 0x98a80f, 0xc99a12, 0x3a9ae0, 0xdf4a90, 0x35ada3, 0xc8d0c4, 0x6f8c93, 0xf06a55,
                0xaebd2a, 0xddb02f, 0x5cb2f0, 0xe96ba6, 0x52c4ba, 0xfdf6e3,
            ],
        ),
        (Scheme::Sun, false) => (
            0xfdf6e3,
            0x4f666e,
            [
                0x073642, 0xc72a27, 0x657200, 0x8c6900, 0x1a6fb0, 0xb82b70, 0x1a7a72, 0x84928f, 0x5f747c, 0xd9402f,
                0x788600, 0xa27a00, 0x2682cc, 0xcf3d84, 0x229088, 0x2c4a53,
            ],
        ),
        (Scheme::Mono, true) => (
            0x17181b,
            0xdcdde0,
            [
                0x3c3d42, 0xf0f1f3, 0xb9bbc1, 0xd6d8dc, 0xa5a7ae, 0xc6c8cd, 0xe2e3e6, 0xcfd1d5, 0x75777e, 0xffffff,
                0xcfd1d6, 0xe9eaed, 0xbcbec4, 0xdadce0, 0xf3f4f6, 0xffffff,
            ],
        ),
        (Scheme::Mono, false) => (
            0xfafafb,
            0x2b2c30,
            [
                0x2b2c30, 0x101113, 0x55575e, 0x3e4046, 0x64666d, 0x4a4c52, 0x2f3035, 0x8b8d94, 0x6d6f76, 0x000000,
                0x46484e, 0x2c2d32, 0x56585f, 0x3b3d42, 0x202125, 0x1b1c1f,
            ],
        ),
    };
    let bold = match (s, dark) {
        (Scheme::Breeze, true) => 0x3daee9,
        // Without color, bold does not get one either.
        (Scheme::Mono, _) => c[15],
        _ => c[4],
    };
    (Colors { bg, fg, c }, bold)
}

/// The colors the engine uses: those of the scheme over the chosen background.
pub fn terminal(cfg: &Config, sys: &SystemLook) -> Theme {
    let bg = background(cfg, sys);
    let dark = bg.is_dark();
    let (s, _) = ready(cfg, dark);
    let (mut fg, mut c) = (hex(s.fg), s.c.map(hex));
    if cfg.look.scheme == Scheme::Custom {
        let inks = own_inks(cfg, dark);
        fg = readable(inks[0], bg, INK_CONTRAST);
        for (i, own) in inks.into_iter().skip(2).enumerate() {
            c[i + 1] = own;
            c[i + 9] = if dark { own.lighten(0.25) } else { own.darken(0.15) };
        }
    }
    // Over another background they shift only if they get lost in it. Not the first one, which is meant
    // to, nor the grays.
    if cfg.look.scheme == Scheme::Custom || bg != hex(s.bg) {
        for i in (1..7).chain(9..15) {
            c[i] = readable(c[i], bg, INK_CONTRAST);
        }
    }
    let pal = Palette::over_terminal(cfg, sys);
    let cursor = if cfg.text.cursor_accent { readable(pal.accent, bg, 2.0) } else { fg };
    Theme { fg: fg.bytes(), bg: bg.bytes(), cursor: cursor.bytes(), palette: c.map(|c| c.bytes()), dark }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: SystemLook = SystemLook { dark: true, accent: None };
    const LIGHT: SystemLook = SystemLook { dark: false, accent: None };

    /// With any scheme, light or dark, everything programs write is readable.
    #[test]
    fn schemes_are_readable() {
        for &s in Scheme::ALL {
            for dark in [true, false] {
                let (c, bold) = colors(s, dark);
                let bg = hex(c.bg);
                assert!(hex(bold).contrast(&bg) >= 3.4, "{s:?} {dark} bold");
                assert_eq!(bg.is_dark(), dark, "{s:?}");
                assert!(hex(c.fg).contrast(&bg) >= 7.0 || s == Scheme::Sun, "{s:?} {dark} text");
                for (i, v) in c.c.iter().enumerate().skip(1) {
                    let k = hex(*v).contrast(&bg);
                    // 8 is the gray for secondary text and 0 is the one that blends into the background.
                    let min = if i == 8 || i == 7 {
                        2.3
                    } else if dark {
                        3.4
                    } else {
                        3.2
                    };
                    assert!(k >= min, "{s:?} dark={dark} color {i}: {k:.2}");
                }
            }
        }
    }

    #[test]
    fn text_follows_the_chosen_background() {
        let mut c = Config::factory();
        c.general.theme_mode = ThemeMode::Auto;
        assert!(terminal(&c, &DARK).dark && !terminal(&c, &LIGHT).dark);
        c.look.window = WindowColors::Own;
        c.look.bg_dark = Rgba::rgb8(250, 250, 240);
        assert!(!terminal(&c, &DARK).dark);
        assert!(!Palette::over_terminal(&c, &DARK).dark && Palette::resolve(&c, &DARK).dark);
    }

    /// Any text colors over any window color: the text, its colors and the bold can be read, and so
    /// can the settings and the menus.
    #[test]
    fn any_text_over_any_window() {
        let mut c = Config::factory();
        c.general.theme_mode = ThemeMode::Auto;
        c.own_colors.green = Rgba::rgb8(0x10, 0x10, 0x60);
        for own in [0x1a1b21, 0x7a1010, 0x103a8a, 0xe0e000, 0x808080] {
            (c.look.bg_dark, c.look.bg_light) = (hex(own), hex(own));
            for sys in [&DARK, &LIGHT] {
                for &w in WindowColors::ALL {
                    for &s in Scheme::ALL {
                        (c.look.window, c.look.scheme) = (w, s);
                        let (t, pal) = (terminal(&c, sys), Palette::over_terminal(&c, sys));
                        let rgb = |c: [u8; 3]| Rgba::rgb8(c[0], c[1], c[2]);
                        let (bg, what) = (rgb(t.bg), format!("{w:?} {s:?} dark={} {own:x}", sys.dark));
                        assert_eq!(bg.to_hex(), background(&c, sys).to_hex(), "{what}");
                        // (Give or take the rounding to 8 bits. In the middle of the grays there is no more.)
                        let min = if w == WindowColors::Own { 2.6 } else { 2.95 };
                        for i in (1..7).chain(9..15) {
                            let k = rgb(t.palette[i]).contrast(&bg);
                            assert!(k >= min, "{what}: color {i}, {k:.2}");
                        }
                        assert!(pal.bold.contrast(&bg) >= min, "{what}: bold");
                        for pal in [pal, Palette::resolve(&c, sys)] {
                            for (on, min) in [(pal.sheet, 8.0), (pal.panel, 7.0)] {
                                assert!(pal.fg.contrast(&on) >= min, "{what}: {:.2}", pal.fg.contrast(&on));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Your own colors: what was changed stays as it is, and the rest follows light and dark.
    #[test]
    fn own_colors_follow_the_theme() {
        let mut c = Config::factory();
        c.general.theme_mode = ThemeMode::Auto;
        c.look.scheme = Scheme::Breeze;
        let ready = [&DARK, &LIGHT].map(|s| terminal(&c, s));
        c.pick_scheme(Scheme::Custom);
        let own = [&DARK, &LIGHT].map(|s| terminal(&c, s));
        for (a, b) in ready.iter().zip(&own) {
            assert_eq!((a.fg, a.bg, &a.palette[..8]), (b.fg, b.bg, &b.palette[..8]));
        }
        c.own_colors.green = Rgba::rgb8(0x20, 0x90, 0x20);
        for s in [&DARK, &LIGHT] {
            assert_eq!(terminal(&c, s).palette[2], [0x20, 0x90, 0x20]);
        }
    }

    /// The settings and the menus keep the look they had with Termkyn's own colors.
    #[test]
    fn panels_come_from_the_window() {
        let mut c = Config::factory();
        c.general.theme_mode = ThemeMode::Auto;
        (c.look.window, c.look.scheme) = (WindowColors::Text, Scheme::Own);
        for (sys, sheet, panel) in [(&DARK, 0x1d1e23, 0x27282e), (&LIGHT, 0xf4f4f7, 0xfbfbfd)] {
            let pal = Palette::resolve(&c, sys);
            for (got, want) in [(pal.sheet, sheet), (pal.panel, panel)] {
                let near = got.bytes().iter().zip(hex(want).bytes()).all(|(a, b)| a.abs_diff(b) <= 1);
                assert!(near, "{} is not {want:06x}", got.to_hex());
            }
        }
        // And change with it.
        c.look.window = WindowColors::Contrast;
        assert!(Palette::resolve(&c, &DARK).sheet.luminance() < 0.002);
    }

    #[test]
    fn accent_text_is_readable_with_any_accent() {
        for dark in [true, false] {
            let bg = if dark { Rgba::rgb8(0x25, 0x26, 0x2c) } else { Rgba::rgb8(0xfb, 0xfb, 0xfd) };
            for h in (0..360).step_by(15) {
                for l in [0.1, 0.3, 0.5, 0.7, 0.9] {
                    let accent = Rgba::from_hsl(h as f32, 0.8, l);
                    let pal = Palette::resolve(&Config::default(), &SystemLook { dark, accent: Some(accent) });
                    let c = pal.accent_text(bg);
                    assert!(c.contrast(&bg) >= TEXT_CONTRAST, "dark={dark} h={h} l={l}: {:.2}", c.contrast(&bg));
                }
            }
        }
    }
}
