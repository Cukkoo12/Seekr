//! Seekr's look: a calm cool-slate canvas, crisp paper cards, ink-blue text, the logo's blue as
//! the single accent, Segoe UI for the interface and Georgia for quoted passages.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect, RichText, Shadow,
    Stroke, StrokeKind, TextStyle, Theme, pos2, vec2,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub ink3: Color32,
    pub rule: Color32,
    pub rule_strong: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub focus_ring: Color32,
    pub mark: Color32,
    pub ok: Color32,
    pub ok_soft: Color32,
    pub warn: Color32,
}

pub fn palette(dark: bool) -> Palette {
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    if dark {
        Palette {
            dark: true,
            bg: c(0x0D, 0x11, 0x17),
            surface: c(0x15, 0x1B, 0x23),
            surface_alt: c(0x19, 0x20, 0x2A),
            hover: c(0x1B, 0x23, 0x2E),
            selected: c(0x16, 0x21, 0x31),
            ink: c(0xEC, 0xF0, 0xF5),
            ink2: c(0x9C, 0xA8, 0xB8),
            ink3: c(0x6C, 0x78, 0x89),
            rule: c(0x23, 0x2B, 0x36),
            rule_strong: c(0x32, 0x3D, 0x4D),
            accent: c(0x5E, 0xA2, 0xFF),
            accent_soft: Color32::from_rgba_unmultiplied(94, 162, 255, 34),
            focus_ring: Color32::from_rgba_unmultiplied(94, 162, 255, 58),
            mark: Color32::from_rgba_unmultiplied(36, 184, 198, 62),
            ok: c(0x3F, 0xB9, 0x80),
            ok_soft: Color32::from_rgba_unmultiplied(63, 185, 128, 34),
            warn: c(0xE0, 0xA8, 0x4F),
        }
    } else {
        Palette {
            dark: false,
            bg: c(0xF3, 0xF5, 0xF8),
            surface: c(0xFF, 0xFF, 0xFF),
            surface_alt: c(0xF7, 0xF9, 0xFC),
            hover: c(0xFA, 0xFB, 0xFD),
            selected: c(0xF0, 0xF5, 0xFE),
            ink: c(0x14, 0x1B, 0x26),
            ink2: c(0x52, 0x60, 0x71),
            ink3: c(0x7F, 0x8B, 0x99),
            rule: c(0xE2, 0xE7, 0xEE),
            rule_strong: c(0xCC, 0xD4, 0xDF),
            accent: c(0x1B, 0x5E, 0xD4),
            accent_soft: Color32::from_rgba_unmultiplied(27, 94, 212, 22),
            focus_ring: Color32::from_rgba_unmultiplied(27, 94, 212, 42),
            mark: Color32::from_rgba_unmultiplied(16, 168, 192, 54),
            ok: c(0x1A, 0x8C, 0x5B),
            ok_soft: Color32::from_rgba_unmultiplied(26, 140, 91, 24),
            warn: c(0xB9, 0x77, 0x14),
        }
    }
}

pub fn pal(ctx: &egui::Context) -> Palette {
    palette(ctx.theme() == Theme::Dark)
}

/// Muted badge colors (foreground, soft background) for a file extension.
pub fn ext_badge_colors(ext: &str, dark: bool) -> (Color32, Color32) {
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    let a = |r, g, b, al| Color32::from_rgba_unmultiplied(r, g, b, al);
    match ext {
        "pdf" => if dark { (c(0xF2, 0x8B, 0x82), a(242, 139, 130, 34)) } else { (c(0xB3, 0x3A, 0x30), a(179, 58, 48, 22)) },
        "docx" | "rtf" => if dark { (c(0x7B, 0xB3, 0xFF), a(123, 179, 255, 34)) } else { (c(0x1D, 0x5A, 0xB8), a(29, 90, 184, 22)) },
        "html" | "htm" | "json" | "csv" => {
            if dark { (c(0x52, 0xC7, 0xB8), a(82, 199, 184, 32)) } else { (c(0x12, 0x74, 0x6E), a(18, 116, 110, 22)) }
        }
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "webp" => {
            if dark { (c(0xC2, 0x9F, 0xF5), a(194, 159, 245, 34)) } else { (c(0x6D, 0x42, 0xA8), a(109, 66, 168, 20)) }
        }
        _ => if dark { (c(0x9C, 0xA8, 0xB8), a(156, 168, 184, 30)) } else { (c(0x4F, 0x5D, 0x6E), a(79, 93, 110, 20)) },
    }
}

