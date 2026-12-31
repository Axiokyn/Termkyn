//! There is a single drop-down and a single settings window per session: whoever has one stays
//! listening on a socket in `$XDG_RUNTIME_DIR` and the ones that come later only ask it to show it
//! (or to hide it, the drop-down).

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What there is only one of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Only {
    DropDown,
    Settings,
}

/// `None` if there is no folder private to the session: in a shared one, anyone could pass
/// themselves off as Termkyn.
fn path(what: Only) -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    let screen = ["WAYLAND_DISPLAY", "DISPLAY"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))?;
    let screen: String = screen.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let end = match what {
        Only::DropDown => "",
        Only::Settings => "-settings",
    };
    Some(PathBuf::from(dir).join(format!("termkyn-{screen}{end}.sock")))
}

/// The permission to come to the front of whoever opened this program.
pub fn token() -> Option<String> {
    ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// Asks the one already there to appear (or to hide, the drop-down). `false`: there is none.
pub fn ask(what: Only, token: Option<&str>) -> bool {
    path(what).is_some_and(|p| ask_at(&p, token))
}

fn ask_at(path: &Path, token: Option<&str>) -> bool {
    let Ok(mut s) = UnixStream::connect(path) else { return false };
    let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let token = token.unwrap_or_default();
    let mut b = [0u8; 8];
    s.write_all(format!("{token}\n").as_bytes()).is_ok() && s.read(&mut b).is_ok_and(|n| b[..n].starts_with(b"ok"))
}

/// Where it is asked. It goes away with what it is for.
pub struct Door {
    pub l: UnixListener,
    path: PathBuf,
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Stays listening, if there is no other.
pub fn listen(what: Only) -> Option<Door> {
    listen_at(path(what)?)
}

fn listen_at(path: PathBuf) -> Option<Door> {
    let l = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(_) if UnixStream::connect(&path).is_ok() => return None,
        Err(_) => {
            // Left over from one that did not close cleanly.
            let _ = std::fs::remove_file(&path);
            UnixListener::bind(&path).ok()?
        }
    };
    l.set_nonblocking(true).ok()?;
    Some(Door { l, path })
}

/// What was requested: the permission each one brings.
pub fn requests(d: &Door) -> Vec<Option<String>> {
    let mut out = Vec::new();
    while let Ok((mut s, _)) = d.l.accept() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_only_one_and_the_rest_ask_it() {
        let dir = std::env::temp_dir().join(format!("termkyn-ipc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.sock");
        assert!(!ask_at(&path, None), "nobody is there");
        let door = listen_at(path.clone()).unwrap();
        assert!(listen_at(path.clone()).is_none());
        let asks = std::thread::spawn({
            let path = path.clone();
            move || [ask_at(&path, Some("one")), ask_at(&path, None)]
        });
        let mut got = Vec::new();
        while got.len() < 2 {
            got.extend(requests(&door));
        }
        assert_eq!((got, asks.join().unwrap()), (vec![Some("one".into()), None], [true, true]));
        drop(door);
        assert!(!path.exists());
        // One that did not close cleanly leaves it behind.
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists() && listen_at(path).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
