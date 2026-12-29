//! What is in each section.

use super::*;
use crate::app::demo::{self, Shot};
use crate::sketch::{Bit, Part};
use crate::{termfont, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Look,
    Colors,
    Text,
    Typing,
    Welcome,
    Prompt,
    Work,
    Use,
    Commands,
    Tabs,
    DropDown,
    Keys,
    About,
}

impl Page {
    pub const ALL: &'static [Page] = &[
        Page::Look,
        Page::Colors,
        Page::Text,
        Page::Typing,
        Page::Welcome,
        Page::Prompt,
        Page::Work,
        Page::Use,
        Page::Commands,
        Page::Tabs,
        Page::DropDown,
        Page::Keys,
        Page::About,
    ];

    pub fn label(self) -> &'static str {
        tr(match self {
            Page::Look => "Appearance",
            Page::Colors => "Colors and background",
            Page::Text => "Text and cursor",
            Page::Typing => "Typing",
            Page::Welcome => "Welcome screen",
            Page::Prompt => "Prompt",
            Page::Work => "Progress",
            Page::Use => "Use",
            Page::Commands => "Commands",
            Page::Tabs => "Tabs and panes",
            Page::DropDown => "Drop-down",
            Page::Keys => "Shortcuts",
            Page::About => "About",
        })
    }

    pub fn subtitle(self) -> &'static str {
        tr(match self {
            Page::Look => "Language and how the window looks",
            Page::Colors => "The window, the text and what shows behind",
            Page::Text => "The font and the spot where you type",
            Page::Typing => "Suggestions for commands and how passwords are hidden",
            Page::Welcome => "Your system at a glance when the terminal opens",
            Page::Prompt => "What appears before each command: who you are and which folder you are in",
            Page::Work => "The animations while updating, installing or downloading",
            Page::Use => "The wheel, copy and paste, and alerts",
            Page::Commands => "The help around each command",
            Page::Tabs => "What happens on opening and closing",
            Page::DropDown => "A terminal that slides from the edge of the screen",
            Page::Keys => "The keys for each action",
            Page::About => "Version, installation and defaults",
        })
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Page::Look => "window",
            Page::Colors => "palette",
            Page::Text => "text",
            Page::Typing => "cursor",
            Page::Welcome => "sparkles",
            Page::Prompt => "chevron-right",
            Page::Work => "download",
            Page::Use => "mouse",
            Page::Commands => "terminal",
            Page::Tabs => "tab",
            Page::DropDown => "dropdown",
            Page::Keys => "keyboard",
            Page::About => "info",
        }
    }
}

const DARKS: &[u32] = &[0x1a1b21, 0x000000, 0x12151c, 0x10201f, 0x231a2c, 0x2a1b1b, 0x2b2d33];
const LIGHTS: &[u32] = &[0xf6f6fa, 0xffffff, 0xfdf6e3, 0xeef4ee, 0xeaf1fb, 0xfaeef2, 0xe4e5ea];

/// For the text: white and KDE's.
const INKS: &[u32] = &[0xfcfcfc, 0xff615a, 0xf67400, 0xfdbc4b, 0x11d116, 0x1abc9c, 0x3daee9, 0xb57bd0];

const TINTS: &[u32] = &[0xff6b6b, 0xffa552, 0xf2cf5b, 0x6fcf8e, 0x5cc8c8, 0x6aa9f7, 0xb48cf2, 0xf48fb1];

fn rgb(list: &[u32]) -> Vec<Rgba> {
    list.iter().map(|&v| theme::hex(v)).collect()
}

fn pct(v: f32) -> String {
    i18n::percent(v * 100.0)
}

impl Settings {
    pub(super) fn page_content(page: Page, f: &mut Form, cfg: &mut Config, info: &Info, cmds: &mut Vec<Cmd>) -> bool {
        let before = cfg.clone();
        match page {
            Page::Look => look(f, cfg),
            Page::Colors => colors(f, cfg, info),
            Page::Text => text(f, cfg, info),
            Page::Typing => typing(f, cfg),
            Page::Welcome => welcome(f, cfg),
            Page::Prompt => prompt(f, cfg),
            Page::Work => work(f, cfg),
            Page::Use => usage(f, cfg),
            Page::Commands => commands(f, cfg),
            Page::Tabs => tabs(f, cfg),
            Page::DropDown => dropdown(f, cfg, info, cmds),
            Page::Keys => keys(f, cfg),
            Page::About => about(f, cfg, info, cmds),
        }
        *cfg != before
    }
}

