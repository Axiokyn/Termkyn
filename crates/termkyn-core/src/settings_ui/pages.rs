//! Qué hay en cada sección.

use super::*;
use crate::app::demo::Shot;
use crate::sketch::Part;
use crate::termfont;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Look,
    Colors,
    Text,
    Use,
    Commands,
    Tabs,
    DropDown,
    Keys,
    About,
}

impl Page {
    pub const ALL: &'static [Page] = &[
        Page::Look,
        Page::Colors,
        Page::Text,
        Page::Use,
        Page::Commands,
        Page::Tabs,
        Page::DropDown,
        Page::Keys,
        Page::About,
    ];

    pub fn label(self) -> &'static str {
        tr(match self {
            Page::Look => "Apariencia",
            Page::Colors => "Colores y fondo",
            Page::Text => "Texto y cursor",
            Page::Use => "Uso",
            Page::Commands => "Comandos",
            Page::Tabs => "Pestañas y paneles",
            Page::DropDown => "Desplegable",
            Page::Keys => "Atajos",
            Page::About => "Acerca de",
        })
    }

    pub fn subtitle(self) -> &'static str {
        tr(match self {
            Page::Look => "El idioma y cómo es la ventana",
            Page::Colors => "Los colores del texto y lo que se ve detrás",
            Page::Text => "La letra y el lugar donde escribís",
            Page::Use => "La rueda, copiar y pegar, y los avisos",
            Page::Commands => "Las ayudas alrededor de cada comando",
            Page::Tabs => "Qué pasa al abrir y al cerrar",
            Page::DropDown => "Una terminal que baja desde el borde de la pantalla",
            Page::Keys => "Las teclas de cada acción",
            Page::About => "Versión, instalación y valores de fábrica",
        })
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Page::Look => "window",
            Page::Colors => "palette",
            Page::Text => "text",
            Page::Use => "mouse",
            Page::Commands => "terminal",
            Page::Tabs => "tab",
            Page::DropDown => "dropdown",
            Page::Keys => "keyboard",
            Page::About => "info",
        }
    }
}

const DARKS: &[u32] = &[0x1a1b21, 0x000000, 0x12151c, 0x10201f, 0x231a2c, 0x2a1b1b, 0x2b2d33];
const LIGHTS: &[u32] = &[0xf6f6fa, 0xffffff, 0xfdf6e3, 0xeef4ee, 0xeaf1fb, 0xfaeef2, 0xe4e5ea];

fn rgb(list: &[u32]) -> Vec<Rgba> {
    list.iter().map(|&v| crate::theme::hex(v)).collect()
}

fn pct(v: f32) -> String {
    i18n::percent(v * 100.0)
}

impl Settings {
    pub(super) fn page_content(page: Page, f: &mut Form, cfg: &mut Config, info: &Info, cmds: &mut Vec<Cmd>) -> bool {
        let before = cfg.clone();
        match page {
            Page::Look => look(f, cfg),
            Page::Colors => colors(f, cfg, info),
            Page::Text => text(f, cfg, info),
            Page::Use => usage(f, cfg),
            Page::Commands => commands(f, cfg),
            Page::Tabs => tabs(f, cfg),
            Page::DropDown => dropdown(f, cfg, info, cmds),
            Page::Keys => keys(f, cfg),
            Page::About => about(f, cfg, info, cmds),
        }
        *cfg != before
    }
}

