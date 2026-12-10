use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    backend::{Command, Selection, TestScope},
    domain::{
        BackendState, Catalog, ConfiguredGroup, GLOBAL_GROUP, IpPurity, Proxy, ProxyProviders,
        RoutingMode,
    },
    i18n,
    settings::{IpPuritySite, Settings},
};
use eframe::egui::{
    Align, Align2, Button, Color32, CursorIcon, FontId, Label, Layout, Pos2, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    text::{LayoutJob, TextFormat},
};

use super::{
    BackendClient, ippuretest,
    pages::{empty, feed_error, notice, waiting},
    proxies_icons::ProxiesIcons,
    speedtest,
    theme::{self, Palette},
    widgets::{self, Icon},
};

const GROUP_HEIGHT: f32 = 56.0;
const CARD_HEIGHT: f32 = 64.0;
const CARD_GAP: f32 = 8.0;

#[derive(Default)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Proxies {
    group: String,
    search: String,
}

impl Proxies {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        colors: Palette,
        data: &BackendState,
        backend: &dyn BackendClient,
        icons: &mut ProxiesIcons,
        settings: &Settings,
    ) {
        feed_error(ui, colors, &data.proxies);
        if let Some(error) = &data.switch_error {
            notice(
                ui,
                colors,
                &i18n::format("bclash.proxies.switch_failed", &[error]),
            );
        }
        let Some(catalog) = &data.proxies.value else {
            waiting(
                ui,
                colors,
                i18n::get("bclash.proxies.loading"),
                data.proxies.error.is_some(),
            );
            return;
        };
        let configured: HashMap<_, _> = data
            .proxy_groups
            .iter()
            .enumerate()
            .map(|(index, group)| (group.name.as_str(), (index, group)))
            .collect();
        let global_mode = data.routing_mode.value == Some(RoutingMode::Global);
        let mut groups: Vec<_> = catalog
            .proxies
            .iter()
            .filter(|(name, proxy)| {
                proxy.all.is_some()
                    && if name.as_str() == GLOBAL_GROUP {
                        global_mode
                    } else {
                        !proxy.hidden
                    }
            })
            .collect();
        groups.sort_by_key(|(name, proxy)| {
            let order = configured
                .get(name.as_str())
                .map_or(usize::MAX, |(index, _)| *index);
            (
                name.as_str() != GLOBAL_GROUP,
                order,
                !proxy.selectable(),
                *name,
            )
        });
        let Some((first, _)) = groups.first() else {
            empty(ui, colors, i18n::get("bclash.proxies.empty_groups"));
            return;
        };
        let displayed = groups
            .iter()
            .map(|&(name, _)| name)
            .find(|name| **name == self.group)
            .unwrap_or(first);
        self.browse(displayed);

        let view = ProxyView {
            catalog,
            configured,
            providers: data
                .proxy_providers
                .value
                .as_ref()
                .filter(|_| data.proxy_providers.error.is_none()),
            tested: &data.tested,
            purity_site: settings.ip_purity_site,
            purity: settings
                .show_ip_purity
                .then(|| data.ip_purity.get(&settings.ip_purity_site))
                .flatten(),
        };
        let ready = !data.switching && data.proxies.error.is_none();
        let width = ui.available_width();
        let (selection, content_right) = if width < 420.0 {
            ui.horizontal(|ui| {
                widgets::caption(ui, i18n::get("bclash.proxies.groups"), colors);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let width = (ui.available_width() - 8.0).clamp(0.0, 230.0);
                    widgets::select("proxy-group", &self.group, width, colors).show_ui(ui, |ui| {
                        for &(name, _) in &groups {
                            if ui.selectable_label(*name == self.group, name).clicked() {
                                self.browse(name);
                            }
                        }
                    });
                });
            });
            self.members(ui, colors, &view, ready, data.switching, icons)
        } else {
            let group_width = (width * 0.30).clamp(156.0, 290.0);
            let (_, bounds) = ui.allocate_space(ui.available_size());
            let split = bounds.left() + group_width;
            let group_rect = bounds.with_max_x(split);
            let mut group_ui = ui.new_child(
                UiBuilder::new()
                    .id_salt("proxy-group-pane")
                    .layout(Layout::top_down(Align::Min))
                    .max_rect(group_rect),
            );
            group_ui.shrink_clip_rect(group_rect);
            if let Some(name) =
                group_list(&mut group_ui, colors, &view, &groups, &self.group, icons)
            {
                self.browse(name);
            }
            let member_rect = bounds.with_min_x(split + 16.0);
            let mut member_ui = ui.new_child(
                UiBuilder::new()
                    .id_salt("proxy-member-pane")
                    .layout(Layout::top_down(Align::Min))
                    .max_rect(member_rect),
            );
            member_ui.shrink_clip_rect(member_rect);
            self.members(&mut member_ui, colors, &view, ready, data.switching, icons)
        };

        let show_purity = settings.show_ip_purity;
        let (purity_clicked, speed_clicked) =
            widgets::floating_actions(ui, content_right, 1 + usize::from(show_purity), |ui| {
                let purity =
                    show_purity && ippuretest::show(ui, colors, data.ip_purity_testing.as_ref());
                let speed = speedtest::show(ui, colors, data.testing.as_ref());
                (purity, speed)
            });
        if purity_clicked || speed_clicked {
            let scope = self.test_scope(ui, &view);
            backend.send(if purity_clicked {
                Command::IpPureTest {
                    scope,
                    site: settings.ip_purity_site,
                }
            } else {
                Command::SpeedTest(scope)
            });
        }
        if let Some(selection) = selection {
            backend.send(Command::Select(selection));
        }
    }

    fn test_scope(&self, ui: &Ui, view: &ProxyView<'_>) -> TestScope {
        if ui.input(|input| input.pointer.primary_clicked() && input.modifiers.shift) {
            return TestScope::All;
        }
        let group = &view.catalog.proxies[&self.group];
        let member = view.hops(group).last().map_or("", |(name, _)| name);
        TestScope::Selected {
            group: self.group.clone(),
            member: member.to_owned(),
        }
    }

    fn browse(&mut self, name: &str) {
        if self.group != name {
            name.clone_into(&mut self.group);
            self.search.clear();
        }
    }

    fn members(
        &mut self,
        ui: &mut Ui,
        colors: Palette,
        view: &ProxyView<'_>,
        ready: bool,
        switching: bool,
        icons: &mut ProxiesIcons,
    ) -> (Option<Selection>, f32) {
        let group = &view.catalog.proxies[&self.group];
        let mut available = 0;
        let all = group.all.as_deref().unwrap_or_default();
        let mut selection = None;
        let can_switch = ready && group.selectable();

        let mut members = Vec::with_capacity(all.len());
        for name in all {
            let proxy = view.get(name);
            let latency = view.latency(name, proxy, &group.test_url);
            available += usize::from(matches!(latency, Latency::Measured(_)));
            members.push(Member {
                name,
                proxy,
                latency,
            });
        }
        header_row(ui, "member-title", 28.0, |ui| {
            ui.add(
                Label::new(theme::digits(
                    i18n::format("bclash.proxies.available", &[&available, &all.len()]),
                    13.0,
                    colors.muted,
                ))
                .show_tooltip_when_elided(false),
            )
            .on_hover_text(i18n::get("bclash.proxies.available_hint"));
            if switching {
                ui.spinner()
                    .on_hover_text(i18n::get("bclash.proxies.switching"));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if let Some(source) = view.icon(&self.group, group) {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    if !icons.paint(ui, rect, Some(source)) {
                        Icon::Proxy.paint(ui, rect.center(), 12.0, colors.muted);
                    }
                }
                ui.add(
                    Label::new(RichText::new(&self.group).size(19.0).strong())
                        .truncate()
                        .selectable(false)
                        .show_tooltip_when_elided(false),
                )
                .on_hover_text(&self.group);
            });
        });
        let route = view.route(group);
        let current = if route.is_empty() {
            i18n::get("bclash.proxies.outbound_auto").to_owned()
        } else {
            i18n::format("bclash.proxies.outbound", &[&route])
        };
        let search_changed = header_row(ui, "member-toolbar", 32.0, |ui| {
            let changed = widgets::search(
                ui,
                colors,
                &mut self.search,
                i18n::get("bclash.proxies.search"),
                widgets::SEARCH_WIDTH,
            )
            .changed();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    Label::new(RichText::new(&current).size(12.0).color(colors.secondary))
                        .truncate()
                        .selectable(false)
                        .show_tooltip_when_elided(false),
                )
                .on_hover_text(&current);
            });
            changed
        });
        if group.automatic() && !group.fixed.is_empty() {
            if ui
                .add_enabled(
                    can_switch,
                    Button::new(i18n::get("bclash.proxies.restore_auto")),
                )
                .clicked()
            {
                selection = Some(Selection::Automatic {
                    group: self.group.clone(),
                });
            }
        } else if !group.selectable() {
            widgets::caption(ui, i18n::get("bclash.proxies.auto_selected"), colors);
        }
        ui.separator();

        let query = self.search.trim().to_lowercase();
        if !query.is_empty() {
            members.retain(|member| member.name.to_lowercase().contains(&query));
        }
        if members.is_empty() {
            empty(
                ui,
                colors,
                if all.is_empty() {
                    i18n::get("bclash.proxies.group_empty")
                } else {
                    i18n::get("bclash.proxies.no_matches")
                },
            );
            return (selection, ui.max_rect().right());
        }

        let mut scroll = ScrollArea::vertical()
            .id_salt(("proxy-members", &self.group))
            .auto_shrink([false, false]);
        if search_changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let grid_width = ui.available_width() - ui.spacing().scroll.allocated_width();
        let columns = (((grid_width + CARD_GAP) / (216.0 + CARD_GAP)) as usize).clamp(1, 3);
        ui.spacing_mut().item_spacing.y = CARD_GAP;
        let visible_rows = members.len().div_ceil(columns);
        let content_height = visible_rows as f32 * (CARD_HEIGHT + CARD_GAP) - CARD_GAP;
        let reserved_rows = usize::from(content_height + CARD_HEIGHT > ui.available_height());
        let output = scroll.show_rows(ui, CARD_HEIGHT, visible_rows + reserved_rows, |ui, rows| {
            let width = (grid_width - CARD_GAP * (columns - 1) as f32).max(0.0) / columns as f32;
            for row in rows {
                if row >= visible_rows {
                    continue;
                }
                let start = row * columns;
                let end = (start + columns).min(members.len());
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), CARD_HEIGHT),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        for (column, member) in members[start..end].iter().enumerate() {
                            let clicked = ui
                                .push_id((member.name, start + column), |ui| {
                                    member.card(ui, colors, view, group, width, can_switch)
                                })
                                .inner;
                            if clicked {
                                selection = Some(Selection::Choose {
                                    group: self.group.clone(),
                                    member: member.name.to_owned(),
                                });
                            }
                        }
                    },
                );
            }
        });
        let content_right = output.inner_rect.left() + grid_width;
        (selection, content_right)
    }
}

