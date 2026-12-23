//! What each thing in a command is, to color it while it is being typed: the program, whether it
//! exists, the options, the quotes. It only reads what is on screen: nothing is run.

use crate::cell::Color;

/// Some cells of a line that take a color: from, to (not included).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub color: Color,
}

pub const KNOWN: u8 = 2;
pub const UNKNOWN: u8 = 1;
pub const OPTION: u8 = 6;
pub const QUOTE: u8 = 3;
pub const JOINT: u8 = 5;
pub const NOTE: u8 = 8;

/// What can be run: the programs of the computer and what the shell itself has, each in order.
pub struct Words<'a> {
    pub programs: &'a [String],
    pub names: &'a [String],
}

impl Words<'_> {
    pub fn has(&self, w: &str) -> bool {
        [self.programs, self.names].iter().any(|l| l.binary_search_by(|p| p.as_str().cmp(w)).is_ok())
    }

    /// Does anything start like this?
    fn starts(&self, w: &str) -> bool {
        [self.programs, self.names].iter().any(|l| {
            let i = l.partition_point(|p| p.as_str() < w);
            l.get(i).is_some_and(|p| p.starts_with(w))
        })
    }
}

/// Among the names: the shell does not take `#` as a comment (zsh, unless it is asked to).
pub const NO_NOTES: &str = "#off";

/// Another command goes after these.
const OPEN: &[&str] = &["if", "then", "else", "elif", "while", "until", "do", "!", "{", "time"];
const OTHER: &[&str] = &["fi", "done", "esac", "}", "for", "case", "select", "function", "in", "[[", "coproc"];
/// Programs that run the one that follows.
const BEFORE: &[&str] = &["sudo", "doas", "nohup", "env", "exec", "command", "builtin", "nice", "setsid"];