fn look(f: &mut Form, cfg: &mut Config) {
    f.hint();
    let g = &mut cfg.general;
    f.section("General");
    f.choice(
        "Idioma",
        |l| if l == Language::Auto { "el del sistema" } else { "todos los textos de Termkyn" },
        &mut g.language,
        Language::ALL,
        Language::label,
        Art::Language,
        |c, v| c.general.language = v,
    );
    f.choice(
        "Claro u oscuro",
        |m| match m {
            ThemeMode::Auto => "cambia junto con el escritorio",
            ThemeMode::Light => "fondo claro y letras oscuras",
            ThemeMode::Dark => "fondo oscuro y letras claras",
        },
        &mut g.theme_mode,
        ThemeMode::ALL,
        ThemeMode::label,
        Art::Part(Part::Mode),
        |c, v| c.general.theme_mode = v,
    );
    f.toggle(
        "Color de acento del sistema",
        "Usa el mismo color que el resto del escritorio",
        &mut g.accent_from_system,
        Art::Part(Part::SystemAccent),
        |c| c.general.accent_from_system = true,
    );
    if !g.accent_from_system {
        let all: Vec<Rgba> = ACCENTS.iter().map(|&(r, g, b)| Rgba::rgb8(r, g, b)).collect();
        f.colors(
            "Color de acento",
            "Para lo elegido, los botones y las marcas",
            &mut g.accent,
            &all,
            Art::Accent,
            |_| {},
        );
    }
    f.toggle(
        "Animaciones",
        "Los menús y las pestañas aparecen de a poco",
        &mut g.animations,
        Art::Part(Part::Motion),
        |c| c.general.animations = true,
    );
    f.section("La ventana");
    f.choice(
        "Botones de la ventana",
        |_| "La forma y el lugar de minimizar, maximizar y cerrar",
        &mut g.window_buttons,
        WindowButtons::ALL,
        WindowButtons::label,
        Art::Buttons,
        |c, v| c.general.window_buttons = v,
    );
    let l = &mut cfg.look;
    let corner = Some(Art::Shot(Shot::Corner));
    f.slider(
        "Borde de la ventana",
        "Cuánto se nota la línea del contorno",
        &mut l.border_opacity,
        0.0,
        1.0,
        0.05,
        &pct,
        corner,
    );
    f.toggle(
        "Borde con el color de acento",
        "El contorno de la ventana en uso va en color",
        &mut l.border_accent,
        Art::Shot(Shot::Corner),
        |c| {
            c.look.border_accent = true;
            c.look.border_opacity = c.look.border_opacity.max(0.8);
        },
    );
    f.slider(
        "Sombra de la ventana",
        "Cuánto se despega del escritorio",
        &mut l.shadow,
        0.0,
        1.0,
        0.05,
        &pct,
        Some(Art::Shot(Shot::Window)),
    );
}

fn colors(f: &mut Form, cfg: &mut Config, info: &Info) {
    f.section("Los colores");
    f.choice(
        "Colores del texto",
        |_| "Con qué colores escriben los programas. Cada uno tiene su versión clara y su versión oscura",
        &mut cfg.look.scheme,
        Scheme::ALL,
        Scheme::label,
        Art::Shot(Shot::Colors),
        |c, v| c.look.scheme = v,
    );
    let l = &mut cfg.look;
    f.toggle(
        "Cuidar que se lea",
        "Corrige los colores que casi no se distinguen del fondo",
        &mut l.readable,
        Art::Shot(Shot::Faint),
        |c| c.look.readable = true,
    );
    f.section("El fondo");
    f.choice(
        "Estilo del fondo",
        |b| match b {
            BgStyle::Glass => "con un brillo suave arriba",
            BgStyle::Acrylic => "con un velo parejo del color de acento",
            BgStyle::Solid => "un solo color, parejo",
            BgStyle::Gradient => "pasa del color de acento al del fondo",
        },
        &mut l.background,
        BgStyle::ALL,
        BgStyle::label,
        Art::Shot(Shot::Window),
        |c, v| c.look.background = v,
    );
    f.slider(
        "Opacidad del fondo",
        "Más baja deja ver lo que hay detrás",
        &mut l.bg_opacity,
        0.0,
        1.0,
        0.01,
        &pct,
        Some(Art::Part(Part::Opacity)),
    );
    if info.blur {
        f.toggle(
            "Desenfocar lo de atrás",
            "Lo que se trasluce se ve borroso y el texto se lee mejor",
            &mut l.blur,
            Art::Part(Part::Blur),
            |c| c.look.blur = true,
        );
    }
    let mut own = !l.bg_from_scheme;
    f.toggle(
        "Fondo de otro color",
        "En vez del que viene con los colores del texto",
        &mut own,
        Art::Glyph("palette"),
        |_| {},
    );
    l.bg_from_scheme = !own;
    if own {
        f.colors(
            "Fondo en oscuro",
            "El color cuando la ventana es oscura",
            &mut l.bg_dark,
            &rgb(DARKS),
            Art::Shot(Shot::Window),
            |c| {
                c.general.theme_mode = ThemeMode::Dark;
            },
        );
        f.colors(
            "Fondo en claro",
            "El color cuando la ventana es clara",
            &mut l.bg_light,
            &rgb(LIGHTS),
            Art::Shot(Shot::Window),
            |c| {
                c.general.theme_mode = ThemeMode::Light;
            },
        );
    }
    f.slider(
        "Espacio alrededor del texto",
        "La distancia entre las letras y el borde",
        &mut l.padding,
        4.0,
        48.0,
        1.0,
        &|v| format!("{v:.0} px"),
        Some(Art::Part(Part::Padding)),
    );
}

