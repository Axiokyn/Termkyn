//! Ventana de ajustes: secciones a la izquierda y opciones a la derecha, igual que en Dokyn. Los
//! cambios se aplican en vivo.

mod form;
mod pages;
#[cfg(test)]
mod tests;
mod win;

use crate::actions::{Action, Combo, Keymap};
use crate::app::Cmd;
use crate::chrome::{self, Chrome};
use crate::color::Rgba;
use crate::config::*;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::i18n::{self, tr};
use crate::sketch::{self, Art, Ask, Thumbs};
use crate::text::Weight;
use crate::theme::{Palette, SystemLook};
use crate::trf;
use crate::ui::{self, Input, Key, Typed, Ui, id};
use form::Form;
pub use pages::Page;
pub use win::{MIN, SIZE, SettingsWin};

/// Qué tiene el foco del teclado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// Nada: se está usando el mouse.
    None,
    /// La lista de secciones.
    Pages,
    /// Una fila del contenido, contando desde arriba.
    Row(usize),
}

/// Lo que pidió el teclado para la fila con foco en este cuadro.
#[derive(Clone, Copy, Debug, Default)]
struct RowKeys {
    /// Pasos con ← (negativos) y →.
    adjust: i32,
    /// Enter o espacio.
    press: bool,
}

/// Un color propio que se está eligiendo. El matiz se guarda aparte: un gris no lo tiene, y al
/// pasar por uno se perdería.
#[derive(Clone, Debug, PartialEq)]
struct Picker {
    label: String,
    hsl: [f32; 3],
    /// El color que dio `hsl` (si cambió por otro lado, se vuelve a calcular).
    hex: String,
}

impl Picker {
    fn new(label: &str, c: Rgba) -> Picker {
        Picker { label: label.to_string(), hsl: c.to_hsl(), hex: c.to_hex() }
    }
}

pub struct Settings {
    pub page: Page,
    /// Hasta dónde hay que bajar, y lo que se ve ahora (va llegando de a poco).
    scroll: f32,
    shown: f32,
    /// La hora de este cuadro (ver `tick`) y la del último que movió la página.
    now: Option<f64>,
    moved_at: Option<f64>,
    pub input: Input,
    active: Option<u64>,
    content_h: f32,
    focus: Focus,
    /// Cuántas filas se pueden enfocar, como quedaron en el último cuadro.
    rows: usize,
    picker: Option<Picker>,
    focus_rect: Option<Rect>,
    /// Algo cambió después de dibujarse: hace falta otro cuadro.
    again: bool,
    animating: bool,
    /// El marco propio de la ventana (barra de arriba, botones, sombra).
    pub chrome: Chrome,
    /// Los dibujos de las opciones, y el que se está moviendo.
    pub thumbs: Thumbs,
    playing: Option<(u64, f64)>,
    /// La página de los atajos: el que se está cambiando y lo último que hay que contar.
    pub keys_ui: KeysUi,
    /// Ya se apretó una vez un botón que pregunta.
    sure: bool,
}

/// Lo que pasa en la página de los atajos.
#[derive(Clone, Debug, Default)]
pub struct KeysUi {
    pub waiting: Option<Action>,
    pub note: Option<(Action, String)>,
}

/// Lo que la ventana de ajustes tiene que saber del equipo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// Las familias que sirven para una terminal.
    pub fonts: Vec<String>,
    /// Está en el menú de aplicaciones, y es la que abre el escritorio.
    pub installed: bool,
    pub main: bool,
    /// El escritorio sabe desenfocar lo que hay detrás.
    pub blur: bool,
    /// Se puede poner pegada a un borde de la pantalla.
    pub dropdown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

const SIDEBAR_W: f32 = 236.0;
/// Separación del panel del contenido con el borde de la ventana (derecha y abajo).
const PANEL_GAP: f32 = 8.0;
const PANEL_RADIUS: f32 = 12.0;
/// Margen mínimo del contenido a cada lado dentro del panel.
const CONTENT_X: f32 = 32.0;
/// Ancho máximo de la columna de opciones: más ancha, el nombre de una fila queda muy lejos
/// de su control.
const CONTENT_MAX_W: f32 = 760.0;
/// La columna del contenido dentro del panel (x, ancho): centrada, para que en una ventana ancha
/// el espacio que sobra no quede todo de un lado.
fn content_column(panel: Rect) -> (f32, f32) {
    let w = (panel.w - 2.0 * CONTENT_X).min(CONTENT_MAX_W);
    (panel.x + ((panel.w - w) * 0.5).max(CONTENT_X), w)
}

