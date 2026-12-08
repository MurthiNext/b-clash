#[cfg(windows)]
mod windows_fonts;

use std::{cell::OnceCell, sync::Arc};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Frame, Margin, Rect, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::settings::{Accent, Theme};

pub const ICON_FONT: &str = "b-clash-solid";
const DIGIT_FONT: &str = "barlow-digits";
const CARD_RADIUS: u8 = 12;
pub const CONTROL_RADIUS: u8 = 5;

#[derive(Clone, Copy)]
pub struct Palette {
    pub panel: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub panel_line: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub muted: Color32,
    pub overlay: Color32,
    pub nav_active: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub green: Color32,
    pub orange: Color32,
    pub red: Color32,
    sheen: Option<Color32>,
}

struct Swatches {
    panel: u32,
    sidebar: u32,
    surface: u32,
    raised: u32,
    line: u32,
    panel_line: u32,
    menu: u32,
    text: u32,
    secondary: u32,
    muted: u32,
    scroll_thumb: u32,
    red: u32,
    nav: u8,
    selection: f32,
    sheen: Option<u32>,
}

impl Swatches {
    fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Plain => Self {
                panel: 0x111111,
                sidebar: 0x171717,
                surface: 0x161616,
                raised: 0x212121,
                line: 0x222222,
                panel_line: 0x282828,
                menu: 0x1A1A1A,
                text: 0xDEDEDE,
                secondary: 0xC8C8C8,
                muted: 0x8C8C8C,
                scroll_thumb: 0x343434,
                red: 0xD66262,
                nav: 16,
                selection: 0.20,
                sheen: None,
            },
            Theme::Dark => Self {
                panel: 0x0A0A0A,
                sidebar: 0x171717,
                surface: 0x171717,
                raised: 0x262626,
                line: 0x222222,
                panel_line: 0x282828,
                menu: 0x171717,
                text: 0xFAFAFA,
                secondary: 0xE5E5E5,
                muted: 0xA1A1A1,
                scroll_thumb: 0x404040,
                red: 0xFF6467,
                nav: 20,
                selection: 0.20,
                sheen: None,
            },
            Theme::Light => Self {
                panel: 0xFFFFFF,
                sidebar: 0xFAFAFA,
                surface: 0xFFFFFF,
                raised: 0xF5F5F5,
                line: 0xEBEBEB,
                panel_line: 0xE5E5E5,
                menu: 0xFFFFFF,
                text: 0x0A0A0A,
                secondary: 0x262626,
                muted: 0x737373,
                scroll_thumb: 0xD4D4D4,
                red: 0xC82833,
                nav: 12,
                selection: 0.14,
                sheen: None,
            },
            Theme::IridiumDark => Self {
                panel: 0x0C0D12,
                sidebar: 0x111318,
                surface: 0x10121A,
                raised: 0x191921,
                line: 0x23252E,
                panel_line: 0x1F1F24,
                menu: 0x11121B,
                text: 0xE2E5ED,
                secondary: 0xD8DBE4,
                muted: 0x969AA6,
                scroll_thumb: 0x31313A,
                red: 0xE86060,
                nav: 22,
                selection: 0.28,
                sheen: None,
            },
            Theme::IridiumLight => Self {
                panel: 0xDFDFDF,
                sidebar: 0xBEBEBE,
                surface: 0xE5E5E5,
                raised: 0xD2D2D2,
                line: 0xD6D6D6,
                panel_line: 0xCCCCCC,
                menu: 0xE9E9E9,
                text: 0x282828,
                secondary: 0x373737,
                muted: 0x646464,
                scroll_thumb: 0xB2B2B2,
                red: 0xAD3232,
                nav: 26,
                selection: 0.18,
                sheen: Some(0xF2F2F2),
            },
        }
    }
}

