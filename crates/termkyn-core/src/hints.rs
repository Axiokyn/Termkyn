//! What is suggested while a command is being typed: how it could go on. It comes from what was
//! already used (here and in the shell history), from everyday commands and from what is in the
//! folder. None of this leaves the computer or is saved anywhere else.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// The most that is read from the history, and how many commands are kept.
const MAX_READ: u64 = 2 << 20;
const MAX_LINES: usize = 20_000;
/// A command longer than this is not suggested.
const MAX_LEN: usize = 400;
/// How many names are looked at in a folder.
const MAX_NAMES: usize = 4000;
/// How many commands of this session are remembered.
const MAX_MINE: usize = 1000;

/// What the computer has: what was already used (newest to oldest) and the programs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub history: Vec<String>,
    /// In order. The terminals use them too.
    pub programs: Arc<Vec<String>>,
}

/// What is in a folder: each name, and whether it is another folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub path: String,
    pub names: Vec<(String, bool)>,
}

/// What the shell already comes with: it is not in any program folder.
const BUILT_IN: &[&str] = &["cd", "exit", "echo", "export", "source", "history", "alias", "type", "jobs", "kill"];

/// The everyday ones. None deletes or overwrites anything: a suggestion can be taken blindly.
const COMMON: &[&str] = &[
    "git status",
    "git add .",
    "git commit -m \"",
    "git push",
    "git pull",
    "git log --oneline",
    "git diff",
    "git clone ",
    "git checkout ",
    "git switch ",
    "git branch",
    "git stash",
    "git fetch",
    "ls -la",
    "cd ..",
    "mkdir -p ",
    "dnf upgrade",
    "dnf install ",
    "dnf search ",
    "apt update",
    "apt upgrade",
    "apt install ",
    "apt search ",
    "pacman -Syu",
    "pacman -S ",
    "zypper refresh",
    "zypper update",
    "zypper install ",
    "flatpak update",
    "flatpak install ",
    "flatpak list",
    "flatpak run ",
    "snap refresh",
    "snap install ",
    "systemctl status ",
    "systemctl restart ",
    "systemctl --user status ",
    "systemctl enable --now ",
    "journalctl -b -p err",
    "journalctl -f",
    "docker ps",
    "docker compose up -d",
    "docker compose logs -f",
    "docker images",
    "podman ps",
    "npm install",
    "npm run dev",
    "npm run build",
    "npm start",
    "npm test",
    "pnpm install",
    "pnpm dev",
    "yarn install",
    "yarn dev",
    "bun install",
    "bun run dev",
    "cargo build --release",
    "cargo run",
    "cargo test",
    "cargo check",
    "cargo clippy",
    "rustup update",
    "go run .",
    "go build",
    "go test ./...",
    "python3 -m venv .venv",
    "python3 -m http.server",
    "pip install -r requirements.txt",
    "pip install ",
    "source .venv/bin/activate",
    "make",
    "cmake -B build",
    "cmake --build build",
    "ninja -C build",
    "gh pr list",
    "gh pr create",
    "ssh-keygen -t ed25519",
    "ssh-copy-id ",
    "curl -LO ",
    "tar -xf ",
    "tar -czf ",
    "unzip ",
    "rsync -avh --progress ",
    "grep -rn ",
    "find . -name ",
    "df -h",
    "du -sh *",
    "free -h",
    "ps aux",
    "chmod +x ",
    "tail -f ",
    "nano ",
    "code .",
    "ip a",
    "uname -a",
    "lsblk",
    "lscpu",
    "lsusb",
    "lspci",
    "history",
    "exit",
    "clear",
    "fastfetch",
    "htop",
    "btop",
];

/// What goes in front of another command.
const BEFORE: &[&str] = &["sudo ", "doas ", "time ", "nohup "];

