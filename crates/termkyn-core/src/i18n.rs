//! Los idiomas de la interfaz.
//!
//! Los textos se escriben en castellano en el código y pasan por `tr` (o `trf!`, si llevan algo
//! en el medio) al mostrarse. Las traducciones están en `textos.txt`, un bloque por texto con todos
//! los idiomas juntos; las pruebas revisan que no falte ninguna, que estén todas las partes
//! (`{}`) y que entren en su lugar. Un texto que significa dos cosas lleva una aclaración después
//! de `##`, que no se muestra: `tr("Inicio##de una fila")`.
//!
//! Sumar un idioma: agregarlo en `Lang` y en `config::Language`, y su renglón en cada bloque.

use crate::config::Language;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// Un idioma con sus textos (`config::Language` es lo que se elige: puede ser «automático»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
    Pt,
    Fr,
    De,
    It,
}

impl Lang {
    pub const ALL: [Lang; 6] = [Lang::Es, Lang::En, Lang::Pt, Lang::Fr, Lang::De, Lang::It];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
            Lang::Pt => "pt",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::It => "it",
        }
    }

    /// El idioma de un nombre como `pt_BR.UTF-8`, si es de los que hay. En los que se hablan al
    /// lado del castellano en España, castellano.
    pub fn parse(locale: &str) -> Option<Lang> {
        let code = locale.split(['_', '-', '.', '@']).next()?.to_ascii_lowercase();
        match code.as_str() {
            "ca" | "gl" | "eu" | "ast" | "an" => Some(Lang::Es),
            _ => Lang::ALL.into_iter().find(|l| l.code() == code),
        }
    }
}

const TEXTS: &str = include_str!("textos.txt");

/// El idioma en uso. Hasta que el programa lo pone (`set`), el del código.
static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// Solo en este hilo (para las pruebas, que corren a la vez).
    static ONLY_HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

type Table = HashMap<&'static str, &'static str>;

fn table(lang: Lang) -> Option<&'static Table> {
    static TABLES: [OnceLock<Table>; 6] = [const { OnceLock::new() }; 6];
    if lang == Lang::Es {
        return None;
    }
    Some(
        TABLES[lang as usize]
            .get_or_init(|| blocks().into_iter().filter_map(|b| Some((b.get(Lang::Es)?, b.get(lang)?))).collect()),
    )
}

/// Un texto en cada idioma.
#[derive(Clone, Debug, Default)]
pub struct Block([Option<&'static str>; 6]);

impl Block {
    pub fn get(&self, lang: Lang) -> Option<&'static str> {
        self.0[lang as usize]
    }
}

/// Todos los textos, como están en el archivo.
pub fn blocks() -> Vec<Block> {
    let mut out = Vec::new();
    let mut b = Block::default();
    for line in TEXTS.lines().chain([""]) {
        if line.starts_with('#') {
            continue;
        }
        match line.split_once(": ") {
            Some((code, text)) => {
                if code == "*" {
                    b.0.iter_mut().skip(1).for_each(|t| *t = Some(text));
                } else if let Some(l) = Lang::ALL.into_iter().find(|l| l.code() == code) {
                    b.0[l as usize] = Some(text);
                }
            }
            None => {
                if b.0.iter().any(Option::is_some) {
                    out.push(std::mem::take(&mut b));
                }
            }
        }
    }
    out
}

pub fn current() -> Lang {
    match ONLY_HERE.get() {
        Some(lang) => lang,
        None => Lang::ALL[usize::from(CURRENT.load(Ordering::Relaxed)).min(Lang::ALL.len() - 1)],
    }
}

/// Pone el idioma elegido en los ajustes. Devuelve si cambió.
pub fn set(choice: Language) -> bool {
    let lang = resolve(choice) as u8;
    CURRENT.swap(lang, Ordering::Relaxed) != lang
}

fn resolve(choice: Language) -> Lang {
    match choice {
        Language::Auto => system(),
        Language::Es => Lang::Es,
        Language::En => Lang::En,
        Language::Pt => Lang::Pt,
        Language::Fr => Lang::Fr,
        Language::De => Lang::De,
        Language::It => Lang::It,
    }
}

/// El idioma del sistema, o inglés si no es ninguno de los que hay.
pub fn system() -> Lang {
    from_env(|v| std::env::var(v).ok())
}

/// Como lo busca cualquier programa de escritorio: primero la lista de `LANGUAGE` y después el
/// idioma de la sesión. Con la sesión en «C» (sin idioma), esa lista no cuenta.
fn from_env(var: impl Fn(&str) -> Option<String>) -> Lang {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| var(v)).find(|v| !v.is_empty());
    let Some(locale) = locale.filter(|l| !matches!(l.split('.').next(), Some("C" | "POSIX"))) else { return Lang::En };
    let list = var("LANGUAGE").unwrap_or_default();
    list.split(':').chain([locale.as_str()]).find_map(Lang::parse).unwrap_or(Lang::En)
}

/// El texto en el idioma en uso.
pub fn tr(es: &str) -> &str {
    if let Some(s) = table(current()).and_then(|t| t.get(es)) {
        return s;
    }
    es.split_once("##").map_or(es, |(text, _)| text)
}

/// Un texto que pasa por `tr` más adelante, al mostrarse (marcarlo así es lo que hace que las
/// pruebas le exijan traducción).
pub const fn later(es: &'static str) -> &'static str {
    es
}

/// `tr` con valores en el medio: `{}` van en orden, y `{0}`, `{1}`… si el idioma los da vuelta.
#[macro_export]
macro_rules! trf {
    ($text:expr, $($arg:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($text), &[$(&$arg as &dyn std::fmt::Display),+])
    };
}

pub fn fill(text: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut rest, mut next) = (text, 0);
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.push_str(&rest[..i]);
        let at = rest[i + 1..i + j].parse().unwrap_or(next);
        next += 1;
        if let Some(a) = args.get(at) {
            out.push_str(&a.to_string());
        }
        rest = &rest[i + j + 1..];
    }
    out + rest
}

/// Un número ya escrito con punto decimal, como se escribe en este idioma.
pub fn decimal(number: &str) -> String {
    if current() == Lang::En { number.to_string() } else { number.replace('.', ",") }
}

/// Un número con su parte decimal solo si hace falta: «12», «12,5».
pub fn number(v: f32) -> String {
    let t = format!("{v:.1}");
    decimal(t.strip_suffix(".0").unwrap_or(&t))
}

/// Un número grande, con los miles separados por un espacio fino (se lee igual en todos).
pub fn count(n: u32) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

/// Un porcentaje (de 0 a 100): «50 %», o «50%» donde va pegado.
pub fn percent(v: f32) -> String {
    let gap = if matches!(current(), Lang::En | Lang::Pt | Lang::It) { "" } else { " " };
    format!("{}{gap}%", v.round())
}

/// Corre `f` en ese idioma, solo en este hilo.
pub fn in_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    let before = ONLY_HERE.replace(Some(lang));
    let out = f();
    ONLY_HERE.set(before);
    out
}

#[cfg(test)]
pub mod tests;