impl Palette {
    pub fn new(theme: Theme, accent: Accent) -> Self {
        let swatches = Swatches::for_theme(theme);
        let [r, g, b] = accent.0;
        let accent = Color32::from_rgb(r, g, b);
        let surface = rgb(swatches.surface);
        let sidebar = rgb(swatches.sidebar);
        let text = rgb(swatches.text);
        let light = theme.is_light();
        let ink = if light {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        let raised = rgb(swatches.raised);
        let selected = raised.lerp_to_gamma(accent, swatches.selection);
        let panel = rgb(swatches.panel);
        let nav_active = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), swatches.nav);
        let accent_text = contrast_ink(
            accent.lerp_to_gamma(ink, 0.21),
            ink,
            [surface, sidebar, panel, selected],
        );
        Self {
            panel,
            sidebar,
            surface,
            raised,
            line: rgb(swatches.line),
            panel_line: rgb(swatches.panel_line),
            text,
            secondary: rgb(swatches.secondary),
            muted: rgb(swatches.muted),
            overlay: ink,
            nav_active,
            selected,
            accent,
            accent_text,
            green: rgb(if light { 0x207A4C } else { 0x5CC98A }),
            orange: rgb(if light { 0x995910 } else { 0xE8A33D }),
            red: rgb(swatches.red),
            sheen: swatches.sheen.map(rgb),
        }
    }

    pub fn paint_panel(self, ui: &Ui, rect: Rect) {
        let radius = CornerRadius {
            nw: 14,
            sw: 14,
            ..CornerRadius::ZERO
        };
        ui.painter().rect_filled(rect, radius, self.panel);
        if let Some(sheen) = self.sheen {
            let rect = rect.with_min_x(rect.left() + 14.0);
            let end = sheen.lerp_to_gamma(self.accent, 0.09);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), self.panel);
            mesh.colored_vertex(rect.right_top(), end);
            mesh.colored_vertex(rect.left_bottom(), self.panel);
            mesh.colored_vertex(rect.right_bottom(), end);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(2, 1, 3);
            ui.painter().add(egui::Shape::mesh(mesh));
        }
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, self.panel_line),
            StrokeKind::Inside,
        );
    }

    pub fn card(self, padding: i8) -> Frame {
        Frame::new()
            .fill(self.surface)
            .stroke(Stroke::new(1.0_f32, self.line))
            .corner_radius(CARD_RADIUS)
            .inner_margin(Margin::same(padding))
    }
}

fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

fn contrast_ink(color: Color32, ink: Color32, backgrounds: [Color32; 4]) -> Color32 {
    let backgrounds = backgrounds.map(|color| luminance(color) + 0.05);
    for step in 0..=8 {
        let tint = color.lerp_to_gamma(ink, step as f32 / 8.0);
        let l = luminance(tint) + 0.05;
        if backgrounds.iter().all(|&bg| bg.max(l) / bg.min(l) >= 4.5) {
            return tint;
        }
    }
    ink
}

fn luminance(color: Color32) -> f32 {
    let [r, g, b, _] = egui::Rgba::from(color).to_array();
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn init(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

pub fn apply(ctx: &egui::Context, theme: Theme, colors: Palette) {
    let swatches = Swatches::for_theme(theme);
    let (egui_theme, native_theme) = if theme.is_light() {
        (egui::Theme::Light, egui::SystemTheme::Light)
    } else {
        (egui::Theme::Dark, egui::SystemTheme::Dark)
    };
    ctx.set_theme(egui_theme);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(native_theme));
    ctx.style_mut_of(egui_theme, |style| {
        style
            .text_styles
            .insert(egui::TextStyle::Heading, FontId::proportional(18.0));
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(11.0));
        style.animation_time = 0.14;
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(7.0, 3.0);
        style.spacing.interact_size = Vec2::new(22.0, 23.0);
        style.spacing.icon_width = 10.0;
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style.spacing.scroll.bar_width = 4.0;
        style.spacing.scroll.foreground_color = true;
        style.visuals.panel_fill = colors.sidebar;
        style.visuals.window_fill = rgb(swatches.menu);
        style.visuals.window_stroke = Stroke::new(1.0_f32, colors.panel_line);
        style.visuals.window_corner_radius = CornerRadius::same(CARD_RADIUS);
        style.visuals.menu_corner_radius = CornerRadius::same(8);
        style.visuals.widgets.noninteractive.fg_stroke.color = rgb(swatches.scroll_thumb);
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors.line);
        style.visuals.extreme_bg_color = colors.raised;
        style.visuals.faint_bg_color = colors.raised;
        style.visuals.override_text_color = Some(colors.text);
        style.visuals.selection.bg_fill = colors.selected;
        style.visuals.selection.stroke = Stroke::new(1.0_f32, colors.accent_text);
        for widget in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(CONTROL_RADIUS);
            widget.bg_stroke =
                Stroke::new(0.5_f32, colors.raised.lerp_to_gamma(colors.overlay, 0.04));
            widget.fg_stroke = Stroke::new(1.0_f32, colors.secondary);
            widget.bg_fill = colors.raised;
            widget.weak_bg_fill = colors.raised;
            widget.expansion = 0.0;
        }
        for (widget, lift) in [
            (&mut style.visuals.widgets.hovered, 0.055),
            (&mut style.visuals.widgets.active, 0.10),
            (&mut style.visuals.widgets.open, 0.085),
        ] {
            widget.bg_fill = colors.raised.lerp_to_gamma(colors.overlay, lift);
            widget.weak_bg_fill = widget.bg_fill;
            widget.bg_stroke.color = colors.raised.lerp_to_gamma(colors.overlay, lift + 0.04);
            widget.fg_stroke.color = colors.text;
        }
        style.visuals.widgets.active.bg_stroke.color = colors.accent_text;
        style.visuals.popup_shadow.color = Color32::from_black_alpha(70);
    });
}

