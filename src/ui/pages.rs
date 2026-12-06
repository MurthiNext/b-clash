use std::collections::{BTreeMap, VecDeque};

use eframe::egui::{
    self, Align, Button, Color32, Label, Layout, Pos2, RichText, Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder, TableRow};

use crate::{
    i18n,
    model::{Connection, Dashboard, Feed, LOG_LIMIT, LogLevel, Rules, TRAFFIC_SAMPLES, Traffic},
    traffic::{TrafficTotals, Usage},
};

use super::{
    proxies::Proxies,
    theme::{self, Palette},
    widgets,
};

#[derive(Default)]
pub struct Pages {
    pub(super) proxies: Proxies,
    rule_search: String,
    log_search: String,
    log_filter: Option<LogFilter>,
    connection_search: String,
    traffic_group: TrafficGroup,
    traffic_search: String,
    detail: Option<Connection>,
}

impl Pages {
    pub fn reset_session(&mut self) {
        self.proxies = Proxies::default();
        self.log_filter = None;
        self.detail = None;
    }

    pub fn rules(&mut self, ui: &mut Ui, colors: Palette, feed: &Feed<Rules>) {
        feed_error(ui, colors, feed);
        let Some(rules) = &feed.value else {
            waiting(
                ui,
                colors,
                i18n::get("bclash.rules.loading"),
                feed.error.is_some(),
            );
            return;
        };
        let query = self.rule_search.trim().to_lowercase();
        let shown: Vec<_> = rules
            .rules
            .iter()
            .enumerate()
            .filter(|(_, rule)| matches(&query, &[&rule.kind, &rule.payload, &rule.proxy]))
            .collect();
        ui.horizontal(|ui| {
            widgets::search(
                ui,
                colors,
                &mut self.rule_search,
                i18n::get("bclash.rules.search"),
                205.0,
            );
            counter(ui, colors, shown.len(), rules.rules.len());
        });
        if shown.is_empty() {
            empty(ui, colors, i18n::get("bclash.rules.no_matches"));
            return;
        }
        let target_width = (ui.available_width() * 0.23).min(205.0);
        colors.card(10).show(ui, |ui| {
            table(
                ui,
                "rules",
                &[target_width, 60.0],
                &[
                    i18n::get("bclash.column.index"),
                    i18n::get("bclash.column.type"),
                    i18n::get("bclash.column.match"),
                    i18n::get("bclash.column.policy"),
                    i18n::get("bclash.column.hits"),
                ],
                colors,
                false,
            )
            .body(|body| {
                body.rows(29.0, shown.len(), |mut row| {
                    row.set_overline(true);
                    let (index, rule) = shown[row.index()];
                    let tint = if rule.extra.as_ref().is_some_and(|info| info.disabled) {
                        colors.muted
                    } else {
                        colors.text
                    };
                    cell(&mut row, &(index + 1).to_string(), colors.muted);
                    cell(&mut row, &rule.kind, tint);
                    cell(&mut row, &rule.payload, tint);
                    cell(&mut row, &rule.proxy, tint);
                    let hits = rule.extra.as_ref().map_or("—".into(), |info| {
                        if info.disabled {
                            i18n::get("bclash.rules.disabled").to_owned()
                        } else {
                            info.hit_count.to_string()
                        }
                    });
                    cell(&mut row, &hits, colors.muted);
                })
            });
        });
    }

