//! Configuración en TOML. Todo tiene un valor por defecto, así que un archivo parcial o viejo
//! sigue sirviendo.

use crate::color::Rgba;
use crate::trf;
use crate::xdg;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Enum de opciones con nombre estable para el archivo y etiqueta para la interfaz (pasa por
/// `tr`: va en castellano y `textos.txt` tiene las traducciones).
macro_rules! choice_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident => $label:expr),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$vm])* $var),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn label(self) -> &'static str {
                crate::i18n::tr(match self { $($name::$var => $label),+ })
            }
        }
    };
}

choice_enum!(
    /// El idioma de la interfaz. `Auto`: el del sistema. Cada uno con su propio nombre, que es como
    /// lo busca quien lo habla.
    Language {
        Auto => "Automático",
        Es => "Español",
        En => "English",
        Pt => "Português",
        Fr => "Français",
        De => "Deutsch",
        It => "Italiano",
    }
);
choice_enum!(ThemeMode { Auto => "Según el sistema", Light => "Claro", Dark => "Oscuro" });
choice_enum!(
    /// Los botones de la ventana, con los nombres de donde los conoce todo el mundo.
    WindowButtons {
        Block => "Windows",
        Lights => "macOS",
        Stroke => "KDE Plasma",
        Chip => "GNOME",
    }
);
choice_enum!(BgStyle { Glass => "Cristal", Acrylic => "Acrílico", Solid => "Sólido", Gradient => "Degradado" });
choice_enum!(
    /// Los colores con que escriben los programas.
    Scheme {
        Own => "Termkyn",
        Night => "Noche",
        Pastel => "Pastel",
        Frost => "Escarcha",
        Earth => "Tierra",
        Neon => "Neón",
        Sun => "Solar",
        Mono => "Sin color",
    }
);
choice_enum!(CursorStyle { Block => "Bloque", Bar => "Barra", Underline => "Raya" });
choice_enum!(Bell { None => "Nada", Flash => "Un destello", Mark => "Marcar la pestaña" });
choice_enum!(OpenWith { Home => "Carpeta personal", Same => "La misma carpeta" });
choice_enum!(Edge { Top => "Arriba", Bottom => "Abajo" });
choice_enum!(SideBar { Auto => "Al moverse", Always => "Siempre", Never => "Nunca" });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Language,
    pub theme_mode: ThemeMode,
    pub accent_from_system: bool,
    pub accent: Rgba,
    pub window_buttons: WindowButtons,
    pub animations: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            language: Language::Auto,
            theme_mode: ThemeMode::Auto,
            accent_from_system: true,
            accent: Rgba::rgb8(0x3d, 0x8b, 0xfd),
            window_buttons: WindowButtons::Block,
            animations: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub background: BgStyle,
    /// El fondo es el de los colores elegidos; si no, los de abajo.
    pub bg_from_scheme: bool,
    pub bg_dark: Rgba,
    pub bg_light: Rgba,
    pub bg_opacity: f32,
    pub blur: bool,
    pub border_opacity: f32,
    pub border_accent: bool,
    pub shadow: f32,
    pub scheme: Scheme,
    /// Corre los colores que casi no se distinguen del fondo.
    pub readable: bool,
    /// Espacio entre el borde y el texto.
    pub padding: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            background: BgStyle::Glass,
            bg_from_scheme: true,
            bg_dark: Rgba::rgb8(0x1a, 0x1b, 0x21),
            bg_light: Rgba::rgb8(0xf6, 0xf6, 0xfa),
            bg_opacity: 1.0,
            blur: true,
            border_opacity: 0.35,
            border_accent: false,
            shadow: 0.6,
            scheme: Scheme::Own,
            readable: false,
            padding: 12.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    /// Vacía: la que trae Termkyn.
    pub font: String,
    pub size: f32,
    /// Alto del renglón (1 = el de la letra).
    pub line_height: f32,
    pub ligatures: bool,
    /// La negrita, además, con el color más vivo.
    pub bold_bright: bool,
    pub cursor: CursorStyle,
    pub blink: bool,
    /// El cursor se desliza en vez de saltar.
    pub smooth_cursor: bool,
    pub cursor_accent: bool,
}