fn header_row<R>(
    ui: &mut Ui,
    id: &'static str,
    height: f32,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), height));
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .layout(Layout::right_to_left(Align::Center))
            .max_rect(rect),
    );
    row.shrink_clip_rect(rect);
    contents(&mut row)
}

fn group_list<'a>(
    ui: &mut Ui,
    colors: Palette,
    view: &ProxyView<'_>,
    groups: &[(&'a String, &Proxy)],
    selected: &str,
    icons: &mut ProxiesIcons,
) -> Option<&'a str> {
    header_row(ui, "group-title", 28.0, |ui| {
        ui.label(theme::digits(
            i18n::format("bclash.proxies.group_count", &[&groups.len()]),
            13.0,
            colors.muted,
        ));
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.label(
                RichText::new(i18n::get("bclash.proxies.groups"))
                    .size(16.0)
                    .strong(),
            );
        });
    });
    ui.spacing_mut().item_spacing.y = 5.0;
    ScrollArea::vertical()
        .id_salt("proxy-groups")
        .auto_shrink([false, false])
        .show_rows(ui, GROUP_HEIGHT, groups.len(), |ui, rows| {
            let mut chosen = None;
            for &(name, group) in &groups[rows] {
                let clicked = ui
                    .push_id(name, |ui| {
                        group_card(ui, colors, view, name, group, name == selected, icons)
                    })
                    .inner;
                if clicked {
                    chosen = Some(name.as_str());
                }
            }
            chosen
        })
        .inner
}