    pub fn logs(&mut self, ui: &mut Ui, colors: Palette, data: &mut Dashboard) {
        let Some(kernel_level) = data.log_level else {
            empty(ui, colors, i18n::get("bclash.logs.silent"));
            return;
        };
        let log_filter = *self
            .log_filter
            .get_or_insert(LogFilter::Level(kernel_level));
        let mut selected = log_filter;
        let failed = data.logs.error.is_some();
        feed_error(ui, colors, &data.logs);
        let Some(logs) = &mut data.logs.value else {
            waiting(ui, colors, i18n::get("bclash.logs.loading"), failed);
            return;
        };
        ui.horizontal(|ui| {
            widgets::search(
                ui,
                colors,
                &mut self.log_search,
                i18n::get("bclash.logs.search"),
                205.0,
            );
            widgets::select("log-level", selected.label(), 100.0, colors).show_ui(ui, |ui| {
                for filter in LogFilter::ALL {
                    ui.selectable_value(&mut selected, filter, filter.label());
                }
            });
            if ui
                .add_enabled(
                    !logs.is_empty(),
                    Button::new(i18n::get("bclash.logs.clear")),
                )
                .clicked()
            {
                logs.clear();
            }
        });
        if selected != log_filter {
            self.log_filter = Some(selected);
        }
        data.log_filter = selected.minimum();
        let query = self.log_search.trim().to_lowercase();
        let shown: Vec<_> = logs
            .iter()
            .filter(|log| selected.includes(log.level()) && matches(&query, &[&log.message]))
            .collect();
        widgets::caption(
            ui,
            &i18n::format("bclash.logs.summary", &[&shown.len(), &LOG_LIMIT]),
            colors,
        );
        if shown.is_empty() {
            empty(
                ui,
                colors,
                if logs.is_empty() {
                    i18n::get("bclash.logs.waiting")
                } else {
                    i18n::get("bclash.logs.no_matches")
                },
            );
            return;
        }
        colors.card(10).show(ui, |ui| {
            table(
                ui,
                "logs",
                &[],
                &[
                    i18n::get("bclash.column.time"),
                    i18n::get("bclash.column.level"),
                    i18n::get("bclash.column.content"),
                ],
                colors,
                false,
            )
            .body(|body| {
                body.rows(27.0, shown.len(), |mut row| {
                    row.set_overline(true);
                    let log = shown[row.index()];
                    cell(&mut row, &log.time, colors.muted);
                    let tint = match log.level() {
                        Some(LogLevel::Warn) => colors.orange,
                        Some(LogLevel::Error) => colors.red,
                        Some(LogLevel::Info) => colors.accent_text,
                        _ => colors.muted,
                    };
                    cell(&mut row, &log.level.to_uppercase(), tint);
                    row.col(|ui| {
                        ui.add(
                            Label::new(&log.message)
                                .selectable(true)
                                .truncate()
                                .show_tooltip_when_elided(false),
                        )
                        .on_hover_text(&log.message);
                    });
                })
            });
        });
    }

