//! The languages of the interface.
//!
//! Texts are written in English in the code and go through `tr` (or `trf!`, if they carry something
//! in the middle) when shown. The translations are in `texts.txt`, one block per text with all the
//! languages together; the tests check that none is missing, that every part (`{}`) is there and
//! that they fit in their place. A text that means two things carries a clarification after `##`,
//! which is not shown: `tr("Home##key")`.
//!
//! To add a language: add it to `Lang` and to `config::Language`, and its line to every block.

use crate::config::Language;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language with its texts (`config::Language` is what gets chosen: it may be “automatic”).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
    Pt,
    Fr,
    De,
    It,
}

impl Lang {
    pub const ALL: [Lang; 6] = [Lang::En, Lang::Es, Lang::Pt, Lang::Fr, Lang::De, Lang::It];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
            Lang::Pt => "pt",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::It => "it",
        }
    }

    /// The language of a name like `pt_BR.UTF-8`, if it is one of these. For the ones spoken next to
    /// Spanish in Spain, Spanish.
    pub fn parse(locale: &str) -> Option<Lang> {
        let code = locale.split(['_', '-', '.', '@']).next()?.to_ascii_lowercase();
        match code.as_str() {
            "ca" | "gl" | "eu" | "ast" | "an" => Some(Lang::Es),
            _ => Lang::ALL.into_iter().find(|l| l.code() == code),
        }
    }
}

const TEXTS: &str = include_str!("texts.txt");

/// The language in use. Until the program sets it (`set`), the one in the code.
static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// Only in this thread (for the tests, which run at the same time).
    static ONLY_HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

type Table = HashMap<&'static str, &'static str>;

fn table(lang: Lang) -> Option<&'static Table> {
    static TABLES: [OnceLock<Table>; 6] = [const { OnceLock::new() }; 6];
    if lang == Lang::En {
        return None;
    }
    Some(
        TABLES[lang as usize]
            .get_or_init(|| blocks().into_iter().filter_map(|b| Some((b.get(Lang::En)?, b.get(lang)?))).collect()),
    )
}

/// A text in each language.
#[derive(Clone, Debug, Default)]
pub struct Block([Option<&'static str>; 6]);

impl Block {
    pub fn get(&self, lang: Lang) -> Option<&'static str> {
        self.0[lang as usize]
    }
}

/// Every text, as they are in the file.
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

/// Sets the language chosen in the settings. Returns whether it changed.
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

/// The language of the system, or English if it is none of these.
pub fn system() -> Lang {
    from_env(|v| std::env::var(v).ok())
}

/// The way any desktop program looks for it: first the `LANGUAGE` list and then the language of the
/// session. With the session in “C” (no language), that list does not count.
fn from_env(var: impl Fn(&str) -> Option<String>) -> Lang {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| var(v)).find(|v| !v.is_empty());
    let Some(locale) = locale.filter(|l| !matches!(l.split('.').next(), Some("C" | "POSIX"))) else { return Lang::En };
    let list = var("LANGUAGE").unwrap_or_default();
    list.split(':').chain([locale.as_str()]).find_map(Lang::parse).unwrap_or(Lang::En)
}

/// The text in the language in use.
pub fn tr(en: &str) -> &str {
    if let Some(s) = table(current()).and_then(|t| t.get(en)) {
        return s;
    }
    en.split_once("##").map_or(en, |(text, _)| text)
}

/// A text that goes through `tr` later, when shown (marking it like this is what makes the tests ask
/// for its translation).
pub const fn later(en: &'static str) -> &'static str {
    en
}

/// `tr` with values in the middle: `{}` go in order, and `{0}`, `{1}`… if the language swaps them.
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

/// A number already written with a decimal point, the way this language writes it.
pub fn decimal(number: &str) -> String {
    if current() == Lang::En { number.to_string() } else { number.replace('.', ",") }
}

/// A number with its decimal part only if needed: “12”, “12.5”.
pub fn number(v: f32) -> String {
    let t = format!("{v:.1}");
    decimal(t.strip_suffix(".0").unwrap_or(&t))
}

/// A big number, with thin spaces between the thousands (it reads the same in all of them).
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

/// A percentage (0 to 100): “50 %”, or “50%” where it goes together.
pub fn percent(v: f32) -> String {
    let gap = if matches!(current(), Lang::En | Lang::Pt | Lang::It) { "" } else { " " };
    format!("{}{gap}%", v.round())
}

/// Runs `f` in that language, only in this thread.
pub fn in_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    let before = ONLY_HERE.replace(Some(lang));
    let out = f();
    ONLY_HERE.set(before);
    out
}

#[cfg(test)]
pub mod tests;