/// Never offered as what was meant: a slip with these is expensive.
const RISKY: &[&str] = &[
    "dd", "fdisk", "halt", "kill", "killall", "mkswap", "parted", "pkill", "poweroff", "reboot", "rm", "rmdir",
    "shred", "shutdown", "truncate", "wipefs",
];

/// What some programs can be told to do.
const ORDERS: &[(&str, &str)] = &[
    (
        "git",
        "add am apply archive bisect blame branch checkout cherry-pick clean clone commit config describe diff \
         difftool fetch format-patch fsck gc gitk grep gui help init lfs log ls-files merge mergetool mv notes pull \
         push range-diff rebase reflog remote reset restore revert rm shortlog show sparse-checkout stash status \
         submodule switch tag version worktree",
    ),
    (
        "cargo",
        "add bench build check clean clippy doc fetch fix fmt help info init install locate-project login logout \
         metadata new owner package publish remove report run rustc search test tree uninstall update vendor version \
         yank",
    ),
    (
        "docker",
        "attach build builder buildx commit compose container context cp create diff events exec export help history \
         image images import info inspect kill load login logout logs manifest network node pause plugin port ps pull \
         push rename restart rm rmi run save search secret service stack start stats stop swarm system tag top \
         unpause update version volume wait",
    ),
    (
        "podman",
        "attach auto-update build commit compose container cp create diff events exec export generate healthcheck \
         help history image images import info init inspect kill kube load login logout logs machine manifest mount \
         network pause play pod port ps pull push rename restart rm rmi run save search secret start stats stop \
         system tag top unmount unpause unshare untag update version volume wait",
    ),
    (
        "npm",
        "access audit bugs cache ci completion config create dedupe deprecate diff dist-tag docs doctor edit exec \
         explain explore find-dupes fund get help init install link list login logout ls org outdated owner pack ping \
         pkg prefix profile prune publish query rebuild repo restart root run run-script search set start stop team \
         test token undeprecate uninstall unpublish update version view whoami",
    ),
    (
        "systemctl",
        "cat condreload daemon-reexec daemon-reload disable edit enable get-default halt help hibernate is-active \
         is-enabled is-failed isolate kill link list-dependencies list-jobs list-sockets list-timers list-unit-files \
         list-units mask poweroff preset reboot reenable reload reload-or-restart reset-failed restart revert \
         set-default set-property show start status stop suspend try-restart unmask",
    ),
    (
        "dnf",
        "advisory autoremove check check-update check-upgrade clean config-manager copr debuginfo-install distro-sync \
         do downgrade download environment group help history info install leaves list makecache mark module needs-restarting \
         offline provides reinstall remove replay repo repoinfo repolist repoquery search swap system-upgrade update \
         updateinfo upgrade versionlock",
    ),
    (
        "apt",
        "autoclean autopurge autoremove build-dep changelog clean depends dist-upgrade download edit-sources \
         full-upgrade help install list moo policy purge rdepends reinstall remove satisfy search show showsrc source \
         update upgrade",
    ),
    (
        "flatpak",
        "build build-bundle build-export build-finish build-init config create-usb document-export documents enter \
         history info install kill list make-current mask override permissions pin ps remote-add remote-delete \
         remote-info remote-ls remote-modify remotes repair repo run search uninstall update upgrade",
    ),
    (
        "go",
        "build bug clean doc env fix fmt generate get help install list mod run telemetry test tool version vet work",
    ),
];

/// Everything known for making suggestions.
#[derive(Default)]
pub struct Book {
    pub shelf: Arc<Shelf>,
    /// What was run in this session and in which folder, newest to oldest.
    mine: Vec<(String, String)>,
    folders: HashMap<String, Folder>,
    /// Changes when something in here changes.
    pub rev: u64,
}

/// How it goes on, and which folder should be read to know better.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub rest: String,
    pub read: Option<String>,
}

/// Where the typing is happening.
pub struct Place<'a> {
    pub cwd: &'a str,
    pub home: &'a str,
    /// Suggest programs and files too.
    pub files: bool,
    /// What the shell itself has, in order: its own commands, the aliases, the functions.
    pub names: &'a [String],
}