fn look(f: &mut Form, cfg: &mut Config) {
    f.hint();
    let g = &mut cfg.general;
    f.section("General");
    f.choice(
        "Language",
        |l| if l == Language::Auto { "the system’s" } else { "every text in Termkyn" },
        &mut g.language,
        Language::ALL,
        Language::label,
        Art::Language,
        |c, v| c.general.language = v,
    );
    f.choice(
        "Light or dark",
        |m| match m {
            ThemeMode::Auto => "changes along with the desktop",
            ThemeMode::Light => "light background, dark text",
            ThemeMode::Dark => "dark background, light text",
        },
        &mut g.theme_mode,
        ThemeMode::ALL,
        ThemeMode::label,
        Art::Part(Part::Mode),
        |c, v| c.general.theme_mode = v,
    );
    f.toggle("Animations", "Menus and tabs fade in smoothly", &mut g.animations, Art::Part(Part::Motion), |c| {
        c.general.animations = true
    });
    f.section("The window");
    f.choice(
        "Window buttons",
        |_| "The shape and place of minimize, maximize and close",
        &mut g.window_buttons,
        WindowButtons::ALL,
        WindowButtons::label,
        Art::Buttons,
        |c, v| c.general.window_buttons = v,
    );
    let l = &mut cfg.look;
    let corner = Some(Art::Shot(Shot::Corner));
    f.slider("Window border", "How visible the outline is", &mut l.border_opacity, 0.0, 1.0, 0.05, &pct, corner);
    f.toggle(
        "Border in the accent color",
        "The window in use gets a colored outline",
        &mut l.border_accent,
        Art::Shot(Shot::Corner),
        |c| {
            c.look.border_accent = true;
            c.look.border_opacity = c.look.border_opacity.max(0.8);
        },
    );
    f.slider(
        "Window shadow",
        "How much it lifts off the desktop",
        &mut l.shadow,
        0.0,
        1.0,
        0.05,
        &pct,
        Some(Art::Shot(Shot::Shadow)),
    );
}

fn colors(f: &mut Form, cfg: &mut Config, info: &Info) {
    f.section("The window");
    f.choice(
        "Window colors",
        |_| "The background, the menus and the settings. Each one has a light and a dark version",
        &mut cfg.look.window,
        WindowColors::ALL,
        WindowColors::label,
        Art::Part(Part::Tone),
        |c, v| c.look.window = v,
    );
    let l = &mut cfg.look;
    if l.window == WindowColors::Own {
        f.colors(
            "Dark background",
            "The color when the window is dark",
            &mut l.bg_dark,
            &rgb(DARKS),
            Art::Shot(Shot::Window),
            |c| {
                c.general.theme_mode = ThemeMode::Dark;
            },
        );
        f.colors(
            "Light background",
            "The color when the window is light",
            &mut l.bg_light,
            &rgb(LIGHTS),
            Art::Shot(Shot::Window),
            |c| {
                c.general.theme_mode = ThemeMode::Light;
            },
        );
    }
    f.toggle(
        "System accent color",
        "Uses the same color as the rest of the desktop",
        &mut cfg.general.accent_from_system,
        Art::Part(Part::SystemAccent),
        |c| c.general.accent_from_system = true,
    );
    if !cfg.general.accent_from_system {
        let all: Vec<Rgba> = ACCENTS.iter().map(|&(r, g, b)| Rgba::rgb8(r, g, b)).collect();
        f.colors(
            "Accent color",
            "For selected items, buttons and marks",
            &mut cfg.general.accent,
            &all,
            Art::Accent,
            |_| {},
        );
    }
    f.section("The text");
    let mut scheme = cfg.look.scheme;
    let changed = f.choice(
        "Text colors",
        |_| "The colors programs write with. Each one has a light and a dark version",
        &mut scheme,
        Scheme::ALL,
        Scheme::label,
        Art::Shot(Shot::Colors),
        Config::pick_scheme,
    );
    if changed {
        cfg.pick_scheme(scheme);
    }
    if cfg.look.scheme == Scheme::Custom {
        own_colors(f, cfg);
    }
    f.choice(
        "Bold text",
        |b| match b {
            BoldColor::Color => "new versions, titles and whatever a program highlights stand out",
            BoldColor::Bright => "what already has a color gets its lighter version",
            BoldColor::Same => "only the letters are thicker",
        },
        &mut cfg.text.bold,
        BoldColor::ALL,
        BoldColor::label,
        Art::Shot(Shot::Bold),
        |c, v| c.text.bold = v,
    );
    let l = &mut cfg.look;
    f.toggle(
        "Keep text readable",
        "Fixes colors that barely stand out from the background",
        &mut l.readable,
        Art::Shot(Shot::Faint),
        |c| c.look.readable = true,
    );
    f.section("The background");
    f.choice(
        "Background style",
        |b| match b {
            BgStyle::Glass => "with a soft shine at the top",
            BgStyle::Acrylic => "with an even veil of the accent color",
            BgStyle::Solid => "one even color",
            BgStyle::Gradient => "goes from the accent color to the background",
        },
        &mut l.background,
        BgStyle::ALL,
        BgStyle::label,
        Art::Shot(Shot::Window),
        |c, v| c.look.background = v,
    );
    f.slider(
        "Background opacity",
        "Lower lets you see what’s behind",
        &mut l.bg_opacity,
        0.0,
        1.0,
        0.01,
        &pct,
        Some(Art::Part(Part::Opacity)),
    );
    if info.blur {
        f.toggle(
            "Blur what’s behind",
            "What shows through is blurred, so text is easier to read",
            &mut l.blur,
            Art::Part(Part::Blur),
            |c| c.look.blur = true,
        );
    }
    f.slider(
        "Space around the text",
        "The distance between the text and the edge",
        &mut l.padding,
        4.0,
        48.0,
        1.0,
        &|v| format!("{v:.0} px"),
        Some(Art::Part(Part::Padding)),
    );
}

