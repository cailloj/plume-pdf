//! Création de la signature (dessinée, tapée ou importée) et mémorisation locale.

use crate::annotation::{FontKind, Fonts, Item, Kind, Picture};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const BLUE: [u8; 3] = [20, 50, 150];
pub const BLACK: [u8; 3] = [0, 0, 0];

const CANVAS: Vec2 = Vec2::new(520.0, 200.0);
const PEN_WIDTH: f32 = 2.6;
/// Côté maximal conservé pour une image importée.
const MAX_PICTURE: u32 = 1200;

#[derive(Clone)]
pub struct Signature {
    pub kind: Kind,
    /// Largeur / hauteur.
    pub aspect: f32,
    pub color: [u8; 3],
}

impl Signature {
    /// Élément prêt à poser, à une taille courante pour une signature.
    pub fn to_item(&self, fonts: &Fonts) -> Item {
        let width = (60.0 * self.aspect).min(160.0);
        let mut item = Item {
            id: 0,
            page: 0,
            pos: [0.0; 2],
            size: [width, width / self.aspect],
            color: self.color,
            kind: self.kind.clone(),
        };
        item.refit(fonts);
        item
    }

    /// Signature mémorisée lors d'une session précédente.
    pub fn load() -> Option<Self> {
        let dir = folder()?;
        if let Ok(picture) = open_picture(&dir.join("signature.png")) {
            return Some(Self::from_picture(picture));
        }
        Self::parse(&std::fs::read_to_string(dir.join("signature.txt")).ok()?)
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = folder().ok_or("dossier de configuration introuvable")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Self::forget();
        if let Kind::Image(picture) = &self.kind {
            image::save_buffer(
                dir.join("signature.png"),
                &picture.rgba,
                picture.width,
                picture.height,
                image::ColorType::Rgba8,
            )
            .map_err(|e| e.to_string())
        } else {
            std::fs::write(dir.join("signature.txt"), self.serialize()).map_err(|e| e.to_string())
        }
    }

    /// Efface la signature mémorisée.
    pub fn forget() {
        if let Some(dir) = folder() {
            let _ = std::fs::remove_file(dir.join("signature.png"));
            let _ = std::fs::remove_file(dir.join("signature.txt"));
        }
    }

    /// Une ligne d'en-tête, puis le nom tapé ou un trait par ligne.
    fn serialize(&self) -> String {
        let [r, g, b] = self.color;
        match &self.kind {
            Kind::Text { text, .. } => format!("texte {r} {g} {b}\n{text}\n"),
            Kind::Ink { strokes, thickness } => {
                let mut out = format!("traits {r} {g} {b} {} {thickness}\n", self.aspect);
                for stroke in strokes.iter() {
                    let points: Vec<String> = stroke
                        .iter()
                        .map(|[x, y]| format!("{x:.5},{y:.5}"))
                        .collect();
                    out.push_str(&points.join(" "));
                    out.push('\n');
                }
                out
            }
            Kind::Image(_) => String::new(),
        }
    }

    fn parse(data: &str) -> Option<Self> {
        let mut lines = data.lines();
        let mut header = lines.next()?.split(' ');
        let format = header.next()?;
        let mut channel = || header.next()?.parse::<u8>().ok();
        let color = [channel()?, channel()?, channel()?];
        match format {
            "texte" => Some(Self::typed(lines.next()?, color)),
            "traits" => {
                let mut number = || header.next()?.parse::<f32>().ok().filter(|v| *v > 0.0);
                let (aspect, thickness) = (number()?, number()?);
                let strokes = lines
                    .map(|line| {
                        line.split(' ')
                            .map(|point| {
                                let (x, y) = point.split_once(',')?;
                                Some([x.parse().ok()?, y.parse().ok()?])
                            })
                            .collect()
                    })
                    .collect::<Option<Vec<Vec<[f32; 2]>>>>()?;
                Some(Self {
                    kind: Kind::Ink {
                        strokes: Arc::new(strokes),
                        thickness,
                    },
                    aspect,
                    color,
                })
            }
            _ => None,
        }
    }

