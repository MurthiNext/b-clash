use eframe::egui::Ui;

use crate::{domain::TestProgress, i18n};

use super::{
    theme::Palette,
    widgets::{self, Icon},
};

pub(super) fn show(ui: &mut Ui, colors: Palette, testing: Option<&TestProgress>) -> bool {
    let shortcuts = i18n::get("bclash.speedtest.shortcuts");
    let hint = match testing {
        Some(testing) if testing.total > 0 => {
            let progress = i18n::format(
                "bclash.speedtest.progress",
                &[&testing.done, &testing.total, &testing.available],
            );
            format!("{shortcuts}\n{progress}")
        }
        Some(_) => format!("{shortcuts}\n{}", i18n::get("bclash.speedtest.running")),
        None => shortcuts.to_owned(),
    };
    widgets::floating_test(
        ui,
        colors,
        Icon::Gauge,
        i18n::get("bclash.speedtest.selected"),
        hint,
        testing,
    )
}