pub fn strong_family() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn reading_family() -> FontFamily {
    FontFamily::Name("reading".into())
}

fn windows_fonts_dir() -> std::path::PathBuf {
    std::env::var_os("WINDIR")
        .map(|d| std::path::PathBuf::from(d).join("Fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"))
}

fn load(fonts: &mut FontDefinitions, key: &str, file: &str) -> bool {
    let path = windows_fonts_dir().join(file);
    match std::fs::read(path) {
        Ok(bytes) => {
            fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
            true
        }
        Err(_) => false,
    }
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let ui = load(&mut fonts, "segoe", "segoeui.ttf");
    let semi = load(&mut fonts, "segoe-semi", "seguisb.ttf");
    let serif = load(&mut fonts, "georgia", "georgia.ttf");
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |first: &[&str]| {
        let mut v: Vec<String> = first.iter().map(|s| s.to_string()).collect();
        v.extend(base.iter().cloned());
        v
    };
    if ui {
        fonts.families.insert(FontFamily::Proportional, with(&["segoe"]));
    }
    fonts.families.insert(
        strong_family(),
        if semi { with(&["segoe-semi"]) } else { with(if ui { &["segoe"] } else { &[] }) },
    );
    fonts.families.insert(
        reading_family(),
        if serif { with(&["georgia"]) } else { with(if ui { &["segoe"] } else { &[] }) },
    );
    ctx.set_fonts(fonts);

    for theme in [Theme::Light, Theme::Dark] {
        let p = palette(theme == Theme::Dark);
        let mut v = if theme == Theme::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.surface;
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.surface_alt;
        v.window_stroke = Stroke::new(1.0, p.rule);
        v.window_shadow = Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(if p.dark { 90 } else { 22 }) };
        v.popup_shadow = Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(if p.dark { 80 } else { 18 }) };
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(8);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 65);
        v.selection.stroke = Stroke::new(1.0, p.accent);
        v.override_text_color = Some(p.ink);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, p.rule);
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
        for (state, fill, stroke) in [
            (&mut w.inactive, p.surface, p.rule_strong),
            (&mut w.hovered, p.surface_alt, p.accent),
            (&mut w.active, p.selected, p.accent),
        ] {
            state.weak_bg_fill = fill;
            state.bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, stroke);
            state.fg_stroke = Stroke::new(1.0, p.ink);
            state.corner_radius = CornerRadius::same(8);
        }
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.scroll.floating = true;
        s.text_styles.insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(13.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
    });
}

pub fn sheet_frame(ctx: &egui::Context) -> egui::Frame {
    let p = pal(ctx);
    egui::Frame::NONE
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.rule))
        .corner_radius(CornerRadius::same(14))
        .shadow(Shadow {
            offset: [0, 12],
            blur: 36,
            spread: 0,
            color: Color32::from_black_alpha(if p.dark { 115 } else { 28 }),
        })
        .inner_margin(Margin::same(24))
}

pub fn inset_card(p: &Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0, p.rule))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 11))
}

pub fn card_shadow(dark: bool) -> Shadow {
    Shadow {
        offset: [0, 1],
        blur: 4,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 42 } else { 10 }),
    }
}

/// Small bordered keyboard shortcut cap (e.g. `Esc`, `Ctrl+,`, `↵`).
pub fn keycap(ui: &mut egui::Ui, label: &str, p: &Palette) {
    egui::Frame::NONE
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.rule_strong))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).font(FontId::new(11.0, strong_family())).color(p.ink2));
        });
}

/// Crisp vector magnifying glass drawn at `center`.
pub fn draw_search_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.34;
    let c = center + vec2(-size * 0.08, -size * 0.08);
    let s = Stroke::new((size * 0.11).clamp(1.3, 2.0), color);
    painter.circle_stroke(c, r, s);
    let dir = vec2(0.707, 0.707);
    painter.line_segment([c + dir * (r * 0.96), c + dir * (r + size * 0.30)], s);
}