    fn typed(name: &str, color: [u8; 3]) -> Self {
        Self {
            kind: Kind::Text {
                text: name.trim().to_owned(),
                font: FontKind::Script,
                size: 26.0,
            },
            aspect: 3.0, // recalculé par `refit`
            color,
        }
    }

    fn from_picture(picture: Picture) -> Self {
        Self {
            aspect: picture.width as f32 / picture.height as f32,
            kind: Kind::Image(Arc::new(picture)),
            color: BLACK,
        }
    }

    /// Recadre les traits sur leur boîte englobante.
    fn drawn(strokes: &[Vec<Pos2>], color: [u8; 3]) -> Option<Self> {
        let bounds = Rect::from_points(&strokes.concat());
        if strokes.is_empty() || bounds.size().max_elem() < 4.0 {
            return None;
        }
        let size = bounds.size().max(Vec2::splat(8.0));
        let normalized = strokes
            .iter()
            .map(|stroke| {
                stroke
                    .iter()
                    .map(|p| [(p.x - bounds.min.x) / size.x, (p.y - bounds.min.y) / size.y])
                    .collect()
            })
            .collect();
        Some(Self {
            kind: Kind::Ink {
                strokes: Arc::new(normalized),
                thickness: PEN_WIDTH / size.y,
            },
            aspect: size.x / size.y,
            color,
        })
    }
}

fn folder() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(base.join("LecteurPDF"))
}

fn open_picture(path: &Path) -> Result<Picture, String> {
    let picture = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| format!("image illisible : {e}"))?;
    let picture = if picture.width().max(picture.height()) > MAX_PICTURE {
        picture.thumbnail(MAX_PICTURE, MAX_PICTURE)
    } else {
        picture
    };
    let rgba = picture.to_rgba8();
    Ok(Picture {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Rend le papier transparent et recadre sur l'encre (photo ou scan d'une signature).
fn remove_paper(picture: &Picture) -> Option<Picture> {
    let mut rgba = picture.rgba.clone();
    let width = picture.width as usize;
    let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0, 0);
    for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // L'encre, même colorée, a toujours au moins un canal sombre.
        let darkest = pixel[0].min(pixel[1]).min(pixel[2]) as f32;
        let opacity = ((215.0 - darkest) / 75.0).clamp(0.0, 1.0);
        pixel[3] = (pixel[3] as f32 * opacity) as u8;
        if pixel[3] > 40 {
            let (x, y) = (i % width, i / width);
            (left, right) = (left.min(x), right.max(x));
            (top, bottom) = (top.min(y), bottom.max(y));
        }
    }
    if left > right {
        return None;
    }
    let cropped = (top..=bottom)
        .flat_map(|y| rgba[(y * width + left) * 4..(y * width + right + 1) * 4].to_vec())
        .collect();
    Some(Picture {
        width: (right - left + 1) as u32,
        height: (bottom - top + 1) as u32,
        rgba: cropped,
    })
}

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    Draw,
    Type,
    Import,
}

pub enum Outcome {
    Pending,
    Cancelled,
    Accepted(Signature),
}

pub struct Dialog {
    mode: Mode,
    color: [u8; 3],
    strokes: Vec<Vec<Pos2>>,
    name: String,
    original: Option<Picture>,
    clean: bool,
    /// Image après traitement, avec sa texture d'aperçu.
    imported: Option<(Signature, egui::TextureHandle)>,
    remember: bool,
    error: String,
}

