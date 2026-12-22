//! What the welcome tells: which system it is, which machine and how much is in use. It is read
//! from the files the system publishes, without running any program or touching the network.
//!
//! Everything starts from a root folder, so the tests can build their own.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What does not change while the window is open. What could not be found out stays empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub user: String,
    pub host: String,
    pub os: String,
    /// `ID` and then its relatives (`ID_LIKE`): to choose the logo.
    pub ids: Vec<String>,
    pub kernel: String,
    pub machine: String,
    /// Where the packages come from and how many there are.
    pub packages: Vec<(&'static str, usize)>,
    pub shell: String,
    pub desktop: String,
    pub screens: String,
    pub cpu: String,
    pub cores: usize,
    pub gpus: Vec<String>,
}

/// What changes all the time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vitals {
    /// From 0 to 1. It takes having looked twice.
    pub cpu: Option<f32>,
    /// Used and total, in bytes.
    pub memory: (u64, u64),
    pub swap: (u64, u64),
    pub disk: (u64, u64),
    /// How much is left (0 to 1) and whether it is plugged in.
    pub battery: Option<(f32, bool)>,
    /// Seconds since power-on.
    pub uptime: u64,
}

static HERE: Mutex<Option<Arc<Facts>>> = Mutex::new(None);

/// Keeps this machine's data, for the drawings in the settings.
pub fn remember(f: &Arc<Facts>) {
    if let Ok(mut h) = HERE.lock() {
        *h = Some(f.clone());
    }
}

/// This machine's data if it was already read; if not, a sample one.
pub fn known() -> Arc<Facts> {
    HERE.lock().ok().and_then(|h| h.clone()).unwrap_or_else(|| Arc::new(sample().0))
}

/// A made-up machine, for the previews.
pub fn sample() -> (Facts, Vitals) {
    let s = String::from;
    let f = Facts {
        user: s("ana"),
        host: s("home"),
        os: s("Fedora Linux 45 (KDE Plasma)"),
        ids: vec![s("fedora")],
        kernel: s("7.3.9-300.fc45.x86_64"),
        machine: s("Gigabyte B450 AORUS M"),
        packages: vec![("rpm", 2431), ("Flatpak", 38)],
        shell: s("bash"),
        desktop: s("KDE Plasma 6.8.1"),
        screens: s("2560×1440 (2), 1920×1080"),
        cpu: s("AMD Ryzen 5 5600"),
        cores: 12,
        gpus: vec![s("NVIDIA GeForce RTX 5050")],
    };
    const GB: u64 = 1 << 30;
    let v = Vitals {
        cpu: Some(0.23),
        memory: (9 * GB, 32 * GB),
        swap: (0, 8 * GB),
        disk: (610 * GB, 930 * GB),
        battery: None,
        uptime: 36_700,
    };
    (f, v)
}

