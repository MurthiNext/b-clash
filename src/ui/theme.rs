use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Frame, Margin, Pos2, Response,
    Sense, Stroke, Ui, Vec2,
};

pub const ACCENT: Color32 = Color32::from_rgb(79, 125, 255);
const ICON_FONT: &str = "lucide";
const DIGIT_FONT: &str = "barlow-digits";
const CARD_RADIUS: u8 = 12;
const CONTROL_RADIUS: u8 = 8;

#[derive(Clone, Copy)]
pub struct Palette {
    pub shell: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub selected: Color32,
    pub blue: Color32,
    pub green: Color32,
    pub orange: Color32,
    pub red: Color32,
}

impl Palette {
    fn themed(dark: bool) -> Self {
        let gray = Color32::from_gray;
        if dark {
            Self {
                shell: gray(10),
                sidebar: gray(23),
                surface: gray(23),
                raised: gray(38),
                line: gray(40),
                text: gray(250),
                muted: gray(161),
                selected: Color32::from_rgb(34, 47, 79),
                blue: Color32::from_rgb(142, 168, 255),
                green: Color32::from_rgb(92, 201, 138),
                orange: Color32::from_rgb(232, 163, 61),
                red: Color32::from_rgb(255, 100, 103),
            }
        } else {
            Self {
                shell: gray(255),
                sidebar: gray(250),
                surface: gray(255),
                raised: gray(245),
                line: gray(229),
                text: gray(10),
                muted: gray(100),
                selected: Color32::from_rgb(233, 239, 255),
                blue: Color32::from_rgb(45, 86, 197),
                green: Color32::from_rgb(32, 122, 76),
                orange: Color32::from_rgb(161, 92, 16),
                red: Color32::from_rgb(191, 25, 35),
            }
        }
    }

    pub fn current(ctx: &egui::Context) -> Self {
        Self::themed(ctx.theme() == egui::Theme::Dark)
    }

    pub fn card(self, padding: i8) -> Frame {
        Frame::new()
            .fill(self.surface)
            .stroke(Stroke::new(1.0_f32, self.line))
            .corner_radius(CARD_RADIUS)
            .inner_margin(Margin::same(padding))
    }
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let colors = Palette::themed(theme == egui::Theme::Dark);
        ctx.style_mut_of(theme, |style| {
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
            style.visuals.selection.stroke = Stroke::new(1.0_f32, colors.blue);
            style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors.line);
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
            style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors.blue);
        });
    }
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
        if active { palette.blue } else { palette.muted },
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

fn button_info(ui: &Ui, response: &Response, label: &str) {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
}
