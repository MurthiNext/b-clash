use chrono::{DateTime, Datelike, Local};
use eframe::egui::{Label, RichText, ScrollArea, Ui};

use crate::{
    domain::{BackendState, Feed, GeoFileStatus, ProviderResource},
    t,
};

use super::{
    pages::{bytes, feed_error},
    theme::Palette,
    widgets::caption,
};

const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

pub(super) fn show(ui: &mut Ui, colors: Palette, data: &BackendState) {
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            proxy_section(ui, colors, data);
            ui.add_space(10.0);
            rule_section(ui, colors, data);
            ui.add_space(10.0);
            geo_section(ui, colors, data);
        });
}

fn proxy_section(ui: &mut Ui, colors: Palette, data: &BackendState) {
    section(
        ui,
        colors,
        t!("bclash.resources.proxies"),
        &data.proxy_providers,
        |ui, providers| {
            if providers.resources.is_empty() {
                caption(ui, t!("bclash.resources.no_proxies"), colors);
            }
            for (index, (name, provider)) in providers.resources.iter().enumerate() {
                row_title(ui, index, name);
                let nodes = t!("bclash.resources.nodes", provider.proxy_count);
                let quota = provider.subscription.as_ref().and_then(|info| info.quota());
                ui.horizontal_wrapped(|ui| {
                    caption(ui, &nodes, colors);
                    if let Some((remaining, total)) = quota {
                        let text = t!("bclash.resources.quota", bytes(remaining), bytes(total));
                        let tint = if remaining == 0 {
                            colors.orange
                        } else {
                            colors.accent_text
                        };
                        ui.label(RichText::new(text).size(12.0).strong().color(tint));
                    } else {
                        caption(ui, t!("bclash.resources.no_quota"), colors);
                    }
                });
                provider_status(
                    ui,
                    colors,
                    &provider.source,
                    data.proxy_update_intervals.get(name),
                );
            }
        },
    );
}

fn rule_section(ui: &mut Ui, colors: Palette, data: &BackendState) {
    section(
        ui,
        colors,
        t!("bclash.resources.rules"),
        &data.rule_providers,
        |ui, rules| {
            if rules.providers.is_empty() {
                caption(ui, t!("bclash.resources.no_rules"), colors);
            }
            for (index, (name, provider)) in rules.providers.iter().enumerate() {
                row_title(ui, index, name);
                let count = t!("bclash.rules.count", provider.rule_count);
                caption(ui, &count, colors);
                provider_status(
                    ui,
                    colors,
                    &provider.source,
                    data.rule_update_intervals.get(name),
                );
            }
        },
    );
}

fn geo_section(ui: &mut Ui, colors: Palette, data: &BackendState) {
    section(
        ui,
        colors,
        t!("bclash.resources.geo"),
        &data.geo,
        |ui, geo| {
            let schedule = match (geo.config.geo_auto_update, geo.config.geo_update_interval) {
                (Some(false), _) => t!("bclash.resources.auto_off").to_owned(),
                (Some(true), Some(hours)) if hours > 0 => {
                    t!("bclash.resources.geo_interval", hours)
                }
                (Some(true), Some(_)) => t!("bclash.resources.invalid_interval").to_owned(),
                (Some(true), None) => t!("bclash.resources.auto_on").to_owned(),
                (None, _) => t!("bclash.resources.auto_unknown").to_owned(),
            };
            let files = match &geo.files {
                Ok(files) => files,
                Err(error) => {
                    ui.label(RichText::new(error).size(12.0).color(colors.orange));
                    return;
                }
            };
            for (index, file) in files.iter().enumerate() {
                row_title(ui, index, &file.label);
                caption(ui, &file.name, colors);
                let (status, color) = match file.status {
                    GeoFileStatus::Present(Some(modified)) => {
                        let time = DateTime::<Local>::from(modified).format(TIME_FORMAT);
                        (t!("bclash.resources.file_modified", time), colors.muted)
                    }
                    GeoFileStatus::Present(None) => {
                        (t!("bclash.resources.time_unknown").to_owned(), colors.muted)
                    }
                    GeoFileStatus::Missing => (
                        t!("bclash.resources.file_missing").to_owned(),
                        colors.orange,
                    ),
                    GeoFileStatus::Unavailable => (
                        t!("bclash.resources.file_unavailable").to_owned(),
                        colors.orange,
                    ),
                };
                ui.horizontal_wrapped(|ui| {
                    caption(ui, &schedule, colors);
                    let response = ui.label(RichText::new(status).size(11.0).color(color));
                    if matches!(file.status, GeoFileStatus::Present(Some(_))) {
                        response.on_hover_text(t!("bclash.resources.geo_note"));
                    }
                });
            }
        },
    );
}

fn section<T>(
    ui: &mut Ui,
    colors: Palette,
    title: &'static str,
    feed: &Feed<T>,
    content: impl FnOnce(&mut Ui, &T),
) {
    ui.label(RichText::new(title).size(15.0).strong());
    feed_error(ui, colors, feed);
    if feed.error.is_some() && feed.value.is_none() {
        return;
    }
    colors.card(10).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        if let Some(value) = &feed.value {
            content(ui, value);
        } else {
            caption(ui, t!("bclash.common.loading"), colors);
        }
    });
}

fn row_title(ui: &mut Ui, index: usize, name: &str) {
    if index > 0 {
        ui.separator();
    }
    ui.add(Label::new(RichText::new(name).strong()).truncate());
}

fn provider_status(
    ui: &mut Ui,
    colors: Palette,
    source: &ProviderResource,
    interval: Option<&i64>,
) {
    let schedule = match source.vehicle_type.as_str() {
        "HTTP" => match interval {
            Some(seconds) if *seconds > 0 => t!("bclash.resources.provider_interval", seconds),
            Some(_) => t!("bclash.resources.auto_off").to_owned(),
            None => t!("bclash.resources.auto_unknown").to_owned(),
        },
        "File" => t!("bclash.resources.local_file").to_owned(),
        "Inline" => t!("bclash.resources.inline").to_owned(),
        _ => source.vehicle_type.clone(),
    };
    let updated_at = source
        .updated_at
        .as_deref()
        .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
        .filter(|time| time.year() > 1)
        .map_or_else(
            || t!("bclash.resources.time_unknown").to_owned(),
            |time| {
                t!(
                    "bclash.resources.updated_at",
                    time.with_timezone(&Local).format(TIME_FORMAT)
                )
            },
        );
    ui.horizontal_wrapped(|ui| {
        caption(ui, &schedule, colors);
        caption(ui, &updated_at, colors);
    });
}
