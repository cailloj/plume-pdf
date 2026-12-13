//! Apparence : police du système, gris neutres, un seul accent bleu.
//!
//! Le parti pris est celui des visionneuses discrètes : la barre d'outils
//! s'efface (boutons sans cadre jusqu'au survol), la page est le seul objet
//! mis en valeur. Clair et sombre suivent le réglage de Windows.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, Vec2,
};
use std::sync::Arc;

/// Couleurs d'un mode (clair ou sombre).
#[derive(Clone, Copy)]
pub struct Palette {
    /// Fond derrière les pages.
    pub canvas: Color32,
    /// Barres et fenêtres.
    pub chrome: Color32,
    /// Filets de séparation et contours au repos.
    pub hairline: Color32,
    /// Contours au survol.
    pub hairline_strong: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub accent: Color32,
    /// Fond d'un champ de saisie.
    pub field: Color32,
    /// Fond d'un bouton survolé, puis enfoncé.
    pub hover: Color32,
    pub pressed: Color32,
}

pub const LIGHT: Palette = Palette {
    canvas: Color32::from_rgb(0xE5, 0xE5, 0xE8),
    chrome: Color32::from_rgb(0xF7, 0xF7, 0xF8),
    hairline: Color32::from_rgb(0xD9, 0xD9, 0xDE),
    hairline_strong: Color32::from_rgb(0xC2, 0xC2, 0xC8),
    text: Color32::from_rgb(0x1D, 0x1D, 0x1F),
    secondary: Color32::from_rgb(0x6E, 0x6E, 0x73),
    accent: Color32::from_rgb(0x0A, 0x6C, 0xFF),
    field: Color32::WHITE,
    hover: Color32::from_rgb(0xE8, 0xE8, 0xEB),
    pressed: Color32::from_rgb(0xDC, 0xDC, 0xE0),
};

pub const DARK: Palette = Palette {
    canvas: Color32::from_rgb(0x1E, 0x1E, 0x20),
    chrome: Color32::from_rgb(0x2A, 0x2A, 0x2D),
    hairline: Color32::from_rgb(0x3A, 0x3A, 0x3E),
    hairline_strong: Color32::from_rgb(0x52, 0x52, 0x57),
    text: Color32::from_rgb(0xF2, 0xF2, 0xF4),
    secondary: Color32::from_rgb(0x9A, 0x9A, 0xA0),
    accent: Color32::from_rgb(0x3D, 0x8B, 0xFF),
    field: Color32::from_rgb(0x1F, 0x1F, 0x22),
    hover: Color32::from_rgb(0x38, 0x38, 0x3C),
    pressed: Color32::from_rgb(0x44, 0x44, 0x49),
};

pub fn palette(ctx: &egui::Context) -> Palette {
    if ctx.global_style().visuals.dark_mode {
        DARK
    } else {
        LIGHT
    }
}

/// Famille demi-grasse, pour les titres des fenêtres.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.style_mut_of(Theme::Light, |style| apply(style, &LIGHT, false));
    ctx.style_mut_of(Theme::Dark, |style| apply(style, &DARK, true));
}

/// Segoe UI, la police du système, devant les polices fournies avec egui
/// (gardées en secours pour les caractères absents).
fn install_fonts(ctx: &egui::Context) {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let read = |name: &str| std::fs::read(format!("{windows}\\Fonts\\{name}")).ok();
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    if let Some(regular) = read("segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe".into(), Arc::new(FontData::from_owned(regular)));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "segoe".into());
        }
    }
    let mut semibold = fallback;
    if let Some(data) = read("seguisb.ttf") {
        fonts.font_data.insert(
            "segoe-semibold".into(),
            Arc::new(FontData::from_owned(data)),
        );
        semibold.insert(0, "segoe-semibold".into());
    }
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), semibold);
    ctx.set_fonts(fonts);
}

fn apply(style: &mut egui::Style, p: &Palette, dark: bool) {
    use FontFamily::{Monospace, Proportional};
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.5, Proportional)),
        (TextStyle::Body, FontId::new(13.0, Proportional)),
        (TextStyle::Button, FontId::new(13.0, Proportional)),
        (TextStyle::Heading, semibold(17.0)),
        (TextStyle::Monospace, FontId::new(12.0, Monospace)),
    ]
    .into();

    let spacing = &mut style.spacing;
    spacing.item_spacing = Vec2::new(4.0, 6.0);
    spacing.button_padding = Vec2::new(9.0, 3.0);
    spacing.interact_size.y = 26.0;
    spacing.window_margin = Margin::same(20);
    spacing.menu_margin = Margin::same(5);
    spacing.icon_spacing = 6.0;

    let v = &mut style.visuals;
    v.dark_mode = dark;
    v.override_text_color = None;
    v.weak_text_color = Some(p.secondary);
    v.panel_fill = p.chrome;
    v.window_fill = p.chrome;
    v.window_stroke = Stroke::new(1.0, p.hairline);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    let shadow_alpha = if dark { 120 } else { 38 };
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(shadow_alpha),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(shadow_alpha / 2 + 6),
    };
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.hover;
    v.hyperlink_color = p.accent;
    v.error_fg_color = if dark {
        Color32::from_rgb(0xFF, 0x6B, 0x6B)
    } else {
        Color32::from_rgb(0xC9, 0x2A, 0x2A)
    };
    v.selection.bg_fill = p.accent.gamma_multiply(if dark { 0.35 } else { 0.16 });
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.text_cursor.stroke = Stroke::new(1.5, p.accent);

    let radius = CornerRadius::same(6);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.chrome;
    w.noninteractive.weak_bg_fill = p.chrome;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.hairline);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = radius;
    // Au repos : un bouton encadré ressemble à un bouton de dialogue du système
    // (fond de champ, filet fin) ; ceux de la barre d'outils cachent ce cadre.
    for (state, fill, stroke) in [
        (&mut w.inactive, p.field, p.hairline),
        (&mut w.hovered, p.hover, p.hairline),
        (&mut w.active, p.pressed, p.hairline_strong),
        (&mut w.open, p.hover, p.hairline),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.fg_stroke = Stroke::new(1.0, p.text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
}

/// Cadre des fenêtres de dialogue : marges larges, coins arrondis, ombre douce.
pub fn dialog(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::window(&ctx.global_style())
}

/// Bouton principal d'un dialogue : plein, à l'accent, texte blanc.
pub fn primary(ui: &egui::Ui, text: &str) -> egui::Button<'static> {
    let accent = palette(ui.ctx()).accent;
    egui::Button::new(egui::RichText::new(text.to_owned()).color(Color32::WHITE))
        .fill(accent)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(84.0, 0.0))
}

/// Rangée de boutons d'un dialogue, alignée à droite, sur une largeur fixe.
/// Les boutons s'ajoutent de droite à gauche : le principal en premier.
pub fn buttons(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(10.0);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 0.0),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    );
}