    pub fn connections(&mut self, ui: &mut Ui, colors: Palette, data: &Dashboard) {
        feed_error(ui, colors, &data.traffic);
        let snapshot = data.connections.value.as_ref();
        let last = data
            .traffic
            .value
            .as_ref()
            .and_then(|history| history.back());
        let totals = snapshot.filter(|_| data.connections.error.is_none());
        ui.columns(3, |uis| {
            metric(
                &mut uis[0],
                colors,
                i18n::get("bclash.connections.download_rate"),
                last.map(|s| s.down),
                last.and_then(|s| s.down_total)
                    .or(totals.map(|s| s.download_total)),
                colors.accent_text,
            );
            metric(
                &mut uis[1],
                colors,
                i18n::get("bclash.connections.upload_rate"),
                last.map(|s| s.up),
                last.and_then(|s| s.up_total)
                    .or(totals.map(|s| s.upload_total)),
                colors.green,
            );
            colors.card(10).show(&mut uis[2], |ui| {
                ui.set_min_width(ui.available_width());
                widgets::caption(ui, i18n::get("bclash.connections.active"), colors);
                let active = totals.map_or("—".into(), |data| data.connections.len().to_string());
                ui.label(theme::digits(active, 24.0, colors.text));
                widgets::caption(ui, i18n::get("bclash.connections.refresh"), colors);
            });
        });
        colors
            .card(10)
            .show(ui, |ui| chart(ui, colors, data.traffic.value.as_ref()));
        feed_error(ui, colors, &data.connections);
        let Some(snapshot) = snapshot else {
            waiting(
                ui,
                colors,
                i18n::get("bclash.connections.loading"),
                data.connections.error.is_some(),
            );
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(i18n::get("bclash.connections.title")).strong());
            widgets::search(
                ui,
                colors,
                &mut self.connection_search,
                i18n::get("bclash.connections.search"),
                205.0,
            );
        });
        let query = self.connection_search.trim().to_lowercase();
        let shown: Vec<_> = snapshot
            .connections
            .iter()
            .filter(|connection| {
                query.is_empty()
                    || matches(
                        &query,
                        &[
                            &connection.metadata.destination(),
                            &connection.metadata.process,
                            &connection.metadata.process_path,
                            &connection.route(),
                            &connection.matched_rule(),
                        ],
                    )
            })
            .collect();
        if shown.is_empty() {
            empty(
                ui,
                colors,
                if snapshot.connections.is_empty() {
                    i18n::get("bclash.connections.no_active")
                } else {
                    i18n::get("bclash.connections.no_matches")
                },
            );
        } else {
            colors.card(10).show(ui, |ui| {
                table(
                    ui,
                    "connections",
                    &[72.0, 72.0],
                    &[
                        i18n::get("bclash.column.target"),
                        i18n::get("bclash.column.route"),
                        i18n::get("bclash.column.rule"),
                        i18n::get("bclash.column.download"),
                        i18n::get("bclash.column.upload"),
                    ],
                    colors,
                    true,
                )
                .body(|body| {
                    body.rows(28.0, shown.len(), |mut row| {
                        row.set_overline(true);
                        let connection = shown[row.index()];
                        cell(&mut row, &connection.metadata.destination(), colors.text);
                        cell(&mut row, &connection.route(), colors.accent_text);
                        cell(&mut row, &connection.matched_rule(), colors.muted);
                        cell(&mut row, &bytes(connection.download), colors.text);
                        cell(&mut row, &bytes(connection.upload), colors.text);
                        if row
                            .response()
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.detail = Some(connection.clone());
                        }
                    })
                });
            });
        }
        if let Some(detail) = &mut self.detail {
            let current = snapshot
                .connections
                .iter()
                .find(|connection| connection.id == detail.id);
            if let Some(current) = current {
                detail.clone_from(current);
            }
            let status = if data.connections.error.is_some() {
                i18n::get("bclash.connections.status_unknown")
            } else if current.is_some() {
                i18n::get("bclash.connections.active")
            } else {
                i18n::get("bclash.connections.status_closed")
            };
            if !connection_detail(ui.ctx(), colors, detail, status) {
                self.detail = None;
            }
        }
    }

    pub fn traffic(&mut self, ui: &mut Ui, colors: Palette, data: &Dashboard) {
        let history = &data.traffic_history;
        if let Some(error) = &history.error {
            notice(ui, colors, error);
        }
        let Some(totals) = &history.value else {
            waiting(
                ui,
                colors,
                i18n::get("bclash.traffic.loading"),
                history.error.is_some(),
            );
            return;
        };

        ui.horizontal_wrapped(|ui| {
            for group in TrafficGroup::ALL {
                let tab = ui.selectable_value(&mut self.traffic_group, group, group.label());
                if group == TrafficGroup::Processes {
                    tab.on_hover_text(i18n::get("bclash.traffic.process_hint"));
                }
            }
            widgets::search(
                ui,
                colors,
                &mut self.traffic_search,
                i18n::get("bclash.traffic.search"),
                176.0,
            );
        });
        widgets::caption(ui, i18n::get("bclash.traffic.note"), colors);

        let (entries, unknown) = self.traffic_group.entries(totals);
        let query = self.traffic_search.trim().to_lowercase();
        let mut shown: Vec<_> = entries
            .iter()
            .map(|(key, entry)| (if key.is_empty() { unknown } else { key }, entry))
            .filter(|(name, _)| matches(&query, &[*name]))
            .collect();
        shown.sort_unstable_by(|(a_name, a), (b_name, b)| {
            b.total().cmp(&a.total()).then_with(|| a_name.cmp(b_name))
        });
        if shown.is_empty() {
            empty(
                ui,
                colors,
                if entries.is_empty() {
                    i18n::get("bclash.traffic.no_records")
                } else {
                    i18n::get("bclash.traffic.no_matches")
                },
            );
            return;
        }

        ui.push_id(self.traffic_group, |ui| {
            colors.card(10).show(ui, |ui| {
                let size = (ui.available_width() * 0.16).min(104.0);
                let count = (ui.available_width() * 0.12).min(74.0);
                table(
                    ui,
                    "traffic-history",
                    &[size, size, count, size],
                    &[
                        i18n::get("bclash.column.name"),
                        i18n::get("bclash.column.upload"),
                        i18n::get("bclash.column.download"),
                        i18n::get("bclash.column.connections"),
                        i18n::get("bclash.column.traffic"),
                    ],
                    colors,
                    false,
                )
                .body(|body| {
                    body.rows(28.0, shown.len(), |mut row| {
                        row.set_overline(true);
                        let (name, usage) = shown[row.index()];
                        cell(&mut row, name, colors.text);
                        cell(&mut row, &bytes(usage.upload), colors.green);
                        cell(&mut row, &bytes(usage.download), colors.accent_text);
                        cell(&mut row, &usage.connections.to_string(), colors.muted);
                        cell(&mut row, &bytes(usage.total()), colors.text);
                    });
                });
            });
        });
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum TrafficGroup {
    #[default]
    Processes,
    Hosts,
    Outbounds,
}

impl TrafficGroup {
    const ALL: [Self; 3] = [Self::Processes, Self::Hosts, Self::Outbounds];

    fn label(self) -> &'static str {
        match self {
            Self::Processes => i18n::get("bclash.traffic.processes"),
            Self::Hosts => i18n::get("bclash.traffic.hosts"),
            Self::Outbounds => i18n::get("bclash.traffic.outbounds"),
        }
    }

    fn entries(self, totals: &TrafficTotals) -> (&BTreeMap<String, Usage>, &'static str) {
        match self {
            Self::Processes => (
                &totals.processes,
                i18n::get("bclash.traffic.unknown_process"),
            ),
            Self::Hosts => (&totals.hosts, i18n::get("bclash.traffic.unknown_host")),
            Self::Outbounds => (
                &totals.outbounds,
                i18n::get("bclash.traffic.unknown_outbound"),
            ),
        }
    }
}

