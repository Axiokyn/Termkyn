//! Instalación en la carpeta del usuario: el programa, su lugar en el menú y, si se pide, ser la
//! terminal que abre el escritorio. No toca nada del sistema.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
pub use termkyn_core::desktop::ID;
use termkyn_core::{desktop, trf, xdg};

pub struct Paths {
    pub bin: PathBuf,
    pub desktop: PathBuf,
    pub icon: PathBuf,
    /// Para usar `termkyn` desde un atajo o desde otra terminal.
    pub link: PathBuf,
}

pub fn paths() -> Paths {
    let data = xdg::data_home();
    Paths {
        bin: data.join("termkyn/bin/termkyn"),
        desktop: data.join("applications").join(format!("{ID}.desktop")),
        icon: data.join("icons/hicolor/scalable/apps").join(format!("{ID}.svg")),
        link: xdg::home().join(".local/bin/termkyn"),
    }
}

pub fn installed() -> bool {
    let p = paths();
    p.bin.is_file() && p.desktop.is_file()
}

/// Comillas para `Exec` si hacen falta.
fn exec_quote(p: &Path) -> String {
    let s = p.to_string_lossy();
    if s.chars().any(|c| c.is_whitespace() || "\"'\\$`%".contains(c)) {
        let esc = s.replace('\\', "\\\\\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
        format!("\"{}\"", esc.replace('%', "%%"))
    } else {
        s.into_owned()
    }
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| trf!("No se pudo crear {}: {}", d.display(), e))?;
    }
    xdg::write_atomic(path, data)
}

fn same(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(ma), Ok(mb)) if ma.len() == mb.len() => {
            std::fs::read(a).is_ok_and(|x| std::fs::read(b).is_ok_and(|y| x == y))
        }
        _ => false,
    }
}

fn which(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// Corre una herramienta del escritorio y dice si anduvo.
fn run(argv: &[&str]) -> bool {
    let Some((p, args)) = argv.split_first().filter(|(p, _)| which(p)) else { return false };
    Command::new(p)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Que el menú se entere de lo nuevo.
fn refresh(p: &Paths) {
    let _ = run(&["kbuildsycoca6"]) || run(&["kbuildsycoca5"]);
    if let Some(dir) = p.desktop.parent().and_then(Path::to_str) {
        run(&["update-desktop-database", "-q", dir]);
    }
    // La lista de íconos guardada vale mientras la carpeta no cambie.
    if let Some(theme) = p.icon.ancestors().nth(3)
        && let Ok(dir) = std::fs::File::open(theme)
    {
        let _ = dir.set_modified(std::time::SystemTime::now());
    }
}

/// Copia el programa que está corriendo y lo suma al menú.
pub fn install() -> Result<(), String> {
    let p = paths();
    let me = std::env::current_exe().map_err(|e| trf!("No se encontró el programa: {}", e))?;
    if me != p.bin && !same(&me, &p.bin) {
        let data = std::fs::read(&me).map_err(|e| trf!("No se pudo leer {}: {}", me.display(), e))?;
        write(&p.bin, &data)?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p.bin, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    write(&p.desktop, desktop::entry(&exec_quote(&p.bin)).as_bytes())?;
    write(&p.icon, termkyn_core::glyphs::LOGO.as_bytes())?;
    // Solo si no hay otra cosa con ese nombre.
    if std::fs::symlink_metadata(&p.link).is_err()
        && let Some(dir) = p.link.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let _ = std::os::unix::fs::symlink(&p.bin, &p.link);
    }
    refresh(&p);
    Ok(())
}

/// Borra lo que se creó al instalar. La configuración queda.
pub fn uninstall() -> Result<(), String> {
    let p = paths();
    if is_main() {
        unset_main();
    }
    if std::fs::read_link(&p.link).is_ok_and(|t| t == p.bin) {
        let _ = std::fs::remove_file(&p.link);
    }
    for f in [&p.desktop, &p.icon, &p.bin] {
        match std::fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(trf!("No se pudo borrar {}: {}", f.display(), e));
            }
            _ => {}
        }
    }
    // Las carpetas, solo si quedaron vacías.
    for d in p.bin.ancestors().skip(1).take(2) {
        let _ = std::fs::remove_dir(d);
    }
    refresh(&p);
    Ok(())
}

