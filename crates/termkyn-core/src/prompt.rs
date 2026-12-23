//! The prompt: what goes before each command (who, in which folder, on which branch).
//!
//! The shell writes it, not the window. Here we decide what it looks like and leave that in a
//! one-line file; each shell reads it before every command and builds it with its own data.
//! That is why a change in the settings shows up in terminals that are already open.

use crate::color::Rgba;
use crate::config::{Prompt, PromptColors, PromptStyle};
use crate::theme::{hex, readable};
use std::fmt::Write;

/// Between one field of the file and the next.
const SEP: char = '\u{1f}';

/// How the parts are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Join {
    /// With a colored background, one right against the other.
    Joined,
    /// With a colored background, apart.
    Apart,
    /// No background.
    Plain,
}

struct Shape {
    join: Join,
    open: &'static str,
    between: &'static str,
    close: &'static str,
    /// What goes at the start of the first row and of the second.
    first: &'static str,
    second: &'static str,
    symbol: &'static str,
    /// The symbol goes before everything else.
    lead: bool,
}

/// The parts, in order: the icon of each one.
const USER: usize = 0;
const GIT: usize = 2;
const CLOCK: usize = 4;
const ICONS: [char; 5] = ['\u{f007}', '\u{f07b}', '\u{e0a0}', '\u{e73c}', '\u{f017}'];

fn shape(s: PromptStyle) -> Option<Shape> {
    use Join::{Apart, Joined, Plain};
    let of = |join, open, between, close| Shape {
        join,
        open,
        between,
        close,
        first: "",
        second: "",
        symbol: "❯",
        lead: false,
    };
    Some(match s {
        PromptStyle::Own => return None,
        PromptStyle::Ribbon => of(Joined, "", "\u{e0b0}", "\u{e0b0}"),
        PromptStyle::Bubbles => of(Apart, "\u{e0b6}", "", "\u{e0b4}"),
        PromptStyle::Slant => of(Joined, "\u{e0ba}", "\u{e0bc}", "\u{e0bc}"),
        PromptStyle::Flame => of(Joined, "", "\u{e0c0}", "\u{e0c0}"),
        PromptStyle::Pixels => of(Joined, "", "\u{e0c6}", "\u{e0c6}"),
        PromptStyle::Capsule => of(Joined, "\u{e0b6}", "\u{e0b4}", "\u{e0b4}"),
        PromptStyle::Frame => Shape { first: "╭─ ", second: "╰─", ..of(Plain, "", "", "") },
        PromptStyle::Clean => of(Plain, "", "", ""),
        PromptStyle::Arrow => Shape { symbol: "➜", lead: true, ..of(Plain, "", "", "") },
    })
}

/// Can you choose whether typing goes below? With the frame it always does, and with the arrow
/// never.
pub fn picks_line(s: PromptStyle) -> bool {
    !matches!(s, PromptStyle::Own | PromptStyle::Frame | PromptStyle::Arrow)
}

/// How much a color chosen by hand has to stand out: it is respected more than the ready-made ones.
pub const OWN_CONTRAST: f32 = 3.0;

/// Where the colors of the parts come from.
enum Tints {
    /// Out of the terminal's 16: that way they follow the theme, day and night.
    Base([u8; 5]),
    /// Their own, whatever the text colors are.
    Fixed([u32; 5]),
    /// Chosen one by one.
    Own,
}

