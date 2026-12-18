//! Con qué se arranca cada panel: el intérprete del usuario, preparado para avisar dónde empieza
//! y cómo termina cada comando, y las variables que ven los programas.

use std::path::{Path, PathBuf};
use termkyn_core::config::Config;
use termkyn_core::xdg;

const BASH: &str = include_str!("../datos/termkyn.bash");
const ZSHENV: &str = include_str!("../datos/zshenv.zsh");
const ZSH: &str = include_str!("../datos/termkyn.zsh");
const FISH: &str = include_str!("../datos/termkyn.fish");

/// Cómo arrancar un programa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    /// Es el intérprete (no un programa suelto).
    pub shell: bool,
}

/// Lo que no tienen que heredar los programas: es de otra terminal, o del AppImage.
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

/// Dónde quedan los archivos que leen los intérpretes.
fn data_dir() -> PathBuf {
    xdg::data_home().join("termkyn/interprete")
}

/// Los escribe si no están (o si son de otra versión).
pub fn prepare() {
    let d = data_dir();
    let files = [
        ("termkyn.bash", BASH),
        ("zsh/.zshenv", ZSHENV),
        ("zsh/termkyn.zsh", ZSH),
        ("datos/fish/vendor_conf.d/termkyn.fish", FISH),
    ];
    for (name, text) in files {
        let p = d.join(name);
        if std::fs::read_to_string(&p).is_ok_and(|t| t == text) {
            continue;
        }
        if let Err(e) = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&p, text)) {
            eprintln!("termkyn: {}: {e}", p.display());
        }
    }
}

fn executable(p: &Path) -> bool {
    rustix::fs::access(p, rustix::fs::Access::EXEC_OK).is_ok() && p.is_file()
}

/// El intérprete del usuario.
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

/// El nombre pelado de un programa.
pub fn base_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p).trim_start_matches('-')
}

pub fn is_shell(name: &str) -> bool {
    matches!(
        name,
        "bash" | "zsh" | "fish" | "sh" | "dash" | "ksh" | "mksh" | "nu" | "elvish" | "xonsh" | "tcsh" | "csh" | "ash"
    )
}

/// Prepara el arranque de un panel. Con `argv` vacío, el intérprete.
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
    // Con el nombre que conoce cualquier equipo, también los que se visitan por ssh.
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
        "fish" if d.join("datos").is_dir() => {
            let old = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty());
            let old = old.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
            l.env.push(("XDG_DATA_DIRS".into(), format!("{}:{old}", path("datos"))));
            l.env.push(("TERMKYN_DATOS".into(), path("datos")));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arranques() {
        let cfg = Config::default();
        let l = plan(&cfg, &["htop".into()], "/no/existe");
        assert_eq!((l.argv, l.shell, l.cwd), (vec!["htop".to_string()], false, xdg::home()));
        let l = plan(&cfg, &[], "/usr");
        assert!(l.shell && l.cwd == Path::new("/usr") && Path::new(&l.argv[0]).is_file());
        let mut own = Config::default();
        own.r#use.shell = "/no/esta".into();
        assert_ne!(plan(&own, &[], "").argv[0], "/no/esta", "si no existe, el de siempre");
        own.r#use.shell = "/bin/sh -i".into();
        assert_eq!(plan(&own, &[], "").argv, ["/bin/sh", "-i"]);
    }

    /// Quien exporta PROMPT_COMMAND o PS1 se los deja a los intérpretes que abra adentro (tmux, por
    /// ejemplo), que no tienen las funciones de Termkyn: no se tienen que quejar.
    #[test]
    fn bash_adentro_de_bash() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let d = std::env::temp_dir().join(format!("termkyn-bash-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("carpeta");
        std::fs::write(
            d.join(".bashrc"),
            "export PS1='$ '\nexport PROMPT_COMMAND='echo \"propio $? ${mio-no}\"'\nmio=si\n",
        )
        .and_then(|()| std::fs::write(d.join("rc"), BASH))
        .expect("archivos");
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
        child.stdin.take().expect("entrada").write_all(orders.as_bytes()).expect("escribir");
        let o = child.wait_with_output().expect("terminar");
        let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let _ = std::fs::remove_dir_all(&d);
        assert!(!err.contains("__termkyn") && !err.contains("command not found"), "{err}");
        for want in ["propio 0 si", "propio 3 si", "propio 4 no", "\x1b]133;D;3\x07"] {
            assert!(out.contains(want), "falta {want:?} en {out:?}\n{err:?}");
        }
    }
}
