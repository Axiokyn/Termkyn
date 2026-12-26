//! Configuration in TOML. Everything has a default value, so a partial or old file
//! still works.

use crate::color::Rgba;
use crate::theme::hex;
use crate::trf;
use crate::xdg;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use termkyn_vt::term::CursorShape;

/// Enum of options with a stable name for the file and a label for the interface (it goes
/// through `tr`: written in English, and `texts.txt` has the translations).
macro_rules! choice_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident => $label:expr),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$vm])* $var),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn label(self) -> &'static str {
                crate::i18n::tr(match self { $($name::$var => $label),+ })
            }
        }
    };
}

choice_enum!(
    /// The interface language. `Auto`: the system's. Each one under its own name, which is how
    /// whoever speaks it looks for it.
    Language {
        Auto => "Automatic",
        Es => "Español",
        En => "English",
        Pt => "Português",
        Fr => "Français",
        De => "Deutsch",
        It => "Italiano",
    }
);
choice_enum!(ThemeMode { Auto => "Same as the system", Light => "Light", Dark => "Dark" });
choice_enum!(
    /// The window buttons, with the names of where everybody knows them from.
    WindowButtons {
        Block => "Windows",
        Lights => "macOS",
        Stroke => "KDE Plasma",
        Chip => "GNOME",
    }
);
choice_enum!(BgStyle { Glass => "Glass", Acrylic => "Acrylic", Solid => "Solid", Gradient => "Gradient" });
choice_enum!(
    /// The color of the window: its background, the menus and the settings.
    WindowColors {
        /// The background that comes with the text colors.
        Text => "Same as the text",
        Breeze => "Breeze",
        Contrast => "Contrast",
        Graphite => "Graphite",
        Night => "Night",
        Frost => "Frost",
        Ocean => "Ocean",
        Forest => "Forest",
        Grape => "Grape",
        Earth => "Earth",
        Own => "Your own",
    }
);
choice_enum!(
    /// The colors programs write with.
    Scheme {
        Bright => "Bright",
        /// KDE's, the ones in Konsole.
        Breeze => "Breeze",
        Own => "Termkyn",
        Night => "Night",
        Pastel => "Pastel",
        Frost => "Frost",
        Earth => "Earth",
        Neon => "Neon",
        Sun => "Solar",
        Mono => "No color",
        /// The ones in `OwnColors`.
        Custom => "Your own",
    }
);
choice_enum!(
    /// What bold text gets besides thicker letters.
    BoldColor {
        /// What has no color of its own gets one, like in Konsole.
        Color => "In color",
        /// The colors get their lighter version.
        Bright => "Brighter",
        Same => "Same as the text",
    }
);
choice_enum!(
    /// The text cursor.
    CursorStyle {
        Block => "Block",
        Rounded => "Rounded",
        Half => "Half block",
        Outline => "Outline",
        Corners => "Corners",
        Bar => "Bar",
        Underline => "Line",
    }
);

impl CursorStyle {
    /// Whether it is made of lines, so it has a thickness to choose.
    pub fn has_width(self) -> bool {
        matches!(self, Self::Outline | Self::Corners | Self::Bar | Self::Underline)
    }

    /// The one to draw when the program running asked for `shape`: the chosen one if it is a
    /// variant of the same thing, the plain one otherwise.
    pub fn asked(self, shape: Option<CursorShape>) -> CursorStyle {
        match (shape, self) {
            (None, own) => own,
            (Some(CursorShape::Bar), _) => Self::Bar,
            (Some(CursorShape::Underline), _) => Self::Underline,
            (Some(CursorShape::Block), Self::Bar | Self::Underline) => Self::Block,
            (Some(CursorShape::Block), own) => own,
        }
    }
}
choice_enum!(Bell { None => "Nothing", Flash => "A flash", Mark => "Mark the tab" });
choice_enum!(OpenWith { Home => "Home", Same => "Same folder" });
choice_enum!(Edge { Top => "Top", Bottom => "Bottom" });
choice_enum!(SideBar { Auto => "While moving", Always => "Always", Never => "Never" });