fn text(f: &mut Form, cfg: &mut Config, info: &Info) {
    let t = &mut cfg.text;
    f.section("La letra");
    let own = trf!("{} (la de Termkyn)", termfont::OWN);
    let names: Vec<&str> = std::iter::once(own.as_str()).chain(info.fonts.iter().map(String::as_str)).collect();
    let font_of = |i: usize| if i == 0 { String::new() } else { names[i].to_string() };
    let mut idx = names.iter().skip(1).position(|n| *n == t.font).map_or(0, |i| i + 1);
    let was = idx;
    f.cards(
        "Fuente",
        |_| tr("Las que hay en el equipo con todas las letras del mismo ancho"),
        &names,
        &mut idx,
        |i| {
            let font = font_of(i);
            (Art::Font, move |c: &mut Config| c.text.font = font)
        },
    );
    if idx != was {
        t.font = font_of(idx);
    }
    f.slider(
        "Tamaño de la letra",
        "También se cambia con Ctrl y la rueda",
        &mut t.size,
        6.0,
        32.0,
        0.5,
        &i18n::number,
        Some(Art::Shot(Shot::Letters)),
    );
    f.slider(
        "Separación entre renglones",
        "Más aire entre una línea y la otra",
        &mut t.line_height,
        0.8,
        2.0,
        0.05,
        &pct,
        Some(Art::Shot(Shot::Lines)),
    );
    f.toggle(
        "Unir signos",
        "Los signos como =>, != y <= se dibujan como uno solo",
        &mut t.ligatures,
        Art::Shot(Shot::Ligatures),
        |c| c.text.ligatures = true,
    );
    f.toggle(
        "Negrita más viva",
        "El texto en negrita va, además, con el color más claro",
        &mut t.bold_bright,
        Art::Shot(Shot::Bold),
        |c| c.text.bold_bright = true,
    );
    f.section("El cursor");
    f.choice(
        "Forma del cursor",
        |_| "Dónde se va a escribir. Algunos programas la cambian por su cuenta",
        &mut t.cursor,
        CursorStyle::ALL,
        CursorStyle::label,
        Art::Shot(Shot::Cursor),
        |c, v| c.text.cursor = v,
    );
    f.toggle("Parpadea", "Se prende y se apaga mientras no escribís", &mut t.blink, Art::Shot(Shot::Blink), |c| {
        c.text.blink = true;
    });
    f.toggle(
        "Se desliza",
        "Va de un lugar al otro en vez de saltar",
        &mut t.smooth_cursor,
        Art::Part(Part::Trail),
        |c| c.text.smooth_cursor = true,
    );
    f.toggle(
        "Cursor con el color de acento",
        "En vez del que viene con los colores del texto",
        &mut t.cursor_accent,
        Art::Shot(Shot::AccentCursor),
        |c| c.text.cursor_accent = true,
    );
}