fn palette_column(
    ui: &mut Ui,
    colors: Palette,
    width: f32,
    height: f32,
    add: impl FnOnce(&mut Ui),
) {
    colors.card(10).show(ui, |ui| {
        let width = (width - 22.0).max(0.0);
        ui.set_width(width);
        ui.set_min_height((height - 22.0).max(0.0));
        add(ui);
    });
}

fn table<'a>(
    ui: &'a mut Ui,
    id: &'static str,
    trailing: &[f32],
    headers: &[&str],
    colors: Palette,
    clickable: bool,
) -> egui_extras::Table<'a> {
    let width = ui.available_width();
    let connections = [(width * 0.29).min(240.0), (width * 0.25).min(210.0)];
    let body = TableBuilder::new(ui)
        .id_salt(id)
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .cell_layout(Layout::left_to_right(Align::Center))
        .sense(if clickable {
            Sense::click()
        } else {
            Sense::hover()
        });
    let lead: &[f32] = match id {
        "rules" => &[42.0, 120.0],
        "logs" => &[65.0, 67.0],
        "connections" => &connections,
        _ => &[],
    };
    let body = lead.iter().fold(body, |body, width| {
        body.column(Column::exact(*width).clip(true))
    });
    let body = body.column(Column::remainder().clip(true));
    let body = trailing.iter().fold(body, |body, width| {
        body.column(Column::exact(*width).clip(true))
    });
    body.header(26.0, |mut row| {
        for header in headers {
            row.col(|ui| widgets::caption(ui, header, colors));
        }
    })
}

