//! Motor de terminal: interpreta lo que escribe un programa y lleva la pantalla, el historial,
//! los comandos, los enlaces y las imágenes. No dibuja ni sabe de ventanas.

pub mod cell;
pub mod grid;
pub mod image;
pub mod keys;
pub mod parser;
pub mod select;
pub mod term;

pub use cell::{Attr, Cell, Color, Extra, Underline};
pub use grid::{Grid, Row};
pub use term::{Command, Event, Term};