/// One row per color of the text, with what programs use it for. What is shown and changed is the
/// one in use now, light or dark (`theme::own_inks`).
fn own_colors(f: &mut Form, cfg: &mut Config) {
    let list = rgb(INKS);
    let now = theme::own_inks(cfg, f.ui.pal.dark);
    let o = &mut cfg.own_colors;
    let mut row = |label, desc, v: &mut Rgba, ink: u8| {
        let mut c = now[usize::from(ink)];
        if f.colors(label, desc, &mut c, &list, Art::Part(Part::Ink(ink)), |_| {}) {
            *v = c;
        }
    };
    row("Text", "What has no color of its own", &mut o.text, 0);
    row("Bold", "New versions, titles and what stands out", &mut o.bold, 1);
    row("Green", "Programs, package names and what went well", &mut o.green, 3);
    row("Blue", "Folders", &mut o.blue, 5);
    row("Cyan", "Links and details", &mut o.cyan, 7);
    row("Purple", "Pictures and videos", &mut o.purple, 6);
    row("Yellow", "Warnings", &mut o.yellow, 4);
    row("Red", "Errors and compressed files", &mut o.red, 2);
}

fn text(f: &mut Form, cfg: &mut Config, info: &Info) {
    let t = &mut cfg.text;
    f.section("The font");
    let own = trf!("{} (Termkyn’s own)", termfont::OWN);
    let names: Vec<&str> = std::iter::once(own.as_str()).chain(info.fonts.iter().map(String::as_str)).collect();
    let font_of = |i: usize| if i == 0 { String::new() } else { names[i].to_string() };
    let mut idx = names.iter().skip(1).position(|n| *n == t.font).map_or(0, |i| i + 1);
    let was = idx;
    f.cards(
        "Font",
        |_| tr("The ones on this computer whose letters are all the same width"),
        &names,
        &mut idx,
        |i| {
            let font = font_of(i);
            (Art::Font, move |c: &mut Config| c.text.font = font)
        },
    );
    if idx != was {
        t.font = font_of(idx);
    }
    f.slider(
        "Text size",
        "Ctrl and the wheel change it too",
        &mut t.size,
        6.0,
        32.0,
        0.5,
        &i18n::number,
        Some(Art::Shot(Shot::Letters)),
    );
    f.slider(
        "Line spacing",
        "More air between one line and the next",
        &mut t.line_height,
        0.8,
        2.0,
        0.05,
        &pct,
        Some(Art::Shot(Shot::Lines)),
    );
    f.toggle(
        "Join symbols",
        "Symbols like =>, != and <= are drawn as one",
        &mut t.ligatures,
        Art::Shot(Shot::Ligatures),
        |c| c.text.ligatures = true,
    );
    f.section("The cursor");
    f.choice(
        "Cursor shape",
        |_| "The ones made of lines also have a thickness. Some programs change it on their own",
        &mut t.cursor,
        CursorStyle::ALL,
        CursorStyle::label,
        Art::Shot(Shot::Cursor),
        |c, v| c.text.cursor = v,
    );
    if t.cursor.has_width() {
        f.slider(
            "Cursor thickness",
            "How wide its lines are",
            &mut t.cursor_width,
            1.0,
            8.0,
            1.0,
            &|v| format!("{v:.0} px"),
            Some(Art::Shot(Shot::Thickness)),
        );
    }
    f.toggle("Blinks", "Turns on and off while you are not typing", &mut t.blink, Art::Shot(Shot::Blink), |c| {
        c.text.blink = true;
    });
    f.toggle(
        "Glides",
        "Moves from one spot to the next instead of jumping",
        &mut t.smooth_cursor,
        Art::Part(Part::Trail),
        |c| c.text.smooth_cursor = true,
    );
    f.toggle(
        "Cursor in the accent color",
        "Instead of the one that comes with the text colors",
        &mut t.cursor_accent,
        Art::Shot(Shot::AccentCursor),
        |c| c.text.cursor_accent = true,
    );
}