fn text(p: &Path) -> Option<String> {
    // The ones in /proc and /sys claim their size is zero.
    std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// With nothing that moves the cursor or changes colors: it goes straight to the terminal.
fn clean(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

fn line(p: &Path) -> String {
    text(p).map(|t| clean(t.lines().next().unwrap_or_default().trim_end_matches('\0'))).unwrap_or_default()
}

/// The value of `KEY=value`, with or without quotes.
fn value(t: &str, key: &str) -> Option<String> {
    let v = t.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))?;
    Some(clean(v.trim().trim_matches(['"', '\'']))).filter(|v| !v.is_empty())
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The machine's name, if someone gave it one: without it, it is “localhost” or the network
/// address.
fn host_name(full: &str) -> String {
    let short = full.split('.').next().unwrap_or_default();
    let own = short != "localhost" && short.contains(|c: char| !c.is_ascii_digit());
    if own { short.into() } else { String::new() }
}

/// Which system it is, from most specific to most general: “kubuntu”, “ubuntu”, “debian”.
pub fn ids(root: &Path) -> Vec<String> {
    let of = |p: &str| text(&root.join(p));
    ids_in(&of("etc/os-release").or_else(|| of("usr/lib/os-release")).unwrap_or_default())
}

fn ids_in(os: &str) -> Vec<String> {
    let mut ids: Vec<String> = value(os, "ID").into_iter().collect();
    ids.extend(value(os, "ID_LIKE").iter().flat_map(|v| v.split_whitespace()).map(String::from));
    ids
}

/// What the system says with that root (`/`, except in the tests). `shell`: the shell.
pub fn read(root: &Path, home: &Path, shell: &str) -> Facts {
    let at = |p: &str| root.join(p);
    let os = text(&at("etc/os-release")).or_else(|| text(&at("usr/lib/os-release"))).unwrap_or_default();
    let ids = ids_in(&os);
    let env = |k: &str| std::env::var(k).ok().map(|v| clean(&v)).filter(|v| !v.is_empty());
    let cpuinfo = text(&at("proc/cpuinfo")).unwrap_or_default();
    let of = |key: &str| {
        cpuinfo.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim() == key)).map(|(_, v)| v.to_string())
    };
    let model = line(&at("proc/device-tree/model"));
    Facts {
        user: env("USER").or_else(|| env("LOGNAME")).unwrap_or_default(),
        host: host_name(&line(&at("proc/sys/kernel/hostname"))),
        os: value(&os, "PRETTY_NAME").or_else(|| value(&os, "NAME")).unwrap_or_else(|| "Linux".into()),
        ids,
        kernel: line(&at("proc/sys/kernel/osrelease")),
        machine: if model.is_empty() { machine(root) } else { model },
        packages: packages(root, home),
        shell: clean(shell),
        desktop: desktop(root, env("XDG_CURRENT_DESKTOP").as_deref()),
        screens: screens(root),
        cpu: cpu_name(&of("model name").or_else(|| of("Model")).unwrap_or_default()),
        cores: cpuinfo.lines().filter(|l| l.starts_with("processor")).count(),
        gpus: gpus(root),
    }
}

/// What manufacturers put when they put nothing.
fn filler(s: &str) -> bool {
    let s = s.to_lowercase();
    s.is_empty()
        || [
            "default string",
            "to be filled",
            "system product",
            "system name",
            "system version",
            "not specified",
            "o.e.m",
            "none",
            "unknown",
            "invalid",
            "not applicable",
        ]
        .iter()
        .any(|f| s.contains(f))
}

/// The brand without “Inc.” or “Co., Ltd.”.
fn maker(s: &str) -> String {
    let drop = [
        "inc",
        "inc.",
        "co.,",
        "co.",
        "ltd",
        "ltd.",
        "corp",
        "corp.",
        "corporation",
        "technology",
        "computer",
        "electronics",
        "llc",
        "gmbh",
        "international",
    ];
    let words = s.split_whitespace().map(|w| w.trim_end_matches(','));
    let kept: Vec<&str> = words.filter(|w| !drop.contains(&w.to_lowercase().as_str())).collect();
    let s = kept.join(" ");
    match s.to_lowercase().as_str() {
        "asustek" => "ASUS".into(),
        "lenovo" => "Lenovo".into(),
        "hewlett-packard" => "HP".into(),
        "micro-star" => "MSI".into(),
        _ => s,
    }
}

fn machine(root: &Path) -> String {
    let get = |k: &str| Some(line(&root.join("sys/class/dmi/id").join(k))).filter(|v| !filler(v));
    let vendor = get("sys_vendor").or_else(|| get("board_vendor")).map(|v| maker(&v)).unwrap_or_default();
    // Lenovo puts a code as the name, and the name as the version.
    let name =
        if vendor == "Lenovo" { get("product_version").or_else(|| get("product_name")) } else { get("product_name") };
    let name = name.or_else(|| get("board_name")).unwrap_or_default();
    let first = vendor.split_whitespace().next().unwrap_or_default().to_lowercase();
    if name.is_empty() || !first.is_empty() && name.to_lowercase().contains(&first) {
        return if name.is_empty() { vendor } else { name };
    }
    clean(&format!("{vendor} {name}"))
}

