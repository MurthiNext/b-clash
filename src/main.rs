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

fn main() -> Result<(), Box<dyn Error>> {
    let (directory, restarting) = desktop::launch_context()?;
    let paths = core::Paths::new(directory, restarting);
    let mut preferences = settings::Preferences::load(paths.config_dir.join("settings.json"));
    let saved = &preferences.values;
    let mut startup_error = if desktop::SUPPORTED && saved.auto_elevate && !desktop::is_elevated() {
        match desktop::request_elevation(&paths.config_dir) {
            Ok(()) => return Ok(()),
            Err(error) => Some(desktop::elevation_error(error)),
        }
    } else {
        None
    };
    let tray = if desktop::SUPPORTED {
        match desktop::Tray::new() {
            Ok(tray) => {
                if let Err(error) = tray.set_enabled(saved.uses_tray()) {
                    startup_error.get_or_insert_with(|| error.to_string());
                }
                Some(tray)
            }
            Err(error) => {
                startup_error
                    .get_or_insert_with(|| i18n::format("bclash.desktop.tray_init", &[&error]));
                None
            }
        }
    } else {
        None
    };
    let mut in_tray = saved.start_hidden
        && !restarting
        && startup_error.is_none()
        && tray.as_ref().is_some_and(desktop::Tray::is_enabled);
    let managed = core::Managed::new(paths, saved.github_proxy)?;
    let mut window = ui::WindowState::default();
    loop {
        if in_tray
            && let Some(tray) = &tray
            && !tray.wait_for_open()?
        {
            break;
        }
        in_tray = window.show(
            &managed,
            &mut preferences,
            tray.as_ref(),
            startup_error.take(),
        )?;
        if !in_tray {
            break;
        }
    }
    Ok(())
}
