use eframe::egui::{
    self, Align2, Color32, FontId, Key, KeyboardShortcut, Margin, Modifiers, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
};

use super::theme::{CONTROL_RADIUS, ICON_FONT, Palette};
use crate::i18n;

#[derive(Clone, Copy)]
pub enum Icon {
    Proxy = 0xf0e8,
    Rules = 0xf15c,
    Logs = 0xf120,
    Traffic = 0xf201,
    Options = 0xf013,
    Search = 0xf002,
    Folder = 0xf07c,
    External = 0xf35d,
    Download = 0xf019,
    Minimize = 0xf068,
    Window = 0xf2d0,
    Close = 0xf00d,
    Home = 0xf015,
    Appearance = 0xf53f,
    Core = 0xf2db,
    Check = 0xf00c,
    Info = 0xf05a,
    Warning = 0xf071,
    Gauge = 0xf3fd,
}

impl Icon {
    pub fn glyph(self) -> char {
        char::from_u32(self as u32).expect("Invalid icon code point")
    }

    pub fn font(size: f32) -> FontId {
        FontId::new(size, egui::FontFamily::Name(ICON_FONT.into()))
    }

    pub fn paint(self, ui: &Ui, center: Pos2, size: f32, color: Color32) {
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            self.glyph(),
            Self::font(size),
            color,
        );
    }
}

#[derive(Clone, Copy)]
pub enum WindowControl {
    Minimize,
    Maximize,
    Restore,
    Close,
}

pub fn window_button(ui: &mut Ui, control: WindowControl, colors: Palette) -> Response {
    let title = match control {
        WindowControl::Minimize => i18n::get("bclash.window.minimize"),
        WindowControl::Maximize => i18n::get("bclash.window.maximize"),
        WindowControl::Restore => i18n::get("bclash.window.restore"),
        WindowControl::Close => i18n::get("bclash.window.close"),
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    let motion = hover(ui, &response);
    ui.painter().rect_filled(
        rect,
        7,
        colors.overlay.gamma_multiply(16.0 / 255.0 * motion),
    );
    let tint = if matches!(control, WindowControl::Close) {
        colors.red
    } else {
        colors.text
    };
    let tint = colors.secondary.lerp_to_gamma(tint, motion);
    let center = rect.center();
    match control {
        WindowControl::Minimize => Icon::Minimize.paint(ui, center, 11.0, tint),
        WindowControl::Close => Icon::Close.paint(ui, center, 12.0, tint),
        WindowControl::Maximize | WindowControl::Restore => {
            paint_window_outline(ui, center, tint, matches!(control, WindowControl::Restore));
        }
    }
    response.on_hover_text(title)
}

fn paint_window_outline(ui: &Ui, center: Pos2, color: Color32, restore: bool) {
    let painter = ui.painter();
    let scale = ui.pixels_per_point();
    let stroke = Stroke::new((1.2 * scale).round().max(1.0) / scale, color);
    if restore {
        let size = Vec2::splat(7.0);
        let back = Rect::from_center_size(center + Vec2::new(1.5, -1.5), size);
        let front = Rect::from_center_size(center + Vec2::new(-1.5, 1.5), size);
        let clip = painter.clip_rect();
        let split = front.top() - 0.75;
        for visible in [
            clip.with_max_y(split),
            clip.with_min_y(split).with_min_x(front.right() + 0.75),
        ] {
            painter
                .with_clip_rect(visible)
                .rect_stroke(back, 1, stroke, StrokeKind::Inside);
        }
        painter.rect_stroke(front, 1, stroke, StrokeKind::Inside);
    } else {
        let outline = Rect::from_center_size(center, Vec2::splat(9.0));
        painter.rect_stroke(outline, 1, stroke, StrokeKind::Inside);
    }
}

pub fn list_item(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    active: bool,
    colors: Palette,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, label)
    });
    let target = if active {
        1.0
    } else if response.hovered() || response.has_focus() {
        0.48
    } else {
        0.0
    };
    let motion = ui.ctx().animate_value_with_time(response.id, target, 0.14);
    ui.painter()
        .rect_filled(rect, 8, colors.nav_active.gamma_multiply(motion));
    let left = if let Some(icon) = icon {
        icon.paint(
            ui,
            Pos2::new(rect.left() + 16.0, rect.center().y),
            13.0,
            colors.muted.lerp_to_gamma(colors.accent_text, motion),
        );
        rect.left() + 31.0
    } else {
        rect.left() + 12.0
    };
    let color = colors.muted.lerp_to_gamma(colors.text, motion);
    let width = (rect.right() - left - 8.0).max(0.0);
    let mut text =
        egui::text::LayoutJob::simple(label.to_owned(), FontId::proportional(13.5), color, width);
    text.wrap.max_rows = 1;
    text.wrap.break_anywhere = true;
    let text = ui.painter().layout_job(text);
    let truncated = text.elided;
    ui.painter().galley(
        Pos2::new(left, rect.center().y - text.size().y * 0.5),
        text,
        color,
    );
    if truncated {
        response.on_hover_text(label)
    } else {
        response
    }
}

pub const CONTROL_HEIGHT: f32 = 28.0;
pub const SEARCH_WIDTH: f32 = 205.0;

pub fn search(
    ui: &mut Ui,
    colors: Palette,
    query: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let width = width.min(ui.available_width());
    let margin = Margin {
        left: 30,
        right: 8,
        top: 4,
        bottom: 4,
    };
    let response = ui.add(
        TextEdit::singleline(query)
            .hint_text(RichText::new(hint).color(colors.muted))
            .background_color(colors.raised)
            .margin(margin)
            .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
            .desired_width((width - margin.sum().x).max(0.0)),
    );
    Icon::Search.paint(
        ui,
        Pos2::new(response.rect.left() + 15.0, response.rect.center().y),
        11.0,
        colors.muted,
    );
    if !egui::Popup::is_any_open(ui.ctx())
        && ui.input_mut(|input| {
            input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::F))
        })
    {
        response.request_focus();
    }
    response
}

