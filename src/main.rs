#![cfg_attr(windows, windows_subsystem = "windows")]

mod backend;
mod desktop;
mod domain;
mod frontend;
mod i18n;
mod settings;

pub(crate) const APP_NAME: &str = "B Clash";

use std::{error::Error, sync::Arc};

fn main() -> Result<(), Box<dyn Error>> {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(desktop::WINDOW_CHILD_ARG.as_ref()) {
        return desktop::run_window_child();
    }
    let (directory, restarting) = desktop::launch_context()?;
    let paths = backend::Paths::new(directory, restarting);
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
    let backend = Arc::new(backend::Backend::start(
        paths,
        saved.github_proxy,
        saved.healthcheck_on_start,
        saved.system_proxy,
    )?);
    let client = frontend::LocalBackend::new(backend);
    #[cfg(windows)]
    {
        desktop::run_tray(&client, preferences, restarting, startup_error)
    }
    #[cfg(not(windows))]
    {
        let mut preferences = preferences;
        frontend::WindowState::default().show(&client, &mut preferences, None, startup_error)?;
        Ok(())
    }
}
