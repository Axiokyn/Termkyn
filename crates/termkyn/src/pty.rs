//! A program running inside a pane: its real terminal (pty), what is still to be sent to it and
//! what it is doing.

use crate::shell::{self, Launch};
use rustix::pty::{OpenptFlags, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{
    InputModes, LocalModes, OptionalActions, Pid, Winsize, tcgetattr, tcgetpgrp, tcsetattr, tcsetwinsize,
};
use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use termkyn_core::app::Size;
use termkyn_core::layout::PaneId;
use termkyn_core::pane::Proc;

/// The most that is kept for a program that doesn't read.
const MAX_QUEUE: usize = 64 << 20;

pub struct Pty {
    pub fd: OwnedFd,
    pid: Pid,
    shell: bool,
    queue: VecDeque<u8>,
    /// It no longer answers.
    pub over: bool,
    /// When we last looked at what is running, and whether we need to look again.
    pub looked: f64,
    pub stale: bool,
}

/// A pane's program ended.
pub struct Done(pub PaneId, pub i32);

fn winsize(s: Size) -> Winsize {
    Winsize { ws_row: s.rows, ws_col: s.cols, ws_xpixel: s.w, ws_ypixel: s.h }
}

impl Pty {
    /// Starts the program. When it ends, it reports through `done` and with `wake`.
    pub fn spawn(
        id: PaneId,
        l: &Launch,
        size: Size,
        done: Sender<Done>,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Pty> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let fd = openpt(flags)?;
        unlockpt(&fd)?;
        let side = ioctl_tiocgptpeer(&fd, flags)?;
        if let Ok(mut t) = tcgetattr(&side) {
            // So that deleting an accented letter deletes all of it.
            t.input_modes |= InputModes::IUTF8;
            let _ = tcsetattr(&side, OptionalActions::Now, &t);
        }
        if size.cols > 0 {
            tcsetwinsize(&fd, winsize(size))?;
        }
        rustix::io::ioctl_fionbio(&fd, true)?;
        let Some(program) = l.argv.first() else { return Err(io::ErrorKind::InvalidInput.into()) };
        let mut c = Command::new(program);
        c.args(&l.argv[1..]).current_dir(&l.cwd).env("PWD", &l.cwd);
        for k in shell::FORGET {
            c.env_remove(k);
        }
        c.envs(l.env.iter().map(|(k, v)| (k, v)));
        c.stdin(Stdio::from(side.try_clone()?)).stdout(Stdio::from(side.try_clone()?)).stderr(Stdio::from(side));
        new_session(&mut c);
        let mut child = c.spawn()?;
        let pid = Pid::from_child(&child);
        std::thread::Builder::new().name("termkyn-wait".into()).stack_size(64 << 10).spawn(move || {
            let code = child.wait().map_or(0, |s| s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0)));
            let _ = done.send(Done(id, code));
            wake();
        })?;
        let queue = VecDeque::new();
        Ok(Pty { fd, pid, shell: l.shell, queue, over: false, looked: -9.0, stale: true })
    }

    pub fn resize(&self, s: Size) {
        let _ = tcsetwinsize(&self.fd, winsize(s));
    }

    /// Sends it something. What doesn't fit is left for later.
    pub fn write(&mut self, data: &[u8]) {
        if self.queue.len() + data.len() <= MAX_QUEUE {
            self.queue.extend(data);
            self.flush();
        }
    }

    pub fn pending(&self) -> bool {
        !self.queue.is_empty() && !self.over
    }

    pub fn flush(&mut self) {
        while !self.queue.is_empty() && !self.over {
            let (a, _) = self.queue.as_slices();
            match rustix::io::write(&self.fd, a) {
                Ok(0) => break,
                Ok(n) => drop(self.queue.drain(..n)),
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::AGAIN) => break,
                Err(_) => self.over = true,
            }
        }
    }

    /// Reads whatever there is. `None`: nothing left for now.
    pub fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
        loop {
            match rustix::io::read(&self.fd, &mut *buf) {
                Ok(0) => break,
                Ok(n) => return Some(n),
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::AGAIN) => return None,
                Err(_) => break,
            }
        }
        self.over = true;
        None
    }

    /// Is it asking for a password? The program turned off the echo of what is typed, but keeps
    /// reading it line by line. (Editors and shells turn off both.)
    pub fn secret(&self) -> bool {
        tcgetattr(&self.fd)
            .is_ok_and(|t| t.local_modes.contains(LocalModes::ICANON) && !t.local_modes.contains(LocalModes::ECHO))
    }

    /// Which program is in the foreground, where and with which permissions.
    pub fn look(&self) -> Proc {
        let front = tcgetpgrp(self.fd.as_fd()).unwrap_or(self.pid);
        let me = front.as_raw_nonzero().get();
        let own = self.pid.as_raw_nonzero().get();
        let mut p = read_proc(me).or_else(|| read_proc(own)).unwrap_or_default();
        if p.cwd.is_empty() {
            p.cwd = read_proc(own).unwrap_or_default().cwd;
        }
        p.busy = if self.shell { front != self.pid } else { !shell::is_shell(&p.name) };
        p
    }
}

