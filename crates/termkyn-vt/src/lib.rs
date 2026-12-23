//! Terminal engine: interprets what a program writes and keeps the screen, the history, the
//! commands, the links and the images. It does not draw and knows nothing about windows.

pub mod cell;
pub mod grid;
pub mod image;
pub mod ink;
pub mod keys;
mod pack;
pub mod parser;
pub mod select;
pub mod term;

pub use cell::{Attr, Cell, Color, Extra, Underline};
pub use grid::{Grid, Head, Row};
pub use term::{Command, Event, Term};
