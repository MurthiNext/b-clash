use std::collections::VecDeque;

use eframe::egui::{
    self, Align, Button, Color32, Label, Layout, Pos2, RichText, Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder, TableRow};
use tokio::sync::mpsc;

use crate::{
    client::Selection,
    model::{Connection, Dashboard, Feed, LOG_LIMIT, Proxy, Rules, TRAFFIC_SAMPLES, Traffic},
};

use super::{
    theme::{self, Palette},
    widgets,
};

#[derive(Default)]
pub struct Pages {
    group: String,
    member_search: String,
    rule_search: String,
    log_search: String,
    log_level: LogLevel,
    connection_search: String,
    detail: Option<Connection>,
}

impl Pages {
    pub fn reset_session(&mut self) {
        self.group.clear();
        self.member_search.clear();
        self.detail = None;
    }

    pub fn proxies(
        &mut self,
        ui: &mut Ui,
        colors: Palette,
        data: &mut Dashboard,
        sender: &mpsc::Sender<Selection>,
    ) {
        feed_error(ui, colors, &data.proxies);
        if let Some(Err(error)) = &data.switch_result {
            notice(ui, colors, &format!("切换代理失败：{error}"));
        }
        let Some(catalog) = &data.proxies.value else {
            waiting(ui, colors, "正在读取策略组…", data.proxies.error.is_some());
            return;
        };
        let mut groups: Vec<_> = catalog
            .proxies
            .iter()
            .filter(|(_, proxy)| proxy.all.is_some() && !proxy.hidden)
            .collect();
        groups.sort_by_key(|(name, proxy)| (name.as_str() == "GLOBAL", !proxy.selectable(), *name));
        if groups.is_empty() {
            empty(ui, colors, "没有可显示的策略组");
            return;
        }
        if !groups.iter().any(|(name, _)| **name == self.group) {
            self.group.clone_from(groups[0].0);
        }
        let height = ui.available_height();
        let group_width = (ui.available_width() * 0.32).clamp(104.0, 176.0);
        ui.horizontal_top(|ui| {
            palette_column(ui, colors, group_width, height, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    widgets::caption(ui, "策略组", colors);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(theme::digits(groups.len().to_string(), 12.0, colors.muted));
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical().id_salt("groups").show_rows(
                    ui,
                    30.0,
                    groups.len(),
                    |ui, rows| {
                        for (name, group) in &groups[rows] {
                            let active = **name == self.group;
                            let caption = if group.now.is_empty() {
                                &group.kind
                            } else {
                                &group.now
                            };
                            if widgets::list_item(ui, None, name, active, colors)
                                .on_hover_text(caption)
                                .clicked()
                            {
                                self.group.clone_from(name);
                                self.member_search.clear();
                                data.switch_result = None;
                            }
                        }
                    },
                );
            });
            let group = &catalog.proxies[&self.group];
            let members = group.all.as_deref().unwrap_or_default();
            let width = ui.available_width();
            palette_column(ui, colors, width, height, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(RichText::new(&self.group).size(15.0)).truncate())
                        .on_hover_text(&self.group);
                    pill(ui, colors, &group.kind, colors.muted);
                });
                ui.horizontal(|ui| {
                    let current = if group.now.is_empty() {
                        "由 mihomo 决定出站".to_owned()
                    } else {
                        format!("当前出站：{}", group.now)
                    };
                    clipped(ui, &current, colors.muted);
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let reserved = if group.automatic() && !group.fixed.is_empty() {
                        86.0
                    } else {
                        0.0
                    };
                    let search_width = (ui.available_width() - reserved).clamp(112.0, 205.0);
                    widgets::search(
                        ui,
                        colors,
                        &mut self.member_search,
                        "搜索组内节点…",
                        search_width,
                    );
                    if group.automatic()
                        && !group.fixed.is_empty()
                        && ui
                            .add_enabled(
                                !data.switching && data.proxies.error.is_none(),
                                Button::new("恢复自动"),
                            )
                            .clicked()
                    {
                        send(
                            sender,
                            &mut data.switching,
                            &mut data.switch_result,
                            Selection::Automatic {
                                group: self.group.clone(),
                            },
                        );
                    }
                    if data.switching {
                        ui.spinner();
                    }
                });
                ui.separator();
                let query = self.member_search.trim().to_lowercase();
                let shown: Vec<_> = members
                    .iter()
                    .filter(|name| matches(&query, &[name]))
                    .collect();
                if shown.is_empty() {
                    empty(ui, colors, "没有匹配的节点");
                    return;
                }
                let can_switch =
                    group.selectable() && !data.switching && data.proxies.error.is_none();
                let group_name = &self.group;
                let pinned = &group.fixed;
                let current = &group.now;
                let mut selection = None;
                ui.push_id(group_name, |ui| {
                    table(
                        ui,
                        "members",
                        &[72.0, 80.0],
                        &["节点", "延迟", "状态"],
                        colors,
                        can_switch,
                    )
                    .body(|body| {
                        body.rows(30.0, shown.len(), |mut row| {
                            row.set_overline(true);
                            let name = shown[row.index()];
                            let active = name == current;
                            row.set_selected(active);
                            let node = catalog.proxies.get(name);
                            cell(&mut row, name, colors.text);
                            let (delay, tint) = delay(node, group, colors);
                            cell(&mut row, &delay, tint);
                            let status = if name == pinned {
                                "已固定"
                            } else if active {
                                "使用中"
                            } else {
                                ""
                            };
                            cell(&mut row, status, colors.accent_text);
                            if can_switch
                                && row
                                    .response()
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                && (!active || (group.automatic() && name != pinned))
                            {
                                selection = Some(Selection::Choose {
                                    group: group_name.clone(),
                                    member: name.clone(),
                                });
                            }
                        })
                    });
                });
                if let Some(selection) = selection {
                    send(
                        sender,
                        &mut data.switching,
                        &mut data.switch_result,
                        selection,
                    );
                }
            });
        });
    }

    pub fn rules(&mut self, ui: &mut Ui, colors: Palette, feed: &Feed<Rules>) {
        feed_error(ui, colors, feed);
        let Some(rules) = &feed.value else {
            waiting(ui, colors, "正在读取规则…", feed.error.is_some());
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
            widgets::search(ui, colors, &mut self.rule_search, "搜索规则或策略…", 205.0);
            counter(ui, colors, shown.len(), rules.rules.len());
        });
        if shown.is_empty() {
            empty(ui, colors, "没有匹配的规则");
            return;
        }
        let target_width = (ui.available_width() * 0.23).min(205.0);
        colors.card(10).show(ui, |ui| {
            table(
                ui,
                "rules",
                &[target_width, 60.0],
                &["序号", "类型", "匹配内容", "目标策略", "命中"],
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
                            "已禁用".into()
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
        if data.logs_disabled {
            empty(ui, colors, "config.yaml 的 log-level 为 silent");
            return;
        }
        let feed = &mut data.logs;
        feed_error(ui, colors, feed);
        let Some(logs) = &mut feed.value else {
            waiting(ui, colors, "正在订阅日志…", feed.error.is_some());
            return;
        };
        ui.horizontal(|ui| {
            widgets::search(ui, colors, &mut self.log_search, "搜索日志…", 205.0);
            widgets::select("log-level", self.log_level.label(), 100.0, colors).show_ui(ui, |ui| {
                for level in LogLevel::ALL {
                    ui.selectable_value(&mut self.log_level, level, level.label());
                }
            });
            if ui
                .add_enabled(!logs.is_empty(), Button::new("清空显示"))
                .clicked()
            {
                logs.clear();
            }
        });
        let query = self.log_search.trim().to_lowercase();
        let shown: Vec<_> = logs
            .iter()
            .filter(|log| {
                (self.log_level == LogLevel::All || self.log_level == LogLevel::of(&log.level))
                    && matches(&query, &[&log.message])
            })
            .collect();
        widgets::caption(
            ui,
            &format!("显示 {} 条 · 最多保留最近 {LOG_LIMIT} 条", shown.len()),
            colors,
        );
        if shown.is_empty() {
            empty(
                ui,
                colors,
                if logs.is_empty() {
                    "等待 mihomo 输出日志…"
                } else {
                    "没有匹配的日志"
                },
            );
            return;
        }
        colors.card(10).show(ui, |ui| {
            table(ui, "logs", &[], &["时间", "级别", "内容"], colors, false).body(|body| {
                body.rows(27.0, shown.len(), |mut row| {
                    row.set_overline(true);
                    let log = shown[row.index()];
                    cell(&mut row, &log.time, colors.muted);
                    let tint = match LogLevel::of(&log.level) {
                        LogLevel::Warn => colors.orange,
                        LogLevel::Error => colors.red,
                        LogLevel::Info => colors.accent_text,
                        _ => colors.muted,
                    };
                    cell(&mut row, &log.level.to_uppercase(), tint);
                    row.col(|ui| {
                        ui.add(Label::new(&log.message).selectable(true).truncate())
                            .on_hover_text(&log.message);
                    });
                })
            });
        });
    }

    pub fn traffic(&mut self, ui: &mut Ui, colors: Palette, data: &Dashboard) {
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
                "下载速率",
                last.map(|s| s.down),
                last.and_then(|s| s.down_total)
                    .or(totals.map(|s| s.download_total)),
                colors.accent_text,
            );
            metric(
                &mut uis[1],
                colors,
                "上传速率",
                last.map(|s| s.up),
                last.and_then(|s| s.up_total)
                    .or(totals.map(|s| s.upload_total)),
                colors.green,
            );
            colors.card(10).show(&mut uis[2], |ui| {
                ui.set_min_width(ui.available_width());
                widgets::caption(ui, "活跃连接", colors);
                let active = totals.map_or("—".into(), |data| data.connections.len().to_string());
                ui.label(theme::digits(active, 24.0, colors.text));
                widgets::caption(ui, "每秒刷新", colors);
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
                "正在读取活跃连接…",
                data.connections.error.is_some(),
            );
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("连接走向").strong());
            widgets::search(
                ui,
                colors,
                &mut self.connection_search,
                "搜索目标、进程或代理…",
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
                    "当前没有活跃连接"
                } else {
                    "没有匹配的连接"
                },
            );
        } else {
            colors.card(10).show(ui, |ui| {
                table(
                    ui,
                    "connections",
                    &[72.0, 72.0],
                    &["目标", "出站链路", "命中规则", "下载", "上传"],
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
                "连接状态未知"
            } else if current.is_some() {
                "活跃连接"
            } else {
                "连接已结束"
            };
            if !connection_detail(ui.ctx(), colors, detail, status) {
                self.detail = None;
            }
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
            .selectable(false),
    )
    .on_hover_text(display);
}

fn send(
    sender: &mpsc::Sender<Selection>,
    pending: &mut bool,
    result: &mut Option<Result<(), String>>,
    selection: Selection,
) {
    if sender.try_send(selection).is_ok() {
        *pending = true;
        *result = None;
    } else {
        *result = Some(Err("无法提交请求，请重新连接".into()));
    }
}

fn delay(node: Option<&Proxy>, group: &Proxy, colors: Palette) -> (String, Color32) {
    match node.map(|node| node.health(&group.test_url)) {
        Some((true, Some(delay))) => (format!("{delay} ms"), colors.green),
        Some((false, _)) => ("不可用".into(), colors.red),
        _ => ("—".into(), colors.muted),
    }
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

fn pill(ui: &mut Ui, colors: Palette, text: &str, tint: Color32) {
    egui::Frame::new()
        .fill(colors.raised)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(tint));
        });
}