/// A new session, with this terminal as its own.
#[allow(unsafe_code)]
fn new_session(c: &mut Command) {
    // SAFETY: between the fork and the exec only direct system calls are made: no memory
    // allocation and no locks.
    unsafe {
        c.pre_exec(|| {
            rustix::process::setsid()?;
            rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
            // Every signal, back to its default. Opened from a script in the background, this process
            // ignores Ctrl+C, and without this everything inside ignored it too.
            for s in 1..32 {
                libc::signal(s, libc::SIG_DFL);
            }
            Ok(())
        });
    }
}

fn read_proc(pid: i32) -> Option<Proc> {
    let d = format!("/proc/{pid}");
    let comm = std::fs::read_to_string(format!("{d}/comm")).ok()?;
    let line = std::fs::read(format!("{d}/cmdline")).unwrap_or_default();
    let args: Vec<String> =
        line.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let first = args.first().map(|a| shell::base_name(a).to_string()).filter(|a| !a.is_empty());
    let comm = comm.trim().to_string();
    // `comm` is cut at 15 characters; the first argument can be anything.
    let name = match first {
        Some(f) if f.starts_with(&comm) => f,
        _ => comm,
    };
    let status = std::fs::read_to_string(format!("{d}/status")).unwrap_or_default();
    let uid = status.lines().find_map(|l| l.strip_prefix("Uid:")).and_then(|l| l.split_whitespace().nth(1));
    let root = uid == Some("0") && !rustix::process::getuid().is_root();
    let cwd = std::fs::read_link(format!("{d}/cwd")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let remote = matches!(name.as_str(), "ssh" | "mosh-client").then(|| ssh_host(&args)).flatten();
    Some(Proc { name, root, remote, busy: false, cwd })
}

/// Which host an `ssh` goes to.
fn ssh_host(args: &[String]) -> Option<String> {
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        if let Some(o) = a.strip_prefix('-') {
            // The options that take something after them.
            if o.len() == 1 && "BbcDEeFIiJLlmOopQRSWw".contains(o) {
                it.next();
            }
            continue;
        }
        let h = a.trim_start_matches("ssh://");
        return Some(h.rsplit('@').next().unwrap_or(h).split(':').next().unwrap_or(h).to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn until(p: &mut Pty, what: &str) -> String {
        read_until(p, |s| s.contains(what))
    }

    fn read_until(p: &mut Pty, done: impl Fn(&str) -> bool) -> String {
        let (mut out, mut buf) = (Vec::new(), [0u8; 4096]);
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            match p.read(&mut buf) {
                Some(n) => out.extend_from_slice(&buf[..n]),
                None => std::thread::sleep(Duration::from_millis(3)),
            }
            if done(&String::from_utf8_lossy(&out)) {
                break;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Opened from a script in the background (`termkyn &`) it inherits ignoring Ctrl+C: what runs
    /// inside must not inherit it.
    #[test]
    #[allow(unsafe_code)]
    fn ctrl_c_works_even_when_opened_from_a_script() {
        let l = Launch {
            argv: vec!["/bin/sh".into(), "-c".into(), "grep SigIgn /proc/self/status".into()],
            env: Vec::new(),
            cwd: "/".into(),
            shell: false,
        };
        let size = Size { cols: 80, rows: 24, w: 800, h: 480 };
        // SAFETY: it only changes what this process does with two signals, and then restores it.
        let old = unsafe { [libc::SIGINT, libc::SIGQUIT].map(|s| (s, libc::signal(s, libc::SIG_IGN))) };
        let mut p = Pty::spawn(8, &l, size, std::sync::mpsc::channel().0, || {}).unwrap();
        let out = read_until(&mut p, |s| s.contains('\n'));
        for (s, h) in old {
            // SAFETY: same here.
            unsafe { libc::signal(s, h) };
        }
        let mask = out.split_whitespace().nth(1).and_then(|m| u64::from_str_radix(m, 16).ok());
        // (From 32 on they are internal to the system.)
        assert_eq!(mask.map(|m| m & 0x7fff_ffff), Some(0), "{out:?}");
    }

    #[test]
    fn a_real_shell() {
        let l = Launch {
            argv: vec!["/bin/sh".into()],
            env: vec![("PS1".into(), "ready ".into())],
            cwd: "/usr".into(),
            shell: true,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let size = Size { cols: 91, rows: 33, w: 910, h: 660 };
        let mut p = Pty::spawn(7, &l, size, tx, || {}).unwrap();
        assert!(until(&mut p, "ready ").contains("ready "));
        assert!(!p.look().busy && p.look().cwd == "/usr" && !p.look().root);
        p.write(b"stty size; cd /etc; tty\n");
        let out = until(&mut p, "/dev/pts");
        assert!(out.contains("33 91"), "{out}");
        p.resize(Size { cols: 50, rows: 10, w: 0, h: 0 });
        p.write(b"stty size; echo a$((6*7))\n");
        assert!(until(&mut p, "a42").contains("10 50"));
        assert_eq!(p.look().cwd, "/etc");
        p.write(b"sleep 60\n");
        let t = Instant::now();
        // (For an instant it is still a copy of the shell.)
        while p.look().name != "sleep" && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((p.look().busy, p.look().name.as_str()), (true, "sleep"));
        // Ctrl+C arrives as a signal: the session is its own.
        p.write(b"\x03");
        // What is typed before the notice comes back may be lost along with the signal.
        let back = |s: &str| s.split_once("^C").is_some_and(|(_, s)| s.contains("ready "));
        let out = read_until(&mut p, back);
        assert!(back(&out), "{out:?}");
        // It asks for a password, and once finished it no longer does.
        assert!(!p.secret());
        let ask = |p: &mut Pty, on: bool| {
            let t = Instant::now();
            while p.secret() != on && t.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(5));
            }
            p.secret()
        };
        p.write(b"stty -echo; read x; stty echo; echo b$x\n");
        assert!(ask(&mut p, true));
        p.write(b"token\n");
        let out = until(&mut p, "btoken");
        assert!(out.contains("btoken") && !ask(&mut p, false), "{out:?}");
        p.write(b"exit 3\n");
        let d = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((d.0, d.1), (7, 3));
    }

    #[test]
    fn ssh_hosts() {
        let h = |s: &str| ssh_host(&s.split(' ').map(String::from).collect::<Vec<_>>());
        assert_eq!(h("ssh ana@home").as_deref(), Some("home"));
        assert_eq!(h("ssh -p 22 -v -i key home ls").as_deref(), Some("home"));
        assert_eq!(h("ssh -V"), None);
    }
}