impl Book {
    pub fn set_shelf(&mut self, s: Arc<Shelf>) {
        self.shelf = s;
        self.rev += 1;
    }

    pub fn ran(&mut self, cmd: &str, cwd: &str) {
        if usable(cmd) {
            self.mine.retain(|(c, d)| c != cmd || d != cwd);
            self.mine.insert(0, (cmd.into(), cwd.into()));
            self.mine.truncate(MAX_MINE);
        }
        self.rev += 1;
    }

    /// It was not a program: a typo is not suggested again.
    pub fn forget(&mut self, cmd: &str) {
        self.mine.retain(|(c, _)| c != cmd);
        self.rev += 1;
    }

    pub fn set_folder(&mut self, f: Folder) {
        if self.folders.len() > 32 {
            self.folders.clear();
        }
        self.folders.insert(f.path.clone(), f);
        self.rev += 1;
    }

    /// A command ended: there may be new files.
    pub fn stale(&mut self) {
        self.folders.clear();
        self.rev += 1;
    }

    /// How `typed` could go on.
    pub fn complete(&self, typed: &str, at: &Place) -> Answer {
        // With a leading space the command is not saved: nothing is suggested either.
        if typed.trim().is_empty() || typed.starts_with(' ') || typed.contains(['\n', '\0']) {
            return Answer::default();
        }
        let mut read = None;
        let done = |rest: &str, read: Option<String>| Answer { rest: rest.into(), read };
        if let Some(r) = self.known(typed, at, &mut read) {
            return done(r, read);
        }
        // What comes after `sudo` is looked up as if it were on its own.
        let mut line = typed;
        while let Some(l) = BEFORE.iter().find_map(|b| line.strip_prefix(b)) {
            line = l.trim_start();
        }
        if line.is_empty() {
            return done("", read);
        }
        if line.len() < typed.len()
            && let Some(r) = self.known(line, at, &mut read)
        {
            return done(r, read);
        }
        if line.chars().count() < 2 {
            return done("", read);
        }
        let word = line.split(' ').next().unwrap_or(line);
        let there =
            |w: &str| BUILT_IN.contains(&w) || self.shelf.programs.binary_search_by(|p| p.as_str().cmp(w)).is_ok();
        if let Some(c) = COMMON.iter().find(|c| after(c, line).is_some() && there(c.split(' ').next().unwrap_or(c))) {
            return done(&c[line.len()..], read);
        }
        if !at.files {
            return done("", read);
        }
        if line.contains(' ') || line.contains('/') {
            return done(&self.file(line, at, &mut read), read);
        }
        // A program: of those that start like this, the shortest.
        let from = self.shelf.programs.partition_point(|p| p.as_str() < line);
        let all = self.shelf.programs[from..].iter().take_while(|p| p.starts_with(line));
        let best = if there(word) { None } else { all.min_by_key(|p| p.len()) };
        done(best.map_or("", |p| &p[line.len()..]), read)
    }

