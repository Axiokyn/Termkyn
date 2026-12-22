//! Which job a command is doing (updating, installing, downloading, building) and how far along
//! it is.
//!
//! Some programs tell the terminal how far along they are; for the rest, we read the same
//! things a person reads: the percentage, “[3/12]”, “12 MB of 40 MB”. Only what is on screen is
//! looked at, and only while a known command is running.

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Update,
    Install,
    Remove,
    Download,
    Upload,
    Copy,
    Build,
    /// A program that reports its progress, without knowing what it does.
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        tr(match self {
            Kind::Update => "Updating",
            Kind::Install => "Installing",
            Kind::Remove => "Removing",
            Kind::Download => "Downloading",
            Kind::Upload => "Uploading##sending files to a server",
            Kind::Copy => "Copying##files",
            Kind::Build => "Building",
            Kind::Other => "Working",
        })
    }

    pub fn done(self) -> &'static str {
        tr(match self {
            Kind::Update => "Update complete",
            Kind::Install => "Installation complete",
            Kind::Remove => "Removed",
            Kind::Download => "Download complete",
            Kind::Upload => "Upload complete##the files",
            Kind::Copy => "Copy complete",
            Kind::Build => "Build complete",
            Kind::Other => "Done",
        })
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Kind::Update => "refresh",
            Kind::Install => "download",
            Kind::Remove => "trash",
            Kind::Download => "download",
            Kind::Upload => "upload",
            Kind::Copy => "copy",
            Kind::Build => "hammer",
            Kind::Other => "bolt",
        }
    }
}

/// Those that go in front of another command.
const FRONT: &[&str] = &[
    "sudo",
    "doas",
    "pkexec",
    "run0",
    "env",
    "command",
    "nohup",
    "time",
    "nice",
    "ionice",
    "exec",
    "builtin",
    "setsid",
    "stdbuf",
    "unbuffer",
    "caffeinate",
];

/// Which job `line` is, and with which program. Of several commands, the first known one.
pub fn recognize(line: &str) -> Option<(Kind, String)> {
    let line = line.get(..line.floor_char_boundary(2000)).unwrap_or_default();
    line.split(['|', ';', '&', '\n']).find_map(|part| {
        let mut words = part.split_whitespace().map(|w| w.trim_matches(['"', '\'', '(', ')']));
        let mut name = "";
        let mut skip = false;
        for w in words.by_ref() {
            if std::mem::take(&mut skip) {
                continue;
            }
            let base = w.rsplit('/').next().unwrap_or(w);
            // “sudo -u ana”, “LANG=C”…
            if w.starts_with('-') {
                skip = matches!(w, "-u" | "-g" | "-n" | "-c" | "--user" | "--group") && !line.contains("sudo -n");
            } else if !w.contains('=') && !FRONT.contains(&base) {
                name = base;
                break;
            }
        }
        let rest: Vec<&str> = words.collect();
        kind(name, &rest).map(|k| (k, tool(name, &rest)))
    })
}

/// The name to show: what is being downloaded, if known; otherwise, the program.
fn tool(name: &str, rest: &[&str]) -> String {
    let url = rest.iter().find(|w| w.contains("://"));
    if let Some(u) = url
        && matches!(name, "curl" | "wget" | "wget2" | "aria2c" | "axel" | "git")
    {
        let file = u.split(['?', '#']).next().unwrap_or(u).trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        let file: String = file.trim_end_matches(".git").chars().filter(|c| !c.is_control()).take(60).collect();
        if !file.is_empty() {
            return file;
        }
    }
    name.chars().filter(|c| !c.is_control()).take(40).collect()
}