fn usage(f: &mut Form, cfg: &mut Config) {
    let u = &mut cfg.r#use;
    f.section("Subir y bajar");
    const KEEP: &[u32] = &[1_000, 10_000, 50_000, 200_000, 1_000_000];
    // Un deslizador de a saltos: lo que importa es si es poco, mucho o muchísimo.
    let mut at = KEEP.iter().position(|k| *k >= u.history).unwrap_or(KEEP.len() - 1) as f32;
    let was = at;
    let shown = |v: f32| KEEP.get(v.round() as usize).map_or(String::new(), |n| i18n::count(*n));
    f.slider(
        "Líneas que se guardan",
        "Hasta dónde se puede subir a mirar lo de antes",
        &mut at,
        0.0,
        (KEEP.len() - 1) as f32,
        1.0,
        &shown,
        Some(Art::Part(Part::History)),
    );
    if at != was
        && let Some(n) = KEEP.get(at.round() as usize)
    {
        u.history = *n;
    }
    f.choice(
        "Barra del costado",
        |b| match b {
            SideBar::Auto => "aparece al subir o bajar, y después se va",
            SideBar::Always => "está todo el tiempo",
            SideBar::Never => "no aparece; se usa la rueda o el teclado",
        },
        &mut u.scrollbar,
        SideBar::ALL,
        SideBar::label,
        Art::Shot(Shot::Scrollbar),
        |c, v| c.r#use.scrollbar = v,
    );
    f.slider(
        "Renglones por vuelta de rueda",
        "Cuánto baja con cada tope",
        &mut u.wheel_lines,
        1.0,
        12.0,
        1.0,
        &|v| format!("{v:.0}"),
        Some(Art::Part(Part::Wheel)),
    );
    f.toggle(
        "Desplazamiento suave",
        "El texto se desliza en vez de saltar de a renglones",
        &mut u.smooth_scroll,
        Art::Shot(Shot::Gliding),
        |c| c.r#use.smooth_scroll = true,
    );
    f.section("Copiar y pegar");
    f.toggle(
        "Copiar al seleccionar",
        "Lo que marcás con el mouse ya queda copiado",
        &mut u.copy_on_select,
        Art::Shot(Shot::Selected),
        |c| c.r#use.copy_on_select = true,
    );
    f.toggle(
        "Copiar con Ctrl+C",
        "Copia si hay texto seleccionado; si no, corta el programa como siempre",
        &mut u.smart_copy,
        Art::Part(Part::SmartCopy),
        |c| c.r#use.smart_copy = true,
    );
    f.toggle(
        "Avisar antes de pegar varias líneas",
        "Muestra lo que se va a pegar: cada línea se ejecuta sola",
        &mut u.paste_warning,
        Art::Shot(Shot::PasteAsk),
        |c| c.r#use.paste_warning = true,
    );
    f.section("Avisos");
    f.choice(
        "Cuando un programa llama",
        |b| match b {
            Bell::None => "no pasa nada",
            Bell::Flash => "la ventana se ilumina un instante",
            Bell::Mark => "la pestaña queda marcada hasta que la mirás",
        },
        &mut u.bell,
        Bell::ALL,
        Bell::label,
        Art::Shot(Shot::Bell),
        |c, v| c.r#use.bell = v,
    );
    f.toggle(
        "Esconder el puntero al escribir",
        "Vuelve apenas movés el mouse",
        &mut u.hide_mouse,
        Art::Part(Part::HideMouse),
        |c| c.r#use.hide_mouse = true,
    );
}