fn usage(f: &mut Form, cfg: &mut Config) {
    let u = &mut cfg.r#use;
    f.section("Scrolling");
    const KEEP: &[u32] = &[1_000, 10_000, 50_000, 200_000, 1_000_000];
    // A slider that moves in steps: what matters is whether it is a little, a lot or a huge amount.
    let mut at = KEEP.iter().position(|k| *k >= u.history).unwrap_or(KEEP.len() - 1) as f32;
    let was = at;
    let shown = |v: f32| KEEP.get(v.round() as usize).map_or(String::new(), |n| i18n::count(*n));
    f.slider(
        "Lines kept",
        "How far back you can scroll to see earlier text",
        &mut at,
        0.0,
        (KEEP.len() - 1) as f32,
        1.0,
        &shown,
        Some(Art::Part(Part::History)),
    );
    if at != was
        && let Some(n) = KEEP.get(at.round() as usize)
    {
        u.history = *n;
    }
    f.choice(
        "Side bar",
        |b| match b {
            SideBar::Auto => "shows while scrolling, then goes away",
            SideBar::Always => "is there all the time",
            SideBar::Never => "does not show; use the wheel or the keyboard",
        },
        &mut u.scrollbar,
        SideBar::ALL,
        SideBar::label,
        Art::Shot(Shot::Scrollbar),
        |c, v| c.r#use.scrollbar = v,
    );
    f.slider(
        "Lines per wheel step",
        "How far it moves with each step",
        &mut u.wheel_lines,
        1.0,
        12.0,
        1.0,
        &|v| format!("{v:.0}"),
        Some(Art::Part(Part::Wheel)),
    );
    f.toggle(
        "Smooth scrolling",
        "Text glides instead of jumping line by line",
        &mut u.smooth_scroll,
        Art::Shot(Shot::Gliding),
        |c| c.r#use.smooth_scroll = true,
    );
    f.section("Copy and paste");
    f.toggle(
        "Copy on select",
        "Whatever you select with the mouse is already copied",
        &mut u.copy_on_select,
        Art::Shot(Shot::Selected),
        |c| c.r#use.copy_on_select = true,
    );
    f.toggle(
        "Copy with Ctrl+C",
        "Copies if text is selected; otherwise it stops the program as usual",
        &mut u.smart_copy,
        Art::Part(Part::SmartCopy),
        |c| c.r#use.smart_copy = true,
    );
    f.toggle(
        "Warn before pasting several lines",
        "Shows what will be pasted: each line runs by itself",
        &mut u.paste_warning,
        Art::Shot(Shot::PasteAsk),
        |c| c.r#use.paste_warning = true,
    );
    f.section("Alerts");
    f.choice(
        "When a program calls",
        |b| match b {
            Bell::None => "nothing happens",
            Bell::Flash => "the window lights up for a moment",
            Bell::Mark => "the tab stays marked until you look at it",
        },
        &mut u.bell,
        Bell::ALL,
        Bell::label,
        Art::Shot(Shot::Bell),
        |c, v| c.r#use.bell = v,
    );
    f.toggle(
        "Hide the pointer while typing",
        "It returns as soon as you move the mouse",
        &mut u.hide_mouse,
        Art::Part(Part::HideMouse),
        |c| c.r#use.hide_mouse = true,
    );
}

