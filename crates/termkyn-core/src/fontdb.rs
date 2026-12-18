//! Encontrar fuentes en cualquier sistema: con las herramientas de fontconfig si están y, si no,
//! recorriendo las carpetas de siempre.

use crate::xdg;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

/// Una fuente dentro de un archivo.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Found {
    pub path: PathBuf,
    pub index: u32,
}

/// Las dos variantes que se buscan por separado.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
}

impl Style {
    pub const ALL: [Style; 4] = [
        Style { bold: false, italic: false },
        Style { bold: true, italic: false },
        Style { bold: false, italic: true },
        Style { bold: true, italic: true },
    ];

    pub fn index(self) -> usize {
        usize::from(self.bold) + 2 * usize::from(self.italic)
    }
}

/// Los bytes de un archivo, para siempre: una fuente abierta se usa hasta que se cierra la app.
pub fn data(path: &Path) -> Option<&'static [u8]> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, &'static [u8]>>> = OnceLock::new();
    let mut open = OPEN.get_or_init(Mutex::default).lock().ok()?;
    if let Some(d) = open.get(path) {
        return Some(d);
    }
    let d: &'static [u8] = Box::leak(map(path)?);
    open.insert(path.to_path_buf(), d);
    Some(d)
}

/// Se lee entero en memoria propia: un archivo de fuente que se actualiza con la app abierta no
/// puede cambiarle los bytes por abajo.
fn map(path: &Path) -> Option<Box<[u8]>> {
    let len = std::fs::metadata(path).ok()?.len();
    (len < 96 * 1024 * 1024).then(|| std::fs::read(path).ok().map(Vec::into_boxed_slice))?
}

pub fn open(f: &Found) -> Option<FontRef<'static>> {
    FontRef::from_index(data(&f.path)?, f.index).ok()
}

fn fc(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn fc_match(pattern: &str) -> Option<(Found, String)> {
    let out = fc("fc-match", &["-f", "%{file}\n%{index}\n%{family}", pattern])?;
    let mut l = out.lines();
    let path = PathBuf::from(l.next()?);
    // Los 16 bits de arriba dicen qué variante con nombre es: acá no hacen falta.
    let index = l.next()?.trim().parse::<u32>().unwrap_or(0) & 0xffff;
    path.is_file().then(|| (Found { path, index }, l.next().unwrap_or_default().to_string()))
}

/// Lo que Fontconfig entiende como parte del pedido y en un nombre va con una barra adelante.
fn escape(name: &str) -> String {
    name.chars().flat_map(|c| ['\\'].into_iter().filter(move |_| "-:,=\\".contains(c)).chain([c])).collect()
}

/// La fuente de ese nombre, en esa variante.
pub fn family(name: &str, style: Style) -> Option<Found> {
    let weight = if style.bold { "bold" } else { "regular" };
    let slant = if style.italic { "italic" } else { "roman" };
    if let Some((f, names)) = fc_match(&format!("{}:{weight}:{slant}", escape(name))) {
        // Sin una con ese nombre contesta con cualquiera.
        if names.split(',').any(|n| n.trim().eq_ignore_ascii_case(name.trim())) {
            return Some(f);
        }
    }
    let all = installed();
    let list = all.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim())).map(|(_, l)| l)?;
    let score = |e: &Entry| u32::from(e.style.bold != style.bold) + 2 * u32::from(e.style.italic != style.italic);
    list.iter().min_by_key(|e| score(e)).map(|e| e.found.clone())
}

/// Una fuente que tenga ese carácter.
pub fn covering(c: char, color: bool) -> Option<Found> {
    let has = |f: &Found| open(f).is_some_and(|r| r.charmap().map(c).is_some_and(|g| g.to_u32() != 0));
    let base = if color { "emoji" } else { "monospace" };
    if let Some((f, _)) = fc_match(&format!("{base}:charset={:x}", c as u32)).filter(|(f, _)| has(f)) {
        return Some(f);
    }
    let all = installed();
    let mut list: Vec<(&String, &Entry)> = all.iter().flat_map(|(n, l)| l.iter().map(move |e| (n, e))).collect();
    let rank = |(n, e): &(&String, &Entry)| {
        (e.color != color, e.style != Style::default(), !e.mono, !n.contains("Sans"), n.contains("Serif"))
    };
    list.sort_by_key(rank);
    list.into_iter().map(|(_, e)| &e.found).find(|f| has(f)).cloned()
}

/// La de los textos de la interfaz.
pub fn sans(bold: bool) -> Option<PathBuf> {
    let pattern = if bold { "sans-serif:bold" } else { "sans-serif" };
    if let Some((f, _)) = fc_match(pattern).filter(|(f, _)| f.index == 0) {
        return Some(f.path);
    }
    let all = installed();
    ["Noto Sans", "Inter", "Cantarell", "Ubuntu", "DejaVu Sans", "Liberation Sans", "Open Sans", "Roboto"]
        .iter()
        .filter_map(|n| all.get(*n))
        .flatten()
        .filter(|e| !e.style.italic && e.found.index == 0)
        .min_by_key(|e| e.style.bold != bold && !e.variable)
        .map(|e| e.found.path.clone())
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub found: Found,
    pub style: Style,
    pub mono: bool,
    pub color: bool,
    variable: bool,
}