/// “AMD Ryzen 5 5600 6-Core Processor” → “AMD Ryzen 5 5600”.
fn cpu_name(s: &str) -> String {
    let s = s.replace("(R)", "").replace("(r)", "").replace("(TM)", "").replace("(tm)", "");
    let s = s.split(" @ ").next().unwrap_or_default().split(" with Radeon").next().unwrap_or_default().to_string();
    let drop = |w: &&str| !(w.ends_with("-Core") || matches!(*w, "CPU" | "Processor" | "processor"));
    clean(&s.split_whitespace().filter(drop).collect::<Vec<_>>().join(" "))
}

/// The desktop, with its version if it publishes it.
fn desktop(root: &Path, current: Option<&str>) -> String {
    let Some(d) = current.and_then(|c| c.split(':').rfind(|p| !p.is_empty())) else { return String::new() };
    let session = |f: &str| text(&root.join("usr/share").join(f)).unwrap_or_default();
    let (name, version) = match d {
        "KDE" => {
            let v = [
                "wayland-sessions/plasma.desktop",
                "xsessions/plasmax11.desktop",
                "wayland-sessions/plasmawayland.desktop",
            ]
            .iter()
            .find_map(|f| value(&session(f), "X-KDE-PluginInfo-Version"));
            ("KDE Plasma", v)
        }
        "GNOME" => {
            let t = session("gnome/gnome-version.xml");
            let tag = |k: &str| Some(t.split_once(&format!("<{k}>"))?.1.split_once('<')?.0.to_string());
            ("GNOME", tag("platform").map(|p| tag("minor").map_or(p.clone(), |m| format!("{p}.{m}"))))
        }
        d => (d, None),
    };
    clean(&version.map_or(name.to_string(), |v| format!("{name} {v}")))
}

/// The connected monitors: “2560×1440 (2), 1920×1080”.
fn screens(root: &Path) -> String {
    let dir = root.join("sys/class/drm");
    let mut found: Vec<(String, usize)> = Vec::new();
    for n in names(&dir) {
        if line(&dir.join(&n).join("status")) != "connected" {
            continue;
        }
        let mode = line(&dir.join(&n).join("modes")).replace('x', "×");
        match found.iter_mut().find(|(m, _)| *m == mode) {
            _ if mode.is_empty() => {}
            Some((_, k)) => *k += 1,
            None => found.push((mode, 1)),
        }
    }
    let area = |m: &str| m.split('×').filter_map(|v| v.parse::<u64>().ok()).product::<u64>();
    found.sort_by_key(|(m, _)| std::cmp::Reverse(area(m)));
    let one = |(m, k): &(String, usize)| if *k > 1 { format!("{m} ({k})") } else { m.clone() };
    found.iter().map(one).collect::<Vec<_>>().join(", ")
}

// ---------------------------------------------------------------- the graphics cards

fn gpus(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    // The NVIDIA driver gives the name.
    let nv = root.join("proc/driver/nvidia/gpus");
    for n in names(&nv) {
        let t = text(&nv.join(n).join("information")).unwrap_or_default();
        out.extend(t.lines().find_map(|l| l.strip_prefix("Model:")).map(clean));
    }
    let drm = root.join("sys/class/drm");
    let mut ids: Option<String> = None;
    for n in names(&drm).iter().filter(|n| n.starts_with("card") && !n.contains('-')) {
        let id = |k: &str| line(&drm.join(n).join("device").join(k)).trim_start_matches("0x").to_lowercase();
        let (vendor, device) = (id("vendor"), id("device"));
        if vendor.is_empty() || vendor == "10de" && !out.is_empty() {
            continue;
        }
        let list = ids.get_or_insert_with(|| {
            let known = ["usr/share/hwdata/pci.ids", "usr/share/misc/pci.ids", "usr/share/pci.ids"];
            known.iter().find_map(|p| text(&root.join(p))).unwrap_or_default()
        });
        out.extend(pci_name(list, &vendor, &device));
    }
    out.dedup();
    out
}

