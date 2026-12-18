//! Dibujo, configuración y lógica de Termkyn (sin ventanas: no depende de Wayland ni de X11).
//!
//! El dibujo y los controles son los de Dokyn, para que las dos apps se vean iguales.

pub mod actions;
pub mod anim;
pub mod app;
pub mod boxes;
pub mod chrome;
pub mod color;
pub mod config;
pub mod desktop;
pub mod emoji;
pub mod face;
pub mod field;
pub mod fontdb;
pub mod geom;
pub mod gfx;
pub mod glyphs;
pub mod i18n;
pub mod layout;
pub mod links;
pub mod menu;
pub mod palette;
pub mod pane;
pub mod raster;
pub mod settings_ui;
pub mod sketch;
pub mod termfont;
pub mod text;
pub mod theme;
pub mod ui;
pub mod view;
pub mod xdg;