fn typing(f: &mut Form, cfg: &mut Config) {
    let t = &mut cfg.typing;
    if t.suggest || t.mask != Mask::None {
        f.stage("Typing", Art::Shot(Shot::Typing), 116.0, demo::TYPING);
    }
    f.section("Colors");
    f.toggle(
        "Color what you type",
        "Green if the command exists and red if it doesn’t, with its options and what is in quotes apart",
        &mut t.colors,
        Art::Shot(Shot::Ink),
        |c| c.typing.colors = true,
    );
    if t.colors && cfg.look.scheme == Scheme::Mono {
        f.y += 6.0;
        f.note("With “No color” they come out gray: choose others in Colors and background › Text colors.");
        f.y += 6.0;
    }
    if (t.colors || t.suggest) && !cfg.commands.integration {
        f.y += 6.0;
        f.note("Colors and suggestions need “Recognize commands”.");
        f.toggle(
            "Recognize commands",
            "Knows where each one starts and how it ends. Applies to what you open from now on",
            &mut cfg.commands.integration,
            Art::Part(Part::Blocks),
            |c| c.commands.integration = true,
        );
    }
    f.section("Suggestions");
    f.toggle(
        "Suggest the rest",
        "As you type a command, a dimmer text shows how it might end",
        &mut t.suggest,
        Art::Shot(Shot::Ghost),
        |c| c.typing.suggest = true,
    );
    if t.suggest {
        f.toggle(
            "Programs and files too",
            "Besides what you have already used, what is installed and what is in the folder",
            &mut t.files,
            Art::Shot(Shot::GhostFile),
            |c| c.typing.files = true,
        );
        f.toggle(
            "Tab accepts it",
            "With nothing suggested, or if you press it again, it completes as always",
            &mut t.tab,
            Art::Part(Part::TabKey),
            |c| c.typing.tab = true,
        );
        f.toggle(
            "Fix typos",
            "If a command fails because it was misspelled, the next line suggests it well written",
            &mut t.fix,
            Art::Shot(Shot::Fix),
            |c| c.typing.fix = true,
        );
        f.slider(
            "How visible they are",
            "Lower means dimmer than what you type",
            &mut t.strength,
            0.2,
            0.9,
            0.05,
            &pct,
            Some(Art::Shot(Shot::GhostFaint)),
        );
        f.y += 6.0;
        f.note("→ or End also accept all of it, and Ctrl + → one word at a time. Esc hides it. They come from your history and from what is on this computer: nothing is sent anywhere.");
    }
    f.section("Passwords");
    f.choice(
        "How they are hidden",
        |m| match m {
            Mask::None => "nothing shows, not even how many letters there are",
            Mask::Symbols => "random signs that change with every key",
            Mask::Mixed => "a different shape for each letter",
            Mask::Pulse => "a line that beats with every key, without showing how many there are",
            _ => "one shape per letter",
        },
        &mut t.mask,
        Mask::ALL,
        Mask::label,
        Art::Shot(Shot::Mask),
        |c, v| c.typing.mask = v,
    );
    if t.mask == Mask::None {
        return;
    }
    f.choice(
        "Color",
        |_| "What color the shapes are",
        &mut t.mask_color,
        MaskColor::ALL,
        MaskColor::label,
        Art::Shot(Shot::MaskColor),
        |c, v| c.typing.mask_color = v,
    );
    f.toggle(
        "A padlock in front",
        "Shows that the terminal is waiting for a password",
        &mut t.lock,
        Art::Shot(Shot::Lock),
        |c| c.typing.lock = true,
    );
    f.y += 6.0;
    f.note("Nothing of the password is kept: only the keys are counted. Anyone looking at the screen can count them too, except with “Pulse” or “Nothing”.");
}

