use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Id, Key, Margin, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2,
};

use crate::{i18n, settings::Accent};

use super::{
    theme::Palette,
    widgets::{self, Icon},
};

const PADDING: f32 = 13.0;
const FIELD_WIDTH: f32 = 188.0;
const FIELD_HEIGHT: f32 = 176.0;
const HUE_HEIGHT: f32 = 9.0;
const HUE_GAP: f32 = 12.0;
const FOOTER_GAP: f32 = 14.0;
const FOOTER_HEIGHT: f32 = 24.0;
const FIELD_RADIUS: f32 = 7.0;
const PANEL_RADIUS: u8 = 14;
const MODE_WIDTH: f32 = 54.0;
const COPY_WIDTH: f32 = 22.0;
const CELL_GAP: f32 = 3.0;
const MENU_WIDTH: f32 = 120.0;
const MENU_HEIGHT: f32 = 104.0;
const MENU_ROW: f32 = 32.0;
const MENU_PADDING: f32 = 4.0;
const COPIED_SECONDS: f64 = 1.5;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum PickerMode {
    #[default]
    Hex,
    Rgb,
    Hsv,
}

impl PickerMode {
    const ALL: [Self; 3] = [Self::Hex, Self::Rgb, Self::Hsv];

    fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsv => "HSV",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Hex => Icon::Paint,
            Self::Rgb => Icon::Appearance,
            Self::Hsv => Icon::Swatch,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Hex,
    R,
    G,
    B,
    H,
    S,
    V,
}

impl Field {
    fn key(self) -> usize {
        match self {
            Self::Hex => 0,
            Self::R => 1,
            Self::G => 2,
            Self::B => 3,
            Self::H => 4,
            Self::S => 5,
            Self::V => 6,
        }
    }
}

#[derive(Clone, Default)]
struct PickerState {
    mode: PickerMode,
    editing: Option<Field>,
    edit_text: String,
    select_all: bool,
    copied_at: f64,
    menu_open: bool,
}