/// The commercial name of a card, according to the `hwdata` list.
fn pci_name(list: &str, vendor: &str, device: &str) -> Option<String> {
    let brand = match vendor {
        "1002" => "AMD",
        "10de" => "NVIDIA",
        "8086" => "Intel",
        // The ones in virtual machines mean nothing to anyone.
        _ => return None,
    };
    let mut inside = false;
    for l in list.lines().filter(|l| !l.starts_with('#')) {
        if !l.starts_with('\t') {
            if inside {
                break;
            }
            inside = l.starts_with(vendor);
        } else if inside
            && !l.starts_with("\t\t")
            && let Some(name) = l.trim_start().strip_prefix(device)
        {
            let name = name.trim();
            // “Navi 23 [Radeon RX 6600/6600 XT]” → “Radeon RX 6600”.
            let name = name.rsplit_once('[').map_or(name, |(_, n)| n.trim_end_matches(']'));
            let name = name.split(" / ").next().unwrap_or(name).split('/').next().unwrap_or(name);
            return Some(clean(&format!("{brand} {name}")));
        }
    }
    Some(brand.into())
}

// ---------------------------------------------------------------- the packages

fn packages(root: &Path, home: &Path) -> Vec<(&'static str, usize)> {
    let at = |p: &str| root.join(p);
    let dirs = |p: PathBuf| names(&p).iter().filter(|n| !n.starts_with('.')).count();
    let mut v = Vec::new();
    let rpm = ["usr/lib/sysimage/rpm/rpmdb.sqlite", "var/lib/rpm/rpmdb.sqlite", "usr/share/rpm/rpmdb.sqlite"];
    v.push(("rpm", rpm.iter().find_map(|p| sqlite_rows(&at(p), "Packages")).unwrap_or(0)));
    let dpkg = text(&at("var/lib/dpkg/status")).unwrap_or_default();
    v.push(("deb", dpkg.lines().filter(|l| *l == "Status: install ok installed").count()));
    let local = names(&at("var/lib/pacman/local"));
    v.push(("pacman", local.iter().filter(|n| *n != "ALPM_DB_VERSION").count()));
    let apk = text(&at("lib/apk/db/installed")).unwrap_or_default();
    v.push(("apk", apk.lines().filter(|l| l.starts_with("P:")).count()));
    let ebuilds = names(&at("var/db/pkg"));
    v.push(("emerge", ebuilds.iter().map(|c| dirs(at("var/db/pkg").join(c))).sum()));
    let user = home.join(".local/share/flatpak/app");
    v.push(("Flatpak", dirs(at("var/lib/flatpak/app")) + dirs(user)));
    // There can be several versions of each one: “firefox_4173.snap”.
    let mut snaps: Vec<String> = names(&at("var/lib/snapd/snaps"));
    snaps.retain(|n| n.ends_with(".snap"));
    snaps.iter_mut().for_each(|n| n.truncate(n.rfind('_').unwrap_or(n.len())));
    snaps.dedup();
    v.push(("Snap", snaps.len()));
    v.retain(|(_, n)| *n > 0);
    v
}

/// How many rows a table has, adding up those of each leaf of the tree: `rpm -qa` takes a
/// hundred times longer and has to be run. Nothing the file says can make this read forever.
fn sqlite_rows(path: &Path, table: &str) -> Option<usize> {
    let f = File::open(path).ok()?;
    let mut head = [0u8; 100];
    f.read_exact_at(&mut head, 0).ok()?;
    if !head.starts_with(b"SQLite format 3\0") {
        return None;
    }
    let size = match u16::from_be_bytes([head[16], head[17]]) {
        1 => 65536,
        n => usize::from(n),
    };
    if size < 512 {
        return None;
    }
    let mut left = 60_000usize;
    let mut rows = 0usize;
    let mut root = None;
    walk(&f, size, 1, 0, &mut left, &mut |page, cells| {
        let find = |&at: &usize| schema_root(page.get(at..)?, table);
        root = root.or_else(|| cells.iter().find_map(find));
    })?;
    let root = root?;
    count(&f, size, root, 0, &mut left, &mut rows)?;
    Some(rows)
}

fn be(b: &[u8], at: usize, n: usize) -> Option<usize> {
    Some(b.get(at..at + n)?.iter().fold(0, |a, v| a << 8 | usize::from(*v)))
}

