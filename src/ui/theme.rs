use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response,
    Sense, Stroke, Ui, Vec2,
};

use crate::settings::{Accent, Theme};

const ICON_FONT: &str = "lucide";
const DIGIT_FONT: &str = "barlow-digits";
const CARD_RADIUS: u8 = 12;
const CONTROL_RADIUS: u8 = 8;

#[derive(Clone, Copy)]
pub struct Palette {
    pub shell: Color32,
    pub toolbar: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub green: Color32,
    pub orange: Color32,
    pub red: Color32,
    sheen: Option<Color32>,
}

struct Swatches {
    shell: u32,
    toolbar: u32,
    sidebar: u32,
    surface: u32,
    raised: u32,
    line: u32,
    text: u32,
    muted: u32,
    red: u32,
    selection: f32,
    sheen: Option<u32>,
}

impl Swatches {
    fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Plain => Self {
                shell: 0x141414,
                toolbar: 0x151515,
                sidebar: 0x171717,
                surface: 0x161616,
                raised: 0x212121,
                line: 0x282828,
                text: 0xDEDEDE,
                muted: 0x8C8C8C,
                red: 0xD66262,
                selection: 0.20,
                sheen: None,
            },
            Theme::Dark => Self {
                shell: 0x0A0A0A,
                toolbar: 0x0A0A0A,
                sidebar: 0x171717,
                surface: 0x171717,
                raised: 0x262626,
                line: 0x282828,
                text: 0xFAFAFA,
                muted: 0xA1A1A1,
                red: 0xFF6467,
                selection: 0.20,
                sheen: None,
            },
            Theme::Light => Self {
                shell: 0xFFFFFF,
                toolbar: 0xFFFFFF,
                sidebar: 0xFAFAFA,
                surface: 0xFFFFFF,
                raised: 0xF5F5F5,
                line: 0xE5E5E5,
                text: 0x0A0A0A,
                muted: 0x737373,
                red: 0xC82833,
                selection: 0.14,
                sheen: None,
            },
            Theme::IridiumDark => Self {
                shell: 0x12151E,
                toolbar: 0x0B0D14,
                sidebar: 0x14161C,
                surface: 0x11131B,
                raised: 0x191921,
                line: 0x23252E,
                text: 0xE2E5ED,
                muted: 0x969AA6,
                red: 0xE86060,
                selection: 0.28,
                sheen: Some(0x21263A),
            },
            Theme::IridiumLight => Self {
                shell: 0xDFDFDF,
                toolbar: 0xDFDFDF,
                sidebar: 0xBEBEBE,
                surface: 0xE5E5E5,
                raised: 0xD2D2D2,
                line: 0xCDCDCD,
                text: 0x282828,
                muted: 0x646464,
                red: 0xAD3232,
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
        let accent_text = contrast_ink(
            accent.lerp_to_gamma(ink, 0.21),
            ink,
            [surface, sidebar, selected],
        );
        Self {
            shell: rgb(swatches.shell),
            toolbar: rgb(swatches.toolbar),
            sidebar,
            surface,
            raised,
            line: rgb(swatches.line),
            text,
            muted: rgb(swatches.muted),
            selected,
            accent,
            accent_text,
            green: rgb(if light { 0x207A4C } else { 0x5CC98A }),
            orange: rgb(if light { 0x995910 } else { 0xE8A33D }),
            red: rgb(swatches.red),
            sheen: swatches.sheen.map(rgb),
        }
    }

    pub fn paint_content(self, ui: &Ui, rect: Rect) {
        if let Some(sheen) = self.sheen {
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), self.shell);
            mesh.colored_vertex(rect.right_top(), sheen.lerp_to_gamma(self.accent, 0.09));
            mesh.colored_vertex(rect.left_bottom(), self.shell);
            mesh.colored_vertex(rect.right_bottom(), self.shell);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(2, 1, 3);
            ui.painter().add(egui::Shape::mesh(mesh));
        }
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

fn contrast_ink(color: Color32, ink: Color32, backgrounds: [Color32; 3]) -> Color32 {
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
            .insert(egui::TextStyle::Heading, FontId::proportional(19.0));
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(11.0));
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.spacing.interact_size = Vec2::new(30.0, 30.0);
        style.spacing.scroll.bar_width = 6.0;
        style.visuals.panel_fill = colors.shell;
        style.visuals.window_fill = colors.surface;
        style.visuals.window_stroke = Stroke::new(1.0_f32, colors.line);
        style.visuals.window_corner_radius = CornerRadius::same(CARD_RADIUS);
        style.visuals.menu_corner_radius = CornerRadius::same(CONTROL_RADIUS);
        style.visuals.extreme_bg_color = colors.raised;
        style.visuals.faint_bg_color = colors.raised;
        style.visuals.override_text_color = Some(colors.text);
        style.visuals.selection.bg_fill = colors.selected;
        style.visuals.selection.stroke = Stroke::new(1.0_f32, colors.accent_text);
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors.line);
        style.visuals.widgets.noninteractive.fg_stroke.color = colors.muted;
        for widget in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            widget.corner_radius = CornerRadius::same(CONTROL_RADIUS);
            widget.bg_stroke = Stroke::new(1.0_f32, colors.line);
            widget.fg_stroke = Stroke::new(1.0_f32, colors.text);
            widget.bg_fill = colors.raised;
            widget.weak_bg_fill = colors.raised;
            widget.expansion = 0.0;
        }
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors.muted);
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors.accent_text);
    });
}