fn panel_bg(pal: &Palette) -> Rgba {
    if pal.dark { Rgba::rgb8(0x1d, 0x1e, 0x23) } else { Rgba::rgb8(0xf4, 0xf4, 0xf7) }
}

/// Un velo blanco sobre el panel, ya mezclado: un color opaco se pinta mucho más rápido.
fn raised(pal: &Palette, a: f32) -> Rgba {
    panel_bg(pal).mix(Rgba::WHITE, a)
}

const ACCENTS: &[(u8, u8, u8)] = &[
    (0x3d, 0x8b, 0xfd),
    (0x8e, 0x5c, 0xf6),
    (0xe0, 0x4f, 0x9b),
    (0xe5, 0x48, 0x4d),
    (0xf5, 0x8a, 0x1f),
    (0xe8, 0xb3, 0x1a),
    (0x3c, 0xb3, 0x71),
    (0x13, 0xa8, 0xb5),
    (0x8a, 0x8d, 0x99),
];

impl Settings {
    pub fn new() -> Settings {
        Settings {
            page: Page::ALL[0],
            scroll: 0.0,
            shown: 0.0,
            now: None,
            moved_at: None,
            input: Input::default(),
            active: None,
            content_h: 0.0,
            focus: Focus::None,
            rows: 0,
            picker: None,
            focus_rect: None,
            again: false,
            animating: false,
            chrome: Chrome::default(),
            thumbs: Thumbs::default(),
            playing: None,
            keys_ui: KeysUi::default(),
            sure: false,
        }
    }

    /// Alto de todo el contenido de la sección (con lo que no entra en la ventana).
    pub fn content_height(&self) -> f32 {
        self.content_h
    }