fn read_page(f: &File, size: usize, n: usize, bytes: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; bytes];
    f.read_exact_at(&mut b, (n.checked_sub(1)? as u64) * size as u64).ok()?;
    Some(b)
}

/// Walks the leaves of a small tree, with the whole rows (the index of tables).
fn walk(
    f: &File,
    size: usize,
    page: usize,
    depth: usize,
    left: &mut usize,
    each: &mut impl FnMut(&[u8], &[usize]),
) -> Option<()> {
    *left = left.checked_sub(1).filter(|_| depth < 12)?;
    let b = read_page(f, size, page, size)?;
    let h = if page == 1 { 100 } else { 0 };
    let n = be(&b, h + 3, 2)?;
    match b.get(h)? {
        0x0d => {
            let cells: Option<Vec<usize>> = (0..n).map(|i| be(&b, h + 8 + i * 2, 2)).collect();
            each(&b, &cells?);
        }
        0x05 => {
            for i in 0..n {
                let child = be(&b, be(&b, h + 12 + i * 2, 2)?, 4)?;
                walk(f, size, child, depth + 1, left, each)?;
            }
            walk(f, size, be(&b, h + 8, 4)?, depth + 1, left, each)?;
        }
        _ => return None,
    }
    Some(())
}

/// From the leaves only the number of rows is read.
fn count(f: &File, size: usize, page: usize, depth: usize, left: &mut usize, rows: &mut usize) -> Option<()> {
    *left = left.checked_sub(1).filter(|_| depth < 12)?;
    let head = read_page(f, size, page, 12)?;
    match head[0] {
        0x0d => *rows += be(&head, 3, 2)?,
        0x05 => {
            let b = read_page(f, size, page, size)?;
            for i in 0..be(&b, 3, 2)? {
                count(f, size, be(&b, be(&b, 12 + i * 2, 2)?, 4)?, depth + 1, left, rows)?;
            }
            count(f, size, be(&b, 8, 4)?, depth + 1, left, rows)?;
        }
        _ => return None,
    }
    Some(())
}

fn varint(b: &[u8], at: &mut usize) -> Option<usize> {
    let mut v = 0usize;
    for i in 0..9 {
        let c = *b.get(*at)?;
        *at += 1;
        if i == 8 {
            return Some(v << 8 | usize::from(c));
        }
        v = v << 7 | usize::from(c & 0x7f);
        if c < 0x80 {
            return Some(v);
        }
    }
    None
}

/// A row of the index (type, name, table, page, text): the page, if it is the table wanted.
fn schema_root(cell: &[u8], table: &str) -> Option<usize> {
    let mut at = 0;
    varint(cell, &mut at)?;
    varint(cell, &mut at)?;
    let start = at;
    let head = varint(cell, &mut at)?;
    let kinds = [varint(cell, &mut at)?, varint(cell, &mut at)?, varint(cell, &mut at)?, varint(cell, &mut at)?];
    let mut at = start.checked_add(head)?;
    let mut out = [&cell[..0]; 4];
    for (o, k) in out.iter_mut().zip(kinds) {
        let n = match k {
            1..=4 => k,
            5 => 6,
            6 | 7 => 8,
            k if k >= 12 => (k - 12) / 2,
            _ => 0,
        };
        *o = cell.get(at..at.checked_add(n)?)?;
        at += n;
    }
    (out[0] == b"table" && out[1] == table.as_bytes()).then(|| be(out[3], 0, out[3].len()))?
}

// ---------------------------------------------------------------- what changes

/// Looks at how much is in use. The processor is measured between one look and the next.
#[derive(Default)]
pub struct Sampler {
    last: Option<(u64, u64)>,
}