fn cell(row: &mut TableRow<'_, '_>, text: &str, color: Color32) {
    row.col(|ui| clipped(ui, text, color));
}

fn clipped(ui: &mut Ui, text: &str, color: Color32) {
    let display = if text.is_empty() { "—" } else { text };
    ui.add(
        Label::new(RichText::new(display).size(13.0).color(color))
            .truncate()
            .selectable(false)
            .show_tooltip_when_elided(false),
    )
    .on_hover_text(display);
}

fn matches(query: &str, values: &[&str]) -> bool {
    query.is_empty()
        || values
            .iter()
            .any(|value| value.to_lowercase().contains(query))
}

fn counter(ui: &mut Ui, colors: Palette, shown: usize, total: usize) {
    ui.label(theme::digits(
        format!("{shown} / {total}"),
        12.0,
        colors.muted,
    ));
}

pub(super) fn feed_error<T>(ui: &mut Ui, colors: Palette, feed: &Feed<T>) {
    if let Some(error) = &feed.error {
        if feed.value.is_some() {
            notice(ui, colors, &i18n::format("bclash.feed.stale", &[error]));
        } else {
            notice(ui, colors, error);
        }
    }
}

pub(super) fn notice(ui: &mut Ui, colors: Palette, text: &str) {
    palette_column(ui, colors, ui.available_width(), 30.0, |ui| {
        ui.label(RichText::new(text).size(12.0).color(colors.orange));
    });
}

pub(super) fn waiting(ui: &mut Ui, colors: Palette, text: &str, failed: bool) {
    if !failed {
        empty(ui, colors, text);
    }
}

pub(super) fn empty(ui: &mut Ui, colors: Palette, text: &str) {
    palette_column(ui, colors, ui.available_width(), 78.0, |ui| {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new(text).size(13.0).color(colors.muted));
        });
    });
}

fn metric(
    ui: &mut Ui,
    colors: Palette,
    title: &str,
    rate: Option<u64>,
    total: Option<u64>,
    tint: Color32,
) {
    colors.card(10).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        widgets::caption(ui, title, colors);
        let rate = rate.map_or("—".into(), |rate| format!("{}/s", bytes(rate)));
        ui.label(theme::digits(rate, 24.0, tint));
        let total = total.map_or("—".into(), bytes);
        widgets::caption(ui, &i18n::format("bclash.common.total", &[&total]), colors);
    });
}

fn bytes(size: u64) -> String {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let unit = (size.checked_ilog2().unwrap_or(0) / 10).min(6);
    if unit == 0 {
        return format!("{size} B");
    }
    let value = size as f64 / (1_u64 << (unit * 10)) as f64;
    format!("{value:.1} {}", UNITS[unit as usize])
}