fn kind(name: &str, rest: &[&str]) -> Option<Kind> {
    use Kind::{Build, Copy, Download, Install, Remove, Update, Upload};
    let verb = rest.iter().copied().find(|w| !w.starts_with('-') && !w.starts_with('+')).unwrap_or_default();
    let flag = |c: char| rest.iter().any(|w| w.starts_with('-') && !w.starts_with("--") && w.contains(c));
    let has = |s: &str| rest.contains(&s);
    if has("--help") || has("--version") {
        return None;
    }
    let packages = |v: &str| {
        Some(match v {
            "upgrade" | "update" | "up" | "dup" | "dist-upgrade" | "full-upgrade" | "distro-sync" | "safe-upgrade"
            | "patch" | "refresh" | "ref" | "system-upgrade" | "self-update" | "rebase" | "switch" => Update,
            "install" | "in" | "add" | "reinstall" | "localinstall" | "groupinstall" | "group" | "swap" | "sync"
            | "layer" => Install,
            "remove" | "rm" | "erase" | "autoremove" | "purge" | "uninstall" | "del" | "delete" => Remove,
            "download" | "fetch" | "makecache" => Download,
            _ => return None,
        })
    };
    match name {
        "dnf"
        | "dnf5"
        | "yum"
        | "microdnf"
        | "apt"
        | "apt-get"
        | "aptitude"
        | "nala"
        | "zypper"
        | "apk"
        | "rpm-ostree"
        | "bootc"
        | "flatpak"
        | "snap"
        | "brew"
        | "port"
        | "eopkg"
        | "transactional-update"
        | "pkg"
        | "winget"
        | "fwupdmgr"
        | "opkg" => packages(verb),
        "pacman" | "yay" | "paru" | "pikaur" | "pamac" | "trizen" | "aura" => {
            if rest.is_empty() && name != "pacman" {
                return Some(Update);
            }
            let sync = flag('S') || has("--sync");
            if sync && (flag('u') || has("--sysupgrade")) {
                Some(Update)
            } else if sync && !flag('s') && !flag('i') && !flag('l') || flag('U') {
                Some(if flag('w') { Download } else { Install })
            } else if flag('R') || has("--remove") {
                Some(Remove)
            } else {
                packages(verb)
            }
        }
        "xbps-install" => Some(if flag('u') { Update } else { Install }),
        "xbps-remove" => Some(Remove),
        "emerge" | "nix-env" | "guix" => Some(if has("--search") { return None } else { Install }),
        "nixos-rebuild" | "home-manager" | "darwin-rebuild" => {
            matches!(verb, "switch" | "boot" | "test" | "build").then_some(Update)
        }
        "topgrade" | "unattended-upgrade" | "do-release-upgrade" | "ujust" => Some(Update),
        "rustup" => match verb {
            "update" => Some(Update),
            "toolchain" | "component" | "target" | "install" => Some(Install),
            _ => None,
        },
        "pip" | "pip3" | "pipx" | "uv" | "conda" | "mamba" | "micromamba" | "poetry" | "pdm" | "gem" | "bundle"
        | "composer" => {
            if name == "uv" && verb == "pip" {
                return packages(rest.iter().skip_while(|w| **w != "pip").nth(1).copied().unwrap_or_default());
            }
            packages(verb)
        }
        "npm" | "pnpm" | "bun" | "deno" => match verb {
            "i" | "ci" => Some(Install),
            _ => packages(verb),
        },
        "yarn" => {
            if rest.is_empty() {
                Some(Install)
            } else {
                packages(verb)
            }
        }
        "cargo" => match verb {
            "build" | "b" | "check" | "c" | "clippy" | "doc" | "test" | "t" | "bench" | "nextest" => Some(Build),
            "install" => Some(Install),
            "fetch" | "update" => Some(Download),
            _ => None,
        },
        "go" => match verb {
            "build" | "test" => Some(Build),
            "install" => Some(Install),
            "get" | "mod" => Some(Download),
            _ => None,
        },
        "make" | "gmake" | "ninja" | "samu" | "mvn" | "gradle" | "gradlew" | "xcodebuild" | "makepkg" | "rpmbuild"
        | "dpkg-buildpackage" | "mock" => Some(Build),
        "cmake" => has("--build").then_some(Build),
        "meson" => (verb == "compile").then_some(Build),
        "dotnet" | "zig" | "swift" | "nix" | "bazel" => (verb == "build").then_some(Build),
        "docker" | "podman" | "nerdctl" | "buildah" | "skopeo" => match verb {
            "pull" => Some(Download),
            "push" => Some(Upload),
            "copy" => Some(Copy),
            "build" | "buildx" => Some(Build),
            _ => None,
        },
        "ollama" | "hf" | "huggingface-cli" => match verb {
            "pull" | "download" => Some(Download),
            "push" | "upload" => Some(Upload),
            _ => None,
        },
        "git" => match verb {
            "clone" | "pull" | "fetch" | "submodule" => Some(Download),
            "push" => Some(Upload),
            _ => None,
        },
        // Without saving to a file, curl shows a page: there is nothing to wait for.
        "curl" => (flag('o') || flag('O') || has("--output") || has("--remote-name")).then_some(Download),
        "wget" | "wget2" | "aria2c" | "axel" | "yt-dlp" | "youtube-dl" | "gallery-dl" | "spotdl" | "steamcmd" => {
            Some(Download)
        }
        "rsync" | "scp" | "rclone" | "dd" | "pv" | "cpg" | "restic" | "borg" => Some(Copy),
        _ => None,
    }
}

/// What was understood from the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// From 0 to 1.
    pub part: Option<f32>,
    /// “10.2 MB/s”, as the program says it.
    pub speed: Option<String>,
    /// Seconds left.
    pub left: Option<u32>,
    /// “3 of 12”.
    pub count: Option<(u32, u32)>,
    /// It is waiting for an answer.
    pub asks: bool,
}

/// Reads the last rows, from top to bottom.
pub fn read(lines: &[String]) -> Reading {
    let mut lines: Vec<&str> = lines.iter().map(|l| l.trim_end()).collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.last().is_some_and(|l| asks(l)) {
        return Reading { asks: true, ..Reading::default() };
    }
    let near = &lines[lines.len().saturating_sub(14)..];
    if let Some(r) = layers(near) {
        return r;
    }
    // The overall total takes precedence over each part's.
    let total = near.iter().rev().take(8).find(|l| {
        let l = l.trim_start_matches(|c: char| c.is_ascii_digit() || " [](/)".contains(c));
        l.starts_with("Total") && l.contains('%')
    });
    if let Some(l) = total {
        let mut r = one(l);
        r.part = percents(l).last().copied().or(r.part);
        // Once the whole is finished, what follows is further down.
        if r.part.is_some_and(|p| p < 1.0) {
            return r;
        }
    }
    near.iter().rev().take(6).map(|l| one(l)).find(|r| r.part.is_some()).unwrap_or_default()
}

