//! Installed with Flatpak. In there neither the shell nor the programs of the computer can be seen,
//! so what the sandbox runs only opens the same file on the outside: it uses no library, and it
//! works there as it is.

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use termkyn_core::desktop::ID;

/// What only the one who opens it knows, and has to reach the outside.
const PASS: [&str; 3] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID", "TERMKYN_DISPLAY"];

/// Where the program is, seen from outside, if this is the sandbox of its own Flatpak. In the one of
/// another application (an editor's terminal) there is nothing to do.
fn outside(info: &str) -> Option<PathBuf> {
    let value = |key: &str| info.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    (value("name") == Some(ID)).then(|| value("app-path"))?.map(|p| Path::new(p).join("bin/termkyn"))
}

/// The command that opens it there. It closes when the sandbox does.
fn command(program: &Path, var: impl Fn(&str) -> Option<OsString>, args: impl Iterator<Item = OsString>) -> Command {
    let mut c = Command::new("flatpak-spawn");
    c.args(["--host", "--watch-bus"]);
    for k in PASS {
        if let Some(v) = var(k).filter(|v| !v.is_empty()) {
            let mut a = OsString::from(format!("--env={k}="));
            a.push(v);
            c.arg(a);
        }
    }
    c.arg(program).args(args);
    c
}

/// Goes outside if it is in its sandbox. It only comes back if there is no need to, or with what
/// went wrong.
pub fn leave() -> Result<(), String> {
    let Some(program) = std::fs::read_to_string("/.flatpak-info").ok().and_then(|i| outside(&i)) else {
        return Ok(());
    };
    let e = command(&program, |k| std::env::var_os(k), std::env::args_os().skip(1)).exec();
    Err(format!("flatpak-spawn: {e}"))
}

/// What the desktop has to run to open it, if the program is the one of a Flatpak:
/// `…/app/<ID>/<arch>/<branch>/<commit>/files/bin/termkyn` is `…/exports/bin/<ID>`.
fn exported(program: &Path) -> Option<PathBuf> {
    let mut up = program.ancestors().skip(1);
    let files = up.nth(1).filter(|d| d.ends_with("files"))?;
    let app = files.ancestors().nth(4).filter(|d| d.ends_with(Path::new("app").join(ID)))?;
    Some(app.ancestors().nth(2)?.join("exports/bin").join(ID))
}

pub fn launcher() -> Option<PathBuf> {
    exported(&std::env::current_exe().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "[Application]\nname=com.axiokyn.Termkyn\nruntime=runtime/org.freedesktop.Platform/x86_64/25.08\n\n\
        [Instance]\ninstance-id=1\n\
        app-path=/var/lib/flatpak/app/com.axiokyn.Termkyn/x86_64/stable/ab12/files\napp-commit=ab12\n";

    #[test]
    fn it_goes_outside_only_from_its_own_sandbox() {
        let p = outside(INFO).unwrap();
        assert_eq!(p, Path::new("/var/lib/flatpak/app/com.axiokyn.Termkyn/x86_64/stable/ab12/files/bin/termkyn"));
        assert_eq!(outside(&INFO.replace("name=com.axiokyn.Termkyn", "name=com.visualstudio.code")), None);
        assert_eq!(outside(&INFO.replace("app-path=", "other-path=")), None);
        assert_eq!(outside(""), None);
    }

    #[test]
    fn what_it_runs() {
        let var = |k: &str| match k {
            "XDG_ACTIVATION_TOKEN" => Some("a b".into()),
            "DESKTOP_STARTUP_ID" => Some(OsString::new()),
            _ => None,
        };
        let c = command(Path::new("/x/bin/termkyn"), var, ["-e", "htop", "--tree"].map(OsString::from).into_iter());
        assert_eq!(c.get_program(), "flatpak-spawn");
        let args: Vec<_> = c.get_args().map(|a| a.to_str().unwrap()).collect();
        let want =
            ["--host", "--watch-bus", "--env=XDG_ACTIVATION_TOKEN=a b", "/x/bin/termkyn", "-e", "htop", "--tree"];
        assert_eq!(args, want);
    }

    #[test]
    fn what_the_desktop_opens() {
        let of = |p: &str| exported(Path::new(p));
        for at in ["/var/lib/flatpak", "/home/ana/.local/share/flatpak"] {
            let p = format!("{at}/app/{ID}/x86_64/stable/ab12/files/bin/termkyn");
            assert_eq!(of(&p), Some(format!("{at}/exports/bin/{ID}").into()));
        }
        for p in ["/home/ana/.local/share/termkyn/bin/termkyn", "/usr/bin/termkyn", "/app/other/x/y/z/files/bin/a", "/"]
        {
            assert_eq!(of(p), None, "{p}");
        }
    }
}
