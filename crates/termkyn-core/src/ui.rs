//! Controles en modo inmediato (ajustes, lanzador y menús): cada cuadro se arma de nuevo y
//! los eventos se resuelven contra las posiciones que se van dibujando.

use crate::color::Rgba;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::text::Weight;
use crate::theme::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    /// Mayús+Tab.
    BackTab,
    Home,
    End,
    PageUp,
    PageDown,
    /// Ctrl+Retroceso: borrar la palabra.
    WordBackspace,
}

/// Estado del puntero y teclado para un cuadro.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub pos: Option<(f32, f32)>,
    pub down: bool,
    pub just_pressed: bool,
    pub just_released: bool,
    pub press_pos: Option<(f32, f32)>,
    pub right_pressed: bool,
    pub scroll: f32,
    /// El puntero se movió en este cuadro (elegir con las flechas no lo tapa un puntero quieto).
    pub motion: bool,
    pub keys: Vec<Key>,
    pub text: String,
    /// Letras y teclas en el orden en que llegaron (para editar texto: «ab», ⌫, «c» = «ac»).
    pub typed: Vec<Typed>,
}

/// Algo tipeado: una letra o una tecla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Char(char),
    Key(Key),
}

impl Input {
    /// Llegó texto del teclado.
    pub fn type_str(&mut self, t: &str) {
        self.text.push_str(t);
        self.typed.extend(t.chars().map(Typed::Char));
    }

    /// Llegó una tecla.
    pub fn press(&mut self, k: Key) {
        self.keys.push(k);
        self.typed.push(Typed::Key(k));
    }

    pub fn moved(&self) -> bool {
        self.motion
    }

    pub fn hover(&self, r: &Rect) -> bool {
        self.pos.is_some_and(|(x, y)| r.contains(x, y))
    }

    /// Clic completo (se apretó y se soltó dentro de `r`).
    pub fn clicked(&self, r: &Rect) -> bool {
        self.just_released && self.hover(r) && self.press_pos.is_some_and(|(x, y)| r.contains(x, y))
    }

    pub fn pressed_in(&self, r: &Rect) -> bool {
        self.just_pressed && self.hover(r)
    }

    pub fn right_clicked(&self, r: &Rect) -> bool {
        self.right_pressed && self.hover(r)
    }

    pub fn holding(&self, r: &Rect) -> bool {
        self.down && self.hover(r) && self.press_pos.is_some_and(|(x, y)| r.contains(x, y))
    }

    /// Limpia lo que vale solo por un cuadro.
    pub fn end_frame(&mut self) {
        self.just_pressed = false;
        self.just_released = false;
        self.right_pressed = false;
        self.scroll = 0.0;
        self.motion = false;
        self.keys.clear();
        self.text.clear();
        self.typed.clear();
        if !self.down {
            self.press_pos = None;
        }
    }
}

/// La pista de un deslizador, llena hasta `t` (0 a 1), con su perilla de radio `kr`.
pub fn paint_slider(p: &mut Painter, pal: &Palette, track: Rect, t: f32, kr: f32) {
    p.fill_rrect(track, 2.0, pal.fg.with_alpha(0.18));
    p.fill_rrect(Rect::new(track.x, track.y, track.w * t, track.h), 2.0, pal.accent);
    let (kx, ky) = (track.x + track.w * t, track.cy());
    p.fill_circle(kx, ky + 0.8, kr, Rgba::BLACK.with_alpha(0.22));
    // Un borde fino: con el tema claro, la perilla blanca sobre la fila blanca no se veía.
    p.fill_circle(kx, ky, kr, Rgba::BLACK.with_alpha(if pal.dark { 0.25 } else { 0.18 }));
    p.fill_circle(kx, ky, kr - 0.75, Rgba::WHITE);
    p.fill_circle(kx, ky, 3.0, pal.accent);
}