fn commands(f: &mut Form, cfg: &mut Config) {
    let k = &mut cfg.commands;
    f.section("Ayudas");
    f.toggle(
        "Reconocer los comandos",
        "Sabe dónde empieza y cómo termina cada uno. Vale para lo que abras de ahora en más",
        &mut k.integration,
        Art::Part(Part::Blocks),
        |c| c.commands.integration = true,
    );
    if k.integration {
        f.toggle(
            "Marcas al costado",
            "Una marca por comando: en rojo si falló, y al lado cuánto tardó",
            &mut k.marks,
            Art::Shot(Shot::Marks),
            |c| c.commands.marks = true,
        );
        f.toggle(
            "Botones de cada comando",
            "Con el mouse sobre el comando: copiar lo que respondió o repetirlo",
            &mut k.toolbar,
            Art::Shot(Shot::Toolbar),
            |c| c.commands.toolbar = true,
        );
        f.toggle(
            "Comando a la vista",
            "Al subir por una respuesta larga, arriba queda qué comando fue",
            &mut k.sticky,
            Art::Shot(Shot::Sticky),
            |c| c.commands.sticky = true,
        );
        f.toggle(
            "Avisar cuando termina",
            "Si un comando largo termina mientras estás en otra ventana",
            &mut k.notify,
            Art::Part(Part::Notify),
            |c| c.commands.notify = true,
        );
        if k.notify {
            let secs = |v: f32| {
                if v < 60.0 {
                    trf!("{} s", format!("{v:.0}"))
                } else {
                    trf!("{} min", i18n::number((v / 6.0).round() / 10.0))
                }
            };
            f.slider(
                "Desde cuánto es largo",
                "Los más cortos no avisan",
                &mut k.notify_secs,
                3.0,
                120.0,
                1.0,
                &secs,
                Some(Art::Part(Part::Delay)),
            );
        }
    }
    f.section("Cuidado");
    f.toggle(
        "Color cuando hay que tener cuidado",
        "La barra se pone roja como administrador y naranja en otro equipo",
        &mut k.remote_color,
        Art::Shot(Shot::Root),
        |c| c.commands.remote_color = true,
    );
}

fn tabs(f: &mut Form, cfg: &mut Config) {
    let t = &mut cfg.tabs;
    f.section("Al abrir");
    f.choice(
        "Dónde se abre lo nuevo",
        |o| match o {
            OpenWith::Home => "siempre en tu carpeta personal",
            OpenWith::Same => "donde estabas parado",
        },
        &mut t.open_in,
        OpenWith::ALL,
        OpenWith::label,
        Art::Part(Part::OpenIn),
        |c, v| c.tabs.open_in = v,
    );
    f.toggle(
        "Volver a abrir las pestañas",
        "Al arrancar, las mismas de la última vez en las mismas carpetas",
        &mut t.restore,
        Art::Part(Part::Restore),
        |c| c.tabs.restore = true,
    );
    f.section("Paneles y cierre");
    f.toggle(
        "Apagar un poco los demás paneles",
        "Así se nota enseguida en cuál estás escribiendo",
        &mut t.dim,
        Art::Shot(Shot::Split),
        |c| c.tabs.dim = true,
    );
    f.toggle(
        "Preguntar antes de cerrar",
        "Solo si hay algo trabajando",
        &mut t.confirm,
        Art::Shot(Shot::CloseAsk),
        |c| c.tabs.confirm = true,
    );
}

/// Con qué se muestra y se esconde la desplegable.
pub const DROP_COMMAND: &str = "termkyn --desplegable";

