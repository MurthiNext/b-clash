#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Tray, autostart_enabled, is_elevated, request_elevation, set_autostart};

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

    pub struct Tray;

    impl Tray {
        pub fn new(_: &eframe::CreationContext<'_>) -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub fn set_enabled(&self, _: bool) -> io::Result<()> {
            Ok(())
        }

        pub fn is_hidden(&self) -> bool {
            false
        }

        pub fn hide(&self) -> bool {
            false
        }

        pub fn exit_requested(&self) -> bool {
            false
        }

        pub fn set_drag_regions(&self, _: Option<[eframe::egui::Rect; 2]>) {}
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
