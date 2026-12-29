//! Installation in the user's folder: the program, its place in the menu and, if requested,
//! being the terminal the desktop opens. It touches nothing of the system.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
pub use termkyn_core::desktop::ID;
use termkyn_core::{desktop, trf, xdg};

pub struct Paths {
    pub bin: PathBuf,
    pub desktop: PathBuf,
    pub icon: PathBuf,
    /// To use `termkyn` from a shortcut or from another terminal.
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

/// Quotes for `Exec` if needed.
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
        std::fs::create_dir_all(d).map_err(|e| trf!("Could not create {}: {}", d.display(), e))?;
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

/// Runs a desktop tool and says whether it worked.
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

/// Let the menu know about what is new.
fn refresh(p: &Paths) {
    let _ = run(&["kbuildsycoca6"]) || run(&["kbuildsycoca5"]);
    if let Some(dir) = p.desktop.parent().and_then(Path::to_str) {
        run(&["update-desktop-database", "-q", dir]);
    }
    // The cached icon list is valid as long as the folder doesn't change.
    if let Some(theme) = p.icon.ancestors().nth(3)
        && let Ok(dir) = std::fs::File::open(theme)
    {
        let _ = dir.set_modified(std::time::SystemTime::now());
    }
}

/// Copies the running program and adds it to the menu.
pub fn install() -> Result<(), String> {
    let p = paths();
    let me = std::env::current_exe().map_err(|e| trf!("The program was not found: {}", e))?;
    if me != p.bin && !same(&me, &p.bin) {
        let data = std::fs::read(&me).map_err(|e| trf!("Could not read {}: {}", me.display(), e))?;
        write(&p.bin, &data)?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p.bin, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    write(&p.desktop, desktop::entry(&exec_quote(&p.bin)).as_bytes())?;
    write(&p.icon, termkyn_core::glyphs::LOGO.as_bytes())?;
    // Only if there is nothing else with that name.
    if std::fs::symlink_metadata(&p.link).is_err()
        && let Some(dir) = p.link.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let _ = std::os::unix::fs::symlink(&p.bin, &p.link);
    }
    refresh(&p);
    Ok(())
}

/// Deletes what was created when installing. The configuration stays.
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
                return Err(trf!("Could not delete {}: {}", f.display(), e));
            }
            _ => {}
        }
    }
    // What the shells read: it is written again when starting. The ones open go back to their prompt.
    let _ = std::fs::remove_dir_all(crate::shell::data_dir());
    // The folders, only if they ended up empty.
    for d in p.bin.ancestors().skip(1).take(2) {
        let _ = std::fs::remove_dir(d);
    }
    refresh(&p);
    Ok(())
}

/// From the AppImage: if it was already installed, the copy is updated to this version.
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

// ---------------------------------------------------------------- the desktop's terminal

/// Where `xdg-terminal-exec` looks for it, which is how more and more desktops resolve it.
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

/// Have the desktop open it when a terminal is needed.
pub fn make_main() -> Result<(), String> {
    let bin = match crate::flatpak::launcher() {
        Some(p) => p,
        None => {
            install()?;
            paths().bin
        }
    };
    let bin = bin.to_string_lossy();
    let mut v = lines();
    v.retain(|l| l.trim() != entry());
    v.insert(0, entry());
    write(&list(), (v.join("\n") + "\n").as_bytes())?;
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
    fn menu_file() {
        let d = desktop::entry(&exec_quote(Path::new("/home/ana/my apps/termkyn")));
        assert!(d.starts_with("[Desktop Entry]\n"));
        assert!(d.contains("\nExec=\"/home/ana/my apps/termkyn\"\n"), "{d}");
        assert!(d.contains("\nExec=\"/home/ana/my apps/termkyn\" --dropdown\n"));
        for a in ["new-window", "dropdown", "settings"] {
            assert!(d.contains(&format!("[Desktop Action {a}]\n")));
        }
        assert_eq!(exec_quote(Path::new("/ab/termkyn")), "/ab/termkyn");
    }
}
