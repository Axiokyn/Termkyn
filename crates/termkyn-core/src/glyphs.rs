//! The interface's own icons (24×24 SVG strokes) with a cache by size and color.

use crate::color::Rgba;
use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{Pixmap, Transform};

fn body(name: &str) -> Option<&'static str> {
    Some(match name {
        "search" => r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21"/>"#,
        "power" => r#"<path d="M12 3v8"/><path d="M6.4 6.6a8 8 0 1 0 11.2 0"/>"#,
        "restart" => r#"<path d="M20 12a8 8 0 1 1-2.4-5.7"/><path d="M20 4v5h-5"/>"#,
        "settings" => {
            r#"<circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="7"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9L7 7M17 17l2.1 2.1M4.9 19.1L7 17M17 7l2.1-2.1"/>"#
        }
        "chevron-right" => r#"<path d="M9 5l7 7-7 7"/>"#,
        "chevron-left" => r#"<path d="M15 5l-7 7 7 7"/>"#,
        "chevron-up" => r#"<path d="M5 15l7-7 7 7"/>"#,
        "chevron-down" => r#"<path d="M5 9l7 7 7-7"/>"#,
        "trash" => {
            r#"<path d="M4 7h16"/><path d="M9 7V4h6v3"/><path d="M6 7l1 13h10l1-13"/><path d="M10 11v5M14 11v5"/>"#
        }
        "user" => r#"<circle cx="12" cy="7.5" r="4"/><path d="M4.5 20.5a7.5 7.5 0 0 1 15 0"/>"#,
        "branch" => {
            r#"<circle cx="6.5" cy="5.5" r="2.5"/><circle cx="6.5" cy="18.5" r="2.5"/><circle cx="17.5" cy="7.5" r="2.5"/><path d="M6.5 8v8M17.5 10c0 4-5 4.5-10.8 6"/>"#
        }
        "home" => r#"<path d="M3 11l9-8 9 8"/><path d="M5 10v10h5v-6h4v6h5V10"/>"#,
        "folder" => {
            r#"<path d="M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2h8.5A1.5 1.5 0 0 1 21 8.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z"/>"#
        }
        "download" => r#"<path d="M12 4v11"/><path d="M7 10l5 5 5-5"/><path d="M5 20h14"/>"#,
        "refresh" => {
            r#"<path d="M4.5 10a8 8 0 0 1 14-3.2L20 8.5"/><path d="M20 4v4.5h-4.5"/><path d="M19.5 14a8 8 0 0 1-14 3.2L4 15.5"/><path d="M4 20v-4.5h4.5"/>"#
        }
        "upload" => r#"<path d="M12 15V4"/><path d="M7 9l5-5 5 5"/><path d="M5 20h14"/>"#,
        "hammer" => {
            r#"<path d="M13.5 10.5L5.2 18.8a1.7 1.7 0 0 1-2.4-2.4l8.3-8.3"/><path d="M9.5 6.5L12 4h4l5.5 5.5-3.3 3.3-2.7-1L13 9.5z"/>"#
        }
        "copy" => {
            r#"<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>"#
        }
        "bell" => r#"<path d="M6 16v-5.5a6 6 0 0 1 12 0V16l1.5 2h-15z"/><path d="M10 21h4"/>"#,
        "bell-off" => {
            r#"<path d="M6 16v-5.5a6 6 0 0 1 12 0V16l1.5 2h-15z"/><path d="M10 21h4"/><path d="M4 4l16 16"/>"#
        }
        "image" => {
            r#"<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="M21 16l-5-5-9 9"/>"#
        }
        "document" => r#"<path d="M6 3h8l4 4v14H6z"/><path d="M14 3v4h4"/><path d="M9 12h6M9 16h6"/>"#,
        "desktop" => r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>"#,
        "star" => r#"<path d="M12 3l2.8 5.7 6.2.9-4.5 4.4 1 6.2-5.5-2.9-5.5 2.9 1-6.2L3 9.6l6.2-.9z"/>"#,
        "close" => r#"<path d="M6 6l12 12M18 6L6 18"/>"#,
        "plus" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "minus" => r#"<path d="M5 12h14"/>"#,
        "check" => r#"<path d="M5 12.5l4.5 4.5L19 7"/>"#,
        "resize" => r#"<path d="M14 4h6v6M10 20H4v-6"/><path d="M19.5 4.5l-6 6M4.5 19.5l6-6"/>"#,
        "window" => r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 9h18"/>"#,
        "palette" => {
            r#"<path d="M12 3a9 9 0 1 0 0 18c1.5 0 2-1 2-2s-1-1.5-1-2.5 1-1.5 2-1.5h2a4 4 0 0 0 4-4c0-4.4-4-8-9-8z"/><circle cx="7.5" cy="11" r="1.2"/><circle cx="10" cy="7" r="1.2"/><circle cx="15" cy="7.5" r="1.2"/>"#
        }
        "sparkles" => r#"<path d="M12 3l2 6 6 2-6 2-2 6-2-6-6-2 6-2z"/><path d="M19 3v4M17 5h4"/>"#,
        "menu" => r#"<path d="M4 6h16M4 12h16M4 18h10"/>"#,
        "info" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6"/><circle cx="12" cy="7.5" r=".6" fill="C"/>"#,
        "help" => {
            r#"<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 0 1 5 .5c0 1.5-2.5 2-2.5 3.5"/><circle cx="12" cy="17" r=".6" fill="C"/>"#
        }
        "code" => r#"<path d="M8 7l-5 5 5 5M16 7l5 5-5 5"/>"#,
        "globe" => r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>"#,
        "eye" => r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#,
        "bolt" => r#"<path d="M13 2L4 14h7l-1 8 9-12h-7z"/>"#,
        "mouse" => r#"<rect x="6" y="3" width="12" height="18" rx="6"/><path d="M12 7v4"/>"#,
        "clock" => r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3.5 2"/>"#,
        "play" => {
            r#"<path d="M8 5.6v12.8a1 1 0 0 0 1.5.85l10-6.4a1 1 0 0 0 0-1.7l-10-6.4A1 1 0 0 0 8 5.6z" fill="C"/>"#
        }
        "repeat" => {
            r#"<path d="M4 11V9a3 3 0 0 1 3-3h13"/><path d="M17 3l3 3-3 3"/><path d="M20 13v2a3 3 0 0 1-3 3H4"/><path d="M7 21l-3-3 3-3"/>"#
        }
        "layers" => r#"<path d="M12 3l9 5-9 5-9-5z"/><path d="M3 13l9 5 9-5"/>"#,
        "shield" => r#"<path d="M12 3l7 3v5c0 4.6-2.9 8-7 10-4.1-2-7-5.4-7-10V6z"/>"#,
        "split-right" => {
            r#"<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M12 5v14"/><path d="M16.5 9.5v5M14 12h5"/>"#
        }
        "split-down" => {
            r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 12h18"/><path d="M12 14v4M10 16h4"/>"#
        }
        "paste" => {
            r#"<rect x="5" y="5" width="14" height="16" rx="2"/><rect x="9" y="3" width="6" height="4" rx="1"/><path d="M9 12h6M9 16h4"/>"#
        }
        "select" => {
            r#"<path d="M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3"/><path d="M8 12h8"/>"#
        }
        "copy-out" => {
            r#"<rect x="4" y="4" width="16" height="6" rx="1.5"/><path d="M4 14h9M4 18h6"/><path d="M15 16l3 3 3-3M18 12v7"/>"#
        }
        "link" => {
            r#"<path d="M10 14a4 4 0 0 0 5.7 0l3.1-3.1a4 4 0 0 0-5.7-5.7L12 6.3"/><path d="M14 10a4 4 0 0 0-5.7 0l-3.1 3.1a4 4 0 0 0 5.7 5.7l1.1-1.1"/>"#
        }
        "broom" => {
            r#"<path d="M19 4l-7 8"/><path d="M8.5 10.5l5.5 5c-1 3-3.5 4.5-9 4.5 1.2-1 1.5-2 1.5-3.5 0 0-1.5.5-2.5.2 2.5-1 3.5-3.2 4.5-6.2z"/>"#
        }
        "expand" => r#"<path d="M14 4h6v6M10 20H4v-6"/><path d="M20 4l-7 7M4 20l7-7"/>"#,
        "fullscreen" => r#"<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/>"#,
        "broadcast" => {
            r#"<circle cx="12" cy="12" r="2" fill="C"/><path d="M8 16a5.6 5.6 0 0 1 0-8M16 8a5.6 5.6 0 0 1 0 8"/><path d="M5 19a9.8 9.8 0 0 1 0-14M19 5a9.8 9.8 0 0 1 0 14"/>"#
        }
        "arrow-left" => r#"<path d="M20 12H5M11 6l-6 6 6 6"/>"#,
        "arrow-right" => r#"<path d="M4 12h15M13 6l6 6-6 6"/>"#,
        "arrow-up" => r#"<path d="M12 20V5M6 11l6-6 6 6"/>"#,
        "arrow-down" => r#"<path d="M12 4v15M6 13l6 6 6-6"/>"#,
        "edit" => r#"<path d="M4 20l1-4L16 5l3 3L8 19z"/><path d="M14 7l3 3"/>"#,
        "tab" => r#"<path d="M3 19V8.5A1.5 1.5 0 0 1 4.5 7H11v4h10v8z"/><path d="M14 7h5"/>"#,
        "zoom-in" => r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21M10.5 8v5M8 10.5h5"/>"#,
        "zoom-out" => r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21M8 10.5h5"/>"#,
        "text" => {
            r#"<path d="M3 18L8 6l5 12M4.8 14h6.4"/><path d="M20.5 18v-7M20.5 14.5a3 3 0 1 1-6 0 3 3 0 0 1 6 0z"/>"#
        }
        "terminal" => r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M7 9l3 3-3 3M12.5 15H17"/>"#,
        "server" => {
            r#"<rect x="4" y="4" width="16" height="7" rx="1.5"/><rect x="4" y="13" width="16" height="7" rx="1.5"/><path d="M8 7.5h.1M8 16.5h.1"/>"#
        }
        "cube" => r#"<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z"/><path d="M4 7.5l8 4.5 8-4.5M12 12v9"/>"#,
        "keyboard" => {
            r#"<rect x="2.5" y="6" width="19" height="12" rx="2"/><path d="M6.5 10h.1M10 10h.1M13.5 10h.1M17 10h.1M8 14h8"/>"#
        }
        "cursor" => {
            r#"<path d="M9 4h2.5a1 1 0 0 1 1 1v14a1 1 0 0 0 1 1H16M9 20h2.5a1 1 0 0 0 1-1M16 4h-2.5a1 1 0 0 0-1 1"/>"#
        }
        "warning" => r#"<path d="M12 4l9 16H3z"/><path d="M12 10v4M12 17h.1"/>"#,
        "sliders" => {
            r#"<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>"#
        }
        "dropdown" => {
            r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 12h18"/><path d="M9.5 15l2.5 2.5 2.5-2.5"/>"#
        }
        "history" => r#"<path d="M4 12a8 8 0 1 0 2.6-5.9"/><path d="M4 4v5h5"/><path d="M12 8v4.5l3 1.5"/>"#,
        _ => return None,
    })
}