fn install_fonts(ctx: &egui::Context) {
    use fontdb::{Database, Family, Query};

    let mut db = Database::new();
    db.load_system_fonts();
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
        let families: Vec<_> = names.iter().map(|name| Family::Name(name)).collect();
        let Some(face) = db.query(&Query {
            families: &families,
            ..Query::default()
        }) else {
            continue;
        };
        let Some(data) = db.with_face_data(face, |bytes, face_index| {
            let mut data = FontData::from_owned(bytes.to_vec());
            data.index = face_index;
            Arc::new(data)
        }) else {
            continue;
        };
        let name = format!("system-{index}");
        fonts.font_data.insert(name.clone(), data);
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
            "../../assets/fonts/lucide-subset.ttf"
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

pub fn digits(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(FontId::new(size, FontFamily::Name(DIGIT_FONT.into())))
        .color(color)
}

#[derive(Clone, Copy)]
pub enum Icon {
    Proxy,
    Rules,
    Logs,
    Traffic,
    Options,
    Search,
    Folder,
    External,
    Download,
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl Icon {
    fn glyph(self) -> char {
        match self {
            Self::Proxy => '\u{e53e}',
            Self::Rules => '\u{e0cc}',
            Self::Logs => '\u{e181}',
            Self::Traffic => '\u{e038}',
            Self::Options => '\u{e154}',
            Self::Search => '\u{e151}',
            Self::Folder => '\u{e247}',
            Self::External => '\u{e0b9}',
            Self::Download => '\u{e0b2}',
            Self::Minimize => '\u{e11c}',
            Self::Maximize => '\u{e167}',
            Self::Restore => '\u{e09e}',
            Self::Close => '\u{e1b2}',
        }
    }

    pub fn paint(self, ui: &Ui, center: Pos2, size: f32, color: Color32) {
        ui.painter().text(
            center,
            egui::Align2::CENTER_CENTER,
            self.glyph(),
            FontId::new(size, FontFamily::Name(ICON_FONT.into())),
            color,
        );
    }
}

pub fn icon_button(ui: &mut Ui, icon: Icon, title: &str, palette: Palette) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    button_info(ui, &response, title);
    let hover = response.hovered() || response.has_focus();
    let close = matches!(icon, Icon::Close) && hover;
    if hover {
        let fill = if close { palette.red } else { palette.raised };
        ui.painter().rect_filled(rect, CONTROL_RADIUS, fill);
    }
    let tint = if close {
        palette.shell
    } else if hover {
        palette.text
    } else {
        palette.muted
    };
    icon.paint(ui, rect.center(), 13.0, tint);
    response.on_hover_text(title)
}

pub fn nav_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    active: bool,
    palette: Palette,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    button_info(ui, &response, label);
    let hover = response.hovered() || response.has_focus();
    let motion = ui
        .ctx()
        .animate_bool_with_time(response.id.with("nav-hover"), hover, 0.12);
    let fill = if active {
        palette.selected
    } else {
        palette.sidebar.lerp_to_gamma(palette.raised, motion)
    };
    if active || motion > 0.0 {
        ui.painter().rect_filled(rect, CONTROL_RADIUS, fill);
    }
    icon.paint(
        ui,
        Pos2::new(rect.left() + 17.0, rect.center().y),
        16.0,
        if active {
            palette.accent_text
        } else {
            palette.muted
        },
    );
    ui.painter().text(
        Pos2::new(rect.left() + 33.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        if active || hover {
            palette.text
        } else {
            palette.muted
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, value: &mut bool, label: &str, palette: Palette) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(34.0, 20.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });
    let amount = ui.ctx().animate_bool_with_time(response.id, *value, 0.12);
    let fill = palette.raised.lerp_to_gamma(palette.accent, amount);
    let border = if response.hovered() || response.has_focus() {
        palette.accent_text
    } else {
        palette.line
    };
    ui.painter().rect(
        rect,
        10.0,
        fill,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), amount);
    let knob = if luminance(fill) < 0.179 {
        Color32::WHITE
    } else {
        rgb(0x262626)
    };
    ui.painter()
        .circle_filled(Pos2::new(x, rect.center().y), 6.0, knob);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn button_info(ui: &Ui, response: &Response, label: &str) {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
}