choice_enum!(
    /// How a new window greets you.
    Greeting {
        Cards => "Cards",
        Classic => "Classic",
        Dials => "Gauges",
        Banner => "Banner",
        Ribbon => "Ribbon",
        None => "Nothing",
    }
);
choice_enum!(Logo { System => "Your system’s", Tux => "Tux", Own => "Termkyn" });
choice_enum!(GreetIn { Window => "Each window", Tab => "Each tab" });
choice_enum!(
    /// What goes before the place where you type.
    PromptStyle {
        Own => "Yours",
        Ribbon => "Ribbons",
        Bubbles => "Bubbles",
        Slant => "Slanted",
        Flame => "Flames",
        Pixels => "Pixels",
        Capsule => "Capsule",
        Frame => "Frame",
        Clean => "Clean",
        Arrow => "Arrow",
    }
);
choice_enum!(
    /// The first ones come from the text colors; the rest have their own.
    PromptColors {
        Vivid => "Vivid",
        Cool => "Cool",
        Warm => "Warm",
        Gray => "Muted",
        Ocean => "Ocean",
        Sunset => "Sunset",
        Forest => "Forest",
        Pastel => "Pastel",
        Neon => "Neon",
        Fire => "Fire",
        Grape => "Grape",
        Rainbow => "Rainbow",
        Own => "Your own",
    }
);
choice_enum!(
    /// The animation of an update or a download.
    Effect {
        Water => "Water",
        Rocket => "Rocket",
        Train => "Train",
        Blocks => "Blocks",
        Muncher => "Muncher",
        Cat => "Cat",
        Plant => "Plant",
        Boxes => "Boxes",
        Snake => "Snake",
        Comet => "Comet",
        Equalizer => "Equalizer",
        Rain => "Letter rain",
        Ring => "Ring",
        Plain => "Bar",
        Surprise => "Surprise",
    }
);
choice_enum!(Finish { Confetti => "Confetti", Check => "Check mark", None => "Nothing" });
choice_enum!(WorkAt { Text => "In the text", Right => "Top right", Center => "Top center", Low => "Bottom right" });
choice_enum!(
    /// What covers a password while it is typed.
    Mask {
        None => "Nothing",
        Dots => "Dots",
        Tiny => "Small dots",
        Rings => "Rings",
        Asterisks => "Asterisks",
        Squares => "Squares",
        Diamonds => "Diamonds",
        Bars => "Bars",
        Dashes => "Dashes",
        Stars => "Stars",
        Hearts => "Hearts",
        Moons => "Moons",
        Flowers => "Flowers",
        Drops => "Drops",
        Bolts => "Lightning",
        Paws => "Paw prints",
        Cats => "Kittens",
        Symbols => "Symbols",
        Mixed => "Mix",
        Pulse => "Pulse",
    }
);
choice_enum!(MaskColor { Text => "Same as the text", Accent => "Accent", Blend => "Gradient", Rainbow => "Rainbow" });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Language,
    pub theme_mode: ThemeMode,
    pub accent_from_system: bool,
    pub accent: Rgba,
    pub window_buttons: WindowButtons,
    pub animations: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            language: Language::Auto,
            theme_mode: ThemeMode::Auto,
            accent_from_system: true,
            accent: Rgba::rgb8(0x3d, 0x8b, 0xfd),
            window_buttons: WindowButtons::Block,
            animations: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub background: BgStyle,
    pub window: WindowColors,
    /// The background with `WindowColors::Own`.
    pub bg_dark: Rgba,
    pub bg_light: Rgba,
    pub bg_opacity: f32,
    pub blur: bool,
    pub border_opacity: f32,
    pub border_accent: bool,
    pub shadow: f32,
    pub scheme: Scheme,
    /// Shifts the colors that can hardly be told apart from the background.
    pub readable: bool,
    /// Space between the edge and the text.
    pub padding: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            background: BgStyle::Glass,
            window: WindowColors::Text,
            bg_dark: Rgba::rgb8(0x1a, 0x1b, 0x21),
            bg_light: Rgba::rgb8(0xf6, 0xf6, 0xfa),
            bg_opacity: 1.0,
            blur: true,
            border_opacity: 0.35,
            border_accent: false,
            shadow: 0.6,
            scheme: Scheme::Own,
            readable: false,
            padding: 12.0,
        }
    }
}

