//! Rutas XDG, archivos INI sencillos (kdeglobals, os-release, user-dirs) y escritura atómica.

use crate::trf;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn env_dir(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() && Path::new(&v).is_absolute() => PathBuf::from(v),
        _ => home().join(fallback),
    }
}

pub fn config_home() -> PathBuf {
    env_dir("XDG_CONFIG_HOME", ".config")
}

pub fn data_home() -> PathBuf {
    env_dir("XDG_DATA_HOME", ".local/share")
}

pub fn state_home() -> PathBuf {
    env_dir("XDG_STATE_HOME", ".local/state")
}

pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => std::env::temp_dir(),
    }
}

/// `$XDG_DATA_HOME` seguido de `$XDG_DATA_DIRS`, más las exportaciones de Flatpak y Snap si
/// existen y no estaban.
pub fn data_dirs() -> Vec<PathBuf> {
    let mut out = vec![data_home()];
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for d in dirs.split(':').filter(|d| !d.is_empty()) {
        push_unique(&mut out, PathBuf::from(d));
    }
    for extra in [
        data_home().join("flatpak/exports/share"),
        PathBuf::from("/var/lib/flatpak/exports/share"),
        PathBuf::from("/var/lib/snapd/desktop"),
        PathBuf::from("/usr/share"),
    ] {
        if extra.is_dir() {
            push_unique(&mut out, extra);
        }
    }
    out
}

fn push_unique(v: &mut Vec<PathBuf>, p: PathBuf) {
    let norm = PathBuf::from(p.to_string_lossy().trim_end_matches('/'));
    if !v.iter().any(|x| x == &norm) {
        v.push(norm);
    }
}

/// Escribe a un temporal en la misma carpeta, sincroniza y renombra.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    // Si es un enlace (gestores de dotfiles), se escribe en su destino y el enlace queda. Si
    // el destino no se puede escribir (home-manager lo apunta a /nix/store), se reemplaza el
    // enlace: mejor eso que no poder guardar nunca.
    if path.is_symlink()
        && let Ok(target) = std::fs::canonicalize(path)
        && write_replacing(&target, data).is_ok()
    {
        return Ok(());
    }
    write_replacing(path, data)
}

/// Escribe a un temporal en la misma carpeta, sincroniza y renombra encima de `path`.
fn write_replacing(path: &Path, data: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or_else(|| trf!("ruta sin carpeta: {}", path.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| trf!("no se pudo crear {}: {}", dir.display(), e))?;
    let tmp = dir.join(format!(
        ".{}.tmp{}",
        path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
        std::process::id()
    ));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(trf!("no se pudo guardar {}: {}", path.display(), e));
    }
    Ok(())
}

/// INI muy simple: `[grupo]` y `clave=valor`. Las claves repetidas se quedan con la última.
pub fn parse_ini(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut group = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(g) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = g.to_string();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.entry(group.clone()).or_default().insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

pub fn read_ini(path: &Path) -> HashMap<String, HashMap<String, String>> {
    std::fs::read_to_string(path).map(|t| parse_ini(&t)).unwrap_or_default()
}

/// Carpetas de usuario (Documentos, Descargas...) según `user-dirs.dirs`.
pub fn user_dir(key: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config_home().join("user-dirs.dirs")).ok()?;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim() != format!("XDG_{key}_DIR") {
            continue;
        }
        let v = v.trim().trim_matches('"');
        let p = match v.strip_prefix("$HOME") {
            Some(rest) => home().join(rest.trim_start_matches('/')),
            None => PathBuf::from(v),
        };
        return (p != home()).then_some(p);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_basico() {
        let m = parse_ini("# c\n[General]\nAccentColor=1,2,3\n\n[Icons]\nTheme = breeze-dark\n");
        assert_eq!(m["General"]["AccentColor"], "1,2,3");
        assert_eq!(m["Icons"]["Theme"], "breeze-dark");
    }

    #[test]
    fn escritura_atomica() {
        let dir = std::env::temp_dir().join(format!("dokyn-xdg-{}", std::process::id()));
        let p = dir.join("a/b.txt");
        write_atomic(&p, b"hola").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "hola");
        // Un archivo que es un enlace (gestores de dotfiles): se escribe en el destino y el
        // enlace queda.
        let real = dir.join("real.txt");
        let link = dir.join("link.txt");
        write_atomic(&real, b"viejo").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, b"nuevo").unwrap();
        assert!(link.is_symlink(), "el enlace se reemplazó por un archivo");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "nuevo");
        // Un enlace a un lugar de solo lectura (home-manager lo apunta a /nix/store): no se
        // puede escribir ahí, así que se reemplaza el enlace y se guarda igual.
        use std::os::unix::fs::PermissionsExt;
        let ro = dir.join("solo-lectura");
        write_atomic(&ro.join("c.txt"), b"fijo").unwrap();
        let link2 = dir.join("link2.txt");
        std::os::unix::fs::symlink(ro.join("c.txt"), &link2).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = write_atomic(&link2, b"mio");
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read_to_string(&link2).unwrap(), "mio");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