/// Is it a question? “¿Está de acuerdo [s/N]?:”, “Contraseña:”.
fn asks(l: &str) -> bool {
    let l = l.trim().to_lowercase();
    let end = l.trim_end_matches([':', '?', '>', ' ']);
    let choice = |s: &str| {
        let Some((_, inside)) = s.rsplit_once(['[', '(']) else { return false };
        let Some(inside) = inside.strip_suffix([']', ')']) else { return false };
        let mut parts = inside.split('/');
        let (a, b) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let short = |s: &str| (1..=4).contains(&s.chars().count()) && s.chars().all(char::is_alphabetic);
        parts.clone().all(short) && short(a) && short(b)
    };
    choice(end)
        || l.ends_with(':')
            && ["password", "passphrase", "contraseña", "senha", "mot de passe", "passwort"]
                .iter()
                .any(|w| l.contains(w))
}

/// A single row.
fn one(l: &str) -> Reading {
    if let Some(r) = curl(l) {
        return r;
    }
    let count = count(l);
    let sizes = sizes(l);
    let (own, first) = percent(l);
    let part = match (count, own) {
        (Some((n, m)), Some(p)) if !first => Some((n.saturating_sub(1) as f32 + p) / m as f32),
        (_, Some(p)) => Some(p),
        (Some((n, m)), None) => Some(match sizes {
            Some((a, b)) => (n.saturating_sub(1) as f32 + a / b) / m as f32,
            None => n as f32 / m as f32,
        }),
        (None, None) => sizes.map(|(a, b)| a / b),
    };
    let (speed, left) = pace(l);
    Reading { part: part.map(|p| p.clamp(0.0, 1.0)), speed, left, count, asks: false }
}

/// The row's percentage, and whether it comes first.
fn percent(l: &str) -> (Option<f32>, bool) {
    let all = percents(l);
    // “45% [4 linux 12 MB/40 MB 27%]”: the total comes first. Otherwise, the last one counts.
    let lead = l.trim_start().trim_start_matches(['[', '(']).trim_start();
    let first = lead.split_once('%').is_some_and(|(n, _)| n.trim().parse::<f32>().is_ok());
    (if first { all.first() } else { all.last() }.copied(), first)
}

/// How far along this row alone is: in “[3/14] vim 50%”, half.
pub fn alone(l: &str) -> Option<f32> {
    let k = match curl(l) {
        Some(r) => r.part,
        None => percent(l).0.or_else(|| sizes(l).map(|(a, b)| a / b)),
    };
    k.or_else(|| count(l).map(|(n, m)| n as f32 / m as f32)).map(|k| k.clamp(0.0, 1.0))
}

/// A progress bar drawn with characters: its columns (without the brackets) and how far it is
/// filled, if that can be told by looking at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub from: usize,
    pub to: usize,
    pub part: Option<f32>,
}

/// What the done part, the tip and the remaining part are drawn with.
const FULL: &str = "#=*+>-━─█▉▊▋▓■▰●•⣿";
const TIP: &str = ">#@-=╸╺╾╼▏▎▍▌▋▊▉█▒▓cC⣀⣄⣤⣦⣶⣷⡀⡄⡆⡇⣇⣧";
const REST: &str = " .-·░▒━─□▱○_o";
/// The shortest bar that is taken for a bar.
const SHORT: usize = 5;

/// Looks for a bar in a row: one character and one color per column.
pub fn bar(row: &[char], ink: &[u64]) -> Option<Bar> {
    let framed = row.iter().enumerate().filter_map(|(i, c)| {
        let close = match c {
            '[' => ']',
            '(' => ')',
            '|' => '|',
            '│' => '│',
            '┃' => '┃',
            '▕' => '▏',
            _ => return None,
        };
        let inside = row[i + 1..].iter().position(|k| *k == close)?;
        let part = strip(&row[i + 1..][..inside])?;
        Some(Bar { from: i + 1, to: i + 1 + inside, part })
    });
    framed.max_by_key(|b| b.to - b.from).or_else(|| loose(row, ink))
}

/// Is what is between the brackets a bar? `Some(None)`: yes, but its progress is unknown.
fn strip(s: &[char]) -> Option<Option<f32>> {
    let first = *s.first().filter(|_| s.len() >= SHORT)?;
    let full = s.iter().take_while(|c| **c == first).count();
    if full == s.len() {
        // All the same: full, empty, or dashes, which mean one or the other depending on the program.
        return match first {
            '-' | '─' | '━' => Some(None),
            _ if FULL.contains(first) => Some(Some(1.0)),
            _ if REST.contains(first) => Some(None),
            _ => None,
        };
    }
    if !FULL.contains(first) {
        return None;
    }
    // In “####----” the dash that follows is not the tip: it is the remaining part.
    let tip = usize::from(TIP.contains(s[full]) && !(REST.contains(s[full]) && s.get(full + 1) == Some(&s[full])));
    let rest = &s[full + tip..];
    // pacman's muncher has crumbs left: “C  o  o ”.
    let plain = rest.iter().all(|c| REST.contains(*c));
    let kinds = rest.iter().filter(|c| **c != ' ' && **c != 'o').collect::<std::collections::HashSet<_>>().len();
    (plain && kinds <= 1).then_some(Some((full + tip) as f32 / s.len() as f32))
}

