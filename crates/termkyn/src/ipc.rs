//! La desplegable es una sola por sesión: la primera queda escuchando en un socket de
//! `$XDG_RUNTIME_DIR` y las que vienen después solo le piden que se muestre o se esconda.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

/// `None` si no hay una carpeta propia de la sesión: en una compartida, cualquiera podría
/// hacerse pasar por Termkyn.
fn path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    let screen = ["WAYLAND_DISPLAY", "DISPLAY"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))?;
    let screen: String = screen.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    Some(PathBuf::from(dir).join(format!("termkyn-{screen}.sock")))
}

/// Le pide a la que ya está que aparezca o se esconda. `false`: no hay ninguna.
pub fn toggle() -> bool {
    let Some(mut s) = path().and_then(|p| UnixStream::connect(p).ok()) else { return false };
    let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    // El permiso para ponerse adelante lo tiene quien apretó la tecla.
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    let mut b = [0u8; 8];
    s.write_all(format!("{token}\n").as_bytes()).is_ok() && s.read(&mut b).is_ok_and(|n| b[..n].starts_with(b"ok"))
}

/// Queda escuchando, si no hay otra.
pub fn listen() -> Option<UnixListener> {
    let path = path()?;
    let l = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(_) if UnixStream::connect(&path).is_ok() => return None,
        Err(_) => {
            // Quedó de una que se cerró mal.
            let _ = std::fs::remove_file(&path);
            UnixListener::bind(&path).ok()?
        }
    };
    l.set_nonblocking(true).ok()?;
    Some(l)
}

/// Lo que pidieron: el permiso que trae cada uno.
pub fn requests(l: &UnixListener) -> Vec<Option<String>> {
    let mut out = Vec::new();
    while let Ok((mut s, _)) = l.accept() {
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
        let mut b = [0u8; 512];
        let n = s.read(&mut b).unwrap_or(0);
        if n == 0 {
            continue;
        }
        let t = String::from_utf8_lossy(&b[..n]).trim().to_string();
        out.push((!t.is_empty()).then_some(t));
        let _ = s.write_all(b"ok\n");
    }
    out
}

pub fn cleanup() {
    if let Some(p) = path() {
        let _ = std::fs::remove_file(p);
    }
}