/// Todo lo instalado, por nombre. Se arma una sola vez, la primera que hace falta.
pub fn installed() -> &'static BTreeMap<String, Vec<Entry>> {
    static ALL: OnceLock<BTreeMap<String, Vec<Entry>>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut dirs: Vec<PathBuf> = xdg::data_dirs().iter().map(|d| d.join("fonts")).collect();
        dirs.extend([xdg::data_home().join("fonts"), xdg::home().join(".fonts")]);
        dirs.extend(["/usr/share/fonts", "/usr/local/share/fonts", "/run/host/fonts"].map(PathBuf::from));
        // Donde las guarda Fontconfig en sistemas que no usan esas carpetas.
        if let Some(list) = fc("fc-list", &["--format", "%{file}\n"]) {
            let mut more: Vec<PathBuf> =
                list.lines().filter_map(|l| Path::new(l).parent().map(Path::to_path_buf)).collect();
            more.sort();
            more.dedup();
            dirs.extend(more);
        }
        scan(&dirs)
    })
}

fn scan(dirs: &[PathBuf]) -> BTreeMap<String, Vec<Entry>> {
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in dirs {
        walk(d, 0, &mut seen, &mut files);
    }
    files.sort();
    files.dedup();
    let mut out: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for path in files {
        let Some(bytes) = map(&path) else { continue };
        let count = match skrifa::raw::FileRef::new(&bytes) {
            Ok(skrifa::raw::FileRef::Collection(c)) => c.len(),
            Ok(_) => 1,
            Err(_) => continue,
        };
        for index in 0..count {
            let Ok(f) = FontRef::from_index(&bytes, index) else { continue };
            let name = |id| f.localized_strings(id).english_or_first().map(|s| s.to_string());
            // La familia como la agrupa quien la hizo («JetBrains Mono», y no «JetBrains Mono Light»).
            let Some(family) = name(StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(StringId::FAMILY_NAME)) else {
                continue;
            };
            let a = f.attributes();
            let variable = !f.axes().is_empty();
            let weight = a.weight.value();
            if !variable && !(380.0..=720.0).contains(&weight) {
                continue;
            }
            let adv = |c: char| {
                let g = f.charmap().map(c)?;
                f.glyph_metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default())
                    .advance_width(g)
            };
            let fixed = f.post().is_ok_and(|p| p.is_fixed_pitch() != 0);
            let same = matches!((adv('i'), adv('W')), (Some(a), Some(b)) if a == b && a > 0.0);
            out.entry(family).or_default().push(Entry {
                found: Found { path: path.clone(), index },
                style: Style { bold: weight >= 600.0, italic: a.style != skrifa::attribute::Style::Normal },
                mono: same || (fixed && adv('i').is_some()),
                color: f.colr().is_ok() || f.cbdt().is_ok() || f.sbix().is_ok(),
                variable,
            });
        }
    }
    out
}

fn walk(dir: &Path, depth: usize, seen: &mut std::collections::HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    let Ok(real) = dir.canonicalize() else { return };
    if depth > 6 || out.len() > 20_000 || !seen.insert(real) {
        return;
    }
    let Ok(list) = std::fs::read_dir(dir) else { return };
    for e in list.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, depth + 1, seen, out);
        } else if p.extension().is_some_and(|x| ["ttf", "otf", "ttc", "otc"].iter().any(|k| x.eq_ignore_ascii_case(k)))
        {
            out.push(p);
        }
    }
}

/// Los nombres de las que sirven para una terminal (todas las letras del mismo ancho).
pub fn monospaced() -> Vec<String> {
    let list = installed().iter().filter(|(_, l)| l.iter().any(|e| e.mono && !e.color && !e.style.italic));
    list.map(|(n, _)| n.clone()).filter(|n| !n.starts_with('.')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorre_carpetas() {
        let dir = std::env::temp_dir().join(format!("termkyn-fuentes-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuentes");
        for f in ["JetBrainsMono.ttf", "JetBrainsMono-Italic.ttf", "SymbolsNerdFontMono.ttf"] {
            std::fs::copy(src.join(f), dir.join("a/b").join(f)).unwrap();
        }
        std::fs::write(dir.join("rota.ttf"), b"nada").unwrap();
        let all = scan(&[dir.clone(), dir.join("a")]);
        let jb = &all["JetBrains Mono"];
        assert_eq!(jb.len(), 2);
        assert!(jb.iter().all(|e| e.mono && !e.color) && jb.iter().any(|e| e.style.italic));
        assert!(!all.values().flatten().any(|e| e.found.path.ends_with("SymbolsNerdFontMono.ttf") && e.mono));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(escape("A-B: C"), "A\\-B\\: C");
    }
}