/// Id estable a partir de un texto (FNV-1a).
pub fn id(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Un control que se puede tocar, tal como quedó dibujado en el cuadro. Lo anotan los
/// controles solo si se pidió con `record_controls`, para las pruebas que hacen clic en todo.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// botón, interruptor, deslizador, opción, color, sección…
    pub kind: &'static str,
    /// La etiqueta de la fila y el texto propio del control.
    pub name: String,
    pub rect: Rect,
    /// Ya está elegido: tocarlo no cambia nada (una opción o un color elegidos).
    pub current: bool,
}

thread_local! {
    static CONTROLS: std::cell::RefCell<Option<(String, Vec<Control>)>> = const { std::cell::RefCell::new(None) };
}

/// Empieza a anotar los controles que se dibujan.
pub fn record_controls() {
    CONTROLS.with(|c| *c.borrow_mut() = Some((String::new(), Vec::new())));
}

/// Corre `f` sin anotar los controles ni los textos cortados que dibuje: los de una miniatura no
/// se tocan ni se leen.
pub fn unrecorded<T>(f: impl FnOnce() -> T) -> T {
    let kept = CONTROLS.with(|c| c.borrow_mut().take());
    let out = crate::gfx::without_truncated(f);
    CONTROLS.with(|c| *c.borrow_mut() = kept);
    out
}

/// Los controles anotados desde la última llamada.
pub fn take_controls() -> Vec<Control> {
    CONTROLS.with(|c| c.borrow_mut().as_mut().map(|(_, v)| std::mem::take(v)).unwrap_or_default())
}

/// La etiqueta de la fila que se está dibujando (va adelante del nombre de sus controles).
pub fn control_context(label: &str) {
    CONTROLS.with(|c| {
        if let Some((ctx, _)) = c.borrow_mut().as_mut() {
            label.clone_into(ctx);
        }
    });
}

/// Anota un control (no hace nada si no se está anotando).
pub fn note_control(kind: &'static str, own: &str, rect: Rect, current: bool) {
    CONTROLS.with(|c| {
        if let Some((ctx, v)) = c.borrow_mut().as_mut() {
            let name = match (ctx.is_empty(), own.is_empty()) {
                (false, false) => format!("{ctx} › {own}"),
                (false, true) => ctx.clone(),
                _ => own.to_string(),
            };
            v.push(Control { kind, name, rect, current });
        }
    });
}

pub struct Ui<'p, 'a> {
    pub p: &'p mut Painter<'a>,
    pub pal: &'p Palette,
    pub input: &'p Input,
    /// Control que se está arrastrando (persistente entre cuadros).
    pub active: &'p mut Option<u64>,
    /// Hubo algún cambio de valor en este cuadro.
    pub changed: bool,
}

impl<'p, 'a> Ui<'p, 'a> {
    pub fn new(p: &'p mut Painter<'a>, pal: &'p Palette, input: &'p Input, active: &'p mut Option<u64>) -> Self {
        Ui { p, pal, input, active, changed: false }
    }

    /// ¿Se está arrastrando este control?
    pub fn is_active(&self, wid: u64) -> bool {
        *self.active == Some(wid)
    }

    pub fn label(&mut self, text: &str, r: Rect, size: f32, w: Weight, c: Rgba) {
        self.p.text_in(text, r, size, w, c, HAlign::Left);
    }

    /// Botón plano con fondo al pasar el mouse. Devuelve true al hacer clic.
    pub fn button(&mut self, r: Rect, text: &str, primary: bool) -> bool {
        let hover = self.input.hover(&r);
        let held = self.input.holding(&r);
        let bg = if primary {
            let a = self.pal.accent;
            if held {
                a.darken(0.15)
            } else if hover {
                a.lighten(0.08)
            } else {
                a
            }
        } else if held {
            self.pal.pressed
        } else if hover {
            self.pal.hover.mix(self.pal.pressed, 0.4)
        } else {
            self.pal.hover
        };
        self.p.fill_rrect(r, 7.0, bg);
        let fg = if primary { self.pal.on_accent } else { self.pal.fg };
        self.p.text_in(text, r.inset_xy(10.0, 0.0), 13.0, Weight::Regular, fg, HAlign::Center);
        note_control("botón", text, r, false);
        self.input.clicked(&r)
    }