/// A bar without brackets: “━━━━━━╸━━━━”, “████░░░░”, “######       45%”.
fn loose(row: &[char], ink: &[u64]) -> Option<Bar> {
    let rail = |c: char| matches!(c, '━' | '╸' | '╺' | '─');
    if let Some(from) = row.iter().position(|c| matches!(c, '━' | '╸' | '╺')) {
        let n = row[from..].iter().take_while(|c| rail(**c)).count();
        if n >= 10 {
            // The remaining part is in another color; the half dash is the tip.
            let turn = (from + 1..from + n).find(|i| ink[*i] != ink[from] || matches!(row[*i], '╸' | '╺'));
            let part = turn.map(|i| (i - from) as f32 / n as f32);
            return Some(Bar { from, to: from + n, part });
        }
    }
    // uv: dashes from end to end, and the remaining part is in gray.
    if let Some(from) = row.windows(16).position(|w| w.iter().all(|c| *c == '-')) {
        let n = row[from..].iter().take_while(|c| **c == '-').count();
        let alone = (from == 0 || row[from - 1] == ' ') && row.get(from + n) == Some(&' ');
        let turns = (from + 1..from + n).filter(|i| ink[*i] != ink[i - 1]).count();
        if alone && turns <= 1 && alone_size(&row[from + n..]) {
            let turn = (from + 1..from + n).find(|i| ink[*i] != ink[from]);
            return Some(Bar { from, to: from + n, part: turn.map(|i| (i - from) as f32 / n as f32) });
        }
    }
    let from = row.iter().enumerate().position(|(i, c)| {
        matches!(c, '█' | '▉' | '■' | '▰' | '⣿' | '#') && (i == 0 || matches!(row[i - 1], ' ' | '%'))
    })?;
    let full = row[from..].iter().take_while(|c| **c == row[from]).count();
    let mut end = from + full;
    if row.get(end).is_some_and(|c| *c != ' ' && TIP.contains(*c) && !REST.contains(*c)) {
        end += 1;
    }
    let seen = end - from;
    let empty = row[end..].iter().take_while(|c| matches!(c, '░' | '▒' | '□' | '▱' | '·')).count();
    if empty > 0 && seen + empty >= 8 {
        return Some(Bar { from, to: end + empty, part: Some(seen as f32 / (seen + empty) as f32) });
    }
    // With spaces up to the percentage: the bar reaches up to there.
    let gap = row[end..].iter().take_while(|c| **c == ' ').count();
    let digits = &row[end + gap..];
    let number = digits.iter().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',')).count();
    let tail = &row[end + gap + number..];
    let percent = number > 0 && tail.iter().find(|c| **c != ' ') == Some(&'%');
    // The number is right-aligned (“  5.0%”, “100.0%”): its slot is always that of the longest one.
    let whole = digits.iter().take_while(|c| c.is_ascii_digit()).count();
    let to = (end + gap).saturating_sub(1 + 3usize.saturating_sub(whole)).max(end);
    (percent && gap > 0 && to - from >= SHORT).then_some(Bar { from, to, part: Some(seen as f32 / (to - from) as f32) })
}

/// Does “12.3 MiB/45.6 MiB” follow?
fn alone_size(rest: &[char]) -> bool {
    sizes(&rest.iter().collect::<String>()).is_some()
}