    /// From what was already used: first here in this folder, then in another, then older history.
    fn known<'a>(&'a self, line: &str, at: &Place, read: &mut Option<String>) -> Option<&'a str> {
        let here = self.mine.iter().filter(|(_, d)| d == at.cwd).find_map(|(c, _)| after(c, line));
        if here.is_some() {
            return here;
        }
        let others = self.mine.iter().map(|(c, _)| c).chain(&self.shelf.history);
        others
            .filter(|c| after(c, line).is_some())
            .take(40)
            .find(|c| self.fits(c, at, read))
            .and_then(|c| after(c, line))
    }

    /// Can it be done here? Entering a folder that is somewhere else, no.
    fn fits(&self, cmd: &str, at: &Place, read: &mut Option<String>) -> bool {
        let Some(to) = cmd.strip_prefix("cd ").map(str::trim) else { return true };
        if to.starts_with(['/', '~', '-', '$', '"', '\'']) || to.starts_with("..") {
            return true;
        }
        let first = to.split('/').next().unwrap_or(to);
        match self.folders.get(at.cwd) {
            Some(f) => f.names.iter().any(|(n, dir)| *dir && n == first),
            None => {
                *read = Some(at.cwd.into());
                false
            }
        }
    }

    /// What was meant by a command that went wrong, if it looks like a typo: whole, in `rest`.
    pub fn mend(&self, cmd: &str, exit: i32, at: &Place) -> Answer {
        let mut read = None;
        let rest = self.mended(cmd, exit, at, &mut read).unwrap_or_default();
        Answer { rest, read }
    }

    fn mended(&self, cmd: &str, exit: i32, at: &Place, read: &mut Option<String>) -> Option<String> {
        if !usable(cmd) || exit == 130 {
            return None;
        }
        let mut line = cmd;
        while let Some(l) = BEFORE.iter().find_map(|b| line.strip_prefix(b)) {
            line = l.trim_start();
        }
        let before = &cmd[..cmd.len() - line.len()];
        let word = line.split(' ').next().filter(|w| !w.contains('/') && w.chars().all(plain))?;
        let rest = &line[word.len()..];
        if word == "cd.." {
            return Some(format!("{before}cd ..{rest}"));
        }
        let has = |l: &[String], w: &str| l.binary_search_by(|p| p.as_str().cmp(w)).is_ok();
        if !BUILT_IN.contains(&word) && !has(&self.shelf.programs, word) && !has(at.names, word) {
            // `sudo` says it in its own way.
            if exit != 127 && before.is_empty() {
                return None;
            }
            let first = |c: &str| c.split(' ').next().unwrap_or_default().to_string();
            let mine = self.mine.iter().map(|(c, _)| c);
            let used: HashSet<String> = mine.chain(&self.shelf.history).map(|c| first(c)).collect();
            let used = |c: &str| used.contains(c) || BUILT_IN.contains(&c) || COMMON.iter().any(|k| first(k) == c);
            let all = self.shelf.programs.iter().chain(at.names).map(String::as_str).chain(BUILT_IN.iter().copied());
            let good = nearest(word, all.filter(|c| !RISKY.contains(c) && !c.starts_with("mkfs")), used)?;
            return Some(format!("{before}{good}{rest}"));
        }
        if exit == 127 {
            return None;
        }
        if word == "cd" {
            let to = rest.trim().trim_end_matches('/');
            if to.is_empty() || !to.chars().all(plain) {
                return None;
            }
            let (dir, name) = to.rsplit_once('/').map_or(("", to), |(_, n)| (&to[..to.len() - n.len()], n));
            let f = self.folder(dir, at, read)?;
            let dirs = || f.names.iter().filter(|(n, d)| *d && n.chars().all(plain)).map(|(n, _)| n.as_str());
            let low = name.to_lowercase();
            if dirs().any(|n| n == name) {
                return None;
            }
            let good = dirs().find(|n| n.to_lowercase() == low).or_else(|| nearest(name, dirs(), |_| true))?;
            return Some(format!("{before}cd {dir}{good}"));
        }
        let list = ORDERS.iter().find(|o| o.0 == word)?.1;
        let sub = rest.split(' ').find(|w| !w.is_empty() && !w.starts_with("--"))?;
        if sub.starts_with('-') || !sub.chars().all(plain) || list.split(' ').any(|s| s == sub) {
            return None;
        }
        let good = nearest(sub, list.split(' '), |_| true)?;
        let (a, b) = rest.split_once(&format!(" {sub}"))?;
        Some(format!("{before}{word}{a} {good}{b}"))
    }

    /// A folder as it is written in a command. If it was not read yet, it is asked for.
    fn folder(&self, dir: &str, at: &Place, read: &mut Option<String>) -> Option<&Folder> {
        let base = if dir.starts_with('/') {
            dir.to_string()
        } else if let Some(d) = dir.strip_prefix("~/") {
            format!("{}/{d}", at.home)
        } else if dir.starts_with('~') || !at.cwd.starts_with('/') {
            return None;
        } else {
            format!("{}/{dir}", at.cwd.trim_end_matches('/'))
        };
        let base = base.trim_end_matches('/');
        let base = if base.is_empty() { "/" } else { base };
        let f = self.folders.get(base);
        if f.is_none() {
            *read = Some(base.into());
        }
        f
    }

    /// The rest of the file name being typed.
    fn file(&self, line: &str, at: &Place, read: &mut Option<String>) -> String {
        let word = line.rsplit(' ').next().unwrap_or_default();
        if !word.chars().all(plain) {
            return String::new();
        }
        let (dir, part) = word.rsplit_once('/').map_or(("", word), |(_, p)| (&word[..word.len() - p.len()], p));
        if part.is_empty() {
            return String::new();
        }
        let Some(f) = self.folder(dir, at, read) else { return String::new() };
        let only_dirs = matches!(line.split(' ').next(), Some("cd" | "pushd" | "rmdir"));
        let hidden = part.starts_with('.');
        let best = f.names.iter().find(|(n, d)| {
            (*d || !only_dirs) && n.starts_with(part) && n.starts_with('.') == hidden && n.chars().all(plain)
        });
        best.map_or(String::new(), |(n, d)| format!("{}{}", &n[part.len()..], if *d { "/" } else { "" }))
    }
}