/// Desde la AppImage: si ya estaba instalada, la copia se pone al día con esta versión.
pub fn update() {
    if std::env::var_os("APPIMAGE").is_none() || !installed() {
        return;
    }
    let p = paths();
    if std::env::current_exe().is_ok_and(|me| me != p.bin && !same(&me, &p.bin))
        && let Err(e) = install()
    {
        eprintln!("termkyn: {e}");
    }
}

// ---------------------------------------------------------------- la terminal del escritorio

/// Donde lo busca `xdg-terminal-exec`, que es como lo resuelven cada vez más escritorios.
fn list() -> PathBuf {
    xdg::config_home().join("xdg-terminals.list")
}

fn lines() -> Vec<String> {
    std::fs::read_to_string(list()).unwrap_or_default().lines().map(str::to_string).collect()
}

fn entry() -> String {
    format!("{ID}.desktop")
}

pub fn is_main() -> bool {
    lines().iter().find(|l| !l.trim().is_empty() && !l.starts_with('#')).is_some_and(|l| l.trim() == entry())
}

fn kde(service: Option<&str>, app: Option<&str>) {
    for (key, v) in [("TerminalService", service), ("TerminalApplication", app)] {
        let mut args = vec!["--file", "kdeglobals", "--group", "General", "--key", key];
        match v {
            Some(v) => args.push(v),
            None => args.push("--delete"),
        }
        let with = |tool| std::iter::once(tool).chain(args.iter().copied()).collect::<Vec<&str>>();
        let _ = run(&with("kwriteconfig6")) || run(&with("kwriteconfig5"));
    }
}

/// Que el escritorio la abra cuando haga falta una terminal.
pub fn make_main() -> Result<(), String> {
    install()?;
    let mut v = lines();
    v.retain(|l| l.trim() != entry());
    v.insert(0, entry());
    write(&list(), (v.join("\n") + "\n").as_bytes())?;
    let bin = paths().bin.to_string_lossy().into_owned();
    kde(Some(&entry()), Some(&bin));
    for schema in
        ["org.gnome.desktop.default-applications.terminal", "org.cinnamon.desktop.default-applications.terminal"]
    {
        if run(&["gsettings", "set", schema, "exec", &bin]) {
            run(&["gsettings", "set", schema, "exec-arg", "-e"]);
        }
    }
    Ok(())
}

fn unset_main() {
    let mut v = lines();
    v.retain(|l| l.trim() != entry());
    if v.iter().all(|l| l.trim().is_empty()) {
        let _ = std::fs::remove_file(list());
    } else {
        let _ = write(&list(), (v.join("\n") + "\n").as_bytes());
    }
    kde(None, None);
    for schema in
        ["org.gnome.desktop.default-applications.terminal", "org.cinnamon.desktop.default-applications.terminal"]
    {
        if run(&["gsettings", "reset", schema, "exec"]) {
            run(&["gsettings", "reset", schema, "exec-arg"]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archivo_del_menu() {
        let d = desktop::entry(&exec_quote(Path::new("/home/ana/mis apps/termkyn")));
        assert!(d.starts_with("[Desktop Entry]\n"));
        assert!(d.contains("\nExec=\"/home/ana/mis apps/termkyn\"\n"), "{d}");
        assert!(d.contains("\nExec=\"/home/ana/mis apps/termkyn\" --dropdown\n"));
        for a in ["new-window", "dropdown", "settings"] {
            assert!(d.contains(&format!("[Desktop Action {a}]\n")));
        }
        assert_eq!(exec_quote(Path::new("/ab/termkyn")), "/ab/termkyn");
    }
}
