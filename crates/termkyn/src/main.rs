//! Termkyn: a terminal for Linux.

mod flatpak;
mod host;
mod install;
mod ipc;
mod kbd;
mod out;
mod place;
mod pty;
mod screen;
mod shell;
mod util;
mod wl;
mod x11;

use host::{Host, Open};
use std::process::ExitCode;
use termkyn_core::config::{Config, Language, PromptStyle};
use termkyn_core::i18n::{self, later, tr};
use termkyn_core::text::Fonts;
use termkyn_core::{trf, xdg};

/// Wayland if available; otherwise, X11. `TERMKYN_DISPLAY=x11` chooses.
fn connect() -> Result<Box<dyn screen::Screen>, String> {
    let want = std::env::var("TERMKYN_DISPLAY").unwrap_or_default();
    let mut why = Vec::new();
    if want != "x11" {
        match wl::Wayland::connect() {
            Ok(w) => return Ok(Box::new(w)),
            Err(e) => why.push(format!("Wayland: {e}")),
        }
    }
    match x11::X11::connect() {
        Ok(x) => Ok(Box::new(x)),
        Err(e) => {
            why.push(format!("X11: {e}"));
            Err(why.join("; "))
        }
    }
}

/// The options: what they are called and what they do.
const OPTIONS: &[(&str, &str)] = &[
    ("-e, --run …", later("Runs that program instead of the shell. Goes last.")),
    ("--folder=…", later("Starts in that folder.")),
    ("--dropdown", later("Shows or hides the drop-down (for a keyboard shortcut).")),
    ("--settings", later("Opens the settings.")),
    ("--install", later("Copies it to your folder and adds it to the application menu.")),
    ("--uninstall", later("Deletes what installing created (the configuration stays).")),
    ("--version", later("Shows the version.")),
];

fn help() -> String {
    let w = OPTIONS.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    let mut out = format!(
        "Termkyn: {}\n\n{}\n\n",
        tr("a simple, complete terminal"),
        tr("Usage: termkyn [options] [folder or program]")
    );
    for (name, does) in OPTIONS {
        out.push_str(&format!("  {name:w$}  {}\n", tr(does)));
    }
    out
}

#[derive(Debug, Default, PartialEq)]
enum Do {
    #[default]
    Window,
    DropDown,
    Settings,
    Install,
    Uninstall,
    Help,
    Version,
}

