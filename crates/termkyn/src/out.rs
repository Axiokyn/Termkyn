//! What stays outside the window: opening links, notifications, images, and what is remembered
//! from one time to the next.

use crate::place::Place;
use rustix::fs::inotify;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use termkyn_core::config::Config;
use termkyn_core::i18n::tr;
use termkyn_core::{trf, xdg};
use termkyn_vt::image::Image;

// ---------------------------------------------------------------- images

/// The largest image accepted, in pixels.
const MAX_PIXELS: usize = 64 << 20;

pub fn decode_image(d: &[u8]) -> Option<Image> {
    if d.starts_with(b"\x89PNG") { decode_png(d) } else { decode_jpeg(d) }
}

fn decode_png(d: &[u8]) -> Option<Image> {
    let mut dec = png::Decoder::new(d);
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = dec.read_info().ok()?;
    let (w, h) = (r.info().width, r.info().height);
    if w as usize * h as usize > MAX_PIXELS {
        return None;
    }
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgba.len() == w as usize * h as usize * 4).then(|| Image::new(w, h, rgba))
}

fn decode_jpeg(d: &[u8]) -> Option<Image> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut dec = JpegDecoder::new_with_options(ZCursor::new(d), opts);
    dec.decode_headers().ok()?;
    let (w, h) = dec.dimensions()?;
    if w * h > MAX_PIXELS {
        return None;
    }
    let rgba = dec.decode().ok()?;
    (rgba.len() == w * h * 4).then(|| Image::new(w as u32, h as u32, rgba))
}

pub fn inflate(d: &[u8], max: usize) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(d, max).ok()
}

// ---------------------------------------------------------------- other programs

/// Runs something without waiting for it, and without what is only for Termkyn.
pub fn launch(argv: &[&str], token: Option<&str>) -> bool {
    let Some((p, args)) = argv.split_first() else { return false };
    let mut c = Command::new(p);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for k in crate::shell::FORGET.iter().filter(|k| **k != "NO_COLOR") {
        c.env_remove(k);
    }
    if let Some(t) = token {
        c.env("XDG_ACTIVATION_TOKEN", t).env("DESKTOP_STARTUP_ID", t);
    }
    let Ok(mut child) = c.spawn() else { return false };
    // It should not be left hanging around once it finishes.
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || child.wait());
    true
}

/// Opens a link, a file or a folder with whatever the desktop uses.
pub fn open(target: &str, token: Option<String>) {
    // Nothing that could pass for an option.
    if target.starts_with('-') {
        return;
    }
    let t = token.as_deref();
    let _ = launch(&["xdg-open", target], t) || launch(&["gio", "open", target], t) || launch(&["kde-open", target], t);
}

/// A desktop notification. If it is clicked, runs `clicked` (on another thread), with whatever
/// permission to come to the front the desktop gave.
pub fn notify(title: &str, body: &str, clicked: impl FnOnce(Option<String>) + Send + 'static) {
    let icon = format!("--icon={}", crate::install::ID);
    // The desktop reads tags in the text, and here any program writes it.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let base: Vec<String> = [&icon, "--app-name=Termkyn", "--", title, &body].iter().map(|s| s.to_string()).collect();
    let wait = move || {
        let action = format!("--action=default={}", tr("Open"));
        // Old `notify-send` versions do not know these options: it is tried with fewer.
        for extra in [&["--wait", &action, "--activation-token-fd=1"][..], &["--wait", &action], &[]] {
            let mut c = Command::new("notify-send");
            let Ok(o) = c.args(extra).args(&base).stdin(Stdio::null()).stderr(Stdio::null()).output() else { return };
            if o.status.success() {
                if let Some(token) = touched(&String::from_utf8_lossy(&o.stdout)) {
                    clicked(token);
                }
                return;
            }
        }
    };
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(wait);
}

/// What `notify-send` answered: was it clicked?, with what permission?
fn touched(out: &str) -> Option<Option<String>> {
    let (hit, rest): (Vec<&str>, Vec<&str>) = out.split_whitespace().partition(|w| *w == "default");
    (!hit.is_empty()).then(|| rest.first().map(|t| t.to_string()))
}

/// Saves all the text in Documents. Returns what to say.
pub fn save_text(text: &str) -> String {
    let dir = xdg::user_dir("DOCUMENTS").filter(|d| d.is_dir()).unwrap_or_else(xdg::home);
    let base = tr("terminal");
    let path = (1..1000)
        .map(|i| dir.join(if i == 1 { format!("{base}.txt") } else { format!("{base} {i}.txt") }))
        .find(|p| !p.exists());
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match path.ok_or_else(String::new).and_then(|p| {
        std::fs::write(&p, text).map_err(|e| e.to_string())?;
        Ok(format!("{}/{}", name(&dir), name(&p)))
    }) {
        Ok(n) => trf!("Saved in {}", n),
        Err(e) => trf!("Could not save: {}", e),
    }
}

