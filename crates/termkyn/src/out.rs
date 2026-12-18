//! Lo que queda afuera de la ventana: abrir enlaces, avisos, imágenes, y lo que se recuerda de una
//! vez para la otra.

use rustix::fs::inotify;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use termkyn_core::config::Config;
use termkyn_core::i18n::tr;
use termkyn_core::{trf, xdg};
use termkyn_vt::image::Image;

// ---------------------------------------------------------------- imágenes

/// La imagen más grande que se acepta, en píxeles.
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
    (rgba.len() == w as usize * h as usize * 4).then_some(Image { w, h, rgba })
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
    (rgba.len() == w * h * 4).then_some(Image { w: w as u32, h: h as u32, rgba })
}

pub fn inflate(d: &[u8], max: usize) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(d, max).ok()
}

// ---------------------------------------------------------------- otros programas

/// Corre algo sin esperarlo, y sin lo que es solo de Termkyn.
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
    // Que no quede dando vueltas cuando termine.
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || child.wait());
    true
}

/// Abre un enlace, un archivo o una carpeta con lo que use el escritorio.
pub fn open(target: &str, token: Option<String>) {
    // Nada que pueda pasar por una opción.
    if target.starts_with('-') {
        return;
    }
    let t = token.as_deref();
    let _ = launch(&["xdg-open", target], t) || launch(&["gio", "open", target], t) || launch(&["kde-open", target], t);
}

/// Un aviso del escritorio. Si se lo toca corre `clicked` (en otro hilo), con el permiso para
/// ponerse adelante que haya dado el escritorio.
pub fn notify(title: &str, body: &str, clicked: impl FnOnce(Option<String>) + Send + 'static) {
    let icon = format!("--icon={}", crate::install::ID);
    // El escritorio lee etiquetas en el texto, y acá lo escribe cualquier programa.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let base: Vec<String> = [&icon, "--app-name=Termkyn", "--", title, &body].iter().map(|s| s.to_string()).collect();
    let wait = move || {
        let action = format!("--action=default={}", tr("Abrir"));
        // Los `notify-send` viejos no conocen estas opciones: se prueba con menos.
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

/// Lo que contestó `notify-send`: ¿lo tocaron?, ¿con qué permiso?
fn touched(out: &str) -> Option<Option<String>> {
    let (hit, rest): (Vec<&str>, Vec<&str>) = out.split_whitespace().partition(|w| *w == "default");
    (!hit.is_empty()).then(|| rest.first().map(|t| t.to_string()))
}

/// Guarda todo el texto en Documentos. Devuelve qué decir.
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
        Ok(n) => trf!("Guardado en {}", n),
        Err(e) => trf!("No se pudo guardar: {}", e),
    }
}

/// Lo que se soltó encima: la ruta de cada archivo, lista para un comando.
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

/// Entre comillas, si hace falta.
fn quote(s: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+:@%,=".contains(c);
    if !s.is_empty() && s.chars().all(plain) { s.into() } else { format!("'{}'", s.replace('\'', r"'\''")) }
}

// ---------------------------------------------------------------- lo que se recuerda

fn state(name: &str) -> PathBuf {
    xdg::state_home().join("termkyn").join(name)
}

/// Escribe un archivo que solo puede leer el usuario.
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
    let t = std::fs::read_to_string(state("comandos")).unwrap_or_default();
    t.lines().filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Los comandos usados, para la paleta. Los que empiezan con un espacio no se guardan (como en
/// los intérpretes), y los de varios renglones tampoco.
pub fn write_used(used: &[String]) {
    // Otra ventana pudo haber guardado los suyos.
    let mut all: Vec<String> = used.iter().filter(|c| !c.contains('\n') && !c.starts_with(' ')).cloned().collect();
    for c in read_used() {
        if !all.contains(&c) {
            all.push(c);
        }
    }
    all.truncate(400);
    if !all.is_empty() {
        keep("comandos", &(all.join("\n") + "\n"));
    }
}

/// Cada renglón: la carpeta y, si tiene, el nombre de la pestaña.
pub fn read_session() -> Vec<(String, Option<String>)> {
    let t = std::fs::read_to_string(state("pestanas")).unwrap_or_default();
    let one = |l: &str| {
        let (dir, name) = l.split_once('\t').unwrap_or((l, ""));
        (dir.to_string(), (!name.is_empty()).then(|| name.to_string()))
    };
    t.lines().filter(|l| !l.is_empty()).map(one).collect()
}

pub fn write_session(tabs: &[(String, Option<String>)]) {
    let clean = |s: &str| s.replace(['\n', '\t'], " ");
    let line = |(d, n): &(String, Option<String>)| format!("{}\t{}\n", clean(d), clean(n.as_deref().unwrap_or("")));
    keep("pestanas", &tabs.iter().map(line).collect::<String>());
}

/// Columnas y filas de una ventana nueva.
pub fn cells() -> (usize, usize) {
    (100, 28)
}

// ---------------------------------------------------------------- cambios de configuración

/// Mira si cambian la configuración de Termkyn y los colores del escritorio.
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

    /// ¿Cambió alguno de los archivos que importan?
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
    fn avisos_tocados() {
        assert_eq!(touched(""), None);
        assert_eq!(touched("default\n"), Some(None));
        assert_eq!(touched("permiso-1\ndefault\n"), Some(Some("permiso-1".into())));
        assert_eq!(touched("default\npermiso-1\n"), Some(Some("permiso-1".into())));
    }

    #[test]
    fn archivos_soltados() {
        let l = "# hola\r\nfile:///home/ana/a.txt\r\nfile://casa/home/ana/Mis%20cosas/%C3%B1.txt\r\n";
        assert_eq!(dropped(l), "/home/ana/a.txt '/home/ana/Mis cosas/ñ.txt' ");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(rm)"), "'$(rm)'");
        assert_eq!(decode("100%"), "100%");
    }

    #[test]
    fn imagenes() {
        let mut p = Vec::new();
        {
            let mut e = png::Encoder::new(&mut p, 2, 1);
            e.set_color(png::ColorType::Rgb);
            e.write_header().unwrap().write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
        }
        assert_eq!(decode_image(&p), Some(Image { w: 2, h: 1, rgba: vec![1, 2, 3, 255, 4, 5, 6, 255] }));
        assert_eq!(decode_image(b"nada"), None);
        assert_eq!(inflate(b"x\x9cKL\x04\x00\x01\xc5\x00\xc5", 100).as_deref(), None);
    }
}