    /// Botón con un glifo, redondo.
    pub fn icon_button(&mut self, r: Rect, glyph: &str, tint: Option<Rgba>) -> bool {
        let hover = self.input.hover(&r);
        let held = self.input.holding(&r);
        if held {
            self.p.fill_rrect(r, r.h * 0.5, self.pal.pressed);
        } else if hover {
            self.p.fill_rrect(r, r.h * 0.5, self.pal.hover);
        }
        let g = r.h * 0.55;
        self.p.glyph(glyph, Rect::centered(r.cx(), r.cy(), g, g), tint.unwrap_or(self.pal.fg));
        note_control("botón", glyph, r, false);
        self.input.clicked(&r)
    }

    /// Interruptor estilo iOS/Plasma. `r` es el área de clic; se dibuja a la derecha.
    pub fn toggle(&mut self, r: Rect, value: &mut bool) -> bool {
        let tw = 40.0;
        let th = 22.0;
        let tr = Rect::new(r.right() - tw, r.cy() - th * 0.5, tw, th);
        let hover = self.input.hover(&r);
        let on = *value;
        let bg = if on { self.pal.accent } else { self.pal.fg.with_alpha(if hover { 0.28 } else { 0.2 }) };
        self.p.fill_rrect(tr, th * 0.5, bg);
        let kx = if on { tr.right() - th * 0.5 } else { tr.x + th * 0.5 };
        self.p.fill_circle(kx, tr.cy() + 0.6, th * 0.5 - 2.0, Rgba::BLACK.with_alpha(0.18));
        self.p.fill_circle(kx, tr.cy(), th * 0.5 - 2.5, Rgba::WHITE);
        note_control("interruptor", "", r, false);
        if self.input.clicked(&r) {
            *value = !*value;
            self.changed = true;
            return true;
        }
        false
    }

    /// Deslizador horizontal. Devuelve true si cambió el valor.
    pub fn slider(&mut self, wid: u64, r: Rect, value: &mut f32, min: f32, max: f32, step: f32) -> bool {
        let track = Rect::new(r.x + 8.0, r.cy() - 2.0, r.w - 16.0, 4.0);
        note_control("deslizador", "", r, false);
        let span = (max - min).max(f32::EPSILON);
        let t = ((*value - min) / span).clamp(0.0, 1.0);
        let hover = self.input.hover(&r);
        if self.input.pressed_in(&r) {
            *self.active = Some(wid);
        }
        let dragging = *self.active == Some(wid);
        let mut changed = false;
        if dragging {
            if let Some((x, _)) = self.input.pos {
                let nt = ((x - track.x) / track.w).clamp(0.0, 1.0);
                let mut v = min + nt * span;
                if step > 0.0 {
                    v = (v / step).round() * step;
                }
                let v = v.clamp(min, max);
                if (v - *value).abs() > f32::EPSILON {
                    *value = v;
                    changed = true;
                }
            }
            if !self.input.down {
                *self.active = None;
            }
        }
        // La rueda no cambia el valor: al recorrer la página, cada deslizador que pasaba por
        // debajo del puntero se movía solo. Para ajustar fino están las flechas del teclado.
        let t = if changed { ((*value - min) / span).clamp(0.0, 1.0) } else { t };
        paint_slider(self.p, self.pal, track, t, if dragging || hover { 9.0 } else { 8.0 });
        if changed {
            self.changed = true;
        }
        changed
    }

