#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    HitTest, WINDOW_CHILD_ARG, WindowHost, autostart_enabled, is_elevated, request_elevation,
    run_tray, run_window_child, set_autostart,
};

use crate::i18n;

pub const SUPPORTED: bool = cfg!(windows);
pub const WINDOW_RESIZE_GRIP: f32 = 5.0;

pub fn launch_context() -> std::io::Result<(std::path::PathBuf, bool)> {
    let directory = dirs::config_dir()
        .ok_or_else(|| std::io::Error::other("Cannot locate the user configuration directory"))?
        .join("b-clash");
    #[cfg(windows)]
    if let Some(context) = windows::elevated_context(&directory) {
        return Ok(context);
    }
    Ok((directory, false))
}

#[cfg(not(windows))]
mod unsupported {
    use std::{io, path::Path};

    pub struct WindowHost;

    impl WindowHost {
        pub fn attach(&self, _: &eframe::CreationContext<'_>) {}

        pub fn page(&self, _: crate::ui::Page) {}

        pub fn filter(&self, _: Option<crate::model::LogLevel>) {}

        pub fn clear_logs(&self) {}

        pub fn clear_switch_error(&self) {}

        pub fn set_tray_enabled(&self, _: bool) {}

        pub fn disconnected(&self) -> bool {
            false
        }

        pub fn take_error(&self) -> Option<Option<String>> {
            None
        }
    }

    pub struct HitTest;

    impl HitTest {
        pub fn new(_: &eframe::CreationContext<'_>) -> Option<Self> {
            None
        }

        pub fn set_drag_regions(
            &self,
            _: &eframe::egui::Context,
            _: Option<[eframe::egui::Rect; 2]>,
        ) {
        }
    }

    pub fn autostart_enabled() -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn set_autostart(_: bool) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn is_elevated() -> bool {
        false
    }

    pub fn request_elevation(_: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(not(windows))]
pub use unsupported::*;

pub fn elevation_error(error: std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::Interrupted {
        i18n::get("bclash.desktop.elevation_cancelled").to_owned()
    } else {
        i18n::format("bclash.desktop.elevation_failed", &[&error])
    }
}