/// What `line` is missing to be `cmd`. A lone space would not be visible.
pub fn after<'a>(cmd: &'a str, line: &str) -> Option<&'a str> {
    cmd.strip_prefix(line).filter(|r| !r.trim().is_empty())
}

/// The one that looks most like `w`, if any is close enough. `used`: more likely than the rest.
fn nearest<'a>(w: &str, all: impl Iterator<Item = &'a str>, used: impl Fn(&str) -> bool) -> Option<&'a str> {
    let w: Vec<char> = w.chars().collect();
    let far = match w.len() {
        0 | 1 => return None,
        2..=5 => 1,
        _ => 2,
    };
    let mut best = None;
    for c in all {
        let k: Vec<char> = c.chars().collect();
        if k.len() < 2 || k.len().abs_diff(w.len()) > far {
            continue;
        }
        let d = distance(&w, &k);
        if d == 0 || d > far {
            continue;
        }
        // Two letters in the wrong order is the most common slip.
        let swap = d == 1 && k.len() == w.len() && k.iter().zip(&w).filter(|(a, b)| a != b).count() == 2;
        let used = used(c);
        // A program almost nobody uses, only if the word is long enough to tell.
        if !swap && (w.len() == 2 || !used && (w.len() < 4 || k[0] != w[0])) {
            continue;
        }
        let key = (d, !swap, !used, k[0] != w[0], k.len(), c);
        if best.as_ref().is_none_or(|b| key < *b) {
            best = Some(key);
        }
    }
    best.map(|b| b.5)
}

/// How many slips separate two words: a letter missing, extra, changed or swapped with the next one.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut old: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut d = (last[j - 1] + usize::from(a[i - 1] != b[j - 1])).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(old[j - 2] + 1);
            }
            row.push(d);
        }
        old = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

/// When each folder last changed: with something new in one of them, the programs are read again.
pub type Stamp = Vec<Option<std::time::SystemTime>>;

pub fn stamp(path: &str) -> Stamp {
    path.split(':').map(|d| std::fs::metadata(d).and_then(|m| m.modified()).ok()).collect()
}

/// Characters that don't need escaping in a file name.
fn plain(c: char) -> bool {
    c.is_alphanumeric() || "/._-+@%,=:~".contains(c)
}