fn group_card(
    ui: &mut Ui,
    colors: Palette,
    view: &ProxyView<'_>,
    name: &str,
    group: &Proxy,
    active: bool,
    icons: &mut ProxiesIcons,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), GROUP_HEIGHT),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, active, name));
    paint_card(ui, colors, rect, &response, active);
    let center = rect.left_center() + Vec2::new(23.0, 0.0);
    ui.painter().rect_filled(
        Rect::from_center_size(center, Vec2::splat(26.0)),
        6,
        colors.raised,
    );
    let (icon, tint) = if active {
        (Icon::Check, colors.accent_text)
    } else {
        (Icon::Proxy, colors.muted)
    };
    if !icons.paint(
        ui,
        Rect::from_center_size(center, Vec2::splat(19.0)),
        view.icon(name, group),
    ) {
        icon.paint(ui, center, 11.0, tint);
    }

    let left = rect.left() + 43.0;
    let right = rect.right() - 10.0;
    let purity = view.purity(name, Some(group));
    paint_node_name(
        ui,
        colors,
        Pos2::new(left, rect.top() + 17.0),
        right,
        name,
        purity,
    );

    let latency = view.latency(name, Some(group), &group.test_url);
    let bottom = rect.bottom() - 17.0;
    let details_right = match latency {
        Latency::Measured(_) | Latency::Unavailable => {
            latency.paint(ui, Pos2::new(right, bottom), colors).left() - 7.0
        }
        Latency::Untested | Latency::Unknown => right,
    };
    let mut details = text_job(&group.kind, 11.0, colors.muted);
    if !group.now.is_empty() {
        append(&mut details, "  ·  ", 11.0, colors.muted);
        append(&mut details, &group.now, 11.0, colors.secondary);
    }
    paint_line(ui, left, details_right, bottom, details);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.label(RichText::new(name).strong());
            ui.label(&group.kind);
            let route = view.route(group);
            if !route.is_empty() {
                ui.label(i18n::format("bclash.proxies.outbound", &[&route]));
            }
            ui.label(i18n::format("bclash.proxies.latency", &[&latency.label()]));
            if let Some(result) = purity {
                ui.label(ippuretest::details(view.purity_site, result));
            }
        })
        .clicked()
}

