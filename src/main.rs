// Pas de console derrière la fenêtre dans la version finale.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotation;
mod app;
mod document;
mod export;
mod form;
mod history;
#[cfg(windows)]
mod print;
mod signature;
mod text;
mod theme;

use eframe::egui;

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icone.png"))
        .expect("icône intégrée valide");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("Plume PDF ", env!("CARGO_PKG_VERSION")))
            .with_inner_size([1280.0, 850.0])
            .with_min_inner_size([960.0, 520.0])
            .with_icon(icon),
        ..Default::default()
    };
    // Permet « Ouvrir avec… » et l'association des fichiers .pdf.
    let file = std::env::args_os().nth(1).map(Into::into);
    eframe::run_native(
        "Plume PDF",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, file)))),
    )
}