fn welcome(f: &mut Form, cfg: &mut Config) {
    let w = &mut cfg.welcome;
    if w.style != Greeting::None {
        f.stage("Welcome screen", Art::Shot(Shot::Hello), 356.0, 1.6);
    }
    f.section("What it looks like");
    f.choice(
        "Welcome screen style",
        |g| match g {
            Greeting::Cards => "the logo and the details in cards, with three gauges",
            Greeting::Classic => "the big logo and the full list",
            Greeting::Dials => "three dials: processor, memory and disk",
            Greeting::Banner => "a greeting with a landscape that changes with the time of day",
            Greeting::Ribbon => "small, so it takes up no room",
            Greeting::None => "the terminal opens empty",
        },
        &mut w.style,
        Greeting::ALL,
        Greeting::label,
        Art::Shot(Shot::Hello),
        |c, v| c.welcome.style = v,
    );
    if w.style == Greeting::None {
        return;
    }
    f.choice(
        "Logo",
        |_| "The picture next to the details",
        &mut w.logo,
        Logo::ALL,
        Logo::label,
        Art::Shot(Shot::Hello),
        |c, v| c.welcome.logo = v,
    );
    f.section("When");
    f.choice(
        "Where it appears",
        |g| match g {
            GreetIn::Window => "only in the first tab of each one",
            GreetIn::Tab => "also when opening another tab or splitting a panel",
        },
        &mut w.on,
        GreetIn::ALL,
        GreetIn::label,
        Art::Part(Part::GreetIn),
        |c, v| c.welcome.on = v,
    );
    f.toggle(
        "Live gauges",
        "While it is in view, usage refreshes every two seconds",
        &mut w.live,
        Art::Part(Part::Live),
        |c| c.welcome.live = true,
    );
}

fn prompt(f: &mut Form, cfg: &mut Config) {
    if !cfg.commands.integration {
        f.y += 14.0;
        f.note("To change the prompt, “Recognize commands” is needed.");
        f.toggle(
            "Recognize commands",
            "Knows where each one starts and how it ends. Applies to what you open from now on",
            &mut cfg.commands.integration,
            Art::Part(Part::Blocks),
            |c| c.commands.integration = true,
        );
        return;
    }
    let p = &mut cfg.prompt;
    f.stage("Prompt", Art::Shot(Shot::Prompt), 150.0, 0.0);
    f.section("What it looks like");
    f.choice(
        "Prompt style",
        |s| match s {
            PromptStyle::Own => "keeps the one you already had, untouched",
            PromptStyle::Frame => "two rows joined by a line",
            PromptStyle::Clean => "only icons and text, no backgrounds",
            PromptStyle::Arrow => "an arrow and the folder, nice and short",
            _ => "each detail with its own background color",
        },
        &mut p.style,
        PromptStyle::ALL,
        PromptStyle::label,
        Art::Shot(Shot::Prompt),
        |c, v| c.prompt.style = v,
    );
    if p.style == PromptStyle::Own {
        return;
    }
    f.choice(
        "Prompt colors",
        |c| match c {
            PromptColors::Vivid | PromptColors::Cool | PromptColors::Warm | PromptColors::Gray => {
                "comes from the text colors, so it always matches"
            }
            PromptColors::Own => "you choose the color of each part",
            _ => "has its own colors, whatever the text ones are",
        },
        &mut p.colors,
        PromptColors::ALL,
        PromptColors::label,
        Art::Shot(Shot::Prompt),
        |c, v| c.prompt.colors = v,
    );
    if p.colors == PromptColors::Own {
        prompt_colors(f, p);
    }
    f.section("What it shows");
    f.toggle(
        "Who you are",
        "Your user, and the machine name if it has one. As administrator it always shows, in red",
        &mut p.user,
        Art::Part(Part::Prompt(Bit::User)),
        |_| {},
    );
    f.toggle(
        "The git branch",
        "In folders with a git project, which one you are working on",
        &mut p.git,
        Art::Part(Part::Prompt(Bit::Git)),
        |_| {},
    );
    f.toggle(
        "The time",
        "When the previous command finished",
        &mut p.clock,
        Art::Part(Part::Prompt(Bit::Clock)),
        |_| {},
    );
    f.section("Layout");
    if crate::prompt::picks_line(p.style) {
        f.toggle(
            "Type on the row below",
            "Leaves the full width for the command",
            &mut p.own_line,
            Art::Part(Part::Prompt(Bit::Below)),
            |_| {},
        );
    }
    f.toggle(
        "Space between commands",
        "An empty row between one and the next",
        &mut p.space,
        Art::Part(Part::Prompt(Bit::Gap)),
        |_| {},
    );
}

/// One row per part, with its color.
fn prompt_colors(f: &mut Form, p: &mut crate::config::Prompt) {
    let list = rgb(TINTS);
    let mut row = |label, desc, v: &mut Rgba, glyph| {
        f.colors(label, desc, v, &list, Art::Part(Part::PromptColor(glyph)), |_| {});
    };
    row("User color", "Your user and the machine name", &mut p.user_color, "user");
    row("Folder color", "Where you are", &mut p.folder_color, "folder");
    row("Branch color", "The git branch of the project", &mut p.git_color, "branch");
    row("Python color", "The environment, when one is active", &mut p.env_color, "code");
    row("Time color", "When the previous command finished", &mut p.clock_color, "clock");
}