struct Member<'a> {
    name: &'a str,
    proxy: Option<&'a Proxy>,
    latency: Latency,
}

impl Member<'_> {
    fn card(
        &self,
        ui: &mut Ui,
        colors: Palette,
        view: &ProxyView<'_>,
        group: &Proxy,
        width: f32,
        can_switch: bool,
    ) -> bool {
        let active = self.name == group.now;
        let pinned = self.name == group.fixed;
        let clickable = can_switch && (!active || (group.automatic() && !pinned));
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(width, CARD_HEIGHT),
            if clickable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, clickable, active, self.name)
        });
        paint_card(ui, colors, rect, &response, active);
        let response = if clickable {
            response.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            response
        };

        let left = rect.left() + 12.0;
        let right = rect.right() - 12.0;
        let top = rect.top() + 20.0;
        let bottom = rect.bottom() - 20.0;
        let state = match (pinned, active) {
            (true, _) => i18n::get("bclash.proxies.pinned"),
            (_, true) => i18n::get("bclash.proxies.active"),
            _ => "",
        };
        let mut name_right = right;
        if !state.is_empty() {
            let badge = ui.painter().text(
                Pos2::new(right, top),
                Align2::RIGHT_CENTER,
                state,
                FontId::proportional(11.0),
                colors.accent_text,
            );
            name_right = badge.left() - 8.0;
        }
        let purity = view.purity(self.name, self.proxy);
        paint_node_name(
            ui,
            colors,
            Pos2::new(left, top),
            name_right,
            self.name,
            purity,
        );

        let kind = self
            .proxy
            .map(|proxy| proxy.kind.as_str())
            .filter(|kind| !kind.is_empty())
            .unwrap_or(i18n::get("bclash.proxies.type_unknown"));
        let udp = self.proxy.and_then(|proxy| proxy.udp);
        let delay = self.latency.paint(ui, Pos2::new(right, bottom), colors);
        let mut details = text_job(kind, 11.5, colors.muted);
        if udp == Some(true) {
            append(&mut details, "  UDP", 11.5, colors.accent_text);
        }
        if let Some((outbound, _)) = self.proxy.and_then(|proxy| view.hops(proxy).last()) {
            append(&mut details, "  →  ", 11.5, colors.muted);
            append(&mut details, outbound, 11.5, colors.secondary);
        }
        paint_line(ui, left, delay.left() - 8.0, bottom, details);

        response
            .on_hover_ui(|ui| {
                ui.label(RichText::new(self.name).strong());
                let udp = match udp {
                    Some(true) => i18n::get("bclash.proxies.udp_supported"),
                    Some(false) => i18n::get("bclash.proxies.udp_unsupported"),
                    None => i18n::get("bclash.proxies.udp_unknown"),
                };
                ui.label(format!("{kind}  {udp}  {}", self.latency.label()));
                if let Some(result) = purity {
                    ui.label(ippuretest::details(view.purity_site, result));
                }
                if let Some(proxy) = self.proxy {
                    let route = view.route(proxy);
                    if !route.is_empty() {
                        ui.label(i18n::format("bclash.proxies.outbound", &[&route]));
                    }
                }
                if !state.is_empty() {
                    ui.label(if active && pinned {
                        i18n::get("bclash.proxies.active_pinned")
                    } else {
                        state
                    });
                }
            })
            .clicked()
    }
}

