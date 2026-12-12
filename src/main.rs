// Pas de console derrière la fenêtre dans la version finale.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotation;
mod app;
mod document;
mod export;
mod signature;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lecteur PDF")
            .with_inner_size([1180.0, 850.0])
            .with_min_inner_size([640.0, 400.0])
            .with_icon(icon()),
        ..Default::default()
    };
    // Permet « Ouvrir avec… » et l'association des fichiers .pdf.
    let file = std::env::args_os().nth(1).map(Into::into);
    eframe::run_native(
        "Lecteur PDF",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc, file)))),
    )
}

/// Feuille blanche sur fond rouge, traversée d'un trait bleu.
fn icon() -> egui::IconData {
    const SIDE: usize = 64;
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let wave = 44.0 + 5.0 * (x as f32 / 4.5).sin();
            let color = if !(14..50).contains(&x) || !(8..56).contains(&y) {
                [200, 45, 45]
            } else if (20..44).contains(&x) && (y as f32 - wave).abs() < 2.0 {
                [20, 50, 150]
            } else if (20..44).contains(&x) && matches!(y, 16..=18 | 23..=25 | 30..=32) {
                [190, 190, 190]
            } else {
                [255, 255, 255]
            };
            rgba.extend(color);
            rgba.push(255);
        }
    }
    egui::IconData {
        rgba,
        width: SIDE as u32,
        height: SIDE as u32,
    }
}
