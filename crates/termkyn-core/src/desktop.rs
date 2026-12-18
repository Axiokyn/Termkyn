//! El archivo `.desktop`: cómo aparece Termkyn en el menú de aplicaciones.

use crate::i18n::{self, Lang, later, tr};

/// El nombre con que el escritorio reconoce las ventanas y el archivo del menú.
pub const ID: &str = "com.axiokyn.Termkyn";

/// Un dato en todos los idiomas: en inglés el que no lleva ninguno, como pide el formato.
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

/// El archivo del menú, con sus acciones: el escritorio deja ponerle una tecla a cada una.
pub fn entry(exec: &str) -> String {
    let mut out = String::from("[Desktop Entry]\nType=Application\n");
    out.push_str("Name=Termkyn\n");
    out.push_str(&localized("GenericName", later("Terminal")));
    out.push_str(&localized("Comment", later("Una terminal simple y completa")));
    out.push_str(&format!(
        "Exec={exec}\nIcon={ID}\nTerminal=false\nStartupNotify=true\nStartupWMClass=Termkyn\n\
         Categories=System;TerminalEmulator;\nKeywords=terminal;shell;consola;console;bash;zsh;fish;\n\
         X-TerminalArgExec=-e\nX-TerminalArgDir=--folder=\nX-TerminalArgTitle=--title=\n\
         Actions=new-window;dropdown;settings;\n"
    ));
    for (id, name, arg) in [
        ("new-window", later("Ventana nueva"), ""),
        ("dropdown", later("Mostrar o esconder la desplegable"), " --dropdown"),
        ("settings", later("Ajustes"), " --settings"),
    ] {
        out.push_str(&format!("\n[Desktop Action {id}]\n{}Exec={exec}{arg}\n", localized("Name", name)));
    }
    out
}
