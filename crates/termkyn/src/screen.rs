//! Lo que comparten Wayland y X11: qué avisan y qué se les puede pedir.

use crate::kbd::Stroke;
use std::os::fd::{BorrowedFd, OwnedFd};
use termkyn_core::app::Pointer;
use termkyn_core::chrome::ResizeEdge;
use termkyn_core::config::Edge;
use termkyn_core::face::WindowState;
use termkyn_core::geom::Rect;
use termkyn_core::view::Area;
use termkyn_vt::keys::{Button, Kind};
use tiny_skia::Pixmap;

pub type WinId = u64;

/// Algo que pasó en una ventana.
#[derive(Debug)]
pub enum Ev {
    /// Tamaño nuevo, escala y estado. Se dibuja aunque no haya cambiado nada.
    Configure(WinId, Conf),
    Key(WinId, Stroke, Kind),
    /// De un método de entrada.
    Commit(WinId, String),
    Compose(WinId, String),
    Motion(WinId, f32, f32),
    Leave(WinId),
    Press(WinId, Button, f32, f32),
    Release(WinId, Button, f32, f32),
    /// En topes de rueda; `exact`: en píxeles.
    Wheel {
        win: WinId,
        dx: f32,
        dy: f32,
        exact: bool,
    },
    Close(WinId),
    /// Llegó lo copiado.
    Paste(WinId, String),
    /// Va a llegar por acá. `files`: son archivos que se soltaron encima.
    Pipe {
        win: WinId,
        fd: OwnedFd,
        files: bool,
    },
    /// Ya se puede volver a dibujar.
    Ready,
    /// Se perdió lo que se veía: hay que mandarlo de nuevo.
    Expose(WinId),
    /// El escritorio prendió o apagó el desenfoque.
    Blur,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conf {
    /// `None`: el que quiera la ventana.
    pub size: Option<(f32, f32)>,
    /// El tamaño ya cuenta la sombra.
    pub whole: bool,
    /// Lo más grande que entra en la pantalla.
    pub bounds: Option<(f32, f32)>,
    pub scale: f32,
    pub state: WindowState,
}

/// Cómo tiene que ser una ventana nueva.
#[derive(Clone, Debug)]
pub struct Spec {
    pub title: String,
    pub kind: Kindw,
    /// Tamaño a lo ancho y a lo alto, sin la sombra; y el mínimo.
    pub size: (f32, f32),
    pub min: (f32, f32),
    /// Permiso para ponerse adelante (viene de quien la abrió).
    pub token: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kindw {
    Window,
    /// Baja desde un borde de la pantalla.
    DropDown {
        edge: Edge,
        w: f32,
        h: f32,
    },
}

/// La forma de la ventana para el escritorio, en puntos lógicos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Todo, con la sombra.
    pub size: (f32, f32),
    /// Sin la sombra.
    pub window: Rect,
    /// Lo que recibe el puntero (`None`: todo).
    pub input: Option<Rect>,
    pub radius: f32,
    /// Pedir que se desenfoque lo de atrás.
    pub blur: bool,
}

pub trait Screen {
    /// Por dónde llegan las novedades.
    fn fd(&self) -> BorrowedFd<'_>;
    /// Manda lo pendiente antes de esperar. `true`: ya hay cosas para atender.
    fn before_wait(&mut self) -> Result<bool, String>;
    fn after_wait(&mut self, readable: bool) -> Result<(), String>;
    /// Cuándo hay que volver aunque no pase nada (repetición de teclas).
    fn deadline(&self) -> Option<f64>;
    fn events(&mut self, now: f64) -> Vec<Ev>;

    fn open(&mut self, id: WinId, spec: &Spec);
    fn close(&mut self, id: WinId);
    fn shape(&mut self, id: WinId, s: Shape);
    /// ¿Se puede dibujar ahora?
    fn ready(&self, id: WinId, now: f64) -> Ready;
    /// Muestra un cuadro. `false`: todavía no hay lugar; hay que insistir.
    fn present(&mut self, id: WinId, pm: &Pixmap, damage: &[Area]) -> bool;

    fn title(&mut self, id: WinId, t: &str);
    fn pointer(&mut self, id: WinId, p: Pointer);
    fn caret(&mut self, id: WinId, r: Rect);
    fn start_move(&mut self, id: WinId);
    fn start_resize(&mut self, id: WinId, e: ResizeEdge);
    fn minimize(&mut self, id: WinId);
    fn maximize(&mut self, id: WinId, on: bool);
    fn fullscreen(&mut self, id: WinId, on: bool);
    /// La trae adelante.
    fn raise(&mut self, id: WinId, token: Option<String>);
    /// Un permiso para que otra aplicación se ponga adelante (al abrir un enlace).
    fn token(&mut self, id: WinId) -> Option<String>;

    fn copy(&mut self, text: String, primary: bool);
    /// Pide lo copiado: llega con `Ev::Paste` o `Ev::Pipe`.
    fn ask(&mut self, id: WinId, primary: bool);
    fn has_blur(&self) -> bool;
    /// ¿Se puede poner pegada a un borde de la pantalla?
    fn has_edges(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ready {
    Now,
    /// A esta hora.
    At(f64),
    /// Cuando avise con `Ev::Ready`.
    Later,
}