    /// Control segmentado. Si no entran todas las opciones se reparte en filas.
    /// Devuelve el alto usado.
    pub fn segmented(&mut self, r: Rect, options: &[&str], selected: &mut usize) -> f32 {
        if options.is_empty() {
            return 0.0;
        }
        let pad = 3.0;
        let h = 30.0;
        // Ancho natural de cada opción.
        let widths: Vec<f32> = options.iter().map(|o| self.p.measure(o, 12.5, Weight::Regular) + 22.0).collect();
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut acc = 0.0;
        for (i, w) in widths.iter().enumerate() {
            if acc + w > r.w - 2.0 * pad
                && let Some(last) = rows.last()
                && !last.is_empty()
            {
                rows.push(Vec::new());
                acc = 0.0;
            }
            acc += w;
            if let Some(last) = rows.last_mut() {
                last.push(i);
            }
        }
        let total_h = rows.len() as f32 * h + 2.0 * pad;
        let bg = Rect::new(r.x, r.y, r.w, total_h);
        self.p.fill_rrect(bg, 9.0, self.pal.fg.with_alpha(0.07));
        for (ri, row) in rows.iter().enumerate() {
            let natural: f32 = row.iter().map(|&i| widths[i]).sum();
            let extra = ((r.w - 2.0 * pad) - natural).max(0.0) / row.len() as f32;
            let mut x = r.x + pad;
            for &i in row {
                let w = widths[i] + extra;
                let cell = Rect::new(x, r.y + pad + ri as f32 * h, w, h);
                let sel = *selected == i;
                note_control("opción", options[i], cell, sel);
                if sel {
                    self.p.shadow(cell.inset(1.0), 7.0, 3.0, Rgba::BLACK.with_alpha(0.18), 1.0);
                    let c = if self.pal.dark { Rgba::rgb8(0x4a, 0x4b, 0x55) } else { Rgba::WHITE };
                    self.p.fill_rrect(cell.inset(1.0), 7.0, c);
                } else if self.input.hover(&cell) {
                    self.p.fill_rrect(cell.inset(1.0), 7.0, self.pal.hover);
                }
                let fg = if sel { self.pal.fg } else { self.pal.fg.with_alpha(0.8) };
                self.p.text_in(options[i], cell.inset_xy(6.0, 0.0), 12.5, Weight::Regular, fg, HAlign::Center);
                if self.input.clicked(&cell) && !sel {
                    *selected = i;
                    self.changed = true;
                }
                x += w;
            }
        }
        total_h
    }

    /// El redondel del color propio: muestra el elegido si no es uno de `colors`, o un «+».
    /// Devuelve true con un clic.
    pub fn own_color(&mut self, r: Rect, colors: &[Rgba], value: Rgba) -> bool {
        let rad = r.w * 0.5;
        let own = !colors.iter().any(|c| c.to_hex() == value.to_hex());
        let hover = self.input.hover(&r.inset(-2.0));
        note_control("color propio", "", r, false);
        if own {
            self.p.fill_circle(r.cx(), r.cy(), rad + 3.0, self.pal.fg.with_alpha(0.7));
            self.p.fill_circle(r.cx(), r.cy(), rad, self.pal.fg.with_alpha(0.28));
            self.p.fill_circle(r.cx(), r.cy(), rad - 1.0, value);
        } else {
            self.p.fill_circle(r.cx(), r.cy(), rad, if hover { self.pal.pressed } else { self.pal.hover });
            self.p.glyph("plus", r.inset(5.0), self.pal.fg.with_alpha(0.8));
        }
        self.input.clicked(&r.inset(-2.0))
    }

    /// Fila de muestras de color. Devuelve true si se eligió una.
    pub fn swatches(&mut self, r: Rect, colors: &[Rgba], value: &mut Rgba) -> bool {
        let d = 22.0;
        let gap = 8.0;
        let mut x = r.right() - (colors.len() as f32) * (d + gap) + gap;
        let mut changed = false;
        for c in colors {
            let cell = Rect::new(x, r.cy() - d * 0.5, d, d);
            let sel = c.to_hex() == value.to_hex();
            note_control("color", &c.to_hex(), cell, sel);
            if sel {
                self.p.fill_circle(cell.cx(), cell.cy(), d * 0.5 + 3.0, self.pal.fg.with_alpha(0.7));
            }
            // Un aro fino: un color parecido al de la fila (blanco sobre blanco, casi negro
            // sobre oscuro) se perdía.
            self.p.fill_circle(cell.cx(), cell.cy(), d * 0.5, self.pal.fg.with_alpha(0.28));
            self.p.fill_circle(cell.cx(), cell.cy(), d * 0.5 - 1.0, *c);
            if self.input.clicked(&cell.inset(-2.0)) {
                *value = *c;
                changed = true;
                self.changed = true;
            }
            x += d + gap;
        }
        changed
    }
}
