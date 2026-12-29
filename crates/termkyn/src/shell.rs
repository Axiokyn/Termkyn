//! What each pane starts with: the user's shell, set up to report where each command starts
//! and how it ends, and the variables programs see.

use std::path::{Path, PathBuf};
use termkyn_core::config::Config;
use termkyn_core::theme::{self, SystemLook};
use termkyn_core::xdg;
use termkyn_core::{prompt, sysinfo, welcome};

const BASH: &str = include_str!("../data/termkyn.bash");
const ZSHENV: &str = include_str!("../data/zshenv.zsh");
const ZSH: &str = include_str!("../data/termkyn.zsh");
const FISH: &str = include_str!("../data/termkyn.fish");

/// How to start a program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    /// It is the shell (not a standalone program).
    pub shell: bool,
}

/// What programs must not inherit: it belongs to another terminal, or to the AppImage.
pub const FORGET: &[&str] = &[
    "APPDIR",
    "APPIMAGE",
    "ARGV0",
    "OWD",
    "APPIMAGE_EXTRACT_AND_RUN",
    "XDG_ACTIVATION_TOKEN",
    "DESKTOP_STARTUP_ID",
    "WINDOWID",
    "VTE_VERSION",
    "KONSOLE_VERSION",
    "KONSOLE_DBUS_SERVICE",
    "KONSOLE_DBUS_SESSION",
    "KONSOLE_DBUS_WINDOW",
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "ALACRITTY_WINDOW_ID",
    "WEZTERM_PANE",
    "TERM_SESSION_ID",
    "TERMINFO",
    "TERMINFO_DIRS",
    "TERMCAP",
    "LINES",
    "COLUMNS",
    "NO_COLOR",
    "TMUX",
    "STY",
];

/// Where the files the shells read are kept.
pub fn data_dir() -> PathBuf {
    xdg::data_home().join("termkyn/shell")
}

/// Leaves the chosen prompt where the shells read it, including the ones already open.
pub fn style(cfg: &Config, sys: &SystemLook) {
    let logo = welcome::brand(&sysinfo::ids(Path::new("/"))).map(|b| b.0);
    write(&data_dir().join("style"), &prompt::line(&cfg.prompt, logo, theme::background(cfg, sys)));
}

fn write(p: &Path, text: &str) {
    if std::fs::read_to_string(p).is_ok_and(|t| t == text) {
        return;
    }
    // Whole or nothing: there may be a shell reading it.
    if let Err(e) = xdg::write_atomic(p, text.as_bytes()) {
        eprintln!("termkyn: {}: {e}", p.display());
    }
}

/// Writes them if they are missing (or if they are from another version).
pub fn prepare() {
    let d = data_dir();
    let files = [
        ("termkyn.bash", BASH),
        ("zsh/.zshenv", ZSHENV),
        ("zsh/termkyn.zsh", ZSH),
        ("data/fish/vendor_conf.d/termkyn.fish", FISH),
    ];
    for (name, text) in files {
        write(&d.join(name), text);
    }
}

fn executable(p: &Path) -> bool {
    rustix::fs::access(p, rustix::fs::Access::EXEC_OK).is_ok() && p.is_file()
}

/// The user's shell.
fn user_shell(cfg: &Config) -> Vec<String> {
    let own: Vec<String> = cfg.r#use.shell.split_whitespace().map(String::from).collect();
    if let Some(p) = own.first()
        && (executable(Path::new(p)) || !p.contains('/'))
    {
        return own;
    }
    let env = std::env::var("SHELL").ok().filter(|s| executable(Path::new(s)));
    let passwd = || {
        let uid = rustix::process::getuid().as_raw().to_string();
        let text = std::fs::read_to_string("/etc/passwd").ok()?;
        let l = text.lines().find(|l| l.split(':').nth(2) == Some(&uid))?;
        l.split(':').nth(6).filter(|s| executable(Path::new(s))).map(String::from)
    };
    let any = || ["/bin/bash", "/usr/bin/bash"].into_iter().find(|s| executable(Path::new(s))).map(String::from);
    vec![env.or_else(passwd).or_else(any).unwrap_or_else(|| "/bin/sh".into())]
}