#[derive(Debug, Default, PartialEq)]
struct Args {
    what: Do,
    cwd: String,
    argv: Vec<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (key, value) = match a.split_once('=') {
            Some((k, v)) if a.starts_with("--") => (k, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        match key {
            "--settings" => out.what = Do::Settings,
            "--dropdown" => out.what = Do::DropDown,
            "--install" => out.what = Do::Install,
            "--uninstall" => out.what = Do::Uninstall,
            "--help" | "-h" => out.what = Do::Help,
            "--version" | "-V" => out.what = Do::Version,
            "--folder" | "--workdir" | "--working-directory" => {
                let v = value.or_else(|| it.next().cloned());
                out.cwd = v.ok_or_else(|| trf!("Something is missing after {}", key))?;
            }
            // Some desktops pass it; the title is set by each tab.
            "--title" | "-T" => {
                let _ = value.or_else(|| it.next().cloned());
            }
            "-e" | "-x" | "--run" | "--" => {
                out.argv.extend(value);
                out.argv.extend(it.by_ref().cloned());
            }
            k if k.starts_with('-') => return Err(format!("{}\n\n{}", trf!("There is no option {}", k), help())),
            _ if out.cwd.is_empty() && std::path::Path::new(a).is_dir() => out.cwd = a.clone(),
            _ => {
                out.argv.push(a.clone());
                out.argv.extend(it.by_ref().cloned());
            }
        }
    }
    // A single string with spaces is a whole command, as one would type it.
    if let [one] = out.argv.as_slice()
        && one.contains(char::is_whitespace)
        && !std::path::Path::new(one).is_file()
    {
        out.argv = vec!["/bin/sh".into(), "-c".into(), one.clone()];
    }
    Ok(out)
}

/// Where Dokyn's configuration is, to start with the same look.
fn dokyn() -> std::path::PathBuf {
    xdg::config_home().join("dokyn").join("config.toml")
}

fn main() -> ExitCode {
    if let Err(e) = flatpak::leave() {
        eprintln!("termkyn: {e}");
        return ExitCode::FAILURE;
    }
    util::now();
    let path = Config::path();
    i18n::set(Config::read(&path).map_or(Language::Auto, |c| c.general.language));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args = match parse(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let done = |r: Result<(), String>, said: String| match r {
        Ok(()) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("termkyn: {e}");
            ExitCode::FAILURE
        }
    };
    match args.what {
        Do::Help => {
            print!("{}", help());
            return ExitCode::SUCCESS;
        }
        Do::Version => {
            println!("termkyn {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Do::Install if flatpak::launcher().is_some() => {
            return done(Ok(()), tr("It’s there: open it from the menu like any application").into());
        }
        Do::Install => {
            return done(
                install::install(),
                trf!("Done: it is now in the application menu ({}).", install::paths().bin.display()),
            );
        }
        Do::Uninstall => {
            return done(
                install::uninstall(),
                trf!("Done. The configuration was kept in {}.", Config::dir().display()),
            );
        }
        Do::DropDown if ipc::toggle() => return ExitCode::SUCCESS,
        _ => {}
    }
    // It is looked for while the rest gets ready.
    let fonts = Fonts::load();
    install::update();
    // A relative path is from where it was called.
    if args.cwd.is_empty() {
        args.cwd = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
        // From the menu it starts just anywhere: then the home folder is used.
        if args.cwd == "/" {
            args.cwd.clear();
        }
    } else if !args.cwd.starts_with('~')
        && let Ok(d) = std::fs::canonicalize(&args.cwd)
    {
        args.cwd = d.display().to_string();
    }
    let (mut cfg, trouble, existed) = Config::load_from(&path, &dokyn());
    if !existed && shell::own_prompt(&cfg) {
        cfg.prompt.style = PromptStyle::Own;
    }
    i18n::set(cfg.general.language);
    if !existed && let Err(e) = cfg.save_to(&path) {
        eprintln!("termkyn: {e}");
    }
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    let run = || -> Result<(), String> {
        let mut h = Host::new(connect()?, cfg, fonts)?;
        match args.what {
            Do::Settings => h.open_settings(token),
            what => {
                let dropdown = what == Do::DropDown;
                if dropdown {
                    h.ipc = ipc::listen();
                }
                h.open_window(Open { cwd: args.cwd, argv: args.argv, first: !dropdown, token, dropdown });
            }
        }
        if let Some(t) = trouble {
            eprintln!("termkyn: {t}");
            h.say_all(&t, "warning");
        } else if !existed && std::env::var_os("APPIMAGE").is_some() && !install::installed() {
            h.say_all(tr("To have it in the application menu: Settings, About"), "info");
        }
        let r = h.run();
        if h.ipc.is_some() {
            ipc::cleanup();
        }
        r
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("termkyn: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Args {
        parse(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn options() {
        assert_eq!(p(&[]), Args::default());
        assert_eq!(p(&["/usr"]).cwd, "/usr");
        assert_eq!(
            p(&["--folder=/usr", "-e", "htop", "-d", "5"]),
            Args { what: Do::Window, cwd: "/usr".into(), argv: vec!["htop".into(), "-d".into(), "5".into()] }
        );
        assert_eq!(p(&["--workdir", "/usr"]).cwd, "/usr");
        assert_eq!(p(&["htop", "--version"]).argv, ["htop", "--version"]);
        assert_eq!(p(&["-e", "echo hi; read"]).argv, ["/bin/sh", "-c", "echo hi; read"]);
        assert_eq!(p(&["--dropdown"]).what, Do::DropDown);
        assert!(parse(&["--nothing".into()]).is_err() && parse(&["--folder".into()]).is_err());
        // Every option in the help exists.
        for (o, _) in OPTIONS {
            let o = o.split(", ").last().unwrap().trim_end_matches(['…', '=', ' ']);
            let a = if o.ends_with("folder") { format!("{o}=/") } else { o.into() };
            assert!(parse(&[a]).is_ok(), "{o}");
        }
    }
}