pub struct Select(egui::ComboBox);

impl Select {
    pub fn show_ui<R>(
        self,
        ui: &mut Ui,
        menu: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = CONTROL_HEIGHT;
            self.0.show_ui(ui, menu)
        })
        .inner
    }
}

pub fn select(id: &str, label: impl Into<String>, width: f32, colors: Palette) -> Select {
    Select(
        egui::ComboBox::from_id_salt(id)
            .selected_text(RichText::new(label.into()).color(colors.secondary))
            .width(width)
            .truncate()
            .icon(move |ui, rect, _, open| {
                chevron(ui, rect.center(), open, colors);
            }),
    )
}

pub fn centered_choice(
    ui: &mut Ui,
    label: &str,
    value: &str,
    width: f32,
    colors: Palette,
    menu: impl FnOnce(&mut Ui),
) {
    let width = width.min(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, CONTROL_HEIGHT), Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), label);
        info.current_text_value = Some(value.to_owned());
        info
    });
    let popup = egui::Popup::menu(&response)
        .align(egui::RectAlign::from_align2(Align2::CENTER_CENTER))
        .align_alternatives(&[])
        .width(width)
        .frame(
            egui::Frame::popup(ui.style())
                .inner_margin(Margin::symmetric(5, 4))
                .corner_radius(12),
        );
    let open = popup.is_open();
    let visuals = if open {
        &ui.visuals().widgets.open
    } else {
        ui.style().interact(&response)
    };
    ui.painter().rect(
        rect,
        CONTROL_RADIUS,
        visuals.bg_fill,
        visuals.bg_stroke,
        StrokeKind::Inside,
    );
    ui.painter()
        .with_clip_rect(rect.with_max_x(rect.right() - 22.0))
        .text(
            rect.left_center() + Vec2::new(7.0, 0.0),
            Align2::LEFT_CENTER,
            value,
            FontId::proportional(13.0),
            colors.secondary,
        );
    chevron(ui, rect.right_center() - Vec2::new(11.5, 0.0), open, colors);
    popup.show(menu);
}

fn chevron(ui: &Ui, center: Pos2, open: bool, colors: Palette) {
    let tint = if open { colors.secondary } else { colors.muted };
    let dy = if open { 1.5 } else { -1.5 };
    ui.painter().line(
        vec![
            center + Vec2::new(-3.0, dy),
            center + Vec2::new(0.0, -dy),
            center + Vec2::new(3.0, dy),
        ],
        Stroke::new(1.6_f32, tint),
    );
}

pub fn toggle_row(
    ui: &mut Ui,
    value: &mut bool,
    label: &str,
    height: f32,
    colors: Palette,
) -> Rect {
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    ui.painter().text(
        rect.left_center() + Vec2::new(2.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        colors.text,
    );
    let track = Rect::from_center_size(
        rect.right_center() - Vec2::new(15.0, 0.0),
        Vec2::new(30.0, 18.0),
    );
    let amount = ui.ctx().animate_bool_with_time(response.id, *value, 0.14);
    let fill = colors
        .line
        .lerp_to_gamma(colors.accent, amount)
        .lerp_to_gamma(colors.overlay, 0.08 * hover(ui, &response));
    ui.painter().rect_filled(track, 9, fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            track.expand(2.0),
            11,
            Stroke::new(1.0_f32, colors.accent_text),
            StrokeKind::Outside,
        );
    }
    let x = egui::lerp((track.left() + 9.0)..=(track.right() - 9.0), amount);
    let center = Pos2::new(x, track.center().y);
    ui.painter().circle_filled(
        center + Vec2::new(0.0, 0.5),
        7.2,
        Color32::from_black_alpha(26),
    );
    ui.painter().circle_filled(center, 6.8, Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    rect
}

pub fn swatch(ui: &mut Ui, label: &str, color: Color32, colors: Palette) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(21.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let dot = Rect::from_center_size(rect.center(), Vec2::splat(15.0));
    ui.painter().rect_filled(
        dot.expand(1.5),
        CONTROL_RADIUS,
        colors.nav_active.gamma_multiply(hover(ui, &response)),
    );
    ui.painter().rect_filled(dot, 4, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn caption(ui: &mut Ui, label: &str, colors: Palette) {
    ui.label(RichText::new(label).size(11.0).color(colors.muted));
}

fn hover(ui: &Ui, response: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.14,
    )
}

#[derive(Default)]
pub struct Transition(Option<f64>);

impl Transition {
    pub fn start(&mut self, ctx: &egui::Context) {
        self.0 = Some(ctx.input(|input| input.time));
        ctx.request_repaint();
    }

    pub fn show<R>(&mut self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
        let amount = self.0.map_or(1.0, |start| {
            ((ui.input(|input| input.time) - start) / 0.20).clamp(0.0, 1.0) as f32
        });
        let eased = 1.0 - (1.0 - amount).powi(3);
        if amount < 1.0 {
            ui.ctx().request_repaint();
        } else {
            self.0 = None;
        }
        let rect = ui.available_rect_before_wrap();
        let left = (rect.left() + 9.0 * (1.0 - eased)).min(rect.right());
        ui.scope_builder(UiBuilder::new().max_rect(rect.with_min_x(left)), |ui| {
            ui.multiply_opacity(eased);
            contents(ui)
        })
        .inner
    }
}