/// What the user's shell is called.
pub fn name(cfg: &Config) -> String {
    user_shell(cfg).first().map(|p| base_name(p).to_string()).unwrap_or_default()
}

/// Did the user already set up a special prompt (starship and the like)? It is respected.
pub fn own_prompt(cfg: &Config) -> bool {
    let home = xdg::home();
    let files: &[&str] = match name(cfg).as_str() {
        "zsh" => &[".zshrc", ".config/zsh/.zshrc", ".zprofile"],
        "fish" => &[".config/fish/config.fish", ".config/fish/fish_plugins"],
        _ => &[".bashrc", ".bash_profile", ".profile"],
    };
    files.iter().filter_map(|f| std::fs::read_to_string(home.join(f)).ok()).any(|t| prompt::has_own(&t))
}

/// The bare name of a program.
pub fn base_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p).trim_start_matches('-')
}

pub fn is_shell(name: &str) -> bool {
    matches!(
        name,
        "bash" | "zsh" | "fish" | "sh" | "dash" | "ksh" | "mksh" | "nu" | "elvish" | "xonsh" | "tcsh" | "csh" | "ash"
    )
}

/// Prepares the start of a pane. With an empty `argv`, the shell.
pub fn plan(cfg: &Config, argv: &[String], cwd: &str) -> Launch {
    let home = xdg::home();
    let wanted = if let Some(rest) = cwd.strip_prefix("~") {
        home.join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(cwd)
    };
    let cwd = if cwd.is_empty() || !wanted.is_dir() { home } else { wanted };
    let mut l = Launch { argv: argv.to_vec(), env: Vec::new(), cwd, shell: argv.is_empty() };
    let mut set = |k: &str, v: String| l.env.push((k.into(), v));
    // With the name every machine knows, including the ones visited over ssh.
    set("TERM", "xterm-256color".into());
    set("COLORTERM", "truecolor".into());
    set("TERM_PROGRAM", "Termkyn".into());
    set("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION").into());
    if argv.is_empty() {
        l.argv = user_shell(cfg);
        if cfg.commands.integration && l.argv.len() == 1 {
            integrate(&mut l, &data_dir());
        }
    }
    l
}