fn tints(c: PromptColors) -> Tints {
    use Tints::{Base, Fixed};
    match c {
        PromptColors::Vivid => Base([5, 4, 2, 3, 6]),
        PromptColors::Cool => Base([4, 6, 12, 14, 8]),
        PromptColors::Warm => Base([1, 3, 9, 11, 8]),
        PromptColors::Gray => Base([7, 8, 7, 8, 7]),
        PromptColors::Ocean => Fixed([0x2dd4bf, 0x45a5f5, 0x7dd3fc, 0x8be9d6, 0x8f9bfa]),
        PromptColors::Sunset => Fixed([0xff7e6b, 0xffa552, 0xffd166, 0xf78fb3, 0xb58cf0]),
        PromptColors::Forest => Fixed([0x5fb56b, 0xa9c957, 0xd1a066, 0x8fd6b0, 0xd9cfa3]),
        PromptColors::Pastel => Fixed([0xf4a9c0, 0xa9c8f5, 0xb5e3b5, 0xf8dfa1, 0xcdb5f0]),
        PromptColors::Neon => Fixed([0xff4fa3, 0x00e5ff, 0x39ff8a, 0xf5f749, 0xb388ff]),
        PromptColors::Fire => Fixed([0xff5c4d, 0xff8a3d, 0xffc145, 0xffe07a, 0xe0a08a]),
        PromptColors::Grape => Fixed([0xc084fc, 0x9d8cff, 0xe58be8, 0x8fb0ff, 0xd8b8ff]),
        PromptColors::Rainbow => Fixed([0xff6b6b, 0xffa94d, 0xffe066, 0x69db7c, 0x74c0fc]),
        PromptColors::Own => Tints::Own,
    }
}

/// How the shell asks for the color of each part, as text and as background. `paper` is the window's color: the text that goes on top of a part has it, so one
/// that would not stand out is shifted just enough.
fn inks(p: &Prompt, paper: Rgba) -> [(String, String); 5] {
    let exact = |c: Rgba, min: f32| {
        let [r, g, b] = readable(c, paper, min).bytes();
        (format!("38;2;{r};{g};{b}"), format!("48;2;{r};{g};{b}"))
    };
    match tints(p.colors) {
        Tints::Base(c) => c.map(|c| {
            let ink = if c < 8 { 30 + c } else { 82 + c };
            (ink.to_string(), (ink + 10).to_string())
        }),
        Tints::Fixed(c) => c.map(|c| exact(hex(c), 4.5)),
        Tints::Own => {
            [p.user_color, p.folder_color, p.git_color, p.env_color, p.clock_color].map(|c| exact(c, OWN_CONTRAST))
        }
    }
}

/// The file the shells read. `logo`: the system icon. `paper`: the window's background.
///
/// The fields: version, how they are joined, open, between parts, close, start of the first row
/// and of the second, symbol, whether the symbol goes first, whether typing goes below, whether
/// there is an empty row; and for each part, whether it is shown, its text color, its
/// background color and the icon. It ends with a period.
pub fn line(p: &Prompt, logo: Option<char>, paper: Rgba) -> String {
    let Some(s) = shape(p.style) else { return format!("1{SEP}own{SEP}.\n") };
    let join = match s.join {
        Join::Joined => "joined",
        Join::Apart => "apart",
        Join::Plain => "plain",
    };
    let bit = |b: bool| if b { "1" } else { "0" };
    let below = below(p);
    let mut out = String::from("1");
    for f in [join, s.open, s.between, s.close, s.first, s.second, s.symbol, bit(s.lead), bit(below), bit(p.space)] {
        out.push(SEP);
        out.push_str(f);
    }
    for (i, (fg, bg)) in inks(p, paper).into_iter().enumerate() {
        let on = match i {
            USER => p.user,
            GIT => p.git,
            CLOCK => p.clock,
            _ => true,
        };
        let icon = logo.filter(|_| i == USER).unwrap_or(ICONS[i]);
        let _ = write!(out, "{SEP}{}{SEP}{fg}{SEP}{bg}{SEP}{icon}", bit(on));
    }
    let _ = writeln!(out, "{SEP}.");
    out
}

fn below(p: &Prompt) -> bool {
    p.style == PromptStyle::Frame || picks_line(p.style) && p.own_line
}

/// What the shell knows at that moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now<'a> {
    pub user: &'a str,
    pub dir: &'a str,
    pub branch: &'a str,
    /// The Python environment.
    pub env: &'a str,
    pub clock: &'a str,
    pub root: bool,
    /// The last command failed.
    pub failed: bool,
}

