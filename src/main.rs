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
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(desktop::WINDOW_CHILD_ARG.as_ref()) {
        return desktop::run_window_child();
    }
    let (directory, restarting) = desktop::launch_context()?;
    let paths = core::Paths::new(directory, restarting);
    let preferences = settings::Preferences::load(paths.config_dir.join("settings.json"));
    let saved = &preferences.values;
    let startup_error = if desktop::SUPPORTED && saved.auto_elevate && !desktop::is_elevated() {
        match desktop::request_elevation(&paths.config_dir) {
            Ok(()) => return Ok(()),
            Err(error) => Some(desktop::elevation_error(error)),
        }
    } else {
        None
    };
    let managed = core::Managed::new(paths, saved.github_proxy)?;
    #[cfg(windows)]
    {
        desktop::run_tray(&managed, preferences, restarting, startup_error)
    }
    #[cfg(not(windows))]
    {
        let mut preferences = preferences;
        ui::WindowState::default().show(&managed, &mut preferences, None, startup_error)?;
        Ok(())
    }
}
