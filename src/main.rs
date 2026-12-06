#![cfg_attr(windows, windows_subsystem = "windows")]

mod client;
mod config;
mod core;
mod desktop;
mod i18n;
mod model;
mod settings;
mod traffic;
mod ui;

use std::error::Error;

use eframe::egui;

fn main() -> Result<(), Box<dyn Error>> {
    let (directory, restarting) = desktop::launch_context()?;
    let paths = core::Paths::new(directory, restarting);
    let preferences = settings::Preferences::load(paths.config_dir.join("settings.json"));
    let saved = preferences.values.clone();
    let startup_error = if desktop::SUPPORTED && saved.auto_elevate && !desktop::is_elevated() {
        match desktop::request_elevation(&paths.config_dir) {
            Ok(()) => return Ok(()),
            Err(error) => Some(desktop::elevation_error(error)),
        }
    } else {
        None
    };
    let hidden = desktop::SUPPORTED && saved.start_hidden && !restarting && startup_error.is_none();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png"))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(saved.initial_size())
            .with_maximized(saved.remember_window && saved.window_maximized)
            .with_decorations(saved.system_frame)
            .with_visible(!hidden)
            .with_app_id("b-clash")
            .with_icon(icon.clone()),
        ..Default::default()
    };
    eframe::run_native(
        i18n::get("bclash.app.name"),
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::App::new(
                cc,
                paths,
                icon,
                preferences,
                hidden,
                startup_error,
            )?))
        }),
    )?;
    Ok(())
}
