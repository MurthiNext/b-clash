use chrono::{DateTime, Local, Utc};
use eframe::egui::Ui;

use crate::{
    domain::{IpPurity, TestProgress},
    i18n,
    settings::IpPuritySite,
};

use super::{
    theme::Palette,
    widgets::{self, Icon},
};

const TIME_FORMAT: &str = "%Y-%m-%d %H:%M";

pub(super) fn show(ui: &mut Ui, colors: Palette, testing: Option<&TestProgress>) -> bool {
    let shortcuts = i18n::get("bclash.ippuretest.shortcuts");
    let hint = match testing {
        Some(testing) if testing.total > 0 => {
            let progress = i18n::format(
                "bclash.ippuretest.progress",
                &[&testing.done, &testing.total],
            );
            format!("{shortcuts}\n{progress}")
        }
        Some(_) => format!("{shortcuts}\n{}", i18n::get("bclash.ippuretest.running")),
        None => shortcuts.to_owned(),
    };
    widgets::floating_test(
        ui,
        colors,
        Icon::Leaf,
        i18n::get("bclash.ippuretest.selected"),
        hint,
        testing,
    )
}

pub(super) fn details(site: IpPuritySite, result: &IpPurity) -> String {
    let details = i18n::format(
        "bclash.ippuretest.details",
        &[&site.label(), &result.ip, &result.score_label()],
    );
    if result.tested_at == 0 {
        return details;
    }
    let Some(time) = i64::try_from(result.tested_at)
        .ok()
        .and_then(|seconds| DateTime::<Utc>::from_timestamp(seconds, 0))
    else {
        return details;
    };
    let time = time.with_timezone(&Local).format(TIME_FORMAT);
    format!(
        "{details}\n{}",
        i18n::format("bclash.ippuretest.tested_at", &[&time])
    )
}