/// The stretches with color: from, to and which one of the palette. `at`: where the cursor is.
pub fn spans(text: &[char], at: Option<usize>, words: &Words) -> Vec<(usize, usize, u8)> {
    let mut out = Vec::new();
    let end = text.len();
    let get = |i: usize| text.get(i).copied().unwrap_or(' ');
    // A command goes here; it may be the value of an option; what goes here is a file; the options
    // are over.
    let (mut first, mut unsure, mut file, mut plain) = (true, false, false, false);
    let (mut depth, mut ticks) = (0usize, false);
    let mut i = 0;
    while i < end {
        let c = get(i);
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '#' && !words.has(NO_NOTES) {
            out.push((i, end, NOTE));
            break;
        }
        // Arithmetic and lists of values: there are no commands inside.
        if text[i..].starts_with(&['(', '(']) {
            i = close(text, i + 2, &[')', ')']);
            first = false;
            continue;
        }
        if c == '`' {
            out.push((i, i + 1, JOINT));
            ticks = !ticks;
            (first, unsure, file, plain) = (ticks, false, false, false);
            i += 1;
            continue;
        }
        // A function: what it does comes next.
        if c == '(' && get(i + 1) == ')' {
            out.push((i, i + 2, JOINT));
            (first, unsure) = (true, false);
            i += 2;
            continue;
        }
        if "|&;()<>".contains(c) {
            let from = i;
            let redirect = c == '<' || c == '>' || c == '&' && get(i + 1) == '>';
            i += 1;
            if "()".contains(c) {
                depth = if c == '(' { depth + 1 } else { depth.saturating_sub(1) };
            } else {
                while if redirect { "<>&|".contains(get(i)) } else { get(i) == c || c == '|' && get(i) == '&' } {
                    i += 1;
                }
            }
            out.push((from, i, JOINT));
            if redirect {
                file = get(i) != '(';
            } else {
                (first, unsure, file, plain) = (c != ')', false, false, false);
            }
            continue;
        }
        let from = i;
        let mut simple = true;
        while i < end {
            match get(i) {
                c if c.is_whitespace() || "|&;()<>`".contains(c) => break,
                '\\' => {
                    simple = false;
                    i += 2;
                }
                q @ ('\'' | '"') => {
                    simple = false;
                    let start = i;
                    i += 1;
                    while i < end && get(i) != q {
                        i += if q == '"' && get(i) == '\\' { 2 } else { 1 };
                    }
                    i = (i + 1).min(end);
                    out.push((start, i, QUOTE));
                }
                '$' if get(i + 1) == '{' => {
                    simple = false;
                    i = close(text, i + 2, &['}']);
                }
                '$' if text[i + 1..].starts_with(&['(', '(']) => {
                    simple = false;
                    i = close(text, i + 3, &[')', ')']);
                }
                c => {
                    simple &= !"$/~*?[]{}\u{fffd}".contains(c);
                    i += 1;
                }
            }
        }
        i = i.min(end);
        let word: String = text[from..i].iter().collect();
        if i < end && "<>".contains(get(i)) && word.chars().all(|c| c.is_ascii_digit()) {
            out.push((from, i, JOINT));
            continue;
        }
        if std::mem::take(&mut file) {
            continue;
        }
        if word.len() > 1 && word.starts_with('-') && !(first && !unsure) {
            // Up to its value.
            let n = text[from..i].iter().position(|c| *c == '=').unwrap_or(i - from);
            if !plain {
                out.retain(|s| s.0 < from);
                out.push((from, from + n, OPTION));
            }
            plain |= word == "--";
            continue;
        }
        if !first {
            continue;
        }
        let name = |s: &str| {
            s.starts_with(|c: char| c.is_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_alphanumeric() || "_[]+".contains(c))
        };
        if word.split_once('=').is_some_and(|(n, _)| name(n)) {
            if get(i) == '(' && word.ends_with('=') {
                i = close(text, i + 1, &[')']);
            }
            continue;
        }
        if OPEN.contains(&word.as_str()) || OTHER.contains(&word.as_str()) {
            out.push((from, i, JOINT));
            if word == "[[" {
                i = close(text, i, &[']', ']']);
                if text[..i].ends_with(&[']', ']']) {
                    out.push((i - 2, i, JOINT));
                }
            }
            first = OPEN.contains(&word.as_str());
            continue;
        }
        // The one a function is being given, or a case of a `case`.
        let named = get(i) == '(' || get(i) == ')' && depth == 0;
        if !simple && word != "[" || word.starts_with(['!', '%', '=', '+']) || named {
            first = false;
            continue;
        }
        if words.has(&word) {
            out.push((from, i, KNOWN));
            // With an option in between, there is no telling which word is the program.
            first = BEFORE.contains(&word.as_str());
            unsure |= first;
            continue;
        }
        let half = at == Some(i) && words.starts(&word);
        if unsure {
            continue;
        }
        if !half && !words.programs.is_empty() && !words.names.is_empty() {
            out.push((from, i, UNKNOWN));
        }
        first = false;
    }
    out.sort_unstable();
    out
}