pub fn accent(ui: &mut Ui, colors: Palette, label: &str, accent: &mut Accent) {
    let mut color = accent_color(*accent);
    let response = widgets::swatch(ui, label, color, colors);
    let picker = egui::Popup::from_toggle_button_response(&response)
        .id(response.id.with("accent-picker"))
        .gap(6.0)
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .frame(
            egui::Frame::popup(ui.style())
                .fill(colors.surface)
                .stroke(Stroke::new(0.5_f32, colors.panel_line))
                .corner_radius(PANEL_RADIUS)
                .inner_margin(Margin::same(PADDING as i8)),
        );
    let was_open = picker.is_open();
    picker.show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        picker_ui(ui, colors, &mut color, was_open);
    });
    if color != accent_color(*accent) {
        accent.0 = [color.r(), color.g(), color.b()];
    }
    let response = response.on_hover_text(i18n::format(
        "bclash.options.accent_hint",
        &[&String::from(*accent)],
    ));
    egui::Popup::context_menu(&response)
        .id(response.id.with("accent-menu"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .width(120.0)
        .show(|ui| {
            if ui.button(i18n::get("bclash.options.accent_copy")).clicked() {
                ui.ctx().copy_text(String::from(*accent));
                ui.close();
            }
            if ui
                .add_enabled(
                    *accent != Accent::default(),
                    egui::Button::new(i18n::get("bclash.options.accent_reset")),
                )
                .clicked()
            {
                *accent = Accent::default();
                ui.close();
            }
        });
}

fn picker_ui(ui: &mut Ui, colors: Palette, color: &mut Color32, was_open: bool) {
    let state_id = Id::new("b-clash-accent-picker");
    let mut state = ui
        .data(|data| data.get_temp::<PickerState>(state_id))
        .unwrap_or_default();
    if !was_open {
        state.editing = None;
        state.menu_open = false;
    }

    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(
            FIELD_WIDTH,
            FIELD_HEIGHT + HUE_GAP + HUE_HEIGHT + FOOTER_GAP + FOOTER_HEIGHT,
        ),
        Sense::hover(),
    );
    let field = Rect::from_min_size(rect.min, Vec2::new(FIELD_WIDTH, FIELD_HEIGHT));
    let hue_rect = Rect::from_min_size(
        rect.min + Vec2::new(0.0, FIELD_HEIGHT + HUE_GAP),
        Vec2::new(FIELD_WIDTH, HUE_HEIGHT),
    );
    let footer_y = hue_rect.bottom() + FOOTER_GAP;
    let mode_rect = Rect::from_min_size(
        Pos2::new(rect.left(), footer_y),
        Vec2::new(MODE_WIDTH, FOOTER_HEIGHT),
    );
    let copy_rect = Rect::from_min_size(
        Pos2::new(rect.right() - COPY_WIDTH, footer_y),
        Vec2::new(COPY_WIDTH, FOOTER_HEIGHT),
    );
    let hex_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 52.0, footer_y),
        Vec2::new(copy_rect.left() - 4.0 - rect.left() - 52.0, FOOTER_HEIGHT),
    );
    let boxes = channel_boxes(state.mode, hex_rect);

    let field_response = ui.interact(field, ui.id().with("picker-sv"), Sense::click_and_drag());
    let hue_response = ui.interact(
        hue_rect,
        ui.id().with("picker-hue"),
        Sense::click_and_drag(),
    );
    let mode_response = ui
        .interact(mode_rect, ui.id().with("picker-mode"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let copy_response = ui
        .interact(copy_rect, ui.id().with("picker-copy"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    let pointer = ui.ctx().pointer_interact_pos();
    let scroll = ui.input(|input| input.smooth_scroll_delta.y);
    let mut hsb = rgb_to_hsb(*color);

    if let Some(pos) = pointer {
        if field_response.is_pointer_button_down_on() {
            hsb[1] = ((pos.x - field.left()) / field.width()).clamp(0.0, 1.0);
            hsb[2] = 1.0 - ((pos.y - field.top()) / field.height()).clamp(0.0, 1.0);
            *color = hsb_color(hsb);
        } else if hue_response.is_pointer_button_down_on() {
            hsb[0] = ((pos.x - hue_rect.left()) / hue_rect.width()).clamp(0.0, 1.0);
            hsb[1] = hsb[1].max(0.0001);
            hsb[2] = hsb[2].max(0.0001);
            *color = hsb_color(hsb);
        }
    }
    if scroll.abs() > 0.0 {
        let direction = scroll.signum();
        if field_response.hovered() {
            hsb[2] = (hsb[2] + direction * 0.02).clamp(0.0, 1.0);
            *color = hsb_color(hsb);
        } else if hue_response.hovered() {
            hsb[0] = (hsb[0] + direction * 2.0 / 360.0).rem_euclid(1.0);
            hsb[1] = hsb[1].max(0.0001);
            hsb[2] = hsb[2].max(0.0001);
            *color = hsb_color(hsb);
        }
    }

    if state.mode == PickerMode::Hex {
        if state.editing != Some(Field::Hex) {
            let response = ui
                .interact(hex_rect, ui.id().with("picker-hex"), Sense::click())
                .on_hover_cursor(CursorIcon::Text);
            if response.clicked() {
                commit_edit(&mut state, color);
                start_edit(&mut state, Field::Hex, *color);
            }
        }
    } else {
        for (kind, cell) in boxes.iter().copied() {
            if state.editing == Some(kind) {
                continue;
            }
            let response = ui
                .interact(
                    cell,
                    ui.id().with(("picker-cell", kind.key())),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::Text);
            if response.hovered() && scroll.abs() > 0.0 {
                hsb = rgb_to_hsb(*color);
                adjust_channel(kind, scroll.signum(), color, hsb);
            }
            if response.clicked() {
                commit_edit(&mut state, color);
                start_edit(&mut state, kind, *color);
            }
        }
    }

    let hsb = rgb_to_hsb(*color);
    paint_hsv_field(ui, colors, field, hsb[0]);
    paint_hue_field(ui, colors, hue_rect);
    let cursor = Pos2::new(
        field.left() + field.width() * hsb[1],
        field.top() + field.height() * (1.0 - hsb[2]),
    );
    ui.painter().circle_filled(cursor, 7.0, colors.picker_ring);
    ui.painter().circle_filled(cursor, 5.2, *color);
    let handle = Pos2::new(
        hue_rect.left() + hue_rect.width() * hsb[0],
        hue_rect.center().y,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(handle, Vec2::new(10.0, 16.0)),
        5.0,
        colors.picker_ring,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(handle, Vec2::new(6.8, 12.8)),
        3.4,
        hsb_color([hsb[0], 1.0, 1.0]),
    );

    Icon::ChevronDown.paint(
        ui,
        Pos2::new(mode_rect.left() + 7.5, mode_rect.center().y),
        11.0,
        colors.muted,
    );
    ui.painter().text(
        Pos2::new(mode_rect.left() + 16.0, mode_rect.center().y),
        Align2::LEFT_CENTER,
        state.mode.label(),
        FontId::proportional(13.0),
        colors.secondary,
    );
    mode_response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(
            egui::WidgetType::ComboBox,
            ui.is_enabled(),
            state.mode.label(),
        );
        info.current_text_value = Some(state.mode.label().to_owned());
        info
    });
    if mode_response.clicked() {
        state.menu_open = !state.menu_open;
    }

    paint_body(ui, colors, &state, &hex_rect, &boxes, *color, hsb);
    if let Some((rect, kind)) = edit_rect(state.editing, &hex_rect, &boxes) {
        let response = ui.put(
            rect,
            TextEdit::singleline(&mut state.edit_text)
                .id(ui.id().with(("picker-edit", kind.key())))
                .font(FontId::proportional(13.0))
                .text_color(colors.text)
                .horizontal_align(Align::Center)
                .vertical_align(Align::Center)
                .char_limit(if kind == Field::Hex { 6 } else { 3 })
                .margin(Margin::symmetric(2, 2))
                .frame(false)
                .desired_width(rect.width()),
        );
        if state.select_all {
            response.request_focus();
            if let Some(mut edit_state) = TextEdit::load_state(ui.ctx(), response.id) {
                let end = egui::text::CCursor::new(state.edit_text.chars().count());
                edit_state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        end,
                    )));
                edit_state.store(ui.ctx(), response.id);
            }
            state.select_all = false;
        }
        if response.lost_focus()
            || (response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)))
        {
            commit_edit(&mut state, color);
        }
    }

    let now = ui.input(|input| input.time);
    let copied = state.copied_at > 0.0 && now - state.copied_at < COPIED_SECONDS;
    let copy_tint = if copy_response.hovered() {
        colors.text
    } else {
        colors.muted
    };
    if copied {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(
                (COPIED_SECONDS - (now - state.copied_at)).max(0.0),
            ));
        Icon::Check.paint(ui, copy_rect.center(), 11.0, copy_tint);
    } else {
        Icon::Copy.paint(ui, copy_rect.center(), 13.0, copy_tint);
    }
    let copy_response = copy_response.on_hover_text(i18n::get("bclash.options.accent_copy"));
    copy_response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            i18n::get("bclash.options.accent_copy"),
        )
    });
    if copy_response.clicked() {
        ui.ctx().copy_text(hex_text(*color));
        state.copied_at = now;
    }

    let menu_rect = Rect::from_min_size(
        Pos2::new(mode_rect.left(), footer_y - MENU_HEIGHT - 6.0),
        Vec2::new(MENU_WIDTH, MENU_HEIGHT),
    );
    let mut chosen = None;
    if state.menu_open {
        egui::Area::new(ui.id().with("picker-mode-menu"))
            .order(egui::Order::Tooltip)
            .fixed_pos(menu_rect.min)
            .show(ui.ctx(), |ui| {
                let (rect, _) = ui.allocate_exact_size(menu_rect.size(), Sense::hover());
                ui.painter().add(
                    egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 12,
                        spread: 0,
                        color: Color32::from_black_alpha(70),
                    }
                    .as_shape(rect, PANEL_RADIUS),
                );
                ui.painter().rect(
                    rect,
                    PANEL_RADIUS,
                    colors.menu,
                    Stroke::new(0.5_f32, colors.panel_line),
                    StrokeKind::Inside,
                );
                for (index, mode) in PickerMode::ALL.into_iter().enumerate() {
                    let row = Rect::from_min_size(
                        rect.min + Vec2::new(0.0, MENU_PADDING + MENU_ROW * index as f32),
                        Vec2::new(MENU_WIDTH, MENU_ROW),
                    );
                    let response = ui.interact(
                        row,
                        ui.id().with(("picker-mode-row", index)),
                        Sense::click(),
                    );
                    if response.hovered() {
                        ui.painter().rect_filled(
                            Rect::from_min_max(
                                row.min + Vec2::new(6.0, 2.0),
                                row.max - Vec2::new(6.0, 2.0),
                            ),
                            10.0,
                            colors.overlay.gamma_multiply(14.0 / 255.0),
                        );
                    }
                    mode.icon().paint(
                        ui,
                        Pos2::new(row.left() + 22.0, row.center().y),
                        11.0,
                        colors.muted,
                    );
                    ui.painter().text(
                        Pos2::new(row.left() + 38.0, row.center().y),
                        Align2::LEFT_CENTER,
                        mode.label(),
                        FontId::proportional(13.0),
                        colors.text,
                    );
                    if state.mode == mode {
                        Icon::Check.paint(
                            ui,
                            Pos2::new(row.right() - 20.0, row.center().y),
                            9.5,
                            colors.accent_text,
                        );
                    }
                    if response.clicked() {
                        chosen = Some(mode);
                    }
                }
            });
    }
    if let Some(mode) = chosen {
        commit_edit(&mut state, color);
        state.mode = mode;
        state.menu_open = false;
    }

    if ui.input(|input| input.pointer.any_click())
        && let Some(pos) = ui.ctx().pointer_interact_pos()
    {
        let in_menu = state.menu_open && menu_rect.contains(pos);
        if !in_menu {
            if rect.expand(PADDING + 1.0).contains(pos) {
                if !mode_rect.contains(pos) {
                    state.menu_open = false;
                }
            } else if was_open {
                commit_edit(&mut state, color);
                ui.close();
            }
        }
    }

    ui.data_mut(|data| data.insert_temp(state_id, state));
}

