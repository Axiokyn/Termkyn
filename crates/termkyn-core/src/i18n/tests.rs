//! That no translation is missing and that everything fits in its place, in every language.

use super::*;
use crate::geom::Rect;
use crate::gfx::{drawn, take_truncated, watch_truncated};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ what is drawn

/// Checks what is drawn in one language and collects the problems.
pub struct Check {
    lang: Lang,
    /// What is wrong, and where it was first seen.
    problems: Vec<(String, String)>,
    /// The English words that do not exist in this language.
    english: HashSet<String>,
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() > 3).map(str::to_lowercase)
}

/// Runs `f` in every language at once, one per thread, and fails with everything it found.
pub fn each_language(f: impl Fn(&mut Check) + Sync) {
    let f = &f;
    let all: Vec<String> = std::thread::scope(|sc| {
        let hs: Vec<_> = Lang::ALL
            .into_iter()
            .map(|lang| {
                sc.spawn(move || {
                    let all = blocks();
                    let own: HashSet<String> = all.iter().filter_map(|b| b.get(lang)).flat_map(words).collect();
                    let english = all.iter().filter_map(|b| b.get(Lang::En)).flat_map(words);
                    let english = english.filter(|w| !own.contains(w)).collect();
                    let mut c = Check { lang, problems: Vec::new(), english };
                    in_lang(lang, || f(&mut c));
                    c.problems.into_iter().map(|(p, at)| format!("{}: {p} ({at})", lang.code())).collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    assert!(all.is_empty(), "{} problems:\n{}", all.len(), all.join("\n"));
}

impl Check {
    /// Draws with `f` and looks at the texts: whole, in this language and without overlapping.
    pub fn frame(&mut self, what: &str, f: impl FnOnce()) {
        watch_truncated();
        drawn::watch();
        f();
        let (cut, texts) = (take_truncated(), drawn::take());
        let mut out: Vec<String> = cut.iter().map(|t| format!("“{t}” is cut")).collect();
        out.extend(texts.iter().filter(|(t, ..)| self.foreign(t)).map(|(t, ..)| format!("not translated: “{t}”")));
        for (i, (a, ra, la)) in texts.iter().enumerate() {
            // (A single letter is a drawing: the ones seen through the glass.)
            let hit = texts[i + 1..]
                .iter()
                .find(|(b, rb, lb)| la == lb && a.chars().count() > 1 && overlap(ra, rb) && a != b);
            out.extend(hit.map(|(b, ..)| format!("“{a}” and “{b}” overlap")));
        }
        for p in out {
            if !self.problems.iter().any(|(q, _)| *q == p) {
                self.problems.push((p, what.to_string()));
            }
        }
    }

    /// Was it left in English? A text that has a translation, or with words or quotation marks that
    /// are not from this language.
    fn foreign(&self, text: &str) -> bool {
        let Some(table) = table(self.lang) else { return false };
        // (A command is the same in all of them.)
        if Language::ALL.iter().any(|l| l.label() == text) || text.starts_with("sudo ") || text == "cargo build" {
            return false;
        }
        let known = table.get(text).is_some_and(|t| *t != text) && !table.values().any(|t| *t == text);
        known || words(text).any(|w| self.english.contains(&w)) || self.lang != Lang::Pt && text.contains('”')
    }
}

/// Two texts on the same row, one on top of the other.
fn overlap(a: &Rect, b: &Rect) -> bool {
    let (w, h) = (a.right().min(b.right()) - a.x.max(b.x), a.bottom().min(b.bottom()) - a.y.max(b.y));
    w > 1.0 && h > 0.35 * a.h.min(b.h)
}

#[test]
fn every_text_is_in_every_language() {
    let mut seen = HashSet::new();
    let all = blocks();
    assert!(all.len() > 350, "{}", all.len());
    for b in &all {
        let en = b.get(Lang::En).expect("a block without English");
        assert!(seen.insert(en), "twice: “{en}”");
        let shown = en.split("##").next().unwrap_or(en);
        for lang in Lang::ALL.into_iter().skip(1) {
            let t = b.get(lang).unwrap_or_else(|| panic!("“{en}” is not in {}", lang.code()));
            assert!(!t.trim().is_empty() && !t.contains("##"), "{}: “{t}”", lang.code());
            assert_eq!(t.matches("{}").count(), shown.matches("{}").count(), "{}: “{t}”", lang.code());
            assert_eq!(t.matches(['{', '}']).count(), 2 * t.matches("{}").count(), "{}: “{t}”", lang.code());
            let edges = |s: &str| (s.starts_with(' '), s.ends_with(' '));
            assert_eq!(edges(t), edges(shown), "{}: “{t}”", lang.code());
            // The quotation marks of each language, opening and closing.
            let quotes = match lang {
                Lang::Pt => ('“', '”'),
                Lang::De => ('„', '“'),
                _ => ('«', '»'),
            };
            for (q, want) in [(quotes.0, '“'), (quotes.1, '”')] {
                assert_eq!(t.matches(q).count(), shown.matches(want).count(), "{}: “{t}”", lang.code());
            }
        }
    }
}

/// The quoted texts in a Rust file (without the comments or the tests), with what comes right
/// before them.
fn literals(code: &str) -> Vec<(String, String)> {
    let code = code.find("#[cfg(test)]\nmod tests").map_or(code, |i| &code[..i]);
    let (b, mut i, mut out) = (code.as_bytes(), 0, Vec::new());
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => i += code[i..].find('\n').unwrap_or(code.len() - i),
            b'r' if code[i..].starts_with("r#") || code[i..].starts_with("r\"") => {
                let hashes = code[i + 1..].bytes().take_while(|c| *c == b'#').count();
                let start = i + 1 + hashes;
                if b.get(start) == Some(&b'"') {
                    let end = format!("\"{}", "#".repeat(hashes));
                    i = start + 1 + code[start + 1..].find(&end).unwrap_or(0) + end.len();
                } else {
                    i += 1;
                }
            }
            b'\'' if code[i..].starts_with("'\"'") || code[i..].starts_with("'\\\"'") => i += 3,
            b'"' => {
                let mut j = i + 1;
                while b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let before = code[..i].trim_end();
                let from = before.char_indices().rev().nth(11).map_or(0, |(k, _)| k);
                out.push((before[from..].to_string(), code[i + 1..j].to_string()));
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    out
}

fn sources() -> Vec<(PathBuf, Vec<(String, String)>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap_or(Path::new("/"));
    let mut out = Vec::new();
    for dir in [
        "termkyn-core/src",
        "termkyn-core/src/app",
        "termkyn-core/src/settings_ui",
        "termkyn/src",
        "termkyn/src/wl",
        "termkyn/src/x11",
    ] {
        for e in std::fs::read_dir(root.join(dir)).expect("the code is missing").flatten() {
            if e.path().extension().is_some_and(|x| x == "rs") {
                let code = std::fs::read_to_string(e.path()).unwrap_or_default();
                out.push((e.path(), literals(&code)));
            }
        }
    }
    assert!(out.len() > 35);
    out
}

/// Everything the code sends to be translated (and everything read in the settings) has its
/// block, and no blocks are left that are no longer used.
#[test]
fn no_text_is_missing_or_left_over() {
    let all = blocks();
    let known: HashSet<&str> = all.iter().filter_map(|b| b.get(Lang::En)).collect();
    let mut used = HashSet::new();
    let mut missing = Vec::new();
    for (path, list) in sources() {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (before, text) in list {
            if known.contains(text.as_str()) && !before.ends_with("format!(") {
                used.insert(text);
                continue;
            }
            let drawn = ["format!(", "text_in(", "ellipsize(", "wrap("].iter().any(|f| before.ends_with(f));
            let name = |c: char| c.is_alphanumeric() || c == '_';
            let sent =
                ["tr(", "trf!(", "later("].iter().any(|f| before.strip_suffix(f).is_some_and(|b| !b.ends_with(name)));
            // In the settings there is nothing but visible text, and the names of the options are in the
            // configuration.
            let letters = text.chars().filter(|c| c.is_alphabetic()).count() > 1;
            let looks = text.contains([' ', '“', '?']) || text.chars().any(|c| c.is_uppercase() || !c.is_ascii());
            let page = ["settings_ui.rs", "pages.rs", "form.rs", "actions.rs"].contains(&file.as_str())
                && !["e_control(", "env!("].iter().any(|f| before.ends_with(f))
                && !text.starts_with("termkyn --")
                && !["Termkyn", "Mayús", "Shift", "Maj", "Umschalt", "Maiusc"].contains(&text.as_str())
                && (file != "actions.rs" || before.ends_with("\","));
            // (And those of the jobs, in their list; the speeds are not.)
            let option = ["config.rs", "job.rs"].contains(&file.as_str())
                && before.ends_with("=>")
                && text != "Termkyn"
                && !text.ends_with("B/s");
            let units = text.starts_with('{') || text.contains("{v");
            if sent || drawn && known.contains(text.as_str()) || (page || option) && letters && looks && !units {
                missing.push(format!("{file}: “{text}”"));
            }
        }
    }
    assert!(missing.is_empty(), "not translated:\n{}", missing.join("\n"));
    let extra: Vec<_> = known.iter().filter(|k| !used.contains(**k)).collect();
    assert!(extra.is_empty(), "no longer used: {extra:?}");
}

#[test]
fn the_language_comes_from_the_system() {
    let lang = |vars: &[(&str, &str)]| from_env(|v| vars.iter().find(|(k, _)| *k == v).map(|(_, x)| x.to_string()));
    assert_eq!(lang(&[("LANG", "es_AR.UTF-8")]), Lang::Es);
    assert_eq!(lang(&[("LANG", "pt_BR.UTF-8")]), Lang::Pt);
    assert_eq!(lang(&[("LANG", "de_AT")]), Lang::De);
    assert_eq!(lang(&[("LANG", "ca_ES.UTF-8")]), Lang::Es);
    // The one that is missing, in English; same as with no language.
    assert_eq!(lang(&[("LANG", "ja_JP.UTF-8")]), Lang::En);
    assert_eq!(lang(&[("LANG", "C.UTF-8")]), Lang::En);
    assert_eq!(lang(&[]), Lang::En);
    // `LC_ALL` rules, and then `LC_MESSAGES`.
    assert_eq!(lang(&[("LANG", "es_AR.UTF-8"), ("LC_MESSAGES", "fr_FR.UTF-8")]), Lang::Fr);
    assert_eq!(lang(&[("LANG", "es_AR.UTF-8"), ("LC_MESSAGES", "fr_FR"), ("LC_ALL", "it_IT")]), Lang::It);
    // The desktop's list: the first one there is. With the session in “C” it does not count.
    assert_eq!(lang(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "ja:pt_BR:es")]), Lang::Pt);
    assert_eq!(lang(&[("LANG", "fr_FR.UTF-8"), ("LANGUAGE", "ja")]), Lang::Fr);
    assert_eq!(lang(&[("LANG", "C"), ("LANGUAGE", "de")]), Lang::En);
}

#[test]
fn values_go_in_their_place() {
    assert_eq!(fill("{} of {}", &[&1, &"b"]), "1 of b");
    assert_eq!(fill("{1} of {0}", &[&1, &"b"]), "b of 1");
    // A value with braces is not taken as another placeholder, and an extra one does no harm.
    assert_eq!(fill("“{}” and {}", &[&"{}", &2]), "“{}” and 2");
    assert_eq!(fill("{} {} end", &[&1]), "1  end");
    in_lang(Lang::De, || {
        assert_eq!(crate::trf!("{} Settings", "X"), "X-Einstellungen");
        assert_eq!((decimal("1.5"), percent(50.0)), ("1,5".into(), "50 %".into()));
    });
    in_lang(Lang::Es, || {
        assert_eq!((decimal("1.5"), number(12.5)), ("1,5".into(), "12,5".into()));
        assert_eq!(tr("Home##key"), "Inicio");
    });
    assert_eq!((decimal("1.5"), percent(50.0)), ("1.5".into(), "50%".into()));
    assert_eq!(
        (number(12.0), number(12.5), count(1_000), count(50), count(1_000_000)),
        ("12".into(), "12.5".into(), "1\u{202f}000".into(), "50".into(), "1\u{202f}000\u{202f}000".into())
    );
    // In English the clarification is not shown, and what is missing stays as it came.
    assert_eq!((tr("Home##key"), tr("Firefox")), ("Home", "Firefox"));
}
