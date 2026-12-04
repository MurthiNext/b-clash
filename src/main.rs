#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod client;
mod config;
mod core;
mod model;
mod ui;

use std::{error::Error, path::PathBuf};

use eframe::egui;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = match args.next() {
        None => None,
        Some(arg) if arg == "-h" || arg == "--help" => {
            println!("Usage: b-clash [--config <path>]");
            return Ok(());
        }
        Some(arg) if arg == "--config" && args.len() == 1 => args.next().map(PathBuf::from),
        Some(_) => return Err("Usage: b-clash [--config <path>]".into()),
    };
    let paths = core::Paths::new(path)?;
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png"))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 680.0])
            .with_min_inner_size([800.0, 550.0])
            .with_decorations(false)
            .with_app_id("b-clash")
            .with_icon(icon.clone()),
        ..Default::default()
    };
    eframe::run_native(
        "B Clash",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, paths, icon)?))),
    )?;
    Ok(())
}