fn paint_hsv_field(ui: &Ui, colors: Palette, rect: Rect, hue: f32) {
    let hue_color = hsb_color([hue, 1.0, 1.0]);
    let [hr, hg, hb] = [
        hue_color.r() as f32 / 255.0,
        hue_color.g() as f32 / 255.0,
        hue_color.b() as f32 / 255.0,
    ];
    let columns = 32;
    let rows = 30;
    let mut mesh = egui::Mesh::default();
    for y in 0..=rows {
        for x in 0..=columns {
            let saturation = x as f32 / columns as f32;
            let value = 1.0 - y as f32 / rows as f32;
            let white = 1.0 - saturation;
            let tint =
                |channel: f32| (255.0 * value * (white + saturation * channel)).round() as u8;
            mesh.colored_vertex(
                Pos2::new(
                    rect.left() + rect.width() * saturation,
                    rect.top() + rect.height() * (y as f32 / rows as f32),
                ),
                Color32::from_rgb(tint(hr), tint(hg), tint(hb)),
            );
        }
    }
    for y in 0..rows {
        for x in 0..columns {
            let index = y * (columns + 1) + x;
            let below = index + columns + 1;
            mesh.add_triangle(index as u32, index as u32 + 1, below as u32);
            mesh.add_triangle(index as u32 + 1, below as u32 + 1, below as u32);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    mask_corners(ui, rect, FIELD_RADIUS, colors.surface);
    ui.painter().rect_stroke(
        rect,
        FIELD_RADIUS,
        Stroke::new(1.0_f32, colors.line),
        StrokeKind::Inside,
    );
}

fn paint_hue_field(ui: &Ui, colors: Palette, rect: Rect) {
    let steps = 60;
    let mut mesh = egui::Mesh::default();
    for index in 0..=steps {
        let progress = index as f32 / steps as f32;
        let color = hsb_color([progress, 1.0, 1.0]);
        let x = rect.left() + rect.width() * progress;
        mesh.colored_vertex(Pos2::new(x, rect.top()), color);
        mesh.colored_vertex(Pos2::new(x, rect.bottom()), color);
    }
    for index in 0..steps {
        let top = (index * 2) as u32;
        mesh.add_triangle(top, top + 1, top + 2);
        mesh.add_triangle(top + 1, top + 3, top + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    mask_corners(ui, rect, rect.height() * 0.5, colors.surface);
}

fn mask_corners(ui: &Ui, rect: Rect, radius: f32, fill: Color32) {
    let radius = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    if radius <= 0.0 {
        return;
    }
    let steps = (radius * 4.0).ceil() as usize;
    let height = radius / steps as f32;
    let painter = ui.painter();
    for step in 0..steps {
        let distance = step as f32 * height + height * 0.5;
        let inset = radius
            - (radius * radius - (radius - distance).powi(2))
                .max(0.0)
                .sqrt();
        if inset <= 0.0 {
            continue;
        }
        let top = rect.top() + step as f32 * height;
        let bottom = top + height;
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), top),
                Pos2::new(rect.left() + inset, bottom),
            ),
            0.0,
            fill,
        );
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.right() - inset, top),
                Pos2::new(rect.right(), bottom),
            ),
            0.0,
            fill,
        );
        let top = rect.bottom() - (step + 1) as f32 * height;
        let bottom = top + height;
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), top),
                Pos2::new(rect.left() + inset, bottom),
            ),
            0.0,
            fill,
        );
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.right() - inset, top),
                Pos2::new(rect.right(), bottom),
            ),
            0.0,
            fill,
        );
    }
}