struct ProxyView<'a> {
    catalog: &'a Catalog,
    configured: HashMap<&'a str, (usize, &'a ConfiguredGroup)>,
    providers: Option<&'a ProxyProviders>,
    tested: &'a HashMap<String, u16>,
    purity_site: IpPuritySite,
    purity: Option<&'a BTreeMap<String, IpPurity>>,
}

impl<'a> ProxyView<'a> {
    fn icon(&self, name: &str, proxy: &'a Proxy) -> Option<&'a str> {
        proxy
            .icon
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.configured
                    .get(name)?
                    .1
                    .icon
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }

    fn get(&self, name: &str) -> Option<&'a Proxy> {
        self.catalog
            .proxies
            .get(name)
            .or_else(|| self.providers?.get(name))
    }

    fn hops(&self, proxy: &'a Proxy) -> impl Iterator<Item = (&'a str, Option<&'a Proxy>)> + '_ {
        let mut visited = HashSet::new();
        std::iter::successors(
            Some((proxy.now.as_str(), self.get(&proxy.now))),
            |(_, next)| {
                let name = (*next)?.now.as_str();
                Some((name, self.get(name)))
            },
        )
        .take_while(move |(name, _)| !name.is_empty() && visited.insert(*name))
    }

    fn route(&self, proxy: &'a Proxy) -> String {
        self.hops(proxy)
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
            .join(" → ")
    }

    fn purity(&self, name: &str, proxy: Option<&'a Proxy>) -> Option<&IpPurity> {
        let results = self.purity?;
        let target = proxy
            .and_then(|proxy| self.hops(proxy).last())
            .map_or(name, |(name, _)| name);
        results.get(target)
    }

    fn latency(&self, name: &str, proxy: Option<&'a Proxy>, test_url: &'a str) -> Latency {
        let Some(proxy) = proxy else {
            return self.tested_latency(name).unwrap_or(Latency::Unknown);
        };
        let mut leaf = name;
        for (hop, _) in self.hops(proxy) {
            leaf = hop;
        }
        if let Some(latency) = self.tested_latency(leaf) {
            return latency;
        }

        let mut url = test_url;
        let proxies = std::iter::once(Some(proxy)).chain(self.hops(proxy).map(|(_, next)| next));
        for proxy in proxies {
            let Some(proxy) = proxy else {
                return Latency::Unknown;
            };
            if url.is_empty() {
                url = &proxy.test_url;
            }
            match proxy.health(url) {
                (false, _) => return Latency::Unavailable,
                (true, Some(delay)) => return Latency::Measured(delay),
                (true, None) => {}
            }
        }
        Latency::Untested
    }

    fn tested_latency(&self, name: &str) -> Option<Latency> {
        let delay = *self.tested.get(name)?;
        Some(if delay == 0 {
            Latency::Unavailable
        } else {
            Latency::Measured(delay)
        })
    }
}

#[derive(Clone, Copy)]
enum Latency {
    Measured(u16),
    Unavailable,
    Untested,
    Unknown,
}

impl Latency {
    fn label(self) -> String {
        match self {
            Self::Measured(delay) => i18n::format("bclash.common.milliseconds", &[&delay]),
            Self::Unavailable => i18n::get("bclash.proxies.latency_unavailable").to_owned(),
            Self::Untested => i18n::get("bclash.proxies.latency_untested").to_owned(),
            Self::Unknown => i18n::get("bclash.proxies.latency_unknown").to_owned(),
        }
    }

