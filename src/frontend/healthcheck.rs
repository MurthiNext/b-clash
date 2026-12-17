use eframe::egui::Ui;

use crate::{domain::TestProgress, i18n};

use super::{
    theme::Palette,
    widgets::{self, Icon},
};

pub(super) fn show(ui: &mut Ui, colors: Palette, healthchecking: Option<&TestProgress>) -> bool {
    let shortcuts = i18n::get("bclash.healthcheck.shortcuts");
    let hint = match healthchecking {
        Some(healthchecking) if healthchecking.total > 0 => {
            let progress = i18n::format(
                "bclash.healthcheck.progress",
                &[
                    &healthchecking.done,
                    &healthchecking.total,
                    &healthchecking.available,
                ],
            );
            format!("{shortcuts}\n{progress}")
        }
        Some(_) => format!("{shortcuts}\n{}", i18n::get("bclash.healthcheck.running")),
        None => shortcuts.to_owned(),
    };
    widgets::floating_test(
        ui,
        colors,
        Icon::Gauge,
        i18n::get("bclash.healthcheck.selected"),
        hint,
        healthchecking,
    )
}