/// Termkyn's icon (in color, untinted): the Axiokyn family, a dark square with a single mark in
/// amber. The start of a line and what is being typed, with nothing around: a window in outline
/// left them too small to be seen at 16 pixels.
pub const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect x="4" y="4" width="56" height="56" rx="13" fill="#1e2128"/><rect x="4.5" y="4.5" width="55" height="55" rx="12.5" fill="none" stroke="#fff" stroke-opacity=".24"/><path d="M17 20.5l12.5 11.5-12.5 11.5" fill="none" stroke-linecap="round" stroke-linejoin="round" stroke="#ffb13b" stroke-width="6.6"/><path d="M34 43.5h13" fill="none" stroke-linecap="round" stroke-linejoin="round" stroke="#e8eaf0" stroke-width="6.2"/></svg>"##;

/// With the pixels as in `gfx`.
pub fn render_svg(data: &[u8], w: u32, h: u32) -> Option<Pixmap> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let sz = tree.size();
    let (sw, sh) = (sz.width().max(1.0), sz.height().max(1.0));
    let k = (w as f32 / sw).min(h as f32 / sh);
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let tx = (w as f32 - sw * k) * 0.5;
    let ty = (h as f32 - sh * k) * 0.5;
    resvg::render(&tree, Transform::from_row(k, 0.0, 0.0, k, tx, ty), &mut pm.as_mut());
    crate::gfx::swap_red_blue(pm.data_mut());
    Some(pm)
}