/// Crisp vector close/clear `×` icon.
pub fn draw_clear_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let h = size * 0.32;
    let s = Stroke::new(1.6, color);
    painter.line_segment([center + vec2(-h, -h), center + vec2(h, h)], s);
    painter.line_segment([center + vec2(h, -h), center + vec2(-h, h)], s);
}

/// Crisp vector folder icon.
pub fn draw_folder_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let w = size * 0.86;
    let h = size * 0.66;
    let left = center.x - w * 0.5;
    let top = center.y - h * 0.46;
    let s = Stroke::new(1.4, color);
    let tab_w = w * 0.40;
    let tab_h = h * 0.22;
    let body = Rect::from_min_max(pos2(left, top + tab_h), pos2(left + w, top + h));
    painter.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Middle);
    painter.line_segment([pos2(left, top + tab_h), pos2(left, top + 1.0)], s);
    painter.line_segment([pos2(left, top + 1.0), pos2(left + tab_w * 0.78, top + 1.0)], s);
    painter.line_segment([pos2(left + tab_w * 0.78, top + 1.0), pos2(left + tab_w, top + tab_h)], s);
}

/// Crisp vector settings gear icon (outer ring + teeth + hub).
pub fn draw_gear_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = Stroke::new(1.4, color);
    let r_inner = size * 0.16;
    let r_mid = size * 0.31;
    let r_outer = size * 0.42;
    painter.circle_stroke(center, r_inner, s);
    painter.circle_stroke(center, r_mid, s);
    for k in 0..8 {
        let ang = k as f32 * std::f32::consts::FRAC_PI_4;
        let d = vec2(ang.cos(), ang.sin());
        painter.line_segment([center + d * r_mid, center + d * r_outer], s);
    }
}

/// Crisp vector sparkles/semantic icon (4-point star).
pub fn draw_sparkle_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.42;
    let k = size * 0.13;
    let pts = vec![
        center + vec2(0.0, -r),
        center + vec2(k, -k),
        center + vec2(r, 0.0),
        center + vec2(k, k),
        center + vec2(0.0, r),
        center + vec2(-k, k),
        center + vec2(-r, 0.0),
        center + vec2(-k, -k),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Crisp vector return/enter arrow icon (avoids missing `↵` glyphs in Segoe UI).
pub fn draw_enter_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = Stroke::new(1.4, color);
    let x_r = center.x + size * 0.34;
    let x_l = center.x - size * 0.32;
    let y_t = center.y - size * 0.24;
    let y_b = center.y + size * 0.14;
    painter.line_segment([pos2(x_r, y_t), pos2(x_r, y_b)], s);
    painter.line_segment([pos2(x_r, y_b), pos2(x_l, y_b)], s);
    painter.line_segment([pos2(x_l, y_b), pos2(x_l + size * 0.22, y_b - size * 0.19)], s);
    painter.line_segment([pos2(x_l, y_b), pos2(x_l + size * 0.22, y_b + size * 0.19)], s);
}

/// Small bordered keyboard shortcut cap containing a drawn icon.
pub fn keycap_icon(
    ui: &mut egui::Ui,
    p: &Palette,
    draw: impl FnOnce(&egui::Painter, Pos2, f32, Color32),
) {
    egui::Frame::NONE
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.rule_strong))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(13.0, 13.0), egui::Sense::hover());
            draw(ui.painter(), r.center(), 12.0, p.ink2);
        });
}

/// Crisp vector document icon.
pub fn draw_doc_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let w = size * 0.68;
    let h = size * 0.84;
    let r = Rect::from_center_size(center, vec2(w, h));
    let s = Stroke::new(1.35, color);
    painter.rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Middle);
    for dy in [-0.18, 0.02, 0.22] {
        let y = center.y + h * dy;
        let right = if dy > 0.1 { r.right() - w * 0.34 } else { r.right() - w * 0.22 };
        painter.line_segment([pos2(r.left() + w * 0.22, y), pos2(right, y)], s);
    }
}
