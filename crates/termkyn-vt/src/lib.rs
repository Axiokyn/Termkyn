//! Terminal engine: interprets what a program writes and keeps the screen, the history, the
//! commands, the links and the images. It does not draw and knows nothing about windows.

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