fn install_fonts(ctx: &egui::Context) {
    let db = OnceCell::new();
    let mut fonts = egui::FontDefinitions::default();
    let families = [
        &["SST", "Segoe UI", "Helvetica Neue", "Noto Sans"][..],
        &[
            "Microsoft YaHei UI",
            "Microsoft YaHei",
            "PingFang SC",
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "WenQuanYi Micro Hei",
            "SimHei",
            "SimSun",
        ][..],
    ];
    for (index, names) in families.into_iter().enumerate() {
        let Some(data) = system_font(&db, names, index) else {
            continue;
        };
        let name = format!("system-{index}");
        fonts.font_data.insert(name.clone(), Arc::new(data));
        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        if index == 0 {
            proportional.insert(0, name);
        } else {
            proportional.push(name.clone());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push(name);
        }
    }
    fonts.font_data.insert(
        ICON_FONT.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/BClashSolid.ttf"
        ))),
    );
    fonts
        .families
        .insert(FontFamily::Name(ICON_FONT.into()), vec![ICON_FONT.into()]);
    fonts.font_data.insert(
        DIGIT_FONT.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/BarlowCondensed-Digits.ttf"
        ))),
    );
    let mut digits = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    digits.insert(0, DIGIT_FONT.into());
    fonts
        .families
        .insert(FontFamily::Name(DIGIT_FONT.into()), digits);
    ctx.set_fonts(fonts);
}

fn system_font(db: &OnceCell<fontdb::Database>, names: &[&str], _slot: usize) -> Option<FontData> {
    use fontdb::{Database, Family, Query};

    #[cfg(windows)]
    if let Some(font) = windows_fonts::cached(_slot) {
        return Some(font);
    }
    let db = db.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    });
    let families: Vec<_> = names.iter().map(|name| Family::Name(name)).collect();
    let face = db.query(&Query {
        families: &families,
        ..Query::default()
    })?;
    #[cfg(windows)]
    if let Some(font) = windows_fonts::load(db, face, _slot) {
        return Some(font);
    }
    db.with_face_data(face, |bytes, index| {
        let mut data = FontData::from_owned(bytes.to_vec());
        data.index = index;
        data
    })
}

pub fn digits(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(FontId::new(size, FontFamily::Name(DIGIT_FONT.into())))
        .color(color)
}

#[cfg(test)]
mod tests {
    #[test]
    fn digit_font_covers_documented_characters() {
        let face = ttf_parser::Face::parse(
            include_bytes!("../../assets/fonts/BarlowCondensed-Digits.ttf"),
            0,
        )
        .expect("invalid digit font");
        for character in include_str!("../../assets/fonts/digits.txt")
            .trim_end()
            .chars()
        {
            assert!(
                face.glyph_index(character).is_some(),
                "missing digit character {character:?}"
            );
        }
    }

    #[test]
    fn digit_font_uses_tabular_figures() {
        let face = ttf_parser::Face::parse(
            include_bytes!("../../assets/fonts/BarlowCondensed-Digits.ttf"),
            0,
        )
        .expect("invalid digit font");
        for character in '0'..='9' {
            let glyph = face.glyph_index(character).expect("missing digit");
            assert_eq!(face.glyph_hor_advance(glyph), Some(475), "{character}");
        }
    }
}