/// What was dropped on top: the path of each file, ready for a command.
pub fn dropped(list: &str) -> String {
    let mut out = String::new();
    for l in list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let path = l.strip_prefix("file://").map(|p| p.find('/').map_or(p, |i| &p[i..]));
        let text = path.map_or_else(|| l.to_string(), decode);
        out.push_str(&quote(&text));
        out.push(' ');
    }
    out
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// In quotes, if needed.
fn quote(s: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+:@%,=".contains(c);
    if !s.is_empty() && s.chars().all(plain) { s.into() } else { format!("'{}'", s.replace('\'', r"'\''")) }
}

// ---------------------------------------------------------------- what is remembered

fn state(name: &str) -> PathBuf {
    xdg::state_home().join("termkyn").join(name)
}

/// Writes a file only the user can read.
fn keep(name: &str, text: &str) {
    let p = state(name);
    if std::fs::read_to_string(&p).is_ok_and(|t| t == text) {
        return;
    }
    if let Err(e) = xdg::write_atomic(&p, text.as_bytes()) {
        eprintln!("termkyn: {e}");
    }
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
}

pub fn read_used() -> Vec<String> {
    let t = std::fs::read_to_string(state("commands")).unwrap_or_default();
    t.lines().filter(|l| !l.is_empty()).map(String::from).collect()
}

/// The commands used, for the palette. The ones that start with a space are not saved (as in
/// shells), and neither are the ones with several lines.
pub fn write_used(used: &[String]) {
    // Another window may have saved its own.
    let mut all: Vec<String> = used.iter().filter(|c| !c.contains('\n') && !c.starts_with(' ')).cloned().collect();
    for c in read_used() {
        if !all.contains(&c) {
            all.push(c);
        }
    }
    all.truncate(400);
    if !all.is_empty() {
        keep("commands", &(all.join("\n") + "\n"));
    }
}

/// Each line: the folder and, if it has one, the name of the tab.
pub fn read_session() -> Vec<(String, Option<String>)> {
    let t = std::fs::read_to_string(state("tabs")).unwrap_or_default();
    let one = |l: &str| {
        let (dir, name) = l.split_once('\t').unwrap_or((l, ""));
        (dir.to_string(), (!name.is_empty()).then(|| name.to_string()))
    };
    t.lines().filter(|l| !l.is_empty()).map(one).collect()
}

pub fn write_session(tabs: &[(String, Option<String>)]) {
    let clean = |s: &str| s.replace(['\n', '\t'], " ");
    let line = |(d, n): &(String, Option<String>)| format!("{}\t{}\n", clean(d), clean(n.as_deref().unwrap_or("")));
    keep("tabs", &tabs.iter().map(line).collect::<String>());
}

/// The size of the last window, if somebody ever chose one.
pub fn read_place() -> Option<Place> {
    Place::parse(&std::fs::read_to_string(state("window")).ok()?)
}

pub fn write_place(p: Place) {
    keep("window", &p.text());
}

/// Columns and rows of a new window, until somebody gives it another size.
pub fn cells() -> (usize, usize) {
    (100, 28)
}

// ---------------------------------------------------------------- configuration changes

/// Watches for changes in Termkyn's configuration and the desktop colors.
pub struct Watch {
    pub fd: OwnedFd,
}

impl Watch {
    pub fn new() -> Option<Watch> {
        use inotify::{CreateFlags, WatchFlags};
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
        let flags = WatchFlags::CLOSE_WRITE | WatchFlags::MOVED_TO;
        let _ = std::fs::create_dir_all(Config::dir());
        for d in [Config::dir(), xdg::config_home(), xdg::config_home().join("gtk-3.0")] {
            let _ = inotify::add_watch(&fd, &d, flags);
        }
        Some(Watch { fd })
    }

    /// Did any of the files that matter change?
    pub fn changed(&mut self) -> bool {
        let mut buf = [MaybeUninit::<u8>::uninit(); 4096];
        let mut r = inotify::Reader::new(&self.fd, &mut buf);
        let mut hit = false;
        while let Ok(e) = r.next() {
            let name = e.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            hit |= matches!(name.as_str(), "config.toml" | "kdeglobals" | "settings.ini" | "kwinrc");
        }
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicked_notifications() {
        assert_eq!(touched(""), None);
        assert_eq!(touched("default\n"), Some(None));
        assert_eq!(touched("permission-1\ndefault\n"), Some(Some("permission-1".into())));
        assert_eq!(touched("default\npermission-1\n"), Some(Some("permission-1".into())));
    }

    #[test]
    fn dropped_files() {
        let l = "# hello\r\nfile:///home/ana/a.txt\r\nfile://home/home/ana/My%20things/%C3%B1.txt\r\n";
        assert_eq!(dropped(l), "/home/ana/a.txt '/home/ana/My things/ñ.txt' ");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(rm)"), "'$(rm)'");
        assert_eq!(decode("100%"), "100%");
    }

    #[test]
    fn images() {
        let mut p = Vec::new();
        {
            let mut e = png::Encoder::new(&mut p, 2, 1);
            e.set_color(png::ColorType::Rgb);
            e.write_header().unwrap().write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
        }
        assert_eq!(decode_image(&p), Some(Image::new(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255])));
        assert_eq!(decode_image(b"nothing"), None);
        assert_eq!(inflate(b"x\x9cKL\x04\x00\x01\xc5\x00\xc5", 100).as_deref(), None);
    }
}