fn work(f: &mut Form, cfg: &mut Config) {
    let w = &mut cfg.work;
    if w.card {
        f.stage("Progress", Art::Shot(Shot::Work), 190.0, demo::WORK);
    }
    f.section("How it looks");
    f.toggle(
        "Show progress",
        "How far along it is and how long is left when updating the system, installing, downloading, copying or building",
        &mut w.card,
        Art::Shot(Shot::Work),
        |c| c.work.card = true,
    );
    if !w.card {
        return;
    }
    f.choice(
        "Animation",
        |_| "It moves along with the work. With “Surprise”, you get a different one each time",
        &mut w.effect,
        Effect::ALL,
        Effect::label,
        Art::Part(Part::Effect),
        |c, v| c.work.effect = v,
    );
    f.choice(
        "Position",
        |v| match v {
            WorkAt::Text => "Animates the very bar the program draws. Copying still gives you its text",
            _ => "A card. It turns see-through under the mouse, so you can read what it covers",
        },
        &mut w.at,
        WorkAt::ALL,
        WorkAt::label,
        Art::Shot(Shot::Work),
        |c, v| c.work.at = v,
    );
    f.choice(
        "When it finishes well",
        |_| "If something goes wrong, it turns red",
        &mut w.finish,
        Finish::ALL,
        Finish::label,
        Art::Part(Part::Finish),
        |c, v| c.work.finish = v,
    );
    f.y += 6.0;
    f.note("It recognizes dnf, apt, pacman, zypper, flatpak, snap, brew, pip, npm, cargo, git, docker, wget, curl, rsync and many more. Also any program that tells the terminal how far along it is.");
}

fn commands(f: &mut Form, cfg: &mut Config) {
    let k = &mut cfg.commands;
    f.section("Helpers");
    f.toggle(
        "Recognize commands",
        "Knows where each one starts and how it ends. Applies to what you open from now on",
        &mut k.integration,
        Art::Part(Part::Blocks),
        |c| c.commands.integration = true,
    );
    if k.integration {
        f.toggle(
            "Marks on the side",
            "One mark per command: red if it failed, with the time it took",
            &mut k.marks,
            Art::Shot(Shot::Marks),
            |c| c.commands.marks = true,
        );
        f.toggle(
            "Buttons for each command",
            "With the mouse over the command: copy its output or run it again",
            &mut k.toolbar,
            Art::Shot(Shot::Toolbar),
            |c| c.commands.toolbar = true,
        );
        f.toggle(
            "Notify when it finishes",
            "If a long command finishes while you are in another window",
            &mut k.notify,
            Art::Part(Part::Notify),
            |c| c.commands.notify = true,
        );
        if k.notify {
            let secs = |v: f32| {
                if v < 60.0 {
                    trf!("{} s", format!("{v:.0}"))
                } else {
                    trf!("{} min", i18n::number((v / 6.0).round() / 10.0))
                }
            };
            f.slider(
                "What counts as long",
                "Shorter ones don’t notify",
                &mut k.notify_secs,
                3.0,
                120.0,
                1.0,
                &secs,
                Some(Art::Part(Part::Delay)),
            );
        }
    }
    f.section("Caution");
    f.toggle(
        "Color when you need to be careful",
        "The bar turns red as administrator and orange on another computer",
        &mut k.remote_color,
        Art::Shot(Shot::Root),
        |c| c.commands.remote_color = true,
    );
}

fn tabs(f: &mut Form, cfg: &mut Config) {
    let t = &mut cfg.tabs;
    f.section("On opening");
    f.choice(
        "Where new ones open",
        |o| match o {
            OpenWith::Home => "always in your home folder",
            OpenWith::Same => "where you were",
        },
        &mut t.open_in,
        OpenWith::ALL,
        OpenWith::label,
        Art::Part(Part::OpenIn),
        |c, v| c.tabs.open_in = v,
    );
    f.toggle(
        "Reopen the tabs",
        "On start, the same ones as last time in the same folders",
        &mut t.restore,
        Art::Part(Part::Restore),
        |c| c.tabs.restore = true,
    );
    f.section("Panes and closing");
    f.toggle(
        "Dim the other panes a little",
        "So you see at once which one you are typing in",
        &mut t.dim,
        Art::Shot(Shot::Split),
        |c| c.tabs.dim = true,
    );
    f.toggle("Ask before closing", "Only if something is running", &mut t.confirm, Art::Shot(Shot::CloseAsk), |c| {
        c.tabs.confirm = true
    });
}