fn feed_error<T>(ui: &mut Ui, colors: Palette, feed: &Feed<T>) {
    if let Some(error) = &feed.error {
        if feed.value.is_some() {
            notice(ui, colors, &format!("{error} · 显示上次收到的数据"));
        } else {
            notice(ui, colors, error);
        }
    }
}

fn notice(ui: &mut Ui, colors: Palette, text: &str) {
    palette_column(ui, colors, ui.available_width(), 30.0, |ui| {
        ui.label(RichText::new(text).size(12.0).color(colors.orange));
    });
}

fn waiting(ui: &mut Ui, colors: Palette, text: &str, failed: bool) {
    if !failed {
        empty(ui, colors, text);
    }
}

fn empty(ui: &mut Ui, colors: Palette, text: &str) {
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
        widgets::caption(ui, &format!("累计 {total}"), colors);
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
        ui.label("实时速率");
        widgets::caption(ui, "最近 60 秒", colors);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (label, tint) in [("上传", colors.green), ("下载", colors.accent_text)] {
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
            "等待速率样本…",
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
    egui::Window::new("连接详情")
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
                ("目标", meta.destination()),
                ("来源", meta.source()),
                (
                    "入站 / 协议",
                    format!("{} / {}", meta.inbound, meta.network),
                ),
                ("命中规则", connection.matched_rule()),
                ("出站链路", connection.route()),
                (
                    "进程",
                    if meta.process_path.is_empty() {
                        meta.process.clone()
                    } else {
                        meta.process_path.clone()
                    },
                ),
                ("建立时间", connection.start.clone()),
                (
                    "累计下载 / 上传",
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LogLevel {
    #[default]
    All,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    const ALL: [Self; 5] = [Self::All, Self::Debug, Self::Info, Self::Warn, Self::Error];

    fn of(text: &str) -> Self {
        match text {
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warn" | "warning" => Self::Warn,
            "error" => Self::Error,
            _ => Self::All,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "全部级别",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}
