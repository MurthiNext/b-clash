use std::collections::BTreeMap;

use eframe::egui::{
    self, Align, Color32, Label, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBody, TableBuilder, TableRow};

use super::theme::Palette;
use crate::i18n;

const MIN_WIDTH: u32 = 40;
const MAX_WIDTH: u32 = 4096;
const COLUMN_GAP: f32 = 10.0;
const CELL_PADDING: f32 = 6.0;
const HEADER_HEIGHT: f32 = 28.0;
pub(super) const ROW_HEIGHT: f32 = 28.0;

pub(super) struct TableColumn {
    label: &'static str,
    width: u32,
    fill: bool,
}

impl TableColumn {
    pub(super) const fn new(label: &'static str, width: u32) -> Self {
        Self {
            label,
            width,
            fill: false,
        }
    }

    pub(super) const fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

pub(super) fn show(
    ui: &mut Ui,
    id: &'static str,
    preferences: &mut BTreeMap<String, Vec<u32>>,
    columns: &[TableColumn],
    colors: Palette,
    sense: Sense,
    add_body: impl FnOnce(TableBody<'_>),
) {
    let scrollbar_width = ui.spacing().scroll.allocated_width();
    let available = (ui.available_width() - scrollbar_width).max(0.0);
    let widths = column_widths(columns, preferences.get(id).map(Vec::as_slice), available);
    let last = widths.len() - 1;
    let content_width = table_width(&widths) + scrollbar_width;
    let mut resized = None;

    ScrollArea::horizontal()
        .id_salt(id)
        .min_scrolled_width(0.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let width = content_width.max(ui.available_width());
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::new(COLUMN_GAP, 2.0);
            ui.visuals_mut().faint_bg_color = colors.surface.lerp_to_gamma(colors.raised, 0.45);

            let header = Rect::from_min_size(ui.cursor().min, egui::vec2(width, HEADER_HEIGHT));
            ui.painter().rect_filled(header, 5, colors.raised);
            let table = widths.iter().fold(
                TableBuilder::new(ui)
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .min_scrolled_height(0.0)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .sense(sense)
                    .striped(true),
                |table, &width| table.column(Column::exact(width as f32)),
            );
            table
                .header(HEADER_HEIGHT, |mut row| {
                    for column in columns {
                        row.col(|ui| {
                            let text = i18n::get(column.label);
                            label(
                                ui,
                                RichText::new(text)
                                    .size(12.0)
                                    .color(colors.secondary)
                                    .strong(),
                                false,
                            )
                            .on_hover_text(text);
                        });
                    }
                })
                .body(add_body);

            let mut x = header.left() - COLUMN_GAP * 0.5;
            for index in 0..last {
                x += widths[index] as f32 + COLUMN_GAP;
                if let Some((left, right)) = resize_handle(
                    ui,
                    id,
                    index,
                    header,
                    x,
                    widths[index],
                    widths[index + 1],
                    colors,
                ) {
                    resized = Some((index, left, right));
                }
            }
        });

    if let Some((index, left, right)) = resized {
        let mut widths = widths;
        widths[index] = left;
        widths[index + 1] = right;
        preferences.insert(id.to_owned(), widths);
        ui.ctx().request_repaint();
    }
}

fn column_widths(columns: &[TableColumn], saved: Option<&[u32]>, available: f32) -> Vec<u32> {
    let mut widths: Vec<_> = columns.iter().map(|column| column.width).collect();
    if let Some(saved) = saved.filter(|saved| !saved.is_empty() && saved.len() <= columns.len()) {
        for (width, &saved) in widths.iter_mut().zip(saved) {
            *width = saved.clamp(MIN_WIDTH, MAX_WIDTH);
        }
    }
    fit_widths(&widths, available, fill_index(columns))
}

fn fill_index(columns: &[TableColumn]) -> usize {
    columns
        .iter()
        .position(|column| column.fill)
        .unwrap_or(columns.len() - 1)
}

fn table_width(widths: &[u32]) -> f32 {
    widths.iter().sum::<u32>() as f32 + column_spacing(widths.len())
}

fn column_spacing(count: usize) -> f32 {
    COLUMN_GAP * count.saturating_sub(1) as f32
}

fn fit_widths(widths: &[u32], available: f32, fill: usize) -> Vec<u32> {
    let budget = (available - column_spacing(widths.len())).max(0.0) as u32;
    let total: u32 = widths.iter().sum();
    let minimum = MIN_WIDTH * widths.len() as u32;
    let mut fitted = widths.to_vec();
    if budget < minimum {
        return fitted;
    }
    if total > budget {
        let room = budget - minimum;
        let flexible = total - minimum;
        for width in &mut fitted {
            *width = MIN_WIDTH + (*width - MIN_WIDTH) * room / flexible;
        }
    } else {
        fitted[fill] = fitted[fill].saturating_add(budget - total);
    }
    let used: u32 = fitted.iter().sum();
    fitted[fill] = fitted[fill].saturating_add(budget.saturating_sub(used));
    fitted
}

fn resize_handle(
    ui: &Ui,
    table_id: &str,
    index: usize,
    header: Rect,
    x: f32,
    left: u32,
    right: u32,
    colors: Palette,
) -> Option<(u32, u32)> {
    let rect = Rect::from_center_size(
        egui::pos2(x, header.center().y),
        egui::vec2(12.0, header.height()),
    );
    let id = ui.make_persistent_id((table_id, "column-resize", index));
    let response = ui.interact(rect, id, Sense::drag());
    let button = egui::PointerButton::Primary;
    let active = response.dragged_by(button);
    let stroke = if active || response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
        Stroke::new(2.0_f32, colors.accent_text)
    } else {
        Stroke::new(1.0_f32, colors.raised.lerp_to_gamma(colors.muted, 0.45))
    };
    ui.painter()
        .vline(x, (header.top() + 7.0)..=(header.bottom() - 7.0), stroke);

    let pointer = response.interact_pointer_pos();
    if response.drag_started_by(button)
        && let (Some(pointer), Some(delta)) = (pointer, response.total_drag_delta())
    {
        ui.data_mut(|data| data.insert_temp(id, (left, right, pointer.x - delta.x)));
    }
    let start = if response.drag_stopped_by(button) {
        ui.data_mut(|data| data.remove_temp::<(u32, u32, f32)>(id))
    } else if active {
        ui.data(|data| data.get_temp::<(u32, u32, f32)>(id))
    } else {
        None
    };
    let (start_left, start_right, start_x) = start?;
    let (new_left, new_right) = resized_pair(start_left, start_right, pointer?.x - start_x);
    (new_left != left).then_some((new_left, new_right))
}

fn resized_pair(left: u32, right: u32, delta: f32) -> (u32, u32) {
    let total = left + right;
    let left = (left as f32 + delta)
        .round()
        .clamp(MIN_WIDTH as f32, total.saturating_sub(MIN_WIDTH) as f32) as u32;
    (left, total - left)
}

pub(super) fn cell(row: &mut TableRow<'_, '_>, text: &str, color: Color32) {
    let display = if text.is_empty() { "—" } else { text };
    row.col(|ui| {
        label(ui, RichText::new(display).size(13.0).color(color), false).on_hover_text(display);
    });
}

pub(super) fn label(
    ui: &mut Ui,
    text: impl Into<egui::WidgetText>,
    selectable: bool,
) -> egui::Response {
    ui.add_space(CELL_PADDING);
    ui.add(
        Label::new(text)
            .truncate()
            .selectable(selectable)
            .show_tooltip_when_elided(false),
    )
}