/// The prompt already built, as the shell writes it. `None`: its own.
pub fn render(p: &Prompt, logo: Option<char>, paper: Rgba, now: &Now) -> Option<String> {
    let text = line(p, logo, paper);
    let f: Vec<&str> = text.trim_end().split(SEP).collect();
    if f.len() < 32 {
        return None;
    }
    let mut out = String::new();
    if f[10] == "1" {
        out += "\r\n";
    }
    let symbol = format!("\x1b[0;1;{}m{}", if now.failed { 31 } else { 32 }, f[7]);
    if f[8] == "1" {
        let _ = write!(out, "{symbol} ");
    }
    if !f[5].is_empty() {
        let _ = write!(out, "\x1b[0;90m{}", f[5]);
    }
    let mut last = "";
    for (i, t) in [now.user, now.dir, now.branch, now.env, now.clock].into_iter().enumerate() {
        let at = 11 + i * 4;
        // The administrator is always shown, and in red.
        let root = i == USER && now.root;
        if t.is_empty() || f[at] != "1" && !root {
            continue;
        }
        let (fg, bg, icon) = if root { ("31", "41", f[at + 3]) } else { (f[at + 1], f[at + 2], f[at + 3]) };
        match f[1] {
            "joined" => {
                if !last.is_empty() {
                    let _ = write!(out, "\x1b[0;{last};{bg}m{}", f[3]);
                } else if !f[2].is_empty() {
                    let _ = write!(out, "\x1b[0;{fg}m{}", f[2]);
                }
                let _ = write!(out, "\x1b[0;{fg};7m {icon} {t} ");
            }
            "apart" => {
                let gap = if last.is_empty() { "" } else { " " };
                let _ = write!(out, "{gap}\x1b[0;{fg}m{}\x1b[0;{fg};7m{icon} {t}\x1b[0;{fg}m{}", f[2], f[4]);
            }
            _ => {
                let gap = if last.is_empty() { "" } else { "  " };
                let _ = write!(out, "{gap}\x1b[0;1;{fg}m{icon} {t}");
            }
        }
        last = fg;
    }
    if f[1] == "joined" && !last.is_empty() {
        let _ = write!(out, "\x1b[0;{last}m{}", f[4]);
    }
    if f[9] == "1" {
        let _ = write!(out, "\x1b[0m\r\n\x1b[0;90m{}", f[6]);
    } else {
        out += " ";
    }
    if f[8] != "1" {
        let _ = write!(out, "{symbol} ");
    }
    out += "\x1b[0m";
    Some(out)
}