/// The text colors with `Scheme::Custom`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnColors {
    /// The ones it started from: the background and the grays are still theirs.
    pub base: Scheme,
    pub text: Rgba,
    pub bold: Rgba,
    pub red: Rgba,
    pub green: Rgba,
    pub yellow: Rgba,
    pub blue: Rgba,
    pub purple: Rgba,
    pub cyan: Rgba,
}

impl Default for OwnColors {
    fn default() -> Self {
        OwnColors::of(Scheme::Bright, true)
    }
}

impl OwnColors {
    /// Text, bold and the six colors in the order of the terminal.
    pub fn inks(&self) -> [Rgba; 8] {
        [self.text, self.bold, self.red, self.green, self.yellow, self.blue, self.purple, self.cyan]
    }

    /// The ones of a scheme, to change them from there.
    pub fn of(base: Scheme, dark: bool) -> OwnColors {
        let (c, bold) = crate::theme::colors(base, dark);
        OwnColors {
            base,
            text: hex(c.fg),
            bold: hex(bold),
            red: hex(c.c[1]),
            green: hex(c.c[2]),
            yellow: hex(c.c[3]),
            blue: hex(c.c[4]),
            purple: hex(c.c[5]),
            cyan: hex(c.c[6]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    /// Empty: the one that comes with Termkyn.
    pub font: String,
    pub size: f32,
    /// Row height (1 = the font's).
    pub line_height: f32,
    pub ligatures: bool,
    pub bold: BoldColor,
    pub cursor: CursorStyle,
    /// How thick the cursors made of lines are, in points.
    pub cursor_width: f32,
    pub blink: bool,
    /// The cursor slides instead of jumping.
    pub smooth_cursor: bool,
    pub cursor_accent: bool,
}

impl Default for Text {
    fn default() -> Self {
        Text {
            font: String::new(),
            size: 12.0,
            line_height: 1.0,
            ligatures: false,
            // The only one that comes on for an old file too: it was asked for.
            bold: BoldColor::Color,
            cursor: CursorStyle::Block,
            cursor_width: 2.0,
            blink: false,
            smooth_cursor: false,
            cursor_accent: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Use {
    /// How many lines of history are kept.
    pub history: u32,
    pub scrollbar: SideBar,
    /// How many rows each wheel notch scrolls.
    pub wheel_lines: f32,
    pub smooth_scroll: bool,
    pub copy_on_select: bool,
    /// Ctrl+C copies if something is selected.
    pub smart_copy: bool,
    /// Warns before pasting several lines.
    pub paste_warning: bool,
    pub bell: Bell,
    /// Hides the pointer while typing.
    pub hide_mouse: bool,
    /// Program it opens with (empty: the user's).
    pub shell: String,
}

impl Default for Use {
    fn default() -> Self {
        Use {
            history: 10_000,
            scrollbar: SideBar::Auto,
            wheel_lines: 3.0,
            smooth_scroll: false,
            copy_on_select: false,
            smart_copy: false,
            paste_warning: true,
            bell: Bell::Mark,
            hide_mouse: false,
            shell: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commands {
    /// Sets up the shell to know where each command starts and how it ends.
    pub integration: bool,
    /// Mark for each command at the side.
    pub marks: bool,
    /// The buttons of the command under the pointer.
    pub toolbar: bool,
    /// Notification when a long one finishes while you are on something else.
    pub notify: bool,
    pub notify_secs: f32,
    /// The window changes color as administrator or on another machine.
    pub remote_color: bool,
}

impl Default for Commands {
    fn default() -> Self {
        Commands {
            integration: true,
            marks: false,
            toolbar: false,
            notify: false,
            notify_secs: 10.0,
            remote_color: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    pub open_in: OpenWith,
    /// Dims unfocused panes a little.
    pub dim: bool,
    /// Reopens the tabs from last time.
    pub restore: bool,
    /// Asks before closing something that is working.
    pub confirm: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs { open_in: OpenWith::Same, dim: false, restore: false, confirm: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DropDown {
    pub edge: Edge,
    /// Fractions of the screen.
    pub width: f32,
    pub height: f32,
    /// Hides when another window is clicked.
    pub hide_on_blur: bool,
}

impl Default for DropDown {
    fn default() -> Self {
        DropDown { edge: Edge::Top, width: 0.7, height: 0.5, hide_on_blur: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Welcome {
    pub style: Greeting,
    pub logo: Logo,
    pub on: GreetIn,
    /// The machine's usage keeps changing while it is in view.
    pub live: bool,
}

impl Default for Welcome {
    fn default() -> Self {
        Welcome { style: Greeting::None, logo: Logo::System, on: GreetIn::Window, live: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prompt {
    pub style: PromptStyle,
    pub colors: PromptColors,
    /// Who and on which machine.
    pub user: bool,
    /// The folder's git branch.
    pub git: bool,
    pub clock: bool,
    /// What you type goes on the row below.
    pub own_line: bool,
    /// An empty row between one command and the next.
    pub space: bool,
    /// The color of each part, with `PromptColors::Own`.
    pub user_color: Rgba,
    pub folder_color: Rgba,
    pub git_color: Rgba,
    pub env_color: Rgba,
    pub clock_color: Rgba,
}

impl Default for Prompt {
    fn default() -> Self {
        Prompt {
            style: PromptStyle::Own,
            colors: PromptColors::Vivid,
            user: true,
            git: true,
            clock: false,
            own_line: false,
            space: false,
            user_color: hex(0xb48cf2),
            folder_color: hex(0x6aa9f7),
            git_color: hex(0x6fcf8e),
            env_color: hex(0xf2cf5b),
            clock_color: hex(0x5cc8c8),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    /// Show what is left of an update or a download, and where.
    pub card: bool,
    pub effect: Effect,
    pub at: WorkAt,
    pub finish: Finish,
}

impl Default for Work {
    fn default() -> Self {
        Work { card: false, effect: Effect::Water, at: WorkAt::Text, finish: Finish::Confetti }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typing {
    /// Colors for what is typed: the command, whether it exists, the options, the quotes.
    pub colors: bool,
    /// Show, dimmer, how the command could go on.
    pub suggest: bool,
    /// Also with the programs and the files in the folder.
    pub files: bool,
    /// Tab accepts it. Without one in view, it is the shell's.
    pub tab: bool,
    /// After a command that failed because of a typo, suggest it well written.
    pub fix: bool,
    /// How noticeable it is, from 0 to 1.
    pub strength: f32,
    pub mask: Mask,
    pub mask_color: MaskColor,
    /// A padlock in front.
    pub lock: bool,
}

impl Default for Typing {
    fn default() -> Self {
        Typing {
            colors: true,
            suggest: false,
            files: true,
            tab: true,
            fix: true,
            strength: 0.45,
            mask: Mask::None,
            mask_color: MaskColor::Accent,
            lock: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub own_colors: OwnColors,
    pub text: Text,
    pub r#use: Use,
    pub commands: Commands,
    pub tabs: Tabs,
    pub dropdown: DropDown,
    pub welcome: Welcome,
    pub prompt: Prompt,
    /// Updates and downloads.
    pub work: Work,
    /// Suggestions and passwords.
    pub typing: Typing,
    /// Only the shortcuts that were changed (empty: no shortcut).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, String>,
}

impl Config {
    pub fn dir() -> PathBuf {
        xdg::config_home().join("termkyn")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.toml")
    }

    /// How it comes the first time (and when it is reset). Not the same as `default`, which is the
    /// value of an option missing from the file: there, nothing new gets turned on for anyone.
    pub fn factory() -> Config {
        let mut c = Config::default();
        c.general.theme_mode = ThemeMode::Dark;
        c.look.background = BgStyle::Solid;
        c.look.scheme = Scheme::Bright;
        c.text.ligatures = true;
        c.r#use.smart_copy = true;
        c.r#use.smooth_scroll = true;
        c.r#use.hide_mouse = true;
        let k = &mut c.commands;
        (k.marks, k.toolbar, k.notify, k.remote_color) = (true, true, true, true);
        c.tabs.dim = true;
        c.dropdown.hide_on_blur = true;
        c.welcome.style = Greeting::Classic;
        c.prompt.style = PromptStyle::Ribbon;
        (c.prompt.git, c.prompt.clock) = (false, true);
        (c.work.card, c.work.effect, c.work.finish) = (true, Effect::Blocks, Finish::Check);
        (c.typing.suggest, c.typing.mask) = (true, Mask::Dots);
        c
    }

    /// The factory one, with Dokyn's look if it is present: both look the same from the start.
    pub fn first_time(dokyn: &Path) -> Config {
        let mut c = Config::factory();
        let Some(t) = std::fs::read_to_string(dokyn).ok().and_then(|s| s.parse::<toml::Table>().ok()) else {
            return c;
        };
        // Each value separately: one that is not understood does not ruin the others.
        fn take<T: serde::de::DeserializeOwned>(t: &toml::Table, group: &str, key: &str, to: &mut T) {
            if let Some(v) = t.get(group).and_then(|g| g.get(key)).and_then(|v| v.clone().try_into().ok()) {
                *to = v;
            }
        }
        let g = &mut c.general;
        take(&t, "general", "language", &mut g.language);
        take(&t, "general", "theme_mode", &mut g.theme_mode);
        take(&t, "general", "accent_from_system", &mut g.accent_from_system);
        take(&t, "general", "accent", &mut g.accent);
        take(&t, "general", "window_buttons", &mut g.window_buttons);
        let l = &mut c.look;
        take(&t, "look", "background", &mut l.background);
        take(&t, "look", "border_opacity", &mut l.border_opacity);
        take(&t, "look", "border_accent", &mut l.border_accent);
        take(&t, "look", "shadow", &mut l.shadow);
        c.sanitize();
        c
    }

    fn parse(text: &str) -> Result<Config, toml::de::Error> {
        let mut c: Config = toml::from_str(text)?;
        // Two toggles that are now one more option among several.
        if (text.contains("bg_from_scheme") || text.contains("bold_bright"))
            && let Ok(t) = text.parse::<toml::Table>()
        {
            let at = |group: &str, key: &str| t.get(group).and_then(|g| g.get(key));
            if at("look", "bg_from_scheme").and_then(|v| v.as_bool()) == Some(false) && at("look", "window").is_none() {
                c.look.window = WindowColors::Own;
            }
            if at("text", "bold_bright").and_then(|v| v.as_bool()) == Some(true) && at("text", "bold").is_none() {
                c.text.bold = BoldColor::Bright;
            }
        }
        c.sanitize();
        Ok(c)
    }

    /// Chooses the text colors. The first time, your own start from the ones there were.
    pub fn pick_scheme(&mut self, to: Scheme) {
        if to == Scheme::Custom && self.look.scheme != to && self.own_colors == OwnColors::default() {
            self.own_colors = OwnColors::of(self.look.scheme, true);
        }
        self.look.scheme = to;
    }

    /// Reads the configuration without touching the file (when it changes from outside).
    pub fn read(path: &Path) -> Result<Config, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::factory()),
            Err(e) => return Err(trf!("Could not read {}: {}", path.display(), e)),
        };
        Config::parse(&text).map_err(|e| trf!("There is an error in {}: {}", path.display(), e))
    }

    /// Reads the configuration at startup. If the file is broken, moves it aside to `.bad` and uses
    /// the factory values. The `bool` tells whether it already existed.
    pub fn load_from(path: &Path, dokyn: &Path) -> (Config, Option<String>, bool) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Config::parse(&text) {
                Ok(c) => (c, None, true),
                Err(e) => {
                    let bad = path.with_extension("toml.bad");
                    let _ = std::fs::rename(path, &bad);
                    let msg = trf!("The configuration had an error and was set aside as {}: {}", bad.display(), e);
                    (Config::factory(), Some(msg), true)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::first_time(dokyn), None, false),
            Err(e) => (Config::factory(), Some(trf!("Could not read {}: {}", path.display(), e)), true),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        xdg::write_atomic(path, self.to_text()?.as_bytes())
    }

    /// The file. TOML stores numbers with more precision than they have here and they came out as
    /// `0.3499999940395355`: they are written the way one would by hand.
    fn to_text(&self) -> Result<String, String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let short = |line: &str| {
            let (key, v) = line.split_once(" = ").filter(|(_, v)| v.contains('.'))?;
            Some(format!("{key} = {:?}\n", v.parse::<f64>().ok()? as f32))
        };
        Ok(text.lines().map(|l| short(l).unwrap_or_else(|| format!("{l}\n"))).collect())
    }

    /// What can be shown live while a slider is dragged. What is lost when making it
    /// smaller (the saved lines) and what forces the window to be removed and put back (the
    /// size of the drop-down) wait until it is released.
    pub fn while_dragging(&self, now: &Config) -> Config {
        let mut c = self.clone();
        c.r#use.history = now.r#use.history;
        (c.dropdown.width, c.dropdown.height) = (now.dropdown.width, now.dropdown.height);
        c
    }

    /// Brings the numbers into ranges the drawing supports.
    pub fn sanitize(&mut self) {
        fn fit(v: &mut f32, def: f32, min: f32, max: f32) {
            *v = if v.is_finite() { *v } else { def }.clamp(min, max);
        }
        // There is nothing under your own but one of the others.
        if self.own_colors.base == Scheme::Custom {
            self.own_colors.base = Scheme::Bright;
        }
        let l = &mut self.look;
        fit(&mut l.bg_opacity, 0.94, 0.0, 1.0);
        fit(&mut l.border_opacity, 0.35, 0.0, 1.0);
        fit(&mut l.shadow, 0.6, 0.0, 1.0);
        fit(&mut l.padding, 12.0, 4.0, 48.0);
        let t = &mut self.text;
        fit(&mut t.size, 12.0, 6.0, 48.0);
        fit(&mut t.line_height, 1.0, 0.8, 2.0);
        fit(&mut t.cursor_width, 2.0, 1.0, 8.0);
        let u = &mut self.r#use;
        u.history = u.history.min(1_000_000);
        fit(&mut u.wheel_lines, 3.0, 1.0, 12.0);
        fit(&mut self.commands.notify_secs, 10.0, 3.0, 600.0);
        fit(&mut self.typing.strength, 0.45, 0.2, 0.9);
        let d = &mut self.dropdown;
        fit(&mut d.width, 0.7, 0.3, 1.0);
        fit(&mut d.height, 0.5, 0.2, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("termkyn-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip_and_partial() {
        let mut c = Config::factory();
        c.text.font = "Hack".into();
        c.keys.insert("tab.new".into(), "ctrl+t".into());
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        // What is missing from an old file turns nothing on, and what no longer exists does no harm.
        let c: Config = toml::from_str("[text]\nsize = 20.0\n[commands]\nsticky = true\n").unwrap();
        assert_eq!((c.text.size, c.text.ligatures, c.commands.marks), (20.0, false, false));
    }

    /// How it comes the first time: a file like this, whole, is the same as having none.
    #[test]
    fn factory_settings() {
        let text = r##"
[general]
language = "auto"
theme_mode = "dark"
accent_from_system = true
accent = "#3d8bfd"
window_buttons = "block"
animations = true
[look]
background = "solid"
window = "text"
bg_dark = "#1a1b21"
bg_light = "#f6f6fa"
bg_opacity = 1.0
blur = true
border_opacity = 0.35
border_accent = false
shadow = 0.6
scheme = "bright"
readable = false
padding = 12.0
[own_colors]
base = "bright"
text = "#cacaca"
bold = "#5da9f6"
red = "#ff615a"
green = "#b1e969"
yellow = "#ebd99c"
blue = "#5da9f6"
purple = "#e86aff"
cyan = "#82fff7"
[text]
font = ""
size = 12.0
line_height = 1.0
ligatures = true
bold = "color"
cursor = "block"
cursor_width = 2.0
blink = false
smooth_cursor = false
cursor_accent = false
[use]
history = 10000
scrollbar = "auto"
wheel_lines = 3.0
smooth_scroll = true
copy_on_select = false
smart_copy = true
paste_warning = true
bell = "mark"
hide_mouse = true
shell = ""
[commands]
integration = true
marks = true
toolbar = true
notify = true
notify_secs = 10.0
remote_color = true
[tabs]
open_in = "same"
dim = true
restore = false
confirm = true
[dropdown]
edge = "top"
width = 0.7
height = 0.5
hide_on_blur = true
[welcome]
style = "classic"
logo = "system"
on = "window"
live = false
[prompt]
style = "ribbon"
colors = "vivid"
user = true
git = false
clock = true
own_line = false
space = false
user_color = "#b48cf2"
folder_color = "#6aa9f7"
git_color = "#6fcf8e"
env_color = "#f2cf5b"
clock_color = "#5cc8c8"
[work]
card = true
effect = "blocks"
at = "text"
finish = "check"
[typing]
colors = true
suggest = true
files = true
tab = true
fix = true
strength = 0.45
mask = "dots"
mask_color = "accent"
lock = true
"##;
        let c: Config = toml::from_str(text).unwrap();
        assert_eq!(c, Config::factory());
        // And no option is missing from the list above.
        let keys = |t: &str| t.lines().filter(|l| l.contains(" = ")).count();
        assert_eq!(keys(text), keys(&toml::to_string_pretty(&c).unwrap()));
    }

    /// The two toggles there used to be are kept as the option they became.
    #[test]
    fn old_toggles() {
        let c = Config::parse("[look]\nbg_from_scheme = false\n[text]\nbold_bright = true\n").unwrap();
        assert_eq!((c.look.window, c.text.bold), (WindowColors::Own, BoldColor::Bright));
        let c = Config::parse("[look]\nbg_from_scheme = true\n[text]\nbold_bright = false\n").unwrap();
        assert_eq!((c.look.window, c.text.bold), (WindowColors::Text, BoldColor::Color));
        // What was chosen later wins.
        let t = "[look]\nbg_from_scheme = false\nwindow = \"contrast\"\n[text]\nbold_bright = true\nbold = \"same\"\n";
        let c = Config::parse(t).unwrap();
        assert_eq!((c.look.window, c.text.bold), (WindowColors::Contrast, BoldColor::Same));
    }

    /// Your own colors start from the ones there were, once: changing back and forth keeps them.
    #[test]
    fn own_colors_start_from_the_chosen_ones() {
        let mut c = Config::factory();
        c.pick_scheme(Scheme::Neon);
        c.pick_scheme(Scheme::Custom);
        assert_eq!(c.own_colors, OwnColors::of(Scheme::Neon, true));
        c.own_colors.green = Rgba::WHITE;
        c.pick_scheme(Scheme::Sun);
        c.pick_scheme(Scheme::Custom);
        assert_eq!((c.own_colors.base, c.own_colors.green), (Scheme::Neon, Rgba::WHITE));
        c.own_colors.base = Scheme::Custom;
        c.sanitize();
        assert_eq!(c.own_colors.base, Scheme::Bright);
    }

    #[test]
    fn the_first_time_it_looks_like_dokyn() {
        let d = dir("first");
        let p = d.join("dokyn.toml");
        let t = "[general]\naccent = \"#8e5cf6\"\naccent_from_system = false\nwindow_buttons = \"lights\"\n\
                 theme_mode = \"whatever\"\n[look]\nbackground = \"acrylic\"\nborder_opacity = 0.2\n";
        std::fs::write(&p, t).unwrap();
        let c = Config::first_time(&p);
        assert_eq!((c.general.accent.to_hex().as_str(), c.general.accent_from_system), ("#8e5cf6", false));
        assert_eq!((c.general.window_buttons, c.look.background), (WindowButtons::Lights, BgStyle::Acrylic));
        assert_eq!((c.general.theme_mode, c.look.border_opacity), (Config::factory().general.theme_mode, 0.2));
        // A background the terminal does not have stays at its default.
        std::fs::write(&p, "[look]\nbackground = \"shelf3d\"\n").unwrap();
        assert_eq!(Config::first_time(&p), Config::factory());
        assert_eq!(Config::first_time(&d.join("no")), Config::factory());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn broken_file_is_set_aside_but_not_on_reload() {
        let d = dir("broken");
        let p = d.join("config.toml");
        std::fs::write(&p, "this is not = = toml").unwrap();
        assert!(Config::read(&p).is_err() && p.exists());
        let (c, err, _) = Config::load_from(&p, &d.join("no"));
        assert!(c == Config::factory() && err.is_some() && p.with_extension("toml.bad").exists());
        c.save_to(&p).unwrap();
        assert_eq!(Config::read(&p), Ok(c));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn absurd_numbers() {
        let mut c = Config::default();
        (c.text.size, c.look.padding, c.r#use.history) = (f32::NAN, -5.0, u32::MAX);
        c.sanitize();
        assert_eq!((c.text.size, c.look.padding, c.r#use.history), (12.0, 4.0, 1_000_000));
    }

    /// A program can ask for another kind of cursor, but not undo the chosen look of its own kind.
    #[test]
    fn cursor_asked_by_a_program() {
        use CursorStyle::*;
        for &s in CursorStyle::ALL {
            assert_eq!(s.asked(None), s);
            assert_eq!(s.asked(Some(CursorShape::Bar)), Bar);
            assert_eq!(s.asked(Some(CursorShape::Underline)), Underline);
            let block = if matches!(s, Bar | Underline) { Block } else { s };
            assert_eq!(s.asked(Some(CursorShape::Block)), block);
        }
    }

    /// Numbers are saved the way they are written by hand, and read back the same.
    #[test]
    fn short_numbers() {
        let mut c = Config::factory();
        (c.look.border_opacity, c.text.size, c.dropdown.width) = (0.35, 12.5, 0.7);
        (c.text.font, c.r#use.shell) = ("Font 1.5".into(), "a = 1.25".into());
        let text = c.to_text().unwrap();
        for l in ["border_opacity = 0.35", "size = 12.5", "width = 0.7", "shell = \"a = 1.25\"", "bg_opacity = 1.0"] {
            assert!(text.lines().any(|x| x == l), "“{l}” is missing in:\n{text}");
        }
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
    }

    /// While the slider is held no lines are dropped and the drop-down is not removed: that, on
    /// release.
    #[test]
    fn while_dragging() {
        let now = Config::factory();
        let mut c = now.clone();
        (c.r#use.history, c.dropdown.width, c.dropdown.height, c.text.size) = (0, 0.4, 0.9, 20.0);
        let mut want = now.clone();
        want.text.size = 20.0;
        assert_eq!(c.while_dragging(&now), want);
    }
}