impl Sampler {
    pub fn sample(&mut self, root: &Path, home: &Path) -> Vitals {
        let mem = text(&root.join("proc/meminfo")).unwrap_or_default();
        let kb = |k: &str| {
            let l = mem.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':'));
            l.and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024
        };
        let (total, swap) = (kb("MemTotal"), kb("SwapTotal"));
        let free = Some(kb("MemAvailable")).filter(|v| *v > 0).unwrap_or_else(|| kb("MemFree"));
        let now = cpu_time(root);
        let cpu = match (self.last, now) {
            (Some(a), Some(b)) if b.1 > a.1 => Some((b.0.saturating_sub(a.0)) as f32 / (b.1 - a.1) as f32),
            _ => None,
        };
        self.last = now.or(self.last);
        let up = line(&root.join("proc/uptime"));
        Vitals {
            cpu: cpu.map(|v| v.clamp(0.0, 1.0)),
            memory: (total.saturating_sub(free), total),
            swap: (swap.saturating_sub(kb("SwapFree")), swap),
            disk: disk(root, home),
            battery: battery(root),
            uptime: up.split('.').next().and_then(|v| v.parse().ok()).unwrap_or(0),
        }
    }
}

/// Busy and total time, since power-on.
fn cpu_time(root: &Path) -> Option<(u64, u64)> {
    let t = text(&root.join("proc/stat"))?;
    let v: Vec<u64> =
        t.lines().next()?.strip_prefix("cpu ")?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    // user, nice, system, idle, waiting, interrupts…; guest time is already counted.
    let total: u64 = v.iter().take(8).sum();
    let idle = v.get(3)? + v.get(4).copied().unwrap_or(0);
    Some((total.saturating_sub(idle), total))
}

fn disk(root: &Path, home: &Path) -> (u64, u64) {
    let of = |p: &Path| {
        let s = rustix::fs::statvfs(p).ok()?;
        let (total, free, open) = (s.f_blocks * s.f_frsize, s.f_bfree * s.f_frsize, s.f_bavail * s.f_frsize);
        // What is reserved for the system cannot be used: it counts neither as free nor as total.
        let used = total.saturating_sub(free);
        Some((used, used + open)).filter(|d| d.1 > 0)
    };
    // On systems that come prebuilt, the root is a small image that is always full.
    of(root).filter(|d| d.1 > 4 << 30).or_else(|| of(home)).unwrap_or_default()
}

