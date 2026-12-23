//! Drawing, configuration and logic of Termkyn (no windows: it depends on neither Wayland nor
//! X11).
//!
//! The drawing and the controls are Dokyn's, so that both apps look the same.

pub mod actions;
pub mod anim;
pub mod app;
pub mod boxes;
pub mod chrome;
pub mod color;
pub mod config;
pub mod desktop;
pub mod effects;
pub mod emoji;
pub mod face;
pub mod field;
pub mod fontdb;
pub mod geom;
pub mod gfx;
pub mod glyphs;
pub mod hints;
pub mod i18n;
pub mod job;
pub mod layout;
pub mod links;
pub mod mask;
pub mod menu;
pub mod palette;
pub mod pane;
pub mod prompt;
pub mod raster;
pub mod settings_ui;
pub mod sheets;
pub mod sketch;
pub mod sysinfo;
pub mod termfont;
pub mod text;
pub mod theme;
pub mod ui;
pub mod view;
pub mod welcome;
pub mod xdg;
pub mod zone;