fn paint_body(
    ui: &Ui,
    colors: Palette,
    state: &PickerState,
    hex_rect: &Rect,
    boxes: &[(Field, Rect)],
    color: Color32,
    hsb: [f32; 3],
) {
    let painter = ui.painter();
    if state.mode == PickerMode::Hex {
        paint_box(
            painter,
            *hex_rect,
            colors,
            state.editing == Some(Field::Hex),
        );
        let swatch = Rect::from_min_size(hex_rect.min + Vec2::new(7.0, 6.0), Vec2::splat(12.0));
        painter.rect_filled(swatch, 3.0, color);
        if state.editing != Some(Field::Hex) {
            painter.text(
                Rect::from_min_max(
                    Pos2::new(hex_rect.left() + 25.0, hex_rect.top()),
                    Pos2::new(hex_rect.right() - 8.0, hex_rect.bottom()),
                )
                .center(),
                Align2::CENTER_CENTER,
                hex_text(color),
                FontId::proportional(13.0),
                colors.text,
            );
        }
        return;
    }
    for (kind, rect) in boxes {
        paint_box(painter, *rect, colors, state.editing == Some(*kind));
        if state.editing != Some(*kind) {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                channel_text(*kind, color, hsb),
                FontId::proportional(13.0),
                colors.text,
            );
        }
    }
}

