//! Orical Sauvegarde — copie offline des dossiers utilisateur vers un disque externe.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backup;
mod compare;
mod config;
mod folders;
mod history;
mod job;
mod model;
mod scan;
mod state;
mod theme;
mod ui;
mod util;
mod volume;

use std::sync::Arc;

fn main() -> eframe::Result {
    install_panic_hook();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Orical Sauvegarde")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([980.0, 640.0])
            .with_icon(Arc::new(app_icon())),
        ..Default::default()
    };
    eframe::run_native(
        "Orical Sauvegarde",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(app::OricalApp::new(&cc.egui_ctx)))
        }),
    )
}

fn install_panic_hook() {
    let path = config::panic_log_path();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, format!("{info}\n"));
    }));
}

fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png")).expect("logo")
}
