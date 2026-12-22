//! The `.desktop` file: how Termkyn appears in the applications menu.

use crate::i18n::{self, Lang, later, tr};

/// The name by which the desktop recognizes the windows and the menu file.
pub const ID: &str = "com.axiokyn.Termkyn";

/// An entry in every language: the untagged one is in English, as the format requires.
fn localized(key: &str, es: &str) -> String {
    let base = i18n::in_lang(Lang::En, || tr(es).to_string());
    let mut out = format!("{key}={base}\n");
    for lang in Lang::ALL {
        let text = i18n::in_lang(lang, || tr(es).to_string());
        if text != base {
            out.push_str(&format!("{key}[{}]={text}\n", lang.code()));
        }
    }
    out
}

/// The menu file, with its actions: the desktop lets you assign a key to each one.
pub fn entry(exec: &str) -> String {
    let mut out = String::from("[Desktop Entry]\nType=Application\n");
    out.push_str("Name=Termkyn\n");
    out.push_str(&localized("GenericName", later("Terminal")));
    out.push_str(&localized("Comment", later("A simple, complete terminal")));
    out.push_str(&format!(
        "Exec={exec}\nIcon={ID}\nTerminal=false\nStartupNotify=true\nStartupWMClass=Termkyn\n\
         Categories=System;TerminalEmulator;\nKeywords=terminal;shell;consola;console;bash;zsh;fish;\n\
         X-TerminalArgExec=-e\nX-TerminalArgDir=--folder=\nX-TerminalArgTitle=--title=\n\
         Actions=new-window;dropdown;settings;\n"
    ));
    for (id, name, arg) in [
        ("new-window", later("New window"), ""),
        ("dropdown", later("Show or hide the drop-down"), " --dropdown"),
        ("settings", later("Settings"), " --settings"),
    ] {
        out.push_str(&format!("\n[Desktop Action {id}]\n{}Exec={exec}{arg}\n", localized("Name", name)));
    }
    out
}
