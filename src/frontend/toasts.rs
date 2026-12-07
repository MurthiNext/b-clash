use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, Rect, Sense, Vec2};

use super::widgets::Icon;
use crate::domain::{Notice, NoticeKind};

const LIMIT: usize = 3;
const ENTER: Duration = Duration::from_millis(380);
const EXIT: Duration = Duration::from_millis(320);
const HEIGHT: f32 = 36.0;
const STEP: f32 = 45.0;
const RIGHT: f32 = 9.0;
const RADIUS: f32 = 7.5;
const PADDING: f32 = 60.0;
const TEXT_X: f32 = 42.0;
const ICON_X: f32 = 22.5;
const TEXT_SIZE: f32 = 15.75;

pub(super) struct Toasts {
    entries: VecDeque<Toast>,
    next: u64,
}

struct Toast {
    id: u64,
    kind: NoticeKind,
    text: String,
    created: Instant,
    duration: Duration,
    shown_y: Option<f32>,
}

impl Default for Toasts {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            next: 1,
        }
    }
}

impl Toasts {
    pub fn extend(&mut self, notices: Vec<Notice>) {
        for notice in notices {
            self.push(notice.kind, notice.text);
        }
    }

    pub fn push(&mut self, kind: NoticeKind, text: impl Into<String>) {
        let duration = match kind {
            NoticeKind::Info => Duration::from_millis(2500),
            NoticeKind::Success => Duration::from_millis(3000),
            NoticeKind::Error => Duration::from_millis(5000),
        };
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        if self.entries.len() >= LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back(Toast {
            id,
            kind,
            text: text.into(),
            created: Instant::now(),
            duration,
            shown_y: None,
        });
    }

    pub fn show(&mut self, ctx: &egui::Context, bottom: f32) {
        let now = Instant::now();
        let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.1);
        self.entries
            .retain(|toast| now.duration_since(toast.created) < ENTER + toast.duration + EXIT);
        if self.entries.is_empty() {
            return;
        }

        let content_width = (ctx.content_rect().width() - 32.0).max(PADDING + 24.0);
        let max_text = (content_width - PADDING).max(24.0);
        for (index, toast) in self.entries.iter_mut().enumerate() {
            let age = now.duration_since(toast.created);
            let target = bottom + STEP * index as f32;
            let smoothing = 1.0 - (-dt * 18.0).exp();
            let shown = toast.shown_y.get_or_insert(target);
            *shown += (target - *shown) * smoothing;

            let galley = toast_galley(ctx, &toast.text, max_text);
            let width = (galley.size().x + PADDING).min(content_width);
            let (opacity, slide) = if age < ENTER {
                let t = age.as_secs_f32() / ENTER.as_secs_f32();
                (
                    ease_out_cubic(t),
                    (1.0 - ease_out_expo(t)) * (width + RIGHT),
                )
            } else if age < ENTER + toast.duration {
                (1.0, 0.0)
            } else {
                let t = (age - ENTER - toast.duration).as_secs_f32() / EXIT.as_secs_f32();
                (1.0 - ease_out_cubic(t), 0.0)
            };
            if opacity <= 0.0 {
                continue;
            }
            let kind = toast.kind;
            egui::Area::new(egui::Id::new(("toast", toast.id)))
                .anchor(
                    egui::Align2::RIGHT_BOTTOM,
                    Vec2::new(RIGHT - slide, -*shown),
                )
                .order(egui::Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| toast_card(ui, kind, width, &galley, opacity));
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn toast_galley(ctx: &egui::Context, text: &str, max_width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.append(
        text,
        0.0,
        egui::TextFormat::simple(
            egui::FontId::new(TEXT_SIZE, egui::FontFamily::Monospace),
            egui::Color32::PLACEHOLDER,
        ),
    );
    ctx.fonts_mut(|fonts| fonts.layout_job(job))
}

fn toast_card(
    ui: &mut egui::Ui,
    kind: NoticeKind,
    width: f32,
    galley: &Arc<egui::Galley>,
    opacity: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    let painter = ui.painter();
    let alpha = |value: u8| (f32::from(value) * opacity).round() as u8;
    painter.add(
        egui::epaint::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: egui::Color32::from_black_alpha(alpha(70)),
        }
        .as_shape(rect, RADIUS),
    );
    painter.rect_filled(
        rect,
        RADIUS,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, alpha(0x90)),
    );
    let tone = toast_tone(kind);
    let tint = egui::Color32::from_rgba_unmultiplied(tone.r(), tone.g(), tone.b(), alpha(255));
    toast_icon(kind).paint(
        ui,
        egui::Pos2::new(rect.left() + ICON_X, rect.center().y),
        15.0,
        tint,
    );
    let text_color = egui::Color32::from_rgba_unmultiplied(0xE4, 0xE4, 0xE8, alpha(255));
    let clip = Rect::from_min_max(
        egui::Pos2::new(rect.left() + TEXT_X, rect.top()),
        egui::Pos2::new(rect.right() - 9.0, rect.bottom()),
    );
    painter.with_clip_rect(clip).galley(
        egui::Pos2::new(
            rect.left() + TEXT_X,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley.clone(),
        text_color,
    );
}

fn toast_icon(kind: NoticeKind) -> Icon {
    match kind {
        NoticeKind::Info => Icon::Info,
        NoticeKind::Success => Icon::Check,
        NoticeKind::Error => Icon::Warning,
    }
}

fn toast_tone(kind: NoticeKind) -> Color32 {
    match kind {
        NoticeKind::Info => Color32::from_rgb(0xC9, 0xC9, 0xC9),
        NoticeKind::Success => Color32::from_rgb(0x78, 0xC8, 0x6E),
        NoticeKind::Error => Color32::from_rgb(0xE7, 0x4C, 0x4C),
    }
}

fn ease_out_expo(t: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inverse = 1.0 - t;
    1.0 - inverse * inverse * inverse
}
