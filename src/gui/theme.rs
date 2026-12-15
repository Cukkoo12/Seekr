//! Seekr's look: a quiet cool-grey surface, ink-blue text, the logo's blue as the only accent,
//! Segoe UI for the interface and Georgia for the passages (they are quotations from your files).

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub hover: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub ink3: Color32,
    pub rule: Color32,
    pub accent: Color32,
    pub mark: Color32,
}

pub fn palette(dark: bool) -> Palette {
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    if dark {
        Palette {
            bg: c(0x0F, 0x13, 0x18),
            surface: c(0x17, 0x1C, 0x23),
            hover: c(0x1A, 0x21, 0x2A),
            ink: c(0xE8, 0xEC, 0xF1),
            ink2: c(0x9A, 0xA4, 0xB2),
            ink3: c(0x6B, 0x76, 0x85),
            rule: c(0x25, 0x2C, 0x36),
            accent: c(0x6B, 0xA8, 0xFF),
            mark: Color32::from_rgba_unmultiplied(34, 200, 226, 64),
        }
    } else {
        Palette {
            bg: c(0xF6, 0xF7, 0xF9),
            surface: c(0xFF, 0xFF, 0xFF),
            hover: c(0xEC, 0xEF, 0xF4),
            ink: c(0x18, 0x20, 0x2B),
            ink2: c(0x5A, 0x65, 0x73),
            ink3: c(0x8D, 0x96, 0xA3),
            rule: c(0xE1, 0xE5, 0xEA),
            accent: c(0x1D, 0x5F, 0xD0),
            mark: Color32::from_rgba_unmultiplied(14, 165, 190, 60),
        }
    }
}

pub fn pal(ctx: &egui::Context) -> Palette {
    palette(ctx.theme() == Theme::Dark)
}

pub fn strong_family() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn reading_family() -> FontFamily {
    FontFamily::Name("reading".into())
}

fn load(fonts: &mut FontDefinitions, key: &str, file: &str) -> bool {
    match std::fs::read(format!(r"C:\Windows\Fonts\{file}")) {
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
    fonts.families.insert(strong_family(), if semi { with(&["segoe-semi"]) } else { with(if ui { &["segoe"] } else { &[] }) });
    fonts.families.insert(reading_family(), if serif { with(&["georgia"]) } else { with(if ui { &["segoe"] } else { &[] }) });
    ctx.set_fonts(fonts);

    for theme in [Theme::Light, Theme::Dark] {
        let p = palette(theme == Theme::Dark);
        let mut v = if theme == Theme::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.surface;
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.hover;
        v.window_stroke = Stroke::new(1.0, p.rule);
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow::NONE;
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 70);
        v.selection.stroke = Stroke::new(1.0, p.accent);
        v.override_text_color = Some(p.ink);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, p.rule);
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
        for (state, fill) in [(&mut w.inactive, Color32::TRANSPARENT), (&mut w.hovered, p.hover), (&mut w.active, p.hover)] {
            state.weak_bg_fill = fill;
            state.bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, p.rule);
            state.fg_stroke = Stroke::new(1.0, p.ink);
            state.corner_radius = CornerRadius::same(6);
        }
        w.hovered.bg_stroke = Stroke::new(1.0, p.ink3);
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(14.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.scroll.floating = true;
        s.text_styles.insert(TextStyle::Body, FontId::new(14.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(14.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
    });
}

pub fn sheet_frame(ctx: &egui::Context) -> egui::Frame {
    let p = pal(ctx);
    egui::Frame::NONE
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.rule))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(22))
}