pub fn exists(name: &str) -> bool {
    body(name).is_some()
}

fn svg_for(name: &str, color: Rgba, stroke: f32) -> Option<String> {
    let c = color.with_alpha(1.0).to_hex();
    let b = body(name)?.replace("\"C\"", &format!("\"{c}\""));
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="{c}" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round" opacity="{}">{b}</svg>"#,
        color.a.clamp(0.0, 1.0)
    ))
}

#[derive(Default)]
pub struct GlyphCache {
    map: HashMap<(String, u32, [u8; 4]), Option<Rc<Pixmap>>>,
}

impl GlyphCache {
    pub fn get(&mut self, name: &str, px: u32, color: Rgba) -> Option<Rc<Pixmap>> {
        let px = px.clamp(4, 512);
        let key = (name.to_string(), px, color.premul8());
        if let Some(v) = self.map.get(&key) {
            return v.clone();
        }
        // Slightly thicker stroke at small sizes so it doesn't get lost.
        let stroke = if px <= 18 { 2.1 } else { 1.8 };
        let pm = if name == "logo" {
            render_svg(LOGO.as_bytes(), px, px)
        } else {
            svg_for(name, color, stroke).and_then(|s| render_svg(s.as_bytes(), px, px))
        }
        .map(Rc::new);
        if self.map.len() > 600 {
            self.map.clear();
        }
        self.map.insert(key, pm.clone());
        pm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_glyphs_are_valid_svg() {
        let names: Vec<&str> = include_str!("glyphs.rs")
            .lines()
            .take_while(|l| !l.contains("=> return None"))
            .filter_map(|l| l.strip_prefix("        \"")?.split_once("\" =>").map(|(n, _)| n))
            .collect();
        assert!(names.len() > 40);
        // The icons of the actions exist.
        for a in crate::actions::Action::ALL {
            assert!(exists(a.glyph()), "{a:?}");
        }
        let mut c = GlyphCache::default();
        for n in names {
            let pm = c.get(n, 32, Rgba::WHITE);
            assert!(pm.is_some(), "glyph {n} could not be drawn");
            let pm = pm.unwrap();
            assert!(pm.pixels().iter().any(|p| p.alpha() > 0), "glyph {n} is empty");
        }
        assert!(c.get("logo", 64, Rgba::WHITE).is_some());
        assert!(c.get("not-there", 32, Rgba::WHITE).is_none());
    }
}