fn dropdown(f: &mut Form, cfg: &mut Config, info: &Info, cmds: &mut Vec<Cmd>) {
    f.y += 14.0;
    f.note("Una terminal siempre a mano: con una tecla baja desde el borde, y con la misma tecla se esconde con todo lo que tenía abierto.");
    f.section("Cómo se usa");
    if f.button(
        "Ponerle una tecla",
        "En los atajos de teclado del escritorio, sumá uno nuevo con este comando",
        "Copiar el comando",
        Art::Glyph("keyboard"),
    ) {
        cmds.push(Cmd::Copy { text: DROP_COMMAND.into(), primary: false });
    }
    if f.button("Probarla", "Aparece ahora; con el mismo botón se esconde", "Mostrar", Art::Glyph("dropdown")) {
        cmds.push(Cmd::DropDown);
    }
    let d = &mut cfg.dropdown;
    f.section("Cómo es");
    if info.dropdown {
        f.choice(
            "Desde dónde sale",
            |_| "El borde de la pantalla al que va pegada",
            &mut d.edge,
            Edge::ALL,
            Edge::label,
            Art::Part(Part::DropEdge),
            |c, v| c.dropdown.edge = v,
        );
    }
    f.slider(
        "Ancho",
        "Cuánto ocupa de lado a lado de la pantalla",
        &mut d.width,
        0.3,
        1.0,
        0.05,
        &pct,
        Some(Art::Part(Part::DropWidth)),
    );
    f.slider(
        "Alto",
        "Cuánto ocupa de arriba a abajo",
        &mut d.height,
        0.2,
        1.0,
        0.05,
        &pct,
        Some(Art::Part(Part::DropHeight)),
    );
    f.toggle(
        "Esconder al salir",
        "Se guarda sola cuando pasás a otra ventana",
        &mut d.hide_on_blur,
        Art::Part(Part::DropHide),
        |c| c.dropdown.hide_on_blur = true,
    );
}

fn keys(f: &mut Form, cfg: &mut Config) {
    f.y += 14.0;
    f.note("Hacé clic en un atajo y apretá las teclas nuevas. Retroceso lo quita y Escape lo deja como estaba.");
    f.y += 4.0;
    let map = Keymap::new(cfg);
    for &a in Action::ALL {
        f.shortcut(a, &map, cfg);
    }
    f.y += 8.0;
    if f.button("Atajos de fábrica", "Vuelve a poner todos como venían", "Restablecer", Art::Glyph("restart")) {
        cfg.keys.clear();
        *f.keys_ui = KeysUi::default();
        f.ui.changed = true;
    }
}

fn about(f: &mut Form, cfg: &mut Config, info: &Info, cmds: &mut Vec<Cmd>) {
    f.brand();
    f.section("En este equipo");
    let (d, b) = if info.installed {
        ("Ya está: se abre desde el menú, como cualquier aplicación", "Quitarla")
    } else {
        ("La copia a tu carpeta y la suma al menú", "Instalar")
    };
    if f.button("Menú de aplicaciones", d, b, Art::Glyph("download")) {
        cmds.push(if info.installed { Cmd::Uninstall } else { Cmd::Install });
    }
    if info.main {
        f.button("Terminal principal", "Ya es la que abre el escritorio", "Listo", Art::Glyph("terminal"));
    } else if f.button(
        "Terminal principal",
        "Que el escritorio abra Termkyn cuando haga falta una terminal",
        "Usar Termkyn",
        Art::Glyph("terminal"),
    ) {
        cmds.push(Cmd::MainTerminal);
    }
    f.section("La configuración");
    if f.button(
        "Archivo de configuración",
        "Todo lo de esta ventana, en un archivo de texto",
        "Abrir",
        Art::Glyph("document"),
    ) {
        cmds.push(Cmd::Open(Config::path().display().to_string()));
    }
    let b = if *f.sure { "Sí, restablecer" } else { "Restablecer" };
    if f.button("Valores de fábrica", "Vuelve todo a como venía, también los atajos", b, Art::Glyph("restart")) {
        if std::mem::take(f.sure) {
            // El idioma no: sería encontrarse de golpe con otro.
            let language = cfg.general.language;
            *cfg = Config::factory();
            cfg.general.language = language;
            f.ui.changed = true;
        } else {
            *f.sure = true;
        }
    }
}