    /// Va a una sección, desde arriba.
    pub fn show_page(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.thumbs.clear();
            self.to_top();
            self.picker = None;
            (self.keys_ui, self.sure) = (KeysUi::default(), false);
            if matches!(self.focus, Focus::Row(_)) {
                self.focus = Focus::Pages;
            }
        }
    }

    fn to_top(&mut self) {
        (self.scroll, self.shown) = (0.0, 0.0);
    }

    /// La hora del próximo cuadro: con ella la página se desliza hasta donde se pidió. Sin ella
    /// (en las pruebas) salta de una.
    pub fn tick(&mut self, now: f64) {
        self.now = Some(now);
    }

    /// Acerca lo que se ve a donde se pidió. Cada tope de la rueda son 39 px: de un salto se
    /// veía entrecortado.
    fn glide(&mut self, animate: bool) {
        let left = self.scroll - self.shown;
        let Some(now) = self.now.take().filter(|_| animate && left.abs() > 0.4) else {
            (self.shown, self.moved_at) = (self.scroll, None);
            return;
        };
        let dt = self.moved_at.map_or(1.0 / 120.0, |t| (now - t).clamp(0.0, 0.1)) as f32;
        self.shown += left * (1.0 - (-dt * 22.0).exp());
        self.moved_at = Some(now);
        self.again = true;
    }

    /// Se está arrastrando un control (un deslizador).
    pub fn dragging(&self) -> bool {
        self.active.is_some()
    }

    /// Hay que dibujar otro cuadro aunque no llegue ningún evento.
    pub fn needs_frame(&self) -> bool {
        self.again || self.animating
    }

    /// Lo único que falta es mover el dibujo que está debajo del puntero: alcanza con 60
    /// cuadros por segundo aunque la pantalla dé más.
    pub fn only_animating(&self) -> bool {
        self.animating && !self.again
    }

    /// Cuántas filas de la sección se pueden enfocar con el teclado.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Dónde quedó dibujada la fila con foco.
    pub fn focused_rect(&self) -> Option<Rect> {
        self.focus_rect
    }

    /// Reparte el teclado: mueve el foco, desplaza la página o le pasa la tecla a la fila con
    /// foco. Devuelve lo de la fila y si se pidió cerrar.
    fn keyboard(&mut self, view_h: f32) -> (RowKeys, bool) {
        let mut out = RowKeys::default();
        let mut close = false;
        for t in std::mem::take(&mut self.input.typed) {
            let k = match t {
                Typed::Key(k) => k,
                Typed::Char(' ') => Key::Enter,
                Typed::Char(_) => continue,
            };
            let n = self.rows;
            match (k, self.focus) {
                (Key::Escape, _) => close = true,
                (Key::PageDown, _) => self.scroll += view_h * 0.85,
                (Key::PageUp, _) => self.scroll -= view_h * 0.85,
                (Key::Home, _) => self.scroll = 0.0,
                (Key::End, _) => self.scroll = f32::MAX,
                (Key::Tab | Key::BackTab, Focus::None) => self.focus = Focus::Pages,
                (Key::Tab | Key::Right | Key::Enter, Focus::Pages) if n > 0 => self.focus = Focus::Row(0),
                (Key::BackTab, Focus::Pages) if n > 0 => self.focus = Focus::Row(n - 1),
                (Key::Tab, Focus::Row(i)) => {
                    self.focus = if i + 1 < n { Focus::Row(i + 1) } else { Focus::Pages };
                }
                (Key::BackTab, Focus::Row(i)) => self.focus = if i > 0 { Focus::Row(i - 1) } else { Focus::Pages },
                (Key::Up | Key::Down, Focus::None) => self.scroll += if k == Key::Down { 60.0 } else { -60.0 },
                (Key::Up | Key::Down, Focus::Pages) => {
                    let cur = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
                    let to = if k == Key::Down { cur + 1 } else { cur.saturating_sub(1) };
                    if let Some(&p) = Page::ALL.get(to) {
                        self.show_page(p);
                        self.rows = 0;
                    }
                }
                (Key::Down, Focus::Row(i)) => self.focus = Focus::Row((i + 1).min(n.saturating_sub(1))),
                (Key::Up, Focus::Row(i)) => self.focus = Focus::Row(i.saturating_sub(1)),
                (Key::Right, Focus::Row(_)) => out.adjust += 1,
                (Key::Left, Focus::Row(_)) => out.adjust -= 1,
                (Key::Enter, Focus::Row(_)) => out.press = true,
                _ => {}
            }
        }
        (out, close)
    }

    /// Dibuja la ventana. Devuelve si cambió la configuración y los comandos pedidos.
    pub fn frame(
        &mut self,
        p: &mut Painter,
        cfg: &mut Config,
        pal: &Palette,
        sys: &SystemLook,
        info: &Info,
    ) -> (bool, Vec<Cmd>) {
        let mut cmds = Vec::new();
        p.clear();
        // La ventana (sin la sombra) y, adentro, el panel del contenido.
        let win = self.chrome.window(p.width(), p.height());
        let frame_bg = if pal.dark { Rgba::rgb8(0x26, 0x27, 0x2d) } else { Rgba::rgb8(0xe4, 0xe4, 0xea) };
        let panel_bg = panel_bg(pal);
        self.chrome.paint_frame(p, win, frame_bg, pal);
        let panel = Rect::new(
            win.x + SIDEBAR_W,
            win.y + chrome::TOP_H,
            win.w - SIDEBAR_W - PANEL_GAP,
            win.h - chrome::TOP_H - PANEL_GAP,
        );
        p.fill_rrect(panel, PANEL_RADIUS, panel_bg);
        let edge = if pal.dark { Rgba::WHITE.with_alpha(0.05) } else { Rgba::BLACK.with_alpha(0.07) };
        p.stroke_rrect(panel.inset(0.5), PANEL_RADIUS - 0.5, 1.0, edge);

        self.again = false;
        let now = self.now.filter(|_| cfg.general.animations);
        let dragging = self.active.is_some();
        self.thumbs.begin(cfg, sys, p.s);
        self.thumbs.paused = dragging;
        let page_before = self.page;
        let focus_before = self.focus;
        let (keys, close) = self.keyboard(panel.h);
        if close {
            cmds.push(Cmd::Close);
        }
        // Con el mouse, el marco del foco molesta.
        if self.input.just_pressed {
            self.focus = Focus::None;
        }
        let mut follow = self.focus != focus_before || keys.adjust != 0 || keys.press;
        let mut active = self.active;
        let input = self.input.clone();
        let mut changed = false;
        {
            let mut ui = Ui::new(p, pal, &input, &mut active);
            // Barra de arriba: logo y nombre sobre la lista de secciones…
            let bx = win.x + 14.0 + self.chrome.left_width(win);
            ui.p.glyph("logo", Rect::new(bx, win.y + 11.0, 30.0, 30.0), Rgba::WHITE);
            let bar = |x: f32, w: f32| Rect::new(x, win.y, w, chrome::TOP_H);
            let name_w = ui.p.measure("term", 19.0, Weight::Bold);
            ui.p.text_in("term", bar(bx + 40.0, name_w + 2.0), 19.0, Weight::Bold, pal.fg, HAlign::Left);
            let amber = if pal.dark { Rgba::rgb8(0xff, 0xb1, 0x3b) } else { Rgba::rgb8(0xd9, 0x80, 0x00) };
            ui.p.text_in("kyn", bar(bx + 40.0 + name_w, 60.0), 19.0, Weight::Bold, amber, HAlign::Left);
            // …el título de la sección sobre el contenido y los botones de la ventana.
            let buttons = self.chrome.buttons(win);
            let right_limit = buttons.iter().map(|(_, r)| r.x).filter(|&x| x > win.cx()).fold(win.right(), f32::min);
            let tx = content_column(panel).0;
            let tw = (right_limit - tx - 16.0).max(40.0);
            ui.p.text_in(
                self.page.label(),
                Rect::new(tx, win.y + 7.0, tw, 22.0),
                16.5,
                Weight::Bold,
                pal.fg,
                HAlign::Left,
            );
            ui.p.text_in(
                self.page.subtitle(),
                Rect::new(tx, win.y + 28.0, tw, 17.0),
                11.5,
                Weight::Regular,
                pal.fg_dim,
                HAlign::Left,
            );
            if let Some(b) = self.chrome.paint_buttons(ui.p, win, pal, &input) {
                cmds.push(match b {
                    chrome::WinButton::Minimize => Cmd::Minimize,
                    chrome::WinButton::Maximize => Cmd::Maximize,
                    chrome::WinButton::Close => Cmd::Close,
                });
            }
            // Secciones.
            ui::control_context("");
            // Si algún nombre no entra, se achican todos.
            let widest = Page::ALL.iter().map(|pg| ui.p.measure(pg.label(), 13.5, Weight::Regular));
            let size = 13.5 * ((SIDEBAR_W - 67.0) / widest.fold(1.0, f32::max)).min(1.0);
            for (i, &pg) in Page::ALL.iter().enumerate() {
                let r = Rect::new(win.x + 10.0, panel.y + 2.0 + i as f32 * 40.0, SIDEBAR_W - 20.0, 36.0);
                let sel = pg == self.page;
                if sel {
                    ui.p.fill_rrect(r, 8.0, pal.accent.with_alpha(0.22));
                } else if input.hover(&r) {
                    ui.p.fill_rrect(r, 8.0, pal.hover);
                }
                ui.p.glyph(
                    pg.glyph(),
                    Rect::new(r.x + 12.0, r.cy() - 9.0, 18.0, 18.0),
                    if sel { pal.accent } else { pal.fg },
                );
                ui.p.text_in(
                    pg.label(),
                    Rect::new(r.x + 42.0, r.y, r.w - 46.0, r.h),
                    size,
                    Weight::Regular,
                    pal.fg,
                    HAlign::Left,
                );
                ui::note_control("sección", pg.label(), r, sel);
                if sel && self.focus == Focus::Pages {
                    ui.p.stroke_rrect(r.inset(1.0), 7.0, 2.0, pal.accent);
                }
                if input.clicked(&r) && !sel {
                    self.page = pg;
                    self.to_top();
                    self.picker = None;
                    (self.keys_ui, self.sure) = (KeysUi::default(), false);
                }
            }
            // Contenido con desplazamiento, dentro del panel.
            let view = panel;
            if input.scroll != 0.0 && input.hover(&view) && ui.active.is_none() {
                self.scroll += input.scroll * 2.6;
            }
            let max = (self.content_h - view.h).max(0.0);
            self.scroll = self.scroll.clamp(0.0, max);
            self.shown = self.shown.clamp(0.0, max);
            self.glide(cfg.general.animations);
            // En píxeles enteros: el texto queda nítido mientras se mueve.
            let shown = (self.shown * ui.p.s).round() / ui.p.s;
            ui.p.set_clip(Some(view));
            let (cx, cw) = content_column(view);
            let top = view.y + 4.0 - shown;
            let focus = if let Focus::Row(i) = self.focus { Some(i) } else { None };
            let mut f = Form {
                ui: &mut ui,
                x: cx,
                w: cw,
                y: top,
                view,
                focus,
                keys,
                rows: 0,
                focus_rect: None,
                picker: &mut self.picker,
                thumbs: &mut self.thumbs,
                dragging,
                now,
                playing: &mut self.playing,
                keys_ui: &mut self.keys_ui,
                sure: &mut self.sure,
                play_seen: false,
                play_hot: false,
            };
            ui::control_context(self.page.label());
            changed |= Self::page_content(self.page, &mut f, cfg, info, &mut cmds);
            let end = f.y + 26.0;
            let focus_rect = f.focus_rect;
            let rows = f.rows;
            let play_seen = f.play_seen;
            let still_on = f.play_hot;
            if !still_on {
                self.playing = None;
            }
            self.animating = play_seen;
            self.again |= self.thumbs.pending;
            self.focus_rect = focus_rect;
            // Cambió el alto (se abrió o se cerró algo): la posición se corrige en otro cuadro.
            self.again |= self.content_h != end - top;
            self.content_h = end - top;
            if rows != self.rows {
                if let Focus::Row(i) = self.focus {
                    self.focus = if rows == 0 { Focus::Pages } else { Focus::Row(i.min(rows - 1)) };
                }
                self.rows = rows;
            }
            // Que la fila con foco se vea entera.
            if let Some(r) = focus_rect
                && std::mem::take(&mut follow)
            {
                // `r` está donde se dibujó, que puede no ser todavía a donde va la página.
                let before = self.scroll;
                if r.y + shown - before < view.y + 12.0 {
                    self.scroll = shown - (view.y + 12.0 - r.y);
                } else if r.bottom() + shown - before > view.bottom() - 12.0 {
                    self.scroll = shown + r.bottom() - view.bottom() + 12.0;
                }
                self.scroll = self.scroll.clamp(0.0, (self.content_h - view.h).max(0.0));
                self.again |= self.scroll != before;
            }
            ui.p.set_clip(None);
            changed |= ui.changed;
            // Barra de desplazamiento.
            if self.content_h > view.h {
                let track_h = view.h - 16.0;
                let bar_h = (view.h / self.content_h * track_h).max(30.0);
                let t = (shown / (self.content_h - view.h).max(1.0)).clamp(0.0, 1.0);
                let br = Rect::new(view.right() - 9.0, view.y + 8.0 + t * (track_h - bar_h), 4.0, bar_h);
                ui.p.fill_rrect(br, 2.0, pal.fg.with_alpha(0.25));
            }
        }
        // Las secciones se dibujan antes de atender el clic: sin otro cuadro, el título y la
        // sección marcada quedaban viejos hasta mover el mouse.
        if self.page != page_before {
            self.again = true;
            self.thumbs.clear();
        }
        self.active = active;
        // Se soltó un control o cambió algo: los dibujos se ponen al día en los cuadros que siguen.
        self.again |= changed || dragging && self.active.is_none();
        self.input.end_frame();
        if changed {
            cfg.sanitize();
        }
        (changed, cmds)
    }
}