fn paint_box(painter: &egui::Painter, rect: Rect, colors: Palette, editing: bool) {
    painter.rect_filled(rect, FIELD_RADIUS, colors.raised);
    if editing {
        painter.rect_stroke(
            rect,
            FIELD_RADIUS,
            Stroke::new(1.0_f32, colors.accent),
            StrokeKind::Inside,
        );
    }
}

fn channel_boxes(mode: PickerMode, hex_rect: Rect) -> Vec<(Field, Rect)> {
    let fields = match mode {
        PickerMode::Hsv => [Field::H, Field::S, Field::V],
        _ => [Field::R, Field::G, Field::B],
    };
    let width = hex_rect.width() / 3.0 - CELL_GAP;
    fields
        .into_iter()
        .enumerate()
        .map(|(index, field)| {
            let left = hex_rect.left() + index as f32 * (width + CELL_GAP);
            (
                field,
                Rect::from_min_size(
                    Pos2::new(left, hex_rect.top()),
                    Vec2::new(width, hex_rect.height()),
                ),
            )
        })
        .collect()
}

fn edit_rect(
    editing: Option<Field>,
    hex_rect: &Rect,
    boxes: &[(Field, Rect)],
) -> Option<(Rect, Field)> {
    match editing? {
        Field::Hex => Some((
            Rect::from_center_size(hex_rect.center(), Vec2::new(hex_rect.width() - 33.0, 22.0)),
            Field::Hex,
        )),
        kind => boxes
            .iter()
            .find(|(field, _)| *field == kind)
            .map(|(field, rect)| {
                (
                    Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 6.0, 22.0)),
                    *field,
                )
            }),
    }
}

fn start_edit(state: &mut PickerState, field: Field, color: Color32) {
    let hsb = rgb_to_hsb(color);
    state.editing = Some(field);
    state.menu_open = false;
    state.select_all = true;
    state.edit_text = match field {
        Field::Hex => hex_text(color).trim_start_matches('#').to_owned(),
        Field::R => color.r().to_string(),
        Field::G => color.g().to_string(),
        Field::B => color.b().to_string(),
        Field::H => (hsb[0] * 360.0).round().to_string(),
        Field::S => (hsb[1] * 100.0).round().to_string(),
        Field::V => (hsb[2] * 100.0).round().to_string(),
    };
}

