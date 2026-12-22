//! What can be opened from a link. What a terminal shows can come from anyone (a page,
//! another machine, a downloaded file): nothing that gets clicked may be able to run a program.

use std::io::Read;
use std::path::{Path, PathBuf};
use termkyn_vt::term::percent_decode;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Goes as is to whichever desktop program handles it.
    Open(String),
    /// It is a program: the folder it is in gets opened.
    Folder(String),
    No,
}

/// The ones that open a page, a message or a folder on another machine.
const SCHEMES: [&str; 14] =
    ["http", "https", "ftp", "ftps", "sftp", "ssh", "git", "mailto", "tel", "gemini", "gopher", "news", "irc", "ircs"];

/// Extensions of things that run when opened.
const RUNS: [&str; 11] = ["desktop", "jar", "jnlp", "exe", "msi", "bat", "com", "scr", "appimage", "run", "vbs"];

/// A link, either written by a program or recognized in the text.
pub fn url(link: &str) -> Target {
    if link.starts_with("www.") {
        return Target::Open(format!("https://{link}"));
    }
    if link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Target::No;
    }
    let Some((scheme, rest)) = link.split_once(':') else { return Target::No };
    let scheme = scheme.to_ascii_lowercase();
    if scheme == "file" {
        let Some(rest) = rest.strip_prefix("//") else { return Target::No };
        let Some(at) = rest.find('/') else { return Target::No };
        // On another machine it is not the same file.
        if !(at == 0 || rest[..at].eq_ignore_ascii_case("localhost") || rest[..at] == host()) {
            return Target::No;
        }
        let path = rest[at..].split(['?', '#']).next().unwrap_or_default();
        return file(Path::new(&percent_decode(path.as_bytes())));
    }
    // “ssh://-oSomething” would be an option of the program that opens it.
    let host = rest.trim_start_matches('/');
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    if SCHEMES.contains(&scheme.as_str()) && !rest.trim_start_matches('/').starts_with('-') && !host.starts_with('-') {
        Target::Open(link.into())
    } else {
        Target::No
    }
}

/// A file or a folder on this machine.
pub fn file(path: &Path) -> Target {
    let text = |p: &Path| p.to_string_lossy().into_owned();
    // Do not let the name deceive: look at where it leads.
    let Ok(real) = std::fs::canonicalize(path) else { return Target::No };
    if !path.is_absolute() || !runs(&real) && !runs_name(path) {
        return if path.is_absolute() { Target::Open(text(path)) } else { Target::No };
    }
    real.parent().map_or(Target::No, |d| Target::Folder(text(d)))
}

fn runs_name(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    RUNS.contains(&ext.as_str())
}

fn runs(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Ok(m) = std::fs::metadata(p) else { return true };
    if m.is_dir() {
        return false;
    }
    // No pipes or devices: opening them to look could end up waiting forever.
    if !m.is_file() || runs_name(p) {
        return true;
    }
    let mut head = [0; 4];
    let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let head = &head[..n];
    head.starts_with(b"\x7fELF") || m.permissions().mode() & 0o111 != 0 && head.starts_with(b"#!")
}

fn host() -> String {
    rustix::system::uname().nodename().to_string_lossy().into_owned()
}

/// The file a text names (“src/main.rs:12”), if it exists.
pub fn existing(text: &str, cwd: &str, home: &Path) -> Option<PathBuf> {
    let find = |t: &str| {
        let p = match t.strip_prefix("~/") {
            Some(r) => home.join(r),
            None => Path::new(cwd).join(t),
        };
        (!t.is_empty() && p.is_absolute() && p.exists()).then_some(p)
    };
    let mut t = text;
    for _ in 0..3 {
        if let Some(p) = find(t) {
            return Some(p);
        }
        t = t.rsplit_once(':').filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit())).map(|(a, _)| a)?;
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn links() {
        let open = |s: &str| assert_eq!(url(s), Target::Open(s.into()));
        for s in ["https://a.com/b?c=1#d", "HTTP://a.com", "mailto:ana@a.com", "ssh://ana@home", "ftp://a.com/x"] {
            open(s);
        }
        assert_eq!(url("www.a.com"), Target::Open("https://www.a.com".into()));
        for s in [
            "javascript:alert(1)",
            "vbscript:x",
            "data:text/html,x",
            "ssh://-oProxyCommand=x",
            "ssh://ana@-oProxyCommand=x",
            "ms-cxh:x",
            "-x",
            "",
            "https://a.com/\nb",
            "file://other-host/etc/passwd",
            "file:/etc/passwd",
            "file://localhost",
            "smb://a/b",
            "steam://run/1",
            "file:///not/there",
        ] {
            assert_eq!(url(s), Target::No, "{s}");
        }
    }

    #[test]
    fn files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let d = std::env::temp_dir().join(format!("termkyn-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let d = d.canonicalize().unwrap();
        let put = |name: &str, data: &[u8], mode: u32| {
            let p = d.join(name);
            std::fs::write(&p, data).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            p
        };
        let dir = Target::Folder(d.display().to_string());
        let ok = |p: &Path| assert_eq!(file(p), Target::Open(p.display().to_string()));
        ok(&d);
        ok(&put("my note.txt", b"hello", 0o644));
        ok(&put("all-runnable.txt", b"hello", 0o777));
        ok(&put("script.sh", b"#!/bin/sh\n", 0o644));
        assert_eq!(
            url(&format!("file://{}/my%20note.txt", d.display())),
            Target::Open(format!("{}/my note.txt", d.display()))
        );
        for p in [
            put("script", b"#!/bin/sh\n", 0o755),
            put("program", b"\x7fELF...", 0o644),
            put("photo.Desktop", b"[Desktop Entry]", 0o644),
            put("x.jar", b"PK", 0o644),
        ] {
            assert_eq!(file(&p), dir, "{p:?}");
        }
        symlink(d.join("program"), d.join("photo.png")).unwrap();
        assert_eq!(file(&d.join("photo.png")), dir);
        assert_eq!(file(Path::new("/dev/null")), Target::Folder("/dev".into()));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