    fn paint(self, ui: &Ui, pos: Pos2, colors: Palette) -> Rect {
        let tint = match self {
            Self::Measured(delay) if delay >= 250 => colors.orange,
            Self::Measured(_) => colors.green,
            Self::Unavailable => colors.red,
            Self::Untested | Self::Unknown => colors.muted,
        };
        ui.painter().text(
            pos,
            Align2::RIGHT_CENTER,
            self.label(),
            FontId::proportional(12.0),
            tint,
        )
    }
}

fn paint_card(ui: &Ui, colors: Palette, rect: Rect, response: &Response, active: bool) {
    let fill = if active {
        colors.selected
    } else {
        colors.surface
    };
    let hovered = response.hovered() && response.sense.senses_click();
    let fill = fill.lerp_to_gamma(colors.overlay, if hovered { 0.05 } else { 0.0 });
    let border = if response.has_focus() {
        colors.accent_text
    } else if active {
        colors.selected.lerp_to_gamma(colors.accent, 0.35)
    } else {
        colors.line
    };
    ui.painter().rect(
        rect,
        8,
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    if active {
        let marker = Rect::from_center_size(
            rect.left_center() + Vec2::new(1.5, 0.0),
            Vec2::new(3.0, 20.0),
        );
        ui.painter().rect_filled(marker, 1, colors.accent);
    }
}

fn text_job(text: &str, size: f32, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    append(&mut job, text, size, color);
    job
}

fn append(job: &mut LayoutJob, text: &str, size: f32, color: Color32) {
    job.append(
        text,
        0.0,
        TextFormat::simple(FontId::proportional(size), color),
    );
}

fn paint_node_name(
    ui: &Ui,
    colors: Palette,
    origin: Pos2,
    right: f32,
    name: &str,
    purity: Option<&IpPurity>,
) {
    let title = text_job(name, 14.0, colors.text);
    let Some(purity) = purity else {
        paint_line(ui, origin.x, right, origin.y, title);
        return;
    };
    let painter = ui.painter();
    let tint = colors.accent_text;
    let badge = painter.layout_no_wrap(purity.score_label(), FontId::proportional(11.0), tint);
    let badge_width = badge.size().x + 10.0;
    let gap = 6.0;
    let name_right = right - badge_width - gap;
    if name_right - origin.x < 18.0 {
        paint_line(ui, origin.x, right, origin.y, title);
        return;
    }
    let badge_left = paint_line(ui, origin.x, name_right, origin.y, title) + gap;
    let rect = Rect::from_min_size(
        Pos2::new(badge_left, origin.y - 8.0),
        Vec2::new(badge_width, 16.0),
    );
    painter.rect_filled(rect, 4, tint.gamma_multiply(0.16));
    painter.galley(rect.center() - badge.size() * 0.5, badge, tint);
}

fn paint_line(ui: &Ui, left: f32, right: f32, center_y: f32, mut job: LayoutJob) -> f32 {
    if right <= left {
        return left;
    }
    job.wrap.max_width = right - left;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let origin = Pos2::new(left, center_y - galley.size().y * 0.5);
    let end = left + galley.size().x;
    ui.painter().galley(origin, galley, Color32::PLACEHOLDER);
    end
}
