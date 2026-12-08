use std::f32::consts::TAU;

use eframe::egui::{
    self, Color32, CursorIcon, Pos2, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
    epaint::Shadow,
};

use crate::{domain::TestProgress, i18n};

use super::{PAGE_MARGIN_BOTTOM, theme::Palette, widgets::Icon};

const SIZE: f32 = 52.0;
const INSET: f32 = 8.0;
const RADIUS: f32 = 14.0;
const RING_RADIUS: f32 = 17.0;
const RING_STROKE: f32 = 2.2;

pub(super) const TOAST_CLEARANCE: f32 = PAGE_MARGIN_BOTTOM + INSET + SIZE + 8.0;

pub(super) fn show(ui: &Ui, colors: Palette, testing: Option<&TestProgress>, right: f32) -> bool {
    let mut clicked = false;
    let bottom = ui.max_rect().bottom() - INSET;
    egui::Area::new(egui::Id::new("proxy-test-button"))
        .fixed_pos(Pos2::new(right - SIZE, bottom - SIZE))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            clicked = button(ui, colors, testing);
        });
    clicked
}

fn button(ui: &mut Ui, colors: Palette, testing: Option<&TestProgress>) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
    let busy = testing.is_some();
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            !busy,
            if busy {
                i18n::get("bclash.test.running")
            } else {
                i18n::get("bclash.test.selected")
            },
        )
    });

    let hovered = response.hovered() && !busy;
    let motion = ui
        .ctx()
        .animate_bool_with_time(response.id.with("hover"), hovered, 0.14);
    let painter = ui.painter();
    painter.add(
        Shadow {
            offset: [0, 3],
            blur: (12.0 + 3.0 * motion).round() as u8,
            spread: 0,
            color: Color32::from_black_alpha((60.0 + 30.0 * motion).round() as u8),
        }
        .as_shape(rect, RADIUS),
    );
    let fill = colors
        .surface
        .lerp_to_gamma(colors.overlay, 0.035 + 0.05 * motion);
    let border = if response.has_focus() {
        colors.accent_text
    } else {
        colors
            .line
            .lerp_to_gamma(colors.overlay, 0.08 + 0.06 * motion)
    };
    painter.rect(
        rect,
        RADIUS,
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    if let Some(testing) = testing {
        paint_progress(ui, rect.center(), colors, testing);
    }
    let tint = if busy {
        colors.muted
    } else {
        colors.secondary.lerp_to_gamma(colors.text, motion)
    };
    Icon::Gauge.paint(ui, rect.center(), 15.0, tint);

    let hint = i18n::get("bclash.test.shortcuts");
    let response = if let Some(testing) = testing {
        let status = if testing.total == 0 {
            i18n::get("bclash.test.running").to_owned()
        } else {
            i18n::format(
                "bclash.test.progress",
                &[&testing.done, &testing.total, &testing.available],
            )
        };
        response.on_hover_text(format!("{hint}\n{status}"))
    } else {
        response.on_hover_text(hint)
    };
    if busy {
        false
    } else {
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }
}

fn paint_progress(ui: &Ui, center: Pos2, colors: Palette, testing: &TestProgress) {
    let painter = ui.painter();
    painter.circle_stroke(
        center,
        RING_RADIUS,
        Stroke::new(1.5_f32, colors.overlay.gamma_multiply(0.14)),
    );

    let (start, sweep) = if testing.total == 0 {
        ui.ctx().request_repaint();
        (ui.input(|input| input.time) as f32 * 2.4, 0.16)
    } else {
        let fraction = ui.ctx().animate_value_with_time(
            egui::Id::new("proxy-test-button").with("progress"),
            testing.fraction(),
            0.18,
        );
        if fraction <= 0.0 {
            return;
        }
        (-TAU / 4.0, fraction.clamp(0.0, 1.0))
    };

    let steps = ((sweep * 96.0).ceil() as usize).max(2);
    let points: Vec<_> = (0..=steps)
        .map(|step| {
            let angle = start + TAU * sweep * step as f32 / steps as f32;
            center + Vec2::new(angle.cos(), angle.sin()) * RING_RADIUS
        })
        .collect();
    painter.add(egui::Shape::line(
        points,
        Stroke::new(RING_STROKE, colors.accent_text),
    ));
}