fn integrate(l: &mut Launch, d: &Path) {
    let name = base_name(&l.argv[0]).to_string();
    let path = |p: &str| d.join(p).to_string_lossy().into_owned();
    match name.as_str() {
        "bash" if d.join("termkyn.bash").is_file() => l.argv.extend(["--rcfile".into(), path("termkyn.bash")]),
        "zsh" if d.join("zsh/.zshenv").is_file() => {
            if let Ok(z) = std::env::var("ZDOTDIR") {
                l.env.push(("TERMKYN_ZDOTDIR".into(), z));
            }
            l.env.push(("ZDOTDIR".into(), path("zsh")));
        }
        "fish" if d.join("data").is_dir() => {
            let old = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty());
            let old = old.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
            l.env.push(("XDG_DATA_DIRS".into(), format!("{}:{old}", path("data"))));
            l.env.push(("TERMKYN_DATA".into(), path("data")));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termkyn_core::color::Rgba;

    #[test]
    fn launches() {
        let cfg = Config::default();
        let l = plan(&cfg, &["htop".into()], "/not/there");
        assert_eq!((l.argv, l.shell, l.cwd), (vec!["htop".to_string()], false, xdg::home()));
        let l = plan(&cfg, &[], "/usr");
        assert!(l.shell && l.cwd == Path::new("/usr") && Path::new(&l.argv[0]).is_file());
        let mut own = Config::default();
        own.r#use.shell = "/not/here".into();
        assert_ne!(plan(&own, &[], "").argv[0], "/not/here", "if it is not there, the usual one");
        own.r#use.shell = "/bin/sh -i".into();
        assert_eq!(plan(&own, &[], "").argv, ["/bin/sh", "-i"]);
    }

    /// Whoever exports PROMPT_COMMAND or PS1 passes them on to the shells opened inside (tmux, for
    /// example), which do not have Termkyn's functions: they must not complain.
    #[test]
    fn bash_inside_bash() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let d = std::env::temp_dir().join(format!("termkyn-bash-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("folder");
        std::fs::write(
            d.join(".bashrc"),
            "export PS1='$ '\nexport PROMPT_COMMAND='echo \"own $? ${mine-no}\"'\nmine=yes\n",
        )
        .and_then(|()| std::fs::write(d.join("rc"), BASH))
        .expect("files");
        let child = Command::new("bash")
            .args(["--rcfile"])
            .arg(d.join("rc"))
            .arg("-i")
            .env_clear()
            .env("HOME", &d)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let Ok(mut child) = child else { return };
        let orders = "(exit 3)\nbash --norc -i\n(exit 4)\nexit 0\nexit 0\n";
        child.stdin.take().expect("input").write_all(orders.as_bytes()).expect("write");
        let o = child.wait_with_output().expect("finish");
        let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let _ = std::fs::remove_dir_all(&d);
        assert!(!err.contains("__termkyn") && !err.contains("command not found"), "{err}");
        for want in ["own 0 yes", "own 3 yes", "own 4 no", "\x1b]133;D;3\x07"] {
            assert!(out.contains(want), "missing {want:?} in {out:?}\n{err:?}");
        }
    }

    /// The shell says what it has besides the programs: once, and again when it changes.
    #[test]
    fn words_in_bash() {
        let rc = [(".bashrc", "alias mia='ls -a'\nhello() { :; }\n_hidden() { :; }\n"), ("rc", BASH)];
        let orders = "true\nPATH=$PATH:/opt/venv\nfalse\nalias otra=ls\nexit\n";
        words("bash", &["bash", "--rcfile", "HOME_DIR/rc", "-i"], &rc, orders);
    }

    /// `TERMKYN_ZSH=… cargo test words_in`
    #[test]
    fn words_in_zsh() {
        let zsh = which("TERMKYN_ZSH", "zsh");
        let own = "alias mia='ls -a'\nhello() { : }\n_hidden() { : }\nsetopt ksh_arrays sh_word_split\n\
                   source ~/zsh/termkyn.zsh\n";
        let rc = [("zsh/.zshrc", own), ("zsh/termkyn.zsh", ZSH)];
        words("zsh", &[&zsh, "-i"], &rc, "true\nPATH=$PATH:/opt/venv\nfalse\nalias otra=ls\nexit\n");
    }

    fn words(name: &str, args: &[&str], rc: &[(&str, &str)], orders: &str) {
        let Some((d, out, err)) = talk(&format!("words-{name}"), args, rc, orders) else { return };
        let _ = std::fs::remove_dir_all(&d);
        let said: Vec<(Vec<&str>, &str)> = out
            .split("\x1b]133;W;n=")
            .skip(1)
            .map(|s| s.split('\x07').next().and_then(|s| s.split_once(";p=")).expect("both"))
            .map(|(n, p)| (n.split(' ').collect(), p))
            .collect();
        assert_eq!(said.len(), 3, "{name}: {out:?}\n{err}");
        for w in ["cd", "echo", "if", "mia", "hello"] {
            assert!(said[0].0.contains(&w), "{name}: {w} is missing in {:?}", said[0]);
        }
        assert!(!said[0].0.contains(&"_hidden") && !said[1].0.contains(&"otra") && said[2].0.contains(&"otra"));
        // Only zsh takes `#` as one more word when typing.
        assert_eq!(said[0].0.contains(&termkyn_vt::ink::NO_NOTES), name == "zsh");
        assert!(!said[0].1.contains("/opt/venv") && said[1].1.ends_with(":/opt/venv"), "{name}: {said:?}");
        assert!(!err.contains("termkyn"), "no complaints: {err}");
    }

    /// All the styles, with different options: the row the shell builds has to be the
    /// same one shown in the settings.
    fn cases() -> Vec<termkyn_core::config::Prompt> {
        use termkyn_core::config::{Prompt, PromptColors, PromptStyle};
        let mut out = Vec::new();
        for (i, style) in PromptStyle::ALL.iter().copied().filter(|s| *s != PromptStyle::Own).enumerate() {
            // One from the text colors, and one of its own.
            let colors = PromptColors::ALL[i % 4];
            out.push(Prompt { style, colors, ..Prompt::default() });
            let colors = PromptColors::ALL[4 + i % (PromptColors::ALL.len() - 4)];
            out.push(Prompt { style, colors, user: false, own_line: true, space: true, ..Prompt::default() });
            out.push(Prompt { style, colors, git: false, ..Prompt::default() });
        }
        out
    }

    /// A folder with a malicious repository: the branch name tries to run something.
    const TRAP: &str = "x$(touch TRAPPED)`touch TRAPPED`%n\\u%{";

    /// Runs `orders` in a shell with a fake home. Returns what it wrote.
    fn talk(name: &str, args: &[&str], rc: &[(&str, &str)], orders: &str) -> Option<(PathBuf, String, String)> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let d = std::env::temp_dir().join(format!("termkyn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let deep = d.join("one/two/three/four");
        std::fs::create_dir_all(deep.join(".git")).expect("folder");
        std::fs::write(deep.join(".git/HEAD"), format!("ref: refs/heads/{TRAP}\n")).expect("branch");
        for (p, t) in rc {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().expect("folder")).and_then(|()| std::fs::write(p, t)).expect("file");
        }
        for (i, c) in cases().iter().enumerate() {
            std::fs::write(d.join(format!("case{i}")), prompt::line(c, Some('L'), Rgba::BLACK)).expect("case");
        }
        let args: Vec<String> = args.iter().map(|a| a.replace("HOME_DIR", &d.to_string_lossy())).collect();
        let child = Command::new(&args[0])
            .args(&args[1..])
            .env_clear()
            .envs([("HOME", d.as_os_str()), ("USER", "ana".as_ref()), ("LANG", "C.UTF-8".as_ref())])
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("ZDOTDIR", d.join("zsh"))
            .env("TERM", "xterm-256color")
            // Some prompts say the folder, and the one of the project is called like what is looked for.
            .current_dir(&d)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        // Not installed: nothing to test.
        let mut child = child.ok()?;
        child.stdin.take().expect("input").write_all(orders.as_bytes()).expect("write");
        let o = child.wait_with_output().expect("finish");
        let (out, err) =
            (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned());
        let trapped = d.join("TRAPPED").exists() || deep.join("TRAPPED").exists();
        assert!(!trapped, "{name}: something that came from a folder was run\n{err}");
        Some((d, out, err))
    }

    /// Compares each prompt the shell printed with the one in the settings.
    fn compare(name: &str, out: &str, who: &str) {
        let clean = |s: &str| {
            let s = s.replace(['\u{1}', '\u{2}'], "").replace("\r\n", "\n");
            s.replace("\x1b]133;A;redraw=last\x07", "").replace("\x1b]133;A\x07", "").replace("\x1b]133;B\x07", "")
        };
        let got: Vec<&str> = out.split('\u{1e}').collect();
        let all = cases();
        assert_eq!(got.len(), all.len() * 2 + 1, "{name}: {out:?}");
        for (i, c) in all.iter().enumerate() {
            for failed in [false, true] {
                let now =
                    prompt::Now { user: who, dir: "…/two/three/four", branch: TRAP, failed, ..Default::default() };
                let want = prompt::render(c, Some('L'), Rgba::BLACK, &now).expect("with a style");
                let said = got[i * 2 + usize::from(failed)];
                assert_eq!(clean(said), clean(&want), "{name}: {c:?}");
            }
        }
    }

    #[test]
    fn prompt_in_bash() {
        let n = cases().len();
        let orders = format!(
            "cd ~/one/two/three/four\nfor i in {{0..{}}}; do cp ~/case$i ~/style; for r in 0 1; do \
             __termkyn_prompt $r; printf '%s\\x1e' \"${{PS1@P}}\"; done; done > ~/said\n\
             printf '%s\\x1e' \"$(id -un)@${{HOSTNAME%%.*}}\" > ~/who\n\
             printf '1\\x1fown\\x1f.\\n' > ~/style\n__termkyn_prompt 0; printf 'once more %s\\n' \"$PS1\"\nexit\n",
            n - 1
        );
        let rc = [(".bashrc", "PS1='mine> '\n"), ("rc", BASH)];
        let Some((d, out, err)) = talk("prompt", &["bash", "--rcfile", "HOME_DIR/rc", "-i"], &rc, &orders) else {
            return;
        };
        let said = std::fs::read_to_string(d.join("said")).unwrap_or_default();
        let who = std::fs::read_to_string(d.join("who")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&d);
        let who = who.trim_end_matches('\u{1e}');
        let (user, host) = who.split_once('@').expect("who");
        let named = host != "localhost" && host.contains(|c: char| !c.is_ascii_digit());
        let who = if named { who } else { user };
        compare("bash", &said, who);
        assert!(out.contains("mine> "), "their own comes back: {out:?}\n{err}");
        assert!(!err.contains("rc: "), "no complaints: {err}");
    }

    /// Which one to use: the machine's, or the one the variable says (to test one not installed).
    fn which(var: &str, name: &str) -> String {
        std::env::var(var).unwrap_or_else(|_| name.into())
    }

    fn me(host_in: &str) -> String {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
        let full = std::env::var("HOSTNAME").unwrap_or_else(|_| read("/proc/sys/kernel/hostname"));
        let short = full.split('.').next().unwrap_or_default();
        let named = short != "localhost" && short.contains(|c: char| !c.is_ascii_digit());
        if named { format!("{host_in}@{short}") } else { host_in.into() }
    }

    /// `TERMKYN_ZSH=… cargo test prompt_in`
    #[test]
    fn prompt_in_zsh() {
        let zsh = which("TERMKYN_ZSH", "zsh");
        let n = cases().len() - 1;
        let orders = format!(
            "cd ~/one/two/three/four\nfor i in {{0..{n}}}; do cp ~/case$i ~/style; for r in 0 1; do \
             __termkyn_prompt $r; print -rn -- \"${{(%)PS1}}\"$'\\x1e'; done; done > ~/said\n\
             print -r -- \"${{(%):-%n}}\" > ~/who\n\
             print -r -- $'1\\x1fown\\x1f.' > ~/style\n__termkyn_prompt 0; print -r -- \"once more $PS1\"\nexit\n"
        );
        // With the options that most change how a text is understood.
        let rc = [
            ("zsh/.zshrc", "PS1='mine> '\nsetopt prompt_subst ksh_arrays sh_word_split\nsource ~/zsh/termkyn.zsh\n"),
            ("zsh/termkyn.zsh", ZSH),
        ];
        let Some((d, out, err)) = talk("prompt-zsh", &[&zsh, "-i"], &rc, &orders) else { return };
        let said = std::fs::read_to_string(d.join("said")).unwrap_or_default();
        let who = std::fs::read_to_string(d.join("who")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&d);
        assert!(!said.is_empty(), "{out:?}\n{err}");
        compare("zsh", &said, &me(who.trim()));
        assert!(out.contains("once more") && out.contains("mine> "), "their own comes back: {out:?}\n{err}");
        assert!(!err.contains("termkyn"), "no complaints: {err}");
    }

    /// `TERMKYN_FISH=… cargo test prompt_in`
    #[test]
    fn prompt_in_fish() {
        let fish = which("TERMKYN_FISH", "fish");
        let n = cases().len() - 1;
        let orders = format!(
            "cd ~/one/two/three/four\nset -g TERMKYN_DATA ~/data\nsource ~/data/rc.fish\n\
             function fish_prompt; echo -n 'mine> '; end\n\
             for i in (seq 0 {n}); cp ~/case$i ~/style; __termkyn_choose; for r in 0 1; \
             if test $r = 0; true; else; false; end; fish_prompt; printf '\\x1e'; end; end > ~/said\necho $USER > ~/who\n\
             printf '1\\x1fown\\x1f.\\n' > ~/style\n__termkyn_choose; echo once more (fish_prompt)\n"
        );
        let rc = [("data/rc.fish", FISH)];
        let Some((d, out, err)) = talk("prompt-fish", &[&fish, "-i", "-c", &orders], &rc, "") else { return };
        let said = std::fs::read_to_string(d.join("said")).unwrap_or_default();
        let who = std::fs::read_to_string(d.join("who")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&d);
        assert!(!said.is_empty(), "{out:?}\n{err}");
        compare("fish", &said, &me(who.trim()));
        assert!(out.contains("once more mine> "), "their own comes back: {out:?}\n{err}");
        assert!(err.trim().is_empty(), "no complaints: {err}");
    }
}