impl Dialog {
    pub fn new() -> Self {
        Self {
            mode: Mode::Draw,
            color: BLUE,
            strokes: Vec::new(),
            name: String::new(),
            original: None,
            clean: true,
            imported: None,
            remember: true,
            error: String::new(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, fonts: &Fonts) -> Outcome {
        let mut outcome = Outcome::Pending;
        let response = egui::Modal::new(egui::Id::unique("signature"))
            .frame(crate::theme::dialog(ctx))
            .show(ctx, |ui| {
                ui.set_width(CANVAS.x);
                ui.heading("Ma signature");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.mode, Mode::Draw, "Dessiner");
                    ui.selectable_value(&mut self.mode, Mode::Type, "Taper mon nom");
                    ui.selectable_value(&mut self.mode, Mode::Import, "Importer une image");
                    if self.mode != Mode::Import {
                        ui.separator();
                        ui.selectable_value(&mut self.color, BLUE, "Bleu");
                        ui.selectable_value(&mut self.color, BLACK, "Noir");
                    }
                });
                ui.add_space(4.0);

                let signature = match self.mode {
                    Mode::Draw => self.draw(ui),
                    Mode::Type => self.type_name(ui, fonts),
                    Mode::Import => self.import(ui),
                };

                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                }
                ui.checkbox(&mut self.remember, "Mémoriser sur cet ordinateur");
                crate::theme::buttons(ui, CANVAS.x, |ui| {
                    let use_it = crate::theme::primary(ui, "Utiliser cette signature");
                    if ui.add_enabled(signature.is_some(), use_it).clicked()
                        && let Some(signature) = signature
                    {
                        if self.remember {
                            match signature.save() {
                                Ok(()) => outcome = Outcome::Accepted(signature),
                                Err(e) => {
                                    self.error = format!("mémorisation impossible : {e}");
                                    self.remember = false;
                                }
                            }
                        } else {
                            Signature::forget();
                            outcome = Outcome::Accepted(signature);
                        }
                    }
                    if ui.button("Annuler").clicked() {
                        outcome = Outcome::Cancelled;
                    }
                });
            });
        // Un clic à côté ne ferme pas la fenêtre : le dessin en cours serait perdu.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && response.is_top_modal {
            outcome = Outcome::Cancelled;
        }
        outcome
    }

    fn draw(&mut self, ui: &mut egui::Ui) -> Option<Signature> {
        let (rect, response) = ui.allocate_exact_size(CANVAS, Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::WHITE);
        let baseline = rect.bottom() - 45.0;
        painter.hline(
            rect.x_range().shrink(30.0),
            baseline,
            Stroke::new(1.0, Color32::from_gray(205)),
        );
        if response.drag_started() {
            // Le geste commence là où le bouton a été enfoncé.
            let start = ui.input(|i| i.pointer.press_origin());
            self.strokes
                .push(start.map(|p| p - rect.min.to_vec2()).into_iter().collect());
        }
        if response.dragged()
            && let (Some(p), Some(stroke)) =
                (response.interact_pointer_pos(), self.strokes.last_mut())
        {
            let p = p.clamp(rect.min, rect.max) - rect.min.to_vec2();
            if stroke.last().is_none_or(|last| last.distance(p) > 1.5) {
                stroke.push(p);
            }
        }
        let [r, g, b] = self.color;
        for stroke in &self.strokes {
            let points = stroke.iter().map(|p| *p + rect.min.to_vec2()).collect();
            painter.line(points, Stroke::new(PEN_WIDTH, Color32::from_rgb(r, g, b)));
        }
        if self.strokes.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Signez ici à la souris, au stylet ou au doigt",
                egui::FontId::proportional(15.0),
                Color32::from_gray(150),
            );
        }
        if ui
            .add_enabled(!self.strokes.is_empty(), egui::Button::new("Effacer"))
            .clicked()
        {
            self.strokes.clear();
        }
        Signature::drawn(&self.strokes, self.color)
    }

    fn type_name(&mut self, ui: &mut egui::Ui, fonts: &Fonts) -> Option<Signature> {
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .hint_text("Prénom Nom")
                .desired_width(f32::INFINITY),
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::new(CANVAS.x, 110.0), Sense::hover());
        ui.painter().rect_filled(rect, 4.0, Color32::WHITE);
        if self.name.trim().is_empty() {
            return None;
        }
        let signature = Signature::typed(&self.name, self.color);
        let item = signature.to_item(fonts);
        let scale = ui.ctx().pixels_per_point() * 1.6;
        if let Some((size, rgba)) = item.rasterize(fonts, scale) {
            let image = egui::ColorImage::from_rgba_premultiplied(size, &rgba);
            let texture = ui
                .ctx()
                .load_texture("nom", image, egui::TextureOptions::LINEAR);
            paint_centered(ui, &texture, rect);
            // La texture doit survivre jusqu'à la fin du dessin de cette image.
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("nom"), texture));
        }
        Some(signature)
    }

    fn import(&mut self, ui: &mut egui::Ui) -> Option<Signature> {
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui.button("Choisir une image…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg"])
                    .pick_file()
            {
                self.error.clear();
                self.imported = None;
                self.original = open_picture(&path).map_err(|e| self.error = e).ok();
                changed = true;
            }
            changed |= ui
                .checkbox(&mut self.clean, "Retirer le fond blanc")
                .changed();
        });
        if changed && let Some(original) = &self.original {
            let picture = if self.clean {
                remove_paper(original)
            } else {
                Some(Picture {
                    width: original.width,
                    height: original.height,
                    rgba: original.rgba.clone(),
                })
            };
            self.error.clear();
            self.imported = picture.map(|picture| {
                let size = [picture.width as usize, picture.height as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
                let texture = ui
                    .ctx()
                    .load_texture("import", image, egui::TextureOptions::LINEAR);
                (Signature::from_picture(picture), texture)
            });
            if self.imported.is_none() {
                self.error = "aucun trait sombre trouvé dans cette image".into();
            }
        }
        let (rect, _) = ui.allocate_exact_size(CANVAS, Sense::hover());
        ui.painter().rect_filled(rect, 4.0, Color32::WHITE);
        let (signature, texture) = self.imported.as_ref()?;
        paint_centered(ui, texture, rect);
        Some(signature.clone())
    }
}