impl Default for Text {
    fn default() -> Self {
        Text {
            font: String::new(),
            size: 12.0,
            line_height: 1.0,
            ligatures: false,
            bold_bright: false,
            cursor: CursorStyle::Block,
            blink: false,
            smooth_cursor: false,
            cursor_accent: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Use {
    /// Cuántas líneas se guardan para atrás.
    pub history: u32,
    pub scrollbar: SideBar,
    /// Cuántos renglones baja cada tope de la rueda.
    pub wheel_lines: f32,
    pub smooth_scroll: bool,
    pub copy_on_select: bool,
    /// Ctrl+C copia si hay algo seleccionado.
    pub smart_copy: bool,
    /// Avisa antes de pegar varios renglones.
    pub paste_warning: bool,
    pub bell: Bell,
    /// Esconde el puntero al escribir.
    pub hide_mouse: bool,
    /// Programa con que se abre (vacío: el del usuario).
    pub shell: String,
}

impl Default for Use {
    fn default() -> Self {
        Use {
            history: 10_000,
            scrollbar: SideBar::Auto,
            wheel_lines: 3.0,
            smooth_scroll: false,
            copy_on_select: false,
            smart_copy: false,
            paste_warning: true,
            bell: Bell::Mark,
            hide_mouse: false,
            shell: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commands {
    /// Prepara el intérprete para saber dónde empieza y cómo termina cada comando.
    pub integration: bool,
    /// Marca de cada comando al costado.
    pub marks: bool,
    /// Los botones del comando que tiene el puntero encima.
    pub toolbar: bool,
    /// El comando queda fijo arriba al mirar una salida larga.
    pub sticky: bool,
    /// Aviso cuando termina uno largo y se está en otra cosa.
    pub notify: bool,
    pub notify_secs: f32,
    /// La ventana cambia de color como administrador o en otro equipo.
    pub remote_color: bool,
}

impl Default for Commands {
    fn default() -> Self {
        Commands {
            integration: true,
            marks: false,
            toolbar: false,
            sticky: false,
            notify: false,
            notify_secs: 10.0,
            remote_color: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    pub open_in: OpenWith,
    /// Apaga un poco los paneles sin foco.
    pub dim: bool,
    /// Vuelve a abrir las pestañas de la última vez.
    pub restore: bool,
    /// Pregunta antes de cerrar algo que está trabajando.
    pub confirm: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs { open_in: OpenWith::Same, dim: false, restore: false, confirm: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DropDown {
    pub edge: Edge,
    /// Fracciones de la pantalla.
    pub width: f32,
    pub height: f32,
    /// Se esconde al hacer clic en otra ventana.
    pub hide_on_blur: bool,
}

impl Default for DropDown {
    fn default() -> Self {
        DropDown { edge: Edge::Top, width: 0.7, height: 0.5, hide_on_blur: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub text: Text,
    pub r#use: Use,
    pub commands: Commands,
    pub tabs: Tabs,
    pub dropdown: DropDown,
    /// Solo los atajos que se cambiaron (vacío: sin atajo).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, String>,
}

impl Config {
    pub fn dir() -> PathBuf {
        xdg::config_home().join("termkyn")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.toml")
    }

    /// Como viene la primera vez (y al restablecerla). No es lo mismo que `default`, que es lo que
    /// vale una opción que falta en el archivo: ahí no se prende nada nuevo a nadie.
    pub fn factory() -> Config {
        let mut c = Config::default();
        c.look.bg_opacity = 0.94;
        c.text.ligatures = true;
        c.text.smooth_cursor = true;
        c.r#use.smart_copy = true;
        c.r#use.smooth_scroll = true;
        c.r#use.hide_mouse = true;
        let k = &mut c.commands;
        (k.marks, k.toolbar, k.sticky, k.notify, k.remote_color) = (true, true, true, true, true);
        c.tabs.dim = true;
        c.dropdown.hide_on_blur = true;
        c
    }

    /// La de fábrica, con el aspecto que tenga Dokyn si está: las dos se ven iguales de entrada.
    pub fn first_time(dokyn: &Path) -> Config {
        let mut c = Config::factory();
        let Some(t) = std::fs::read_to_string(dokyn).ok().and_then(|s| s.parse::<toml::Table>().ok()) else {
            return c;
        };
        // Cada valor por separado: uno que no se entiende no arruina los demás.
        fn take<T: serde::de::DeserializeOwned>(t: &toml::Table, group: &str, key: &str, to: &mut T) {
            if let Some(v) = t.get(group).and_then(|g| g.get(key)).and_then(|v| v.clone().try_into().ok()) {
                *to = v;
            }
        }
        let g = &mut c.general;
        take(&t, "general", "language", &mut g.language);
        take(&t, "general", "theme_mode", &mut g.theme_mode);
        take(&t, "general", "accent_from_system", &mut g.accent_from_system);
        take(&t, "general", "accent", &mut g.accent);
        take(&t, "general", "window_buttons", &mut g.window_buttons);
        let l = &mut c.look;
        take(&t, "look", "background", &mut l.background);
        take(&t, "look", "border_opacity", &mut l.border_opacity);
        take(&t, "look", "border_accent", &mut l.border_accent);
        take(&t, "look", "shadow", &mut l.shadow);
        c.sanitize();
        c
    }

    /// Lee la configuración sin tocar el archivo (al cambiar por fuera).
    pub fn read(path: &Path) -> Result<Config, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::factory()),
            Err(e) => return Err(trf!("No se pudo leer {}: {}", path.display(), e)),
        };
        let mut c: Config = toml::from_str(&text).map_err(|e| trf!("Hay un error en {}: {}", path.display(), e))?;
        c.sanitize();
        Ok(c)
    }

    /// Lee la configuración al arrancar. Si el archivo está roto, lo aparta a `.bad` y usa los
    /// valores de fábrica. El `bool` dice si ya existía.
    pub fn load_from(path: &Path, dokyn: &Path) -> (Config, Option<String>, bool) {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(mut c) => {
                    c.sanitize();
                    (c, None, true)
                }
                Err(e) => {
                    let bad = path.with_extension("toml.bad");
                    let _ = std::fs::rename(path, &bad);
                    let msg = trf!("La configuración tenía un error y se apartó a {}: {}", bad.display(), e);
                    (Config::factory(), Some(msg), true)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::first_time(dokyn), None, false),
            Err(e) => (Config::factory(), Some(trf!("No se pudo leer {}: {}", path.display(), e)), true),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        xdg::write_atomic(path, text.as_bytes())
    }

    /// Lleva los números a rangos que el dibujo soporta.
    pub fn sanitize(&mut self) {
        fn fit(v: &mut f32, def: f32, min: f32, max: f32) {
            *v = if v.is_finite() { *v } else { def }.clamp(min, max);
        }
        let l = &mut self.look;
        fit(&mut l.bg_opacity, 0.94, 0.0, 1.0);
        fit(&mut l.border_opacity, 0.35, 0.0, 1.0);
        fit(&mut l.shadow, 0.6, 0.0, 1.0);
        fit(&mut l.padding, 12.0, 4.0, 48.0);
        let t = &mut self.text;
        fit(&mut t.size, 12.0, 6.0, 48.0);
        fit(&mut t.line_height, 1.0, 0.8, 2.0);
        let u = &mut self.r#use;
        u.history = u.history.min(1_000_000);
        fit(&mut u.wheel_lines, 3.0, 1.0, 12.0);
        fit(&mut self.commands.notify_secs, 10.0, 3.0, 600.0);
        let d = &mut self.dropdown;
        fit(&mut d.width, 0.7, 0.3, 1.0);
        fit(&mut d.height, 0.5, 0.2, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("termkyn-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ida_y_vuelta_y_parcial() {
        let mut c = Config::factory();
        c.text.font = "Hack".into();
        c.keys.insert("tab.new".into(), "ctrl+t".into());
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        // Lo que falta en un archivo viejo no prende nada.
        let c: Config = toml::from_str("[text]\nsize = 20.0\n").unwrap();
        assert_eq!((c.text.size, c.text.ligatures, c.commands.sticky), (20.0, false, false));
    }

    #[test]
    fn la_primera_vez_se_parece_a_dokyn() {
        let d = dir("primera");
        let p = d.join("dokyn.toml");
        let t = "[general]\naccent = \"#8e5cf6\"\naccent_from_system = false\nwindow_buttons = \"lights\"\n\
                 theme_mode = \"cualquiera\"\n[look]\nbackground = \"acrylic\"\nborder_opacity = 0.2\n";
        std::fs::write(&p, t).unwrap();
        let c = Config::first_time(&p);
        assert_eq!((c.general.accent.to_hex().as_str(), c.general.accent_from_system), ("#8e5cf6", false));
        assert_eq!((c.general.window_buttons, c.look.background), (WindowButtons::Lights, BgStyle::Acrylic));
        assert_eq!((c.general.theme_mode, c.look.border_opacity), (ThemeMode::Auto, 0.2));
        // Un fondo que la terminal no tiene queda como viene.
        std::fs::write(&p, "[look]\nbackground = \"shelf3d\"\n").unwrap();
        assert_eq!(Config::first_time(&p), Config::factory());
        assert_eq!(Config::first_time(&d.join("no")), Config::factory());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn archivo_roto_se_aparta_y_al_releer_no() {
        let d = dir("roto");
        let p = d.join("config.toml");
        std::fs::write(&p, "esto no es = = toml").unwrap();
        assert!(Config::read(&p).is_err() && p.exists());
        let (c, err, _) = Config::load_from(&p, &d.join("no"));
        assert!(c == Config::factory() && err.is_some() && p.with_extension("toml.bad").exists());
        c.save_to(&p).unwrap();
        assert_eq!(Config::read(&p), Ok(c));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn numeros_absurdos() {
        let mut c = Config::default();
        (c.text.size, c.look.padding, c.r#use.history) = (f32::NAN, -5.0, u32::MAX);
        c.sanitize();
        assert_eq!((c.text.size, c.look.padding, c.r#use.history), (12.0, 4.0, 1_000_000));
    }
}