fn chart(ui: &mut Ui, colors: Palette, history: Option<&VecDeque<Traffic>>) {
    ui.horizontal(|ui| {
        ui.label(i18n::get("bclash.connections.live_rate"));
        widgets::caption(ui, i18n::get("bclash.connections.last_minute"), colors);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (label, tint) in [
                (i18n::get("bclash.column.upload"), colors.green),
                (i18n::get("bclash.column.download"), colors.accent_text),
            ] {
                ui.label(RichText::new(label).size(11.0).color(colors.muted));
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.0, tint);
            }
        });
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 75.0), Sense::hover());
    let graph = egui::Rect::from_min_max(
        rect.min + Vec2::new(0.0, 9.0),
        rect.max - Vec2::new(0.0, 3.0),
    );
    let painter = ui.painter();
    for fraction in [0.0, 0.5, 1.0] {
        let y = egui::lerp(graph.y_range(), fraction);
        painter.hline(graph.x_range(), y, Stroke::new(1.0_f32, colors.line));
    }
    let Some(history) = history.filter(|history| !history.is_empty()) else {
        painter.text(
            graph.center(),
            egui::Align2::CENTER_CENTER,
            i18n::get("bclash.connections.waiting_samples"),
            egui::FontId::proportional(12.0),
            colors.muted,
        );
        return;
    };
    let scale = history
        .iter()
        .map(|s| s.up.max(s.down))
        .max()
        .unwrap_or(0)
        .max(1);
    let first = TRAFFIC_SAMPLES - history.len();
    for (measure, tint) in [
        (down as fn(&Traffic) -> u64, colors.accent_text),
        (up, colors.green),
    ] {
        let points: Vec<_> = history
            .iter()
            .enumerate()
            .map(|(index, sample)| {
                let x = egui::lerp(
                    graph.x_range(),
                    (first + index) as f32 / (TRAFFIC_SAMPLES - 1) as f32,
                );
                let y = egui::lerp(graph.y_range(), 1.0 - measure(sample) as f32 / scale as f32);
                Pos2::new(x, y)
            })
            .collect();
        if let Some(point) = points.last() {
            painter.circle_filled(*point, 2.0, tint);
        }
        if points.len() > 1 {
            painter.add(egui::Shape::line(points, Stroke::new(1.5_f32, tint)));
        }
    }
}

fn down(sample: &Traffic) -> u64 {
    sample.down
}
fn up(sample: &Traffic) -> u64 {
    sample.up
}

fn connection_detail(
    ctx: &egui::Context,
    colors: Palette,
    connection: &Connection,
    status: &str,
) -> bool {
    let mut open = true;
    egui::Window::new(i18n::get("bclash.connections.detail_title"))
        .id(egui::Id::new("connection-detail"))
        .open(&mut open)
        .default_width(400.0)
        .max_width(480.0)
        .resizable(false)
        .show(ctx, |ui| {
            let meta = &connection.metadata;
            ui.label(RichText::new(status).size(12.0).color(colors.muted));
            ui.separator();
            let fields = [
                (
                    i18n::get("bclash.connections.detail_target"),
                    meta.destination(),
                ),
                (i18n::get("bclash.connections.detail_source"), meta.source()),
                (
                    i18n::get("bclash.connections.detail_inbound"),
                    format!("{} / {}", meta.inbound, meta.network),
                ),
                (
                    i18n::get("bclash.connections.detail_rule"),
                    connection.matched_rule(),
                ),
                (
                    i18n::get("bclash.connections.detail_route"),
                    connection.route(),
                ),
                (
                    i18n::get("bclash.connections.detail_process"),
                    if meta.process_path.is_empty() {
                        meta.process.clone()
                    } else {
                        meta.process_path.clone()
                    },
                ),
                (
                    i18n::get("bclash.connections.detail_started"),
                    connection.start.clone(),
                ),
                (
                    i18n::get("bclash.connections.detail_traffic"),
                    format!(
                        "{} / {}",
                        bytes(connection.download),
                        bytes(connection.upload)
                    ),
                ),
            ];
            for (label, text) in fields {
                ui.label(RichText::new(label).size(12.0).color(colors.muted));
                ui.add(
                    Label::new(if text.is_empty() { "—" } else { &text })
                        .wrap()
                        .selectable(true),
                );
            }
        });
    open
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogFilter {
    All,
    Level(LogLevel),
}

impl LogFilter {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Level(LogLevel::Debug),
        Self::Level(LogLevel::Info),
        Self::Level(LogLevel::Warn),
        Self::Level(LogLevel::Error),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => i18n::get("bclash.logs.filter_all"),
            Self::Level(level) => level.label(),
        }
    }

    fn minimum(self) -> Option<LogLevel> {
        match self {
            Self::All => None,
            Self::Level(level) => Some(level),
        }
    }

    fn includes(self, level: Option<LogLevel>) -> bool {
        match self {
            Self::All => true,
            Self::Level(minimum) => level.is_some_and(|level| level >= minimum),
        }
    }
}