/// The first word of what was suggested: up to and including the next space or slash.
pub fn first_word(rest: &str) -> &str {
    let from = rest.len() - rest.trim_start_matches([' ', '/']).len();
    let end = rest[from..].find([' ', '/']).map_or(rest.len(), |i| from + i);
    // A folder's slash goes with it.
    if rest[end..].starts_with('/') { &rest[..=end] } else { &rest[..end] }
}

/// Is it worth suggesting?
fn usable(c: &str) -> bool {
    c.len() > 1 && c.len() <= MAX_LEN && !c.starts_with(' ') && !c.chars().any(char::is_control)
}

/// Reads the shell history and which programs there are.
pub fn read(home: &Path, shell: &str, path: &str) -> Shelf {
    let mut files = vec![
        ("bash", home.join(".bash_history")),
        ("zsh", home.join(".zsh_history")),
        ("zsh", home.join(".histfile")),
        ("zsh", home.join(".local/state/zsh/history")),
    ];
    // First the one of the shell in use.
    files.sort_by_key(|(s, _)| *s != shell);
    let mut seen = HashSet::new();
    let mut history = Vec::new();
    for (kind, f) in files {
        let bytes = tail(&f).unwrap_or_default();
        for c in lines(kind, &bytes).into_iter().rev() {
            if history.len() < MAX_LINES && usable(&c) && seen.insert(c.clone()) {
                history.push(c);
            }
        }
    }
    let mut programs: Vec<String> = path.split(':').filter(|d| d.starts_with('/')).flat_map(executables).collect();
    programs.sort();
    programs.dedup();
    Shelf { history, programs: programs.into() }
}

/// The end of a file, starting at a whole line.
fn tail(f: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(f)?;
    let len = f.metadata()?.len();
    let mut out = Vec::new();
    if len > MAX_READ {
        f.seek(SeekFrom::Start(len - MAX_READ))?;
    }
    f.take(MAX_READ).read_to_end(&mut out)?;
    if len > MAX_READ {
        let cut = out.iter().position(|b| *b == b'\n').map_or(out.len(), |i| i + 1);
        out.drain(..cut);
    }
    Ok(out)
}

/// The commands in a history, oldest to newest. Multi-line ones are left out.
fn lines(kind: &str, bytes: &[u8]) -> Vec<String> {
    let zsh = kind == "zsh";
    let text = if zsh { unmeta(bytes) } else { bytes.to_vec() };
    let text = String::from_utf8_lossy(&text);
    let mut out = Vec::new();
    let mut inside = false;
    for l in text.lines() {
        let more = zsh && l.ends_with('\\');
        let skip = std::mem::replace(&mut inside, more) || more;
        // bash writes the time on a separate line; zsh, in front: “: 1700000000:0;ls”.
        let l = match l.strip_prefix(": ").and_then(|r| r.split_once(';')) {
            Some((t, c)) if zsh && t.bytes().all(|b| b.is_ascii_digit() || b == b':') => c,
            _ => l,
        };
        let stamp = !zsh && l.strip_prefix('#').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !skip && !stamp {
            out.push(l.trim_end().to_string());
        }
    }
    out
}

/// zsh stores some characters with a mark in front and one bit flipped.
fn unmeta(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut it = b.iter();
    while let Some(&c) = it.next() {
        out.push(if c == 0x83 { it.next().map_or(c, |n| n ^ 32) } else { c });
    }
    out
}

fn executables(dir: &str) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;
    let Ok(d) = std::fs::read_dir(dir) else { return Vec::new() };
    let ok = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    d.flatten().take(20_000).filter(|e| ok(&e.path())).filter_map(|e| e.file_name().into_string().ok()).collect()
}