fn battery(root: &Path) -> Option<(f32, bool)> {
    let dir = root.join("sys/class/power_supply");
    names(&dir).iter().map(|n| dir.join(n)).find_map(|d| {
        // The mouse's is a battery too.
        if line(&d.join("type")) != "Battery" || line(&d.join("scope")) == "Device" {
            return None;
        }
        let left: f32 = line(&d.join("capacity")).parse().ok()?;
        Some(((left / 100.0).clamp(0.0, 1.0), line(&d.join("status")) != "Discharging"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn fake(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("termkyn-machine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (p, t) in files {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        d
    }

    #[test]
    fn a_made_up_machine() {
        let d = fake(
            "one",
            &[
                (
                    "etc/os-release",
                    "NAME=\"Fedora Linux\"\nPRETTY_NAME=\"Fedora Linux 45 (KDE)\"\nID=fedora\nID_LIKE='rhel centos'\n",
                ),
                ("proc/sys/kernel/osrelease", "7.3.9-300.fc45.x86_64\n"),
                ("proc/sys/kernel/hostname", "ca\x1b[31msa\n"),
                ("proc/cpuinfo", "processor : 0\nmodel name\t: AMD Ryzen 5 5600 6-Core Processor\n\nprocessor : 1\n"),
                ("sys/class/dmi/id/sys_vendor", "Gigabyte Technology Co., Ltd.\n"),
                ("sys/class/dmi/id/product_name", "B450 AORUS M\n"),
                ("sys/class/drm/card1-DP-1/status", "connected\n"),
                ("sys/class/drm/card1-DP-1/modes", "1920x1080\n1280x720\n"),
                ("sys/class/drm/card1-DP-2/status", "connected\n"),
                ("sys/class/drm/card1-DP-2/modes", "2560x1440\n"),
                ("sys/class/drm/card1-DP-3/status", "connected\n"),
                ("sys/class/drm/card1-DP-3/modes", "2560x1440\n"),
                ("sys/class/drm/card1-HDMI-A-1/status", "disconnected\n"),
                ("sys/class/drm/card1/device/vendor", "0x1002\n"),
                ("sys/class/drm/card1/device/device", "0x73ff\n"),
                (
                    "usr/share/hwdata/pci.ids",
                    "1001  Other\n\t73ff  No\n1002  AMD\n\t73fe  Nothing\n\t73ff  Navi 23 [Radeon RX 6600/6600 XT/6600M]\n\t\t1002 0001  Sub\n1003  More\n",
                ),
                (
                    "var/lib/dpkg/status",
                    "Package: a\nStatus: install ok installed\n\nPackage: b\nStatus: deinstall ok config-files\n",
                ),
                ("var/lib/pacman/local/a-1/desc", ""),
                ("var/lib/pacman/local/ALPM_DB_VERSION", "9"),
                ("var/lib/snapd/snaps/core_12.snap", ""),
                ("var/lib/snapd/snaps/core_13.snap", ""),
                ("var/lib/flatpak/app/org.one/x", ""),
                ("home/.local/share/flatpak/app/org.two/x", ""),
            ],
        );
        let f = read(&d, &d.join("home"), "bash");
        assert_eq!(
            (f.os.as_str(), f.ids),
            ("Fedora Linux 45 (KDE)", ["fedora", "rhel", "centos"].map(String::from).to_vec())
        );
        assert_eq!((f.kernel.as_str(), f.host.as_str()), ("7.3.9-300.fc45.x86_64", "ca [31msa"), "no escape codes");
        assert_eq!((f.cpu.as_str(), f.cores), ("AMD Ryzen 5 5600", 2));
        assert_eq!((f.machine.as_str(), f.screens.as_str()), ("Gigabyte B450 AORUS M", "2560×1440 (2), 1920×1080"));
        assert_eq!(f.gpus, ["AMD Radeon RX 6600"]);
        assert_eq!(f.packages, [("deb", 1), ("pacman", 1), ("Flatpak", 2), ("Snap", 1)]);
        std::fs::remove_dir_all(&d).unwrap();
        // With nothing, it does not crash and says it is Linux.
        let f = read(&d, &d, "");
        assert_eq!((f.os.as_str(), f.packages.len(), f.gpus.len()), ("Linux", 0, 0));
    }

    #[test]
    fn names() {
        assert_eq!(cpu_name("Intel(R) Core(TM) i7-8550U CPU @ 1.80GHz"), "Intel Core i7-8550U");
        assert_eq!(cpu_name("AMD Ryzen 7 5700U with Radeon Graphics"), "AMD Ryzen 7 5700U");
        let d = fake(
            "lenovo",
            &[
                ("sys/class/dmi/id/sys_vendor", "LENOVO"),
                ("sys/class/dmi/id/product_name", "20XW004BUS"),
                ("sys/class/dmi/id/product_version", "ThinkPad X1 Carbon Gen 9"),
                ("proc/driver/nvidia/gpus/0000:01:00.0/information", "Model: \t\t NVIDIA GeForce RTX 5050\nIRQ: 1\n"),
                ("sys/class/drm/card0/device/vendor", "0x10de"),
            ],
        );
        assert_eq!(
            (machine(&d).as_str(), gpus(&d)),
            ("Lenovo ThinkPad X1 Carbon Gen 9", vec!["NVIDIA GeForce RTX 5050".to_string()])
        );
        std::fs::remove_dir_all(&d).unwrap();
        let d = fake(
            "pc",
            &[
                ("sys/class/dmi/id/sys_vendor", "To Be Filled By O.E.M."),
                ("sys/class/dmi/id/product_name", "System Product Name"),
                ("sys/class/dmi/id/board_vendor", "ASUSTeK COMPUTER INC."),
                ("sys/class/dmi/id/board_name", "TUF GAMING B550"),
                ("usr/share/wayland-sessions/plasma.desktop", "[Desktop Entry]\nX-KDE-PluginInfo-Version=6.8.1\n"),
            ],
        );
        assert_eq!(machine(&d), "ASUS TUF GAMING B550");
        assert_eq!(
            (desktop(&d, Some("KDE")), desktop(&d, Some("ubuntu:GNOME")), desktop(&d, None)),
            ("KDE Plasma 6.8.1".into(), "GNOME".into(), String::new())
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn without_a_name() {
        let of = ["home", "home.lan", "192.168.1.10", "localhost.localdomain", ""].map(host_name);
        assert_eq!(of, ["home", "home", "", "", ""]);
    }

    #[test]
    fn usage() {
        let mem = "MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 400 kB\nSwapTotal: 50 kB\nSwapFree: 50 kB\n";
        let d = fake(
            "usage",
            &[
                ("proc/meminfo", mem),
                ("proc/stat", "cpu  10 0 10 70 10 0 0 0 5 0\ncpu0 1\n"),
                ("proc/uptime", "3725.51 100.0\n"),
                ("sys/class/power_supply/hidpp/type", "Battery"),
                ("sys/class/power_supply/hidpp/scope", "Device"),
                ("sys/class/power_supply/hidpp/capacity", "9"),
                ("sys/class/power_supply/BAT0/type", "Battery"),
                ("sys/class/power_supply/BAT0/capacity", "80"),
                ("sys/class/power_supply/BAT0/status", "Discharging"),
            ],
        );
        let mut s = Sampler::default();
        let v = s.sample(&d, &d);
        assert_eq!((v.cpu, v.memory, v.swap, v.uptime), (None, (600 << 10, 1000 << 10), (0, 50 << 10), 3725));
        assert_eq!(v.battery, Some((0.8, false)));
        std::fs::write(d.join("proc/stat"), "cpu  40 0 20 120 20 0 0 0 5 0\n").unwrap();
        assert_eq!(s.sample(&d, &d).cpu, Some(0.4));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Against a real database, with thousands of rows that do not fit in one leaf (like rpm's).
    #[test]
    fn count_rows() {
        let d = fake("rows", &[("x", "")]);
        let make = "import sqlite3,sys\nc=sqlite3.connect(sys.argv[1])\n\
            c.execute('create table Other(a)')\n\
            [c.execute(f'create table T{i}(a,b,c,d,e,f,g)') for i in range(60)]\n\
            c.execute(\"create table 'Packages' (hnum INTEGER PRIMARY KEY AUTOINCREMENT, blob BLOB NOT NULL)\")\n\
            c.executemany('insert into Packages(blob) values(?)',((b'x'*(i%9000),) for i in range(3217)))\n\
            c.execute('delete from Packages where hnum%10=0')\nc.commit()\n";
        let p = d.join("rpmdb.sqlite");
        let ok =
            std::process::Command::new("python3").args(["-I", "-c", make]).arg(&p).status().is_ok_and(|s| s.success());
        if ok {
            assert_eq!(sqlite_rows(&p, "Packages"), Some(3217 - 321));
            assert_eq!((sqlite_rows(&p, "Other"), sqlite_rows(&p, "No")), (Some(0), None));
            // Broken in any way: it neither crashes nor hangs.
            let whole = std::fs::read(&p).unwrap();
            let mut seed = 77u32;
            for _ in 0..200 {
                let mut b = whole.clone();
                for _ in 0..40 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let n = b.len();
                    b[(seed >> 4) as usize % n.min(40_000)] = (seed >> 20) as u8;
                }
                b.truncate(b.len() / (1 + seed as usize % 3));
                std::fs::write(&p, &b).unwrap();
                let _ = sqlite_rows(&p, "Packages");
            }
        }
        std::fs::write(&p, "it is not").unwrap();
        assert_eq!(sqlite_rows(&p, "Packages"), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Those of the machine running the tests: only that it is quick (it is read when opening each
    /// window).
    #[test]
    fn the_real_one() {
        let t = std::time::Instant::now();
        let f = read(Path::new("/"), &crate::xdg::home(), "bash");
        let v = Sampler::default().sample(Path::new("/"), &crate::xdg::home());
        println!("{:?}\n{f:#?}\n{v:#?}", t.elapsed());
        assert!(!f.os.is_empty() && v.memory.1 > 0 && v.disk.1 > 0);
    }
}