/// Is another program already used for the prompt? Then theirs is kept by default.
pub fn has_own(rc: &str) -> bool {
    const KNOWN: &[&str] = &[
        "starship init",
        "oh-my-posh",
        "powerlevel10k",
        "p10k",
        "oh-my-zsh",
        "powerline",
        "liquidprompt",
        "oh-my-bash",
        "bash-it",
        "prompt_pure",
        "zimfw",
        "prezto",
        "spaceship",
        "synth-shell",
        "ble.sh",
    ];
    rc.lines().map(str::trim).filter(|l| !l.starts_with('#')).any(|l| KNOWN.iter().any(|k| l.contains(k)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_always_has_the_same_shape() {
        for style in PromptStyle::ALL {
            let p = Prompt { style: *style, ..Prompt::default() };
            for colors in PromptColors::ALL {
                let l = line(&Prompt { colors: *colors, ..p.clone() }, None, Rgba::BLACK);
                assert!(l.ends_with("\u{1f}.\n") && l.matches('\n').count() == 1, "{style:?}");
                assert!(!l.contains(['\\', '$', '`', '%', '\'', '"']), "{style:?}: nothing a shell could run");
                let n = l.split(SEP).count();
                assert_eq!(n, if *style == PromptStyle::Own { 3 } else { 32 }, "{style:?}");
            }
        }
    }

    /// The text of a part has the window's color: it has to be readable by day and by night. And
    /// no two parts look the same.
    #[test]
    fn colors_of_their_own() {
        let (night, day) = (hex(0x1a1b21), Rgba::WHITE);
        let color = |ink: &str| {
            let c: Vec<u8> = ink.strip_prefix("38;2;")?.split(';').filter_map(|n| n.parse().ok()).collect();
            Some(Rgba::rgb8(c[0], c[1], c[2]))
        };
        let mut own = 0;
        for &colors in PromptColors::ALL {
            let p = Prompt { style: PromptStyle::Ribbon, colors, ..Prompt::default() };
            for paper in [night, day] {
                let all = inks(&p, paper);
                assert!(all.iter().all(|(f, b)| color(f).is_none() || b[2..] == f[2..]));
                let all: Vec<Rgba> = all.iter().filter_map(|(f, _)| color(f)).collect();
                own += all.len();
                for (i, c) in all.iter().enumerate() {
                    let min = if colors == PromptColors::Own { OWN_CONTRAST } else { 4.5 };
                    // (Give or take the rounding to 8 bits.)
                    assert!(c.contrast(&paper) >= min - 0.02, "{colors:?} {i}: {}", c.contrast(&paper));
                    assert!(all[i + 1..].iter().all(|d| c.to_hex() != d.to_hex()), "{colors:?} {i}");
                }
            }
            // At night they are exactly the ones chosen.
            if let Tints::Fixed(c) = tints(colors) {
                let got: Vec<_> = inks(&p, night).iter().filter_map(|(f, _)| color(f)).map(|c| c.to_hex()).collect();
                assert_eq!(got, c.map(|c| hex(c).to_hex()), "{colors:?}");
            }
        }
        assert_eq!(own, 9 * 2 * 5);
        let p = Prompt { colors: PromptColors::Own, folder_color: hex(0x112233), ..Prompt::default() };
        assert_eq!(inks(&p, day)[1], ("38;2;17;34;51".into(), "48;2;17;34;51".into()));
        assert_ne!(inks(&p, night)[1].0, "38;2;17;34;51");
    }

    #[test]
    fn parts() {
        let now = Now { user: "ana@home", dir: "~/x", branch: "main", ..Now::default() };
        let mut p = Prompt { style: PromptStyle::Clean, ..Prompt::default() };
        let plain = |s: String| {
            let mut out = String::new();
            let mut skip = false;
            for c in s.chars() {
                match c {
                    '\x1b' => skip = true,
                    'm' if skip => skip = false,
                    _ if !skip => out.push(c),
                    _ => {}
                }
            }
            out
        };
        let see = |p: &Prompt, n: &Now| plain(render(p, Some('L'), Rgba::BLACK, n).unwrap());
        assert_eq!(see(&p, &now), "L ana@home  \u{f07b} ~/x  \u{e0a0} main ❯ ");
        (p.user, p.git, p.own_line, p.space) = (false, false, true, true);
        assert_eq!(see(&p, &now), "\r\n\u{f07b} ~/x\r\n❯ ");
        assert!(see(&p, &Now { root: true, ..now }).contains("ana@home"), "the administrator always shows");
        p.style = PromptStyle::Arrow;
        assert_eq!(see(&p, &now), "\r\n➜ \u{f07b} ~/x ");
        assert!(render(&p, None, Rgba::BLACK, &Now { failed: true, ..now }).unwrap().contains("31m➜"));
        p.style = PromptStyle::Own;
        assert!(render(&p, None, Rgba::BLACK, &now).is_none());
    }

    #[test]
    fn respects_the_one_in_use() {
        assert!(has_own("alias a=b\neval \"$(starship init bash)\"\n"));
        assert!(!has_own("# eval \"$(starship init bash)\"\nPS1='$ '\n"));
    }
}