/// What shows and hides the drop-down.
pub const DROP_COMMAND: &str = "termkyn --dropdown";

fn dropdown(f: &mut Form, cfg: &mut Config, info: &Info, cmds: &mut Vec<Cmd>) {
    f.y += 14.0;
    f.note("A terminal always at hand: one key brings it down from the edge, and the same key hides it with everything it had open.");
    f.section("How to use it");
    if f.button(
        "Give it a key",
        "In your desktop’s keyboard shortcuts, add a new one with this command",
        "Copy the command",
        Art::Glyph("keyboard"),
    ) {
        cmds.push(Cmd::Copy { text: DROP_COMMAND.into(), primary: false });
    }
    if f.button("Try it", "It shows up now; the same button hides it", "Show", Art::Glyph("dropdown")) {
        cmds.push(Cmd::DropDown);
    }
    let d = &mut cfg.dropdown;
    f.section("What it looks like");
    if info.dropdown {
        f.choice(
            "Where it comes from",
            |_| "The screen edge it sticks to",
            &mut d.edge,
            Edge::ALL,
            Edge::label,
            Art::Part(Part::DropEdge),
            |c, v| c.dropdown.edge = v,
        );
    }
    f.slider(
        "Width",
        "How much of the screen it takes side to side",
        &mut d.width,
        0.3,
        1.0,
        0.05,
        &pct,
        Some(Art::Part(Part::DropWidth)),
    );
    f.slider(
        "Height",
        "How much it takes top to bottom",
        &mut d.height,
        0.2,
        1.0,
        0.05,
        &pct,
        Some(Art::Part(Part::DropHeight)),
    );
    f.toggle(
        "Hide when you leave",
        "It goes away by itself when you switch to another window",
        &mut d.hide_on_blur,
        Art::Part(Part::DropHide),
        |c| c.dropdown.hide_on_blur = true,
    );
}

fn keys(f: &mut Form, cfg: &mut Config) {
    f.y += 14.0;
    f.note("Click a shortcut and press the new keys. Backspace removes it and Escape leaves it as it was.");
    f.y += 4.0;
    let map = Keymap::new(cfg);
    for &a in Action::ALL {
        f.shortcut(a, &map, cfg);
    }
    f.y += 8.0;
    if f.button("Default shortcuts", "Puts them all back as they came", "Reset", Art::Glyph("restart")) {
        cfg.keys.clear();
        *f.keys_ui = KeysUi::default();
        f.ui.changed = true;
    }
}

fn about(f: &mut Form, cfg: &mut Config, info: &Info, cmds: &mut Vec<Cmd>) {
    f.brand();
    f.section("On this computer");
    let (d, b) = if info.installed {
        ("It’s there: open it from the menu like any application", "Remove it")
    } else {
        ("Copies it to your folder and adds it to the menu", "Install")
    };
    // With a copy from before, that is the one the menu opens: it has to be possible to remove it.
    if (info.installed || !info.flatpak) && f.button("Application menu", d, b, Art::Glyph("download")) {
        cmds.push(if info.installed { Cmd::Uninstall } else { Cmd::Install });
    }
    if info.main {
        f.button("Main terminal", "It’s already the one the desktop opens", "Done", Art::Glyph("terminal"));
    } else if f.button(
        "Main terminal",
        "Let the desktop open Termkyn whenever a terminal is needed",
        "Use Termkyn",
        Art::Glyph("terminal"),
    ) {
        cmds.push(Cmd::MainTerminal);
    }
    f.section("The configuration");
    if f.button("Configuration file", "Everything in this window, in a text file", "Open", Art::Glyph("document")) {
        cmds.push(Cmd::Open(Config::path().display().to_string()));
    }
    let b = if *f.sure { "Yes, reset" } else { "Reset" };
    if f.button("Factory settings", "Puts everything back as it came, shortcuts included", b, Art::Glyph("restart")) {
        if std::mem::take(f.sure) {
            // Not the language: that would mean suddenly finding yourself with another one.
            let language = cfg.general.language;
            *cfg = Config::factory();
            cfg.general.language = language;
            f.ui.changed = true;
        } else {
            *f.sure = true;
        }
    }
}