fn commit_edit(state: &mut PickerState, color: &mut Color32) {
    let Some(field) = state.editing.take() else {
        return;
    };
    let text = state.edit_text.trim();
    if text.is_empty() {
        return;
    }
    if field == Field::Hex {
        let hex = text.strip_prefix('#').unwrap_or(text);
        if (1..=6).contains(&hex.len())
            && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
            && let Ok(value) = u32::from_str_radix(hex, 16)
        {
            *color = Color32::from_rgb(
                ((value >> 16) & 0xFF) as u8,
                ((value >> 8) & 0xFF) as u8,
                (value & 0xFF) as u8,
            );
        }
        return;
    }
    let Ok(value) = text.parse::<f32>() else {
        return;
    };
    let mut hsb = rgb_to_hsb(*color);
    match field {
        Field::R | Field::G | Field::B => {
            let value = value.round().clamp(0.0, 255.0) as u8;
            let [r, g, b] = [color.r(), color.g(), color.b()];
            *color = Color32::from_rgb(
                if field == Field::R { value } else { r },
                if field == Field::G { value } else { g },
                if field == Field::B { value } else { b },
            );
        }
        Field::H => {
            hsb[0] = (value.clamp(0.0, 360.0) / 360.0).rem_euclid(1.0);
            *color = hsb_color(hsb);
        }
        Field::S => {
            hsb[1] = (value.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0);
            *color = hsb_color(hsb);
        }
        Field::V => {
            hsb[2] = (value.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0);
            *color = hsb_color(hsb);
        }
        Field::Hex => {}
    }
}

fn adjust_channel(field: Field, direction: f32, color: &mut Color32, hsb: [f32; 3]) {
    let mut hsb = hsb;
    match field {
        Field::R | Field::G | Field::B => {
            let step = direction * 5.0;
            let [r, g, b] = [color.r() as f32, color.g() as f32, color.b() as f32];
            *color = Color32::from_rgb(
                (if field == Field::R { r + step } else { r }).clamp(0.0, 255.0) as u8,
                (if field == Field::G { g + step } else { g }).clamp(0.0, 255.0) as u8,
                (if field == Field::B { b + step } else { b }).clamp(0.0, 255.0) as u8,
            );
        }
        Field::H => {
            hsb[0] = (hsb[0] + direction * 2.0 / 360.0).rem_euclid(1.0);
            hsb[1] = hsb[1].max(0.0001);
            hsb[2] = hsb[2].max(0.0001);
            *color = hsb_color(hsb);
        }
        Field::S => {
            hsb[1] = (hsb[1] + direction * 0.02).clamp(0.0, 1.0);
            *color = hsb_color(hsb);
        }
        Field::V => {
            hsb[2] = (hsb[2] + direction * 0.02).clamp(0.0, 1.0);
            *color = hsb_color(hsb);
        }
        Field::Hex => {}
    }
}

fn channel_text(field: Field, color: Color32, hsb: [f32; 3]) -> String {
    match field {
        Field::R => color.r().to_string(),
        Field::G => color.g().to_string(),
        Field::B => color.b().to_string(),
        Field::H => (hsb[0] * 360.0).round().to_string(),
        Field::S => (hsb[1] * 100.0).round().to_string(),
        Field::V => (hsb[2] * 100.0).round().to_string(),
        Field::Hex => String::new(),
    }
}

fn hex_text(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

fn accent_color(accent: Accent) -> Color32 {
    let [r, g, b] = accent.0;
    Color32::from_rgb(r, g, b)
}

fn rgb_to_hsb(color: Color32) -> [f32; 3] {
    let r = color.r() as f32 / 255.0;
    let g = color.g() as f32 / 255.0;
    let b = color.b() as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    let saturation = if max <= 0.0 { 0.0 } else { delta / max };
    [hue.rem_euclid(1.0), saturation, max]
}

fn hsb_color(hsb: [f32; 3]) -> Color32 {
    let hue = hsb[0].rem_euclid(1.0) * 6.0;
    let saturation = hsb[1].clamp(0.0, 1.0);
    let value = hsb[2].clamp(0.0, 1.0);
    let sector = hue.floor() as i32;
    let fraction = hue - sector as f32;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let t = value * (1.0 - saturation * (1.0 - fraction));
    let (r, g, b) = match sector.rem_euclid(6) {
        0 => (value, t, p),
        1 => (q, value, p),
        2 => (p, value, t),
        3 => (p, q, value),
        4 => (t, p, value),
        _ => (value, p, q),
    };
    Color32::from_rgb(
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}
