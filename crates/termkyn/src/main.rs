//! Termkyn: una terminal para Linux.

mod host;
mod install;
mod ipc;
mod kbd;
mod out;
mod pty;
mod screen;
mod shell;
mod util;
mod wl;
mod x11;

use host::{Host, Open};
use std::process::ExitCode;
use termkyn_core::config::{Config, Language};
use termkyn_core::i18n::{self, later, tr};
use termkyn_core::{trf, xdg};

/// Wayland si lo hay; si no, X11. `TERMKYN_PANTALLA=x11` elige.
fn connect() -> Result<Box<dyn screen::Screen>, String> {
    let want = std::env::var("TERMKYN_PANTALLA").unwrap_or_default();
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

/// Las opciones: cómo se llaman en castellano, en los demás idiomas, y qué hacen.
const OPTIONS: &[(&str, &str, &str)] = &[
    ("-e, --ejecutar …", "-e, --run …", later("Corre ese programa en vez del intérprete. Va al final.")),
    ("--carpeta=…", "--folder=…", later("Empieza en esa carpeta.")),
    ("--desplegable", "--dropdown", later("Muestra o esconde la desplegable (para un atajo de teclado).")),
    ("--ajustes", "--settings", later("Abre los ajustes.")),
    ("--instalar", "--install", later("La copia a tu carpeta y la suma al menú de aplicaciones.")),
    ("--desinstalar", "--uninstall", later("Borra lo que se creó al instalar (la configuración queda).")),
    ("--version", "--version", later("Muestra la versión.")),
];

fn help() -> String {
    let es = i18n::current() == i18n::Lang::Es;
    let name = |o: &(&'static str, &'static str, &str)| if es { o.0 } else { o.1 };
    let w = OPTIONS.iter().map(|o| name(o).chars().count()).max().unwrap_or(0);
    let mut out = format!(
        "Termkyn: {}\n\n{}\n\n",
        tr("una terminal simple y completa"),
        tr("Uso: termkyn [opciones] [carpeta o programa]")
    );
    for o in OPTIONS {
        out.push_str(&format!("  {:w$}  {}\n", name(o), tr(o.2)));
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
            "--ajustes" | "--settings" => out.what = Do::Settings,
            "--desplegable" | "--dropdown" => out.what = Do::DropDown,
            "--instalar" | "--install" => out.what = Do::Install,
            "--desinstalar" | "--uninstall" => out.what = Do::Uninstall,
            "--ayuda" | "--help" | "-h" => out.what = Do::Help,
            "--version" | "--versión" | "-V" => out.what = Do::Version,
            "--carpeta" | "--folder" | "--workdir" | "--working-directory" => {
                let v = value.or_else(|| it.next().cloned());
                out.cwd = v.ok_or_else(|| trf!("Falta algo después de {}", key))?;
            }
            // Lo pasan algunos escritorios; el título lo pone cada pestaña.
            "--title" | "-T" => {
                let _ = value.or_else(|| it.next().cloned());
            }
            "-e" | "-x" | "--ejecutar" | "--run" | "--" => {
                out.argv.extend(value);
                out.argv.extend(it.by_ref().cloned());
            }
            k if k.starts_with('-') => return Err(format!("{}\n\n{}", trf!("No existe la opción {}", k), help())),
            _ if out.cwd.is_empty() && std::path::Path::new(a).is_dir() => out.cwd = a.clone(),
            _ => {
                out.argv.push(a.clone());
                out.argv.extend(it.by_ref().cloned());
            }
        }
    }
    // Una sola tira con espacios es una orden entera, como la escribiría uno.
    if let [one] = out.argv.as_slice()
        && one.contains(char::is_whitespace)
        && !std::path::Path::new(one).is_file()
    {
        out.argv = vec!["/bin/sh".into(), "-c".into(), one.clone()];
    }
    Ok(out)
}

/// Dónde está la configuración de Dokyn, para empezar con el mismo aspecto.
fn dokyn() -> std::path::PathBuf {
    xdg::config_home().join("dokyn").join("config.toml")
}

fn main() -> ExitCode {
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
        Do::Install => {
            return done(
                install::install(),
                trf!("Listo: ya está en el menú de aplicaciones ({}).", install::paths().bin.display()),
            );
        }
        Do::Uninstall => {
            return done(install::uninstall(), trf!("Listo. La configuración quedó en {}.", Config::dir().display()));
        }
        Do::DropDown if ipc::toggle() => return ExitCode::SUCCESS,
        _ => {}
    }
    install::update();
    // Una ruta relativa es desde donde se la llamó.
    if args.cwd.is_empty() {
        args.cwd = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
        // Desde el menú se arranca en cualquier lado: ahí va la carpeta personal.
        if args.cwd == "/" {
            args.cwd.clear();
        }
    } else if !args.cwd.starts_with('~')
        && let Ok(d) = std::fs::canonicalize(&args.cwd)
    {
        args.cwd = d.display().to_string();
    }
    let (cfg, trouble, existed) = Config::load_from(&path, &dokyn());
    i18n::set(cfg.general.language);
    if !existed && let Err(e) = cfg.save_to(&path) {
        eprintln!("termkyn: {e}");
    }
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    let run = || -> Result<(), String> {
        let mut h = Host::new(connect()?, cfg)?;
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
            h.say_all(tr("Para tenerla en el menú de aplicaciones: Ajustes, Acerca de"), "info");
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
    fn opciones() {
        assert_eq!(p(&[]), Args::default());
        assert_eq!(p(&["/usr"]).cwd, "/usr");
        assert_eq!(
            p(&["--folder=/usr", "-e", "htop", "-d", "5"]),
            Args { what: Do::Window, cwd: "/usr".into(), argv: vec!["htop".into(), "-d".into(), "5".into()] }
        );
        assert_eq!(p(&["--workdir", "/usr"]).cwd, "/usr");
        assert_eq!(p(&["htop", "--version"]).argv, ["htop", "--version"]);
        assert_eq!(p(&["-e", "echo hola; read"]).argv, ["/bin/sh", "-c", "echo hola; read"]);
        assert_eq!(p(&["--desplegable"]).what, Do::DropDown);
        assert!(parse(&["--nada".into()]).is_err() && parse(&["--carpeta".into()]).is_err());
        // Cada opción de la ayuda existe, en los dos idiomas.
        for (es, en, _) in OPTIONS {
            for o in [es, en] {
                let o = o.split(", ").last().unwrap().trim_end_matches(['…', '=', ' ']);
                let a = if o.ends_with("carpeta") || o.ends_with("folder") { format!("{o}=/") } else { o.into() };
                assert!(parse(&[a]).is_ok(), "{o}");
            }
        }
    }
}