/// Right after the next `what`, or the end.
fn close(text: &[char], from: usize, what: &[char]) -> usize {
    let from = from.min(text.len());
    text[from..].windows(what.len()).position(|w| w == what).map_or(text.len(), |i| from + i + what.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each letter with what it is: `k`nown, `u`nknown, `o`ption, `q`uote, `j`oint, `n`ote.
    fn show(line: &str, at: Option<usize>) -> String {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let programs = list(&["[", "cargo", "cat", "env", "git", "grep", "less", "ls", "make", "sudo", "vim"]);
        let names = list(&[".", ":", "cd", "echo", "ll", "true"]);
        let text: Vec<char> = line.chars().collect();
        let mut out = vec!['.'; text.len()];
        for (a, b, c) in spans(&text, at, &Words { programs: &programs, names: &names }) {
            let k = match c {
                KNOWN => 'k',
                UNKNOWN => 'u',
                OPTION => 'o',
                QUOTE => 'q',
                JOINT => 'j',
                _ => 'n',
            };
            out[a..b].fill(k);
        }
        out.into_iter().collect()
    }

    #[test]
    fn what_each_thing_is() {
        for (line, want) in [
            ("git log -5 | less", "kkk.....oo.j.kkkk"),
            ("gti status", "uuu......."),
            ("ls -la --color=auto x", "kk.ooo.ooooooo......."),
            ("cat \"a b\" 'c'>out 2>&1", "kkk.qqqqq.qqqj....jjj."),
            ("cd x && make -j8 || echo no", "kk...jj.kkkk.ooo.jj.kkkk..."),
            ("A=1 B=\"x y\" cargo run", "......qqqqq.kkkkk...."),
            ("sudo -u root vim x", "kkkk.oo......kkk.."),
            ("sudo gti", "kkkk...."),
            ("env -- nope", "kkk.oo....."),
            ("./run.sh -x", ".........oo"),
            ("~/bin/x y", "........."),
            ("$EDITOR notes", "............."),
            ("ls # all of it", "kk.nnnnnnnnnnn"),
            ("echo a#b \\\" c", "kkkk........."),
            ("for f in a b; do ls; done", "jjj.........j.jj.kkj.jjjj"),
            ("if [ -f x ]; then ll; fi", "jj.k.oo....j.jjjj.kkj.jj"),
            ("[[ a && b ]] && ls", "jj........jj.jj.kk"),
            ("((i++)); ls", ".......j.kk"),
            ("echo $((1+2)) $(git x)", "kkkk...........jkkk..j"),
            ("x=(a b) ls", "........kk"),
            ("hi() { ls; }", "..jj.j.kkj.j"),
            ("echo `gti`", "kkkk.juuuj"),
            ("grep -- -x -y", "kkkk.oo......"),
            ("cat <(ls) <<< x", "kkk.jjkkj.jjj.."),
            ("!! x", "...."),
            ("cat 'open", "kkk.qqqqq"),
            ("cat \\", "kkk.."),
            ("", ""),
            ("日本 -x", "uu.oo"),
        ] {
            assert_eq!(show(line, None), want, "“{line}”");
        }
    }

    #[test]
    fn while_it_is_being_typed() {
        // What may still become something says nothing yet.
        assert_eq!(show("gi", Some(2)), "..");
        assert_eq!(show("gi", None), "uu");
        assert_eq!(show("git", Some(3)), "kkk");
        assert_eq!(show("gix", Some(3)), "uuu");
        assert_eq!(show("gi x", Some(4)), "uu..");
        // Without knowing what there is, nothing is said to be missing.
        let text: Vec<char> = "nope".chars().collect();
        assert_eq!(spans(&text, None, &Words { programs: &[], names: &[] }), []);
        let names = ["cd".to_string()];
        assert_eq!(spans(&text, None, &Words { programs: &[], names: &names }), []);
        assert_eq!(spans(&text, None, &Words { programs: &names, names: &[] }), []);
        // Where `#` is one more word.
        let (text, names): (Vec<char>, _) = ("cd # x".chars().collect(), [NO_NOTES.to_string(), "cd".to_string()]);
        assert_eq!(spans(&text, None, &Words { programs: &names[1..], names: &names }), [(0, 2, KNOWN)]);
    }

    #[test]
    fn nothing_breaks_it() {
        // Every combination of what matters, up to five letters.
        let set: Vec<char> = "a \"'\\$({[)]}`|&;<>=#-!".chars().collect();
        let words = ["a".to_string()];
        let mut text = Vec::new();
        for n in 0..set.len().pow(4) {
            text.clear();
            let mut k = n;
            for _ in 0..4 {
                text.push(set[k % set.len()]);
                k /= set.len();
            }
            let mut last = 0;
            for (a, b, _) in spans(&text, Some(4), &Words { programs: &words, names: &words }) {
                assert!(a < b && b <= text.len() && a >= last, "{text:?}");
                last = b;
            }
        }
    }
}