/// All the percentages in the row, from 0 to 1.
fn percents(l: &str) -> Vec<f32> {
    let mut out = Vec::new();
    for (i, _) in l.match_indices('%') {
        let head = l[..i].trim_end();
        let at = head
            .rfind(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .map_or(0, |k| k + head[k..].chars().next().map_or(1, char::len_utf8));
        if let Ok(v) = head[at..].replace(',', ".").parse::<f32>()
            && (0.0..=100.0).contains(&v)
        {
            out.push(v / 100.0);
        }
    }
    out
}

/// “[3/12]”, “( 3/12)”, “45/123:”, “3 of 12”.
fn count(l: &str) -> Option<(u32, u32)> {
    let b = l.as_bytes();
    for (i, _) in l.match_indices('/') {
        let head = l[..i].trim_end();
        let start = head.len() - head.bytes().rev().take_while(u8::is_ascii_digit).count();
        let tail = l[i + 1..].trim_start();
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        let (Ok(x), Ok(y)) = (head[start..].parse::<u32>(), tail[..n].parse::<u32>()) else { continue };
        let before = head[..start].trim_end().chars().next_back();
        let after = tail[n..].chars().next();
        // In brackets or followed by a colon: anything else may be a date, a path or a size.
        let framed = matches!(before, Some('[' | '(')) && tail[n..].trim_start().starts_with([']', ')']);
        let listed = matches!(after, Some(':' | '…')) && b.get(start.wrapping_sub(1)).is_none_or(|c| *c == b' ');
        if (framed || listed) && y >= 2 && x <= y {
            return Some((x, y));
        }
    }
    None
}

/// A number with its unit at the start of `s`: how many bytes it is and how much room it takes.
fn size_at(s: &str) -> Option<(f32, usize)> {
    let n = s.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.' || *c == b',').count();
    let v: f32 = s[..n].replace(',', ".").parse().ok()?;
    let rest = s[n..].trim_start();
    let gap = s.len() - n - rest.len();
    let (k, len) = match rest.as_bytes() {
        [b'k' | b'K', b'i', b'B', ..] => (1.0e3, 3),
        [b'M', b'i', b'B', ..] => (1.0e6, 3),
        [b'G', b'i', b'B', ..] => (1.0e9, 3),
        [b'T', b'i', b'B', ..] => (1.0e12, 3),
        [b'k' | b'K', b'B', ..] => (1.0e3, 2),
        [b'M', b'B', ..] => (1.0e6, 2),
        [b'G', b'B', ..] => (1.0e9, 2),
        [b'T', b'B', ..] => (1.0e12, 2),
        [b'B', ..] => (1.0, 1),
        _ => return None,
    };
    let word = rest.as_bytes().get(len).is_some_and(u8::is_ascii_alphanumeric);
    (!word).then_some((v * k, n + gap + len))
}

/// “12.3MB/45.6MB”, “45.2/120.5 MB”, “2,1 GB de 4,7 GB”: the amount done and the total.
fn sizes(l: &str) -> Option<(f32, f32)> {
    for (i, c) in l.char_indices() {
        let fresh =
            i == 0 || !l.as_bytes()[i - 1].is_ascii_alphanumeric() && !matches!(l.as_bytes()[i - 1], b'.' | b',');
        if !c.is_ascii_digit() || !fresh {
            continue;
        }
        let s = &l[i..];
        let n = s.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.' || *c == b',').count();
        let (a, used) = match size_at(s) {
            Some((a, used)) => (Some(a), used),
            None => (None, n),
        };
        let rest = s[used..].trim_start();
        let Some(rest) =
            rest.strip_prefix('/').or_else(|| rest.strip_prefix("of ")).or_else(|| rest.strip_prefix("de "))
        else {
            continue;
        };
        let rest = rest.trim_start();
        let Some((b, _)) = size_at(rest) else { continue };
        // “45.2/120.5 MB”: the second one's unit applies to both.
        let a = a.or_else(|| {
            let v: f32 = s[..n].replace(',', ".").parse().ok()?;
            let m = rest.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.' || *c == b',').count();
            let w: f32 = rest[..m].replace(',', ".").parse().ok()?;
            Some(if w > 0.0 { v * b / w } else { 0.0 })
        });
        if let Some(a) = a
            && b > 0.0
            && a <= b * 1.01
        {
            return Some((a, b));
        }
    }
    None
}

/// The speed and the time left.
fn pace(l: &str) -> (Option<String>, Option<u32>) {
    let mut speed = None;
    let mut end = 0;
    for (i, _) in l.match_indices("/s") {
        let head = &l[..i];
        let from = head.trim_end_matches(|c: char| c.is_ascii_alphabetic()).trim_end();
        let at = from.len() - from.bytes().rev().take_while(|c| c.is_ascii_digit() || matches!(c, b'.' | b',')).count();
        if let Some((_, used)) = size_at(&head[at..])
            && at + used == head.len()
        {
            let n = from[at..].trim_matches([',', '.']);
            speed = Some(format!("{n} {}/s", head[from.len()..].trim()));
            end = i + 2;
        }
    }
    let low = l.to_ascii_lowercase();
    let after = low.find("eta").map(|i| i + 3).or(speed.is_some().then_some(end));
    let left = after.and_then(|i| {
        let words = low.get(i..)?.split([' ', '|', ')', ']', ',']).filter(|w| !w.is_empty());
        words.take(8).find_map(|w| seconds(w.trim_start_matches(':')))
    });
    (speed, left)
}

/// “00m12s”, “1h2m”, “12s”, “0:00:12”, “00:12”.
fn seconds(w: &str) -> Option<u32> {
    if !w.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if w.contains(':') {
        let parts: Option<Vec<u32>> = w.split(':').map(|p| p.parse().ok()).collect();
        let parts = parts.filter(|p| p.len() <= 3)?;
        return parts.iter().try_fold(0u32, |a, v| a.checked_mul(60)?.checked_add(*v));
    }
    let (mut total, mut n, mut any) = (0u32, 0u32, false);
    for c in w.chars() {
        let unit = match c {
            '0'..='9' => {
                n = n.checked_mul(10)?.checked_add(c as u32 - 48)?;
                continue;
            }
            'd' => 86400,
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        total = total.checked_add(std::mem::take(&mut n).checked_mul(unit)?)?;
        any = true;
    }
    (any && n == 0).then_some(total)
}

/// The curl table: “45  120M  45 54.0M  0  0  10.2M  0  0:00:11  0:00:05  0:00:06 10.5M”.
/// Since version 8.20 the times are “00:11”, and the ones it doesn't know are left blank.
fn curl(l: &str) -> Option<Reading> {
    let w: Vec<&str> = l.split_ascii_whitespace().collect();
    if !(10..=15).contains(&w.len()) {
        return None;
    }
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    let size = |t: &str| digits(t.strip_suffix(['k', 'K', 'M', 'G', 'T', 'P']).unwrap_or(t));
    let time = |t: &str| {
        let clock = t.contains(':') && t.bytes().all(|c| c.is_ascii_digit() || matches!(c, b':' | b'-'));
        clock || t.strip_suffix(['d', 'h']).is_some_and(digits)
    };
    let pct = |i: usize| w[i].parse::<u32>().ok().filter(|p| *p <= 100);
    let (part, got, _) = (pct(0)?, pct(2)?, pct(4)?);
    let (times, last) = (&w[8..w.len() - 1], w[w.len() - 1]);
    if ![w[1], w[3], w[5], w[6], w[7], last].into_iter().all(size) || !times.iter().all(|t| time(t)) {
        return None;
    }
    let speed = last.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = match &last[speed.len()..] {
        "" => "B/s",
        "k" | "K" => "KB/s",
        "M" => "MB/s",
        "G" => "GB/s",
        _ => return None,
    };
    // With the total unknown, curl leaves the zero: in the total, or in the amount downloaded.
    let known = w[1] != "0" && !(part == 100 && got == 0 && w[1] == w[3]);
    let left = times.get(2).filter(|_| times.len() == 3 && times.iter().all(|t| t.contains(':')));
    Some(Reading {
        part: known.then_some(part as f32 / 100.0),
        speed: (speed != "0").then(|| format!("{speed} {unit}")),
        left: left.and_then(|t| seconds(t)),
        ..Reading::default()
    })
}

/// The layers of `docker pull`: each on its own, the progress is that of all of them.
fn layers(lines: &[&str]) -> Option<Reading> {
    let (mut sum, mut n) = (0.0, 0u32);
    for l in lines {
        let Some((id, what)) = l.split_once(": ") else { continue };
        if id.len() != 12 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        n += 1;
        let k = sizes(what).map_or(0.0, |(a, b)| a / b);
        sum += match what.split_whitespace().next().unwrap_or_default() {
            "Pull" | "Already" => 1.0,
            "Extracting" => 0.75 + 0.25 * k,
            "Download" | "Verifying" => 0.75,
            "Downloading" => 0.75 * k,
            _ => 0.0,
        };
    }
    (n >= 2).then(|| Reading { part: Some(sum / n as f32), ..Reading::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_does() {
        use Kind::*;
        for (l, k, t) in [
            ("sudo dnf upgrade --refresh", Update, "dnf"),
            ("sudo dnf5 -y update", Update, "dnf5"),
            ("dnf install vlc", Install, "dnf"),
            ("sudo -E apt-get dist-upgrade -y", Update, "apt-get"),
            ("sudo apt update && sudo apt upgrade", Update, "apt"),
            ("sudo pacman -Syu", Update, "pacman"),
            ("pacman -S vim", Install, "pacman"),
            ("yay", Update, "yay"),
            ("flatpak update", Update, "flatpak"),
            ("LANG=C sudo -u root /usr/bin/zypper dup", Update, "zypper"),
            ("cd /tmp; wget https://a.org/b/disco.iso?x=1", Download, "disco.iso"),
            ("curl -fLO https://a.org/x.tar.gz", Download, "x.tar.gz"),
            ("git clone --depth 1 https://github.com/a/project.git", Download, "project"),
            ("git push origin main", Upload, "git"),
            ("cargo +nightly build --release", Build, "cargo"),
            ("cmake --build build -j8", Build, "cmake"),
            ("uv pip install numpy", Install, "uv"),
            ("rsync -a --info=progress2 a/ b/", Copy, "rsync"),
            ("ollama pull llama3", Download, "ollama"),
        ] {
            assert_eq!(recognize(l), Some((k, t.to_string())), "{l}");
        }
        for l in [
            "ls -la",
            "dnf search vlc",
            "pacman -Ss vim",
            "pacman -Qi vim",
            "git status",
            "curl https://a.org",
            "cargo run",
            "apt list",
            "echo dnf upgrade",
            "vim make.txt",
            "",
            "sudo",
            "dnf --help",
            "docker ps",
            "=",
            "| ; &&",
        ] {
            assert_eq!(recognize(l), None, "{l}");
        }
    }

    fn at(l: &str) -> Reading {
        read(&l.lines().map(String::from).collect::<Vec<_>>())
    }

    /// What each program really writes.
    #[test]
    fn how_far_along() {
        let near = |l: &str, want: f32| {
            let p = at(l).part.unwrap_or_else(|| panic!("read nothing: {l}"));
            assert!((p - want).abs() < 0.006, "{p} y no {want}: {l}");
        };
        // dnf5: several rows at once and the total below; then, one step per row.
        let dnf = "[1/4] kernel-core-0:7.3.9-300.fc45.x86_64   100% |  25.6 MiB/s |  17.8 MiB |  00m01s\n\
                   [2/4] linux-firmware-0:2026.noarch           30% |  10.2 MiB/s |  90.0 MiB |  00m21s\n\
                   ----------------------------------------------------------------------------------\n\
                   [1/4] Total                                  42% |  12.3 MiB/s | 107.8 MiB |  00m09s";
        near(dnf, 0.42);
        assert_eq!((at(dnf).speed.as_deref(), at(dnf).left), (Some("12.3 MiB/s"), Some(9)));
        near("[ 3/14] Upgrading kernel-core-0:7.3.9          50% | 100.0 MiB/s |  80.0 MiB |  00m00s", 2.5 / 14.0);
        near(
            "[4/4] Total  100% | 1 MiB/s | 9 MiB | 00m09s\nRunning transaction\n[1/8] Verify package files 100% | 1.0 KiB/s | 8.0 B | 00m00s",
            0.125,
        );
        // apt: the download has the total in front; the installation, at the very bottom.
        let apt = "45% [4 linux-image 12.3 MB/45.6 MB 27%]          10.2 MB/s 12s";
        near(apt, 0.45);
        assert_eq!((at(apt).speed.as_deref(), at(apt).left), (Some("10.2 MB/s"), Some(12)));
        near("Desempaquetando vim (2:9.1) ...\nProgreso: [ 67%] [##############################..............]", 0.67);
        near("( 3/12) upgrading linux                    [###########-----------]  50%", 2.5 / 12.0);
        near(" Total (3/12)   120.5 MiB  10.2 MiB/s 00:12 [######----------------]  31%", 0.31);
        near("Updating 3/12…  ████████     45%  10.2 MB/s  00:12", 2.45 / 12.0);
        // Downloads.
        let wget = "disco.iso           45%[========>           ] 120,50M  10,2MB/s    eta 12s";
        near(wget, 0.45);
        assert_eq!((at(wget).speed.as_deref(), at(wget).left), (Some("10,2 MB/s"), Some(12)));
        let curl = " 45  120M   45 54.0M    0     0  10.2M      0  0:00:11  0:00:05  0:00:06 10.5M";
        near(curl, 0.45);
        assert_eq!((at(curl).speed.as_deref(), at(curl).left), (Some("10.5 MB/s"), Some(6)));
        near("######################                    45,3%", 0.453);
        // The new format, with and without the time left, and without knowing the total.
        let new = " 45  2.86M  45  1.31M   0      0  1.30M      0   00:02   00:01   00:01  1.30M";
        near(new, 0.45);
        assert_eq!((at(new).speed.as_deref(), at(new).left), (Some("1.30 MB/s"), Some(1)));
        near(" 68  2.86M  68  1.95M   0      0 995.3k      0   00:02   00:02         995.4k", 0.68);
        let big = "  7 18.62G   7  1.31G   0      0  1.30M      0 4:02:58   00:01 4:02:57  1.30M";
        assert_eq!((at(big).part, at(big).left), (Some(0.07), Some(4 * 3600 + 2 * 60 + 57)));
        near("  1 18.62T   1  1.31G   0      0  1.30M      0  12d 04h   00:01  12d 04h  1.30M", 0.01);
        let blind = "100  1.31M   0  1.31M   0      0  1.30M      0           00:01          1.30M";
        assert_eq!(at(blind).part, None);
        near("[download]  45.3% of  120.50MiB at   10.20MiB/s ETA 00:12", 0.453);
        assert_eq!(at("[download]  45.3% of  120.50MiB at   10.20MiB/s ETA 01:12").left, Some(72));
        near("[#2089b0 400.0KiB/33.2MiB(1%) CN:1 DL:115.7KiB ETA:4m51s]", 0.01);
        assert_eq!(at("[#2089b0 400.0KiB/33.2MiB(1%) CN:1 DL:115.7KiB ETA:4m51s]").left, Some(291));
        near("Receiving objects:  45% (123/273), 10.20 MiB | 5.10 MiB/s", 0.45);
        near("   ━━━━━━━━━━━━╸━━━━━━━━━━━━━━━━ 30.0/120.0 MB 10.2 MB/s eta 0:00:08", 0.25);
        near("pulling 6a0746a1ec1a:  45% ▕████████          ▏ 2.1 GB/4.7 GB   50 MB/s     52s", 0.45);
        near("Copying blob abc [====>-----] 10.0MiB / 40.0MiB | 10.0 MiB/s", 0.25);
        near(
            "a1b2c3d4e5f6: Pull complete\nb1b2c3d4e5f6: Downloading [==>   ]  10MB/40MB\nc1b2c3d4e5f6: Waiting",
            (1.0 + 0.1875) / 3.0,
        );
        near("  1,234,567  45%   10.20MB/s    0:00:12 (xfr#5, to-chk=3/12)", 0.45);
        // Building.
        near("   Compiling syn v2.0\n    Building [=======>        ] 45/123: foo, bar(build)", 45.0 / 123.0);
        near("[45/90] Building CXX object a.cc.o", 0.5);
        near("[ 45%] Building CXX object src/a/b.cc.o", 0.45);
    }

    #[test]
    fn what_it_is_not() {
        for l in [
            "",
            "   ",
            "make: Nada que hacer para 'all'.",
            "gcc -c src/12/34.c -o 5",
            "2026/12/21 10:00",
            "150% of something",
            "%",
            "/",
            "1/",
            "x/y MB",
            "[a/b]",
            "100",
            "day 3/12",
            "http://a.org/3/12",
        ] {
            assert_eq!(at(l).part, None, "{l:?}");
        }
        assert_eq!(count("[13/12]"), None);
    }

    #[test]
    fn when_it_asks() {
        for l in [
            "¿Está de acuerdo [s/N]?: ",
            "Is this ok [y/N]:",
            "Do you want to continue? [Y/n] ",
            "¿Desea continuar? [S/n]",
            ":: Proceed with installation? [Y/n] ",
            "[sudo] contraseña para ana: ",
            "Password: ",
            "Continue? (y/n/a)",
        ] {
            assert!(at(l).asks, "{l}");
        }
        for l in ["[ 3/12] something", "done (a/b/c.txt)", "Total [45/90]", "hello:"] {
            assert!(!at(l).asks, "{l}");
        }
    }

    /// Each program's bar: where it is and how much of it is filled.
    #[test]
    fn where_the_bar_is() {
        let see = |l: &str| {
            let row: Vec<char> = l.chars().collect();
            // “·” marks what is in gray (rich, pip): here, from the first ╺ or after the ╸.
            let mut ink = vec![1u64; row.len()];
            if let Some(i) = row.iter().position(|c| matches!(c, '╸' | '╺')) {
                ink[i + 1..].fill(2);
            }
            bar(&row, &ink).map(|b| (row[b.from..b.to].iter().collect::<String>(), b.part))
        };
        for (l, inside, part) in [
            ("disco.iso   45%[========>           ] 120,50M  10,2MB/s", "========>           ", Some(0.45)),
            ("Progreso: [ 67%] [####################..........]", "####################..........", Some(0.667)),
            ("( 3/12) upgrading linux      [###########-----------]  50%", "###########-----------", Some(0.5)),
            ("(1/2) linux  [-----C  o  o  o ]  30%", "-----C  o  o  o ", Some(0.375)),
            ("    Building [=======>        ] 45/123: foo, bar(build)", "=======>        ", Some(0.5)),
            ("b1b2c3d4e5f6: Downloading [==>       ]  10MB/40MB", "==>       ", Some(0.3)),
            ("pulling 6a0746a1ec1a:  45% ▕████████          ▏ 2.1 GB/4.7 GB", "████████          ", Some(0.444)),
            (" 45%|████▌     | 45/100 [00:05<00:06,  8.97it/s]", "████▌     ", Some(0.5)),
            ("   ━━━━━━━━━━━━╸━━━━━━━━━━━━━━━━ 30.0/120.0 MB 10.2 MB/s", "━━━━━━━━━━━━╸━━━━━━━━━━━━━━━━", Some(0.414)),
            ("Updating 3/12…  ████████              45%  10.2 MB/s", "████████            ", Some(0.4)),
            ("######################                    45,3%", "######################                  ", Some(0.55)),
            ("npm ████████░░░░░░░░ thing", "████████░░░░░░░░", Some(0.5)),
            ("[1/4] kernel-core-0:7.3.9   30% [=====      ] |  25.6 MiB/s |", "=====      ", Some(0.4545)),
            ("[--------------------]   0%", "--------------------", None),
            ("numpy    -------------------- 1.2 MiB/15.5 MiB", "--------------------", None),
            ("Copying blob a1b2 [=====>--------] 10.0MiB / 40.0MiB", "=====>--------", Some(0.43)),
            ("[####################] 100%", "####################", Some(1.0)),
        ] {
            let (got, k) = see(l).unwrap_or_else(|| panic!("did not see the bar: {l}"));
            assert_eq!(got, inside, "{l}");
            assert!(k.zip(part).map_or(k == part, |(a, b)| (a - b).abs() < 0.01), "{k:?} and not {part:?}: {l}");
        }
        for l in [
            "",
            "ls -la [file]",
            "Is this ok [y/N]: ",
            "[1/4] kernel-core 100% |  25.6 MiB/s |  17.8 MiB |  00m01s",
            "| name   | value |",
            "# title of a file",
            "### another title ###",
            "[ OK ] thing",
            "[45/90] Building CXX object a.cc.o",
            "arr[i] = f(x)",
            "(#[cfg(test)])",
            "── section ──",
            "--------------------",
            "name      -------------------- date",
            "███ 3 things",
            "[2026-12-22]",
        ] {
            assert_eq!(see(l), None, "{l}");
        }
    }

    #[test]
    fn the_row_alone() {
        let near = |l: &str, want: f32| assert!((alone(l).unwrap() - want).abs() < 0.006, "{l}: {:?}", alone(l));
        near("[ 3/14] Upgrading kernel-core-0:7.3.9          50% | 100.0 MiB/s |", 0.5);
        near("45% [4 linux-image 12.3 MB/45.6 MB 27%]   10.2 MB/s 12s", 0.45);
        near("[45/90] Building CXX object a.cc.o", 0.5);
        near("Downloading  10MB/40MB", 0.25);
        near("[download]  45.0% of  120.00MiB at   10.20MiB/s ETA 00:12", 0.45);
        near("Copying blob a1b2c3d4e5f6 [=====>--------] 10.0MiB / 40.0MiB | 5.0 MiB/s", 0.25);
        near("disco.iso          45%  120MB  10.2MB/s   00:12 ETA", 0.45);
        near("    1,234,567  45%   10.20MB/s    0:00:05 (xfr#3, to-chk=12/20)", 0.45);
        near("Receiving objects:  45% (450/1000), 10.20 MiB | 5.10 MiB/s", 0.45);
        near(" 68  2.86M  68  1.95M   0      0 995.3k      0   00:02   00:02         995.4k", 0.68);
        near(" 45  120M   45 54.0M    0     0  10.2M      0  0:00:11  0:00:05  0:00:06 10.5M", 0.45);
        assert_eq!(alone("gcc -c a.c -o a.o"), None);
    }

    /// Nothing a program writes can break it.
    #[test]
    fn any_input() {
        let mut s = 7u64;
        let bits = [
            "%",
            "/",
            "45",
            " ",
            "[",
            "]",
            ":",
            "MB",
            "MiB/s",
            "é",
            "…",
            "1.2.3",
            ",",
            "eta",
            "0:00",
            "ETA:",
            "K",
            "99999999999",
            "of ",
            "de ",
            "━",
            "Total",
            "abcdefabcdef: ",
            "####",
            "   ",
            "|",
            "█▌",
            "░░░",
            "╸━━━━━━",
            "----",
        ];
        for _ in 0..20_000 {
            let mut l = String::new();
            for _ in 0..12 {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                l.push_str(bits[(s % bits.len() as u64) as usize]);
            }
            let r = at(&l);
            assert!(r.part.is_none_or(|p| (0.0..=1.0).contains(&p)), "{l}: {r:?}");
            let _ = recognize(&l);
            let row: Vec<char> = l.chars().collect();
            let ink: Vec<u64> = row.iter().map(|c| u64::from(*c as u32) % 3).collect();
            if let Some(b) = bar(&row, &ink) {
                assert!(b.from < b.to && b.to <= row.len() && b.part.is_none_or(|p| (0.0..=1.0).contains(&p)), "{l}");
            }
            assert!(alone(&l).is_none_or(|p| (0.0..=1.0).contains(&p)), "{l}");
        }
    }
}