fn paint_centered(ui: &egui::Ui, texture: &egui::TextureHandle, rect: Rect) {
    let inner = rect.shrink(8.0);
    let size = texture.resolution_vec2();
    let fitted = size
        * (inner.width() / size.x)
            .min(inner.height() / size.y)
            .min(1.0);
    ui.painter().image(
        texture.id(),
        Rect::from_center_size(inner.center(), fitted),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_signature_dessinee_est_relue_a_l_identique() {
        let strokes = vec![
            vec![Pos2::new(10.0, 20.0), Pos2::new(50.0, 60.0)],
            vec![Pos2::new(90.0, 20.0), Pos2::new(110.0, 40.0)],
        ];
        let signature = Signature::drawn(&strokes, BLUE).unwrap();
        assert_eq!(signature.aspect, 2.5);
        let read = Signature::parse(&signature.serialize()).unwrap();
        assert_eq!(read.serialize(), signature.serialize());
        assert_eq!(read.color, BLUE);
    }

    #[test]
    fn une_signature_tapee_est_relue() {
        let read = Signature::parse(&Signature::typed(" Zoé Müller ", BLACK).serialize()).unwrap();
        assert!(matches!(read.kind, Kind::Text { text, .. } if text == "Zoé Müller"));
        assert!(Signature::parse("n'importe quoi").is_none());
        assert!(Signature::drawn(&[], BLUE).is_none());
    }

    #[test]
    fn le_papier_est_retire() {
        // 3 x 3 pixels blancs, un seul point d'encre au centre.
        let mut rgba = vec![255; 36];
        rgba[16..20].copy_from_slice(&[10, 20, 120, 255]);
        let picture = Picture {
            width: 3,
            height: 3,
            rgba,
        };
        let cleaned = remove_paper(&picture).unwrap();
        assert_eq!((cleaned.width, cleaned.height), (1, 1));
        assert_eq!(cleaned.rgba, [10, 20, 120, 255]);
    }
}