/// What is in a folder, in alphabetical order.
pub fn list(path: &str) -> Folder {
    let mut names: Vec<(String, bool)> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .take(MAX_NAMES)
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path().is_dir())))
        .collect();
    names.sort();
    Folder { path: path.into(), names }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        let mut b = Book::default();
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        b.set_shelf(Arc::new(Shelf {
            history: v(&["git push origin main", "sudo dnf upgrade --refresh", "cd photos", "vim ~/notes"]),
            programs: v(&["cargo", "dnf", "git", "ls", "python3", "python3-config", "vim"]).into(),
        }));
        b.set_folder(Folder {
            path: "/home/web".into(),
            names: [(".env", false), ("README.md", false), ("my photo.png", false), ("my-stuff", true), ("src", true)]
                .map(|(n, d)| (n.to_string(), d))
                .to_vec(),
        });
        b
    }

    fn ask(b: &Book, typed: &str) -> String {
        b.complete(typed, &Place { cwd: "/home/web", home: "/home", files: true, names: &[] }).rest
    }

    #[test]
    fn where_each_suggestion_comes_from() {
        let mut b = book();
        // From the history, the everyday ones, the programs and the folder.
        for (typed, rest) in [
            ("git pu", "sh origin main"),
            ("git st", "atus"),
            ("sudo dnf", " upgrade --refresh"),
            ("sudo git st", "atus"),
            ("sudo cargo b", "uild --release"),
            ("pyt", "hon3 -m venv .venv"),
            ("python3-", "config"),
            ("vi", "m ~/notes"),
            ("vim RE", "ADME.md"),
            ("cat my-", "stuff/"),
            ("cd s", "rc/"),
            ("cd L", ""),
            ("cat .e", "nv"),
            // It has a space: it would need escaping.
            ("cat my", "-stuff/"),
            // What is not installed is not suggested.
            ("docker p", ""),
            ("pac", ""),
            // That folder is not here.
            ("cd ph", ""),
            // Nothing to suggest, or not appropriate.
            ("", ""),
            ("  git st", ""),
            ("git status", ""),
            ("sudo ", "dnf upgrade --refresh"),
            ("doas ", ""),
            ("cat \"my-", ""),
            ("cat ", ""),
            ("zzz", ""),
        ] {
            assert_eq!(ask(&b, typed), rest, "“{typed}”");
        }
        // This session's commands go first, and before those, this folder's.
        b.ran("git push --tags", "/other");
        assert_eq!(ask(&b, "git pu"), "sh --tags");
        b.ran("git pull --rebase", "/home/web");
        b.ran("git push --dry-run", "/other");
        assert_eq!(ask(&b, "git pu"), "ll --rebase");
        b.ran("gti status", "/home/web");
        b.forget("gti status");
        assert_eq!(ask(&b, "gti"), "");
        let no_files = Place { cwd: "/home/web", home: "/home", files: false, names: &[] };
        assert_eq!(b.complete("cd s", &no_files).rest, "");
        assert_eq!(b.complete("git st", &no_files).rest, "atus");
    }

    #[test]
    fn typos() {
        let mut b = book();
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut all = v(&["cargo", "cat", "dd", "df", "dnf", "docker", "flatpak", "git", "grep", "gtf", "ls", "mkdir"]);
        all.extend(v(&["lld", "npm", "python3", "reboot", "rm", "sudo", "systemctl", "vim", "xzgrep", "zzuf"]));
        all.sort();
        b.set_shelf(Arc::new(Shelf { history: v(&["vim x"]), programs: all.into() }));
        let names = v(&["echo", "ll", "nvm"]);
        let at = Place { cwd: "/home/web", home: "/home", files: true, names: &names };
        for (cmd, exit, want) in [
            ("gti status", 127, "git status"),
            ("sl", 127, "ls"),
            ("lls -a", 127, "ls -a"),
            ("grpe -rn x", 127, "grep -rn x"),
            ("pyhton3 a.py", 127, "python3 a.py"),
            ("dokcer ps", 127, "docker ps"),
            ("nvim x", 127, "vim x"),
            ("cd..", 127, "cd .."),
            ("sudo sytemctl restart x", 1, "sudo systemctl restart x"),
            ("ehco hi", 127, "echo hi"),
            // Something else went wrong, or it does not look like anything.
            ("gti status", 1, ""),
            ("xz", 127, ""),
            ("zzu", 127, ""),
            ("foobar", 127, ""),
            ("./gti", 127, ""),
            ("x=$(gti)", 127, ""),
            // Not even close: these cannot be undone.
            ("rmm x", 127, ""),
            ("rebot", 127, ""),
            // What each one can be told to do.
            ("git psuh origin", 1, "git push origin"),
            ("git comit -m \"git comit\"", 1, "git commit -m \"git comit\""),
            ("git push", 1, ""),
            ("git zzz", 1, ""),
            ("git -C x psuh", 1, ""),
            ("cargo biuld --release", 101, "cargo build --release"),
            ("sudo dnf isntall x", 2, "sudo dnf install x"),
            ("systemctl --user stauts x", 1, "systemctl --user status x"),
            ("npm isntall", 1, "npm install"),
            // The folder.
            ("cd SRC", 1, "cd src"),
            ("cd scr", 1, "cd src"),
            ("cd my-stuf/", 1, "cd my-stuff"),
            ("cd ~/web", 1, ""),
            ("cd README.m", 1, ""),
            ("cd nothing", 1, ""),
            // It was interrupted.
            ("git psuh", 130, ""),
        ] {
            assert_eq!(b.mend(cmd, exit, &at).rest, want, "“{cmd}” {exit}");
        }
        assert_eq!(b.mend("cd ~/wbe", 1, &at).read.as_deref(), Some("/home"));
    }

    #[test]
    fn which_folder_to_read() {
        let b = book();
        let read = |t: &str| b.complete(t, &Place { cwd: "/home/web", home: "/home", files: true, names: &[] }).read;
        assert_eq!(read("cat src/ma").as_deref(), Some("/home/web/src"));
        assert_eq!(read("cat /etc/ho").as_deref(), Some("/etc"));
        assert_eq!(read("cat /et").as_deref(), Some("/"));
        assert_eq!(read("cat ~/No").as_deref(), Some("/home"));
        assert_eq!(read("cat ~ana/No"), None);
        assert_eq!(read("cat RE"), None);
    }

    #[test]
    fn word_by_word() {
        assert_eq!(first_word("sh origin main"), "sh");
        assert_eq!(first_word(" origin main"), " origin");
        assert_eq!(first_word("rc/main.rs"), "rc/");
        assert_eq!(first_word("atus"), "atus");
        assert_eq!(first_word(" -la naïve"), " -la");
    }

    #[test]
    fn history_files() {
        assert_eq!(lines("bash", b"#1700000000\nls -la\n#note\ncd /\n"), ["ls -la", "#note", "cd /"]);
        let z = b": 1700000000:0;ls\n: 1700000001:5;for a in 1\\\ndo\\\ndone\necho hello\n: odd;x\n";
        assert_eq!(lines("zsh", z), ["ls", "echo hello", ": odd;x"]);
        // “ñ” ends in 0xb1; the characters zsh protects have 0x83 in front.
        assert_eq!(unmeta(&[b'a', 0x83, 0x83 ^ 32, b'b']), [b'a', 0x83, b'b']);
        let d = std::env::temp_dir().join(format!("termkyn-hints-{}", std::process::id()));
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(d.join(".bash_history"), "git status\nls\ngit status\n x\nl\n").unwrap();
        std::fs::write(d.join(".zsh_history"), ": 1:0;make\n").unwrap();
        std::fs::write(d.join("bin/not-runnable"), "").unwrap();
        std::os::unix::fs::symlink("/bin/sh", d.join("bin/thing")).unwrap();
        let s = read(&d, "zsh", &format!("{}:/not/there:relative", d.join("bin").display()));
        let f = list(d.to_str().unwrap());
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(
            (s.history, s.programs.to_vec()),
            (vec!["make".into(), "git status".into(), "ls".into()], vec!["thing".to_string()])
        );
        assert!(f.names.contains(&("bin".into(), true)) && f.names.contains(&(".bash_history".into(), false)));
    }
}
