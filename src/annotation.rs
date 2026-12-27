//! Éléments ajoutés par l'utilisateur : texte, date, signature, coches, images.
//!
//! Le même tracé vectoriel sert à l'aperçu et à l'export : ce qui est affiché
//! est ce qui est enregistré.

use hayro::kurbo::{Affine, BezPath, Cap, Join, Point, Stroke};
use hayro::vello_cpu::color::{AlphaColor, Srgb};
use hayro::vello_cpu::{Pixmap, RenderContext, Resources};
use std::sync::Arc;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

const LINE_HEIGHT: f32 = 1.2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontKind {
    Sans,
    Script,
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// RGBA non prémultiplié.
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub enum Kind {
    Text {
        text: String,
        font: FontKind,
        size: f32,
    },
    /// Traits à main levée, coordonnées entre 0 et 1 dans la boîte de l'élément.
    Ink {
        strokes: Arc<Vec<Vec<[f32; 2]>>>,
        /// Épaisseur relative à la hauteur de la boîte.
        thickness: f32,
    },
    Image(Arc<Picture>),
}

impl PartialEq for Kind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Kind::Text {
                    text: a,
                    font: b,
                    size: c,
                },
                Kind::Text {
                    text: x,
                    font: y,
                    size: z,
                },
            ) => a == x && b == y && c == z,
            (
                Kind::Ink {
                    strokes: a,
                    thickness: b,
                },
                Kind::Ink {
                    strokes: x,
                    thickness: y,
                },
            ) => Arc::ptr_eq(a, x) && b == y,
            (Kind::Image(a), Kind::Image(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Item {
    pub id: u64,
    pub page: usize,
    /// Coin supérieur gauche, en points, dans le repère affiché de la page.
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub color: [u8; 3],
    pub kind: Kind,
}

impl Item {
    /// Met la boîte à jour après un changement de texte ou de corps.
    pub fn refit(&mut self, fonts: &Fonts) {
        if let Kind::Text { text, font, size } = &self.kind {
            self.size = fonts.measure(text, *font, *size);
        }
    }

    /// Redimensionne en conservant les proportions.
    pub fn scale_to_height(&mut self, height: f32, fonts: &Fonts) {
        let ratio = height.max(4.0) / self.size[1];
        if let Kind::Text { size, .. } = &mut self.kind {
            *size = (*size * ratio).clamp(4.0, 200.0);
            self.refit(fonts);
        } else {
            self.size = [self.size[0] * ratio, self.size[1] * ratio];
        }
    }

    /// Tracé dans le repère de l'élément (y vers le bas), avec son style de
    /// trait, ou sans style pour un aplat. `None` pour une image.
    pub fn path(&self, fonts: &Fonts) -> Option<(BezPath, Option<Stroke>)> {
        match &self.kind {
            Kind::Text { text, font, size } => Some((fonts.outline(text, *font, *size), None)),
            Kind::Ink { strokes, thickness } => {
                let stroke = Stroke::new((thickness * self.size[1]) as f64)
                    .with_caps(Cap::Round)
                    .with_join(Join::Round);
                Some((ink_path(strokes, self.size), Some(stroke)))
            }
            Kind::Image(_) => None,
        }
    }

    /// Marge autour de la boîte, pour les traits et lettres qui débordent.
    pub fn margin(&self) -> f32 {
        match &self.kind {
            Kind::Text { size, .. } => size * 0.5,
            Kind::Ink { thickness, .. } => thickness * self.size[1] + 1.0,
            Kind::Image(_) => 0.0,
        }
    }

    /// Image RGBA prémultipliée de l'élément, marge comprise.
    pub fn rasterize(&self, fonts: &Fonts, scale: f32) -> Option<([usize; 2], Vec<u8>)> {
        let (path, stroke) = self.path(fonts)?;
        let margin = self.margin();
        let full = [self.size[0] + 2.0 * margin, self.size[1] + 2.0 * margin];
        let scale = scale.min(4096.0 / full[0].max(full[1]));
        let pixels = |v: f32| (v * scale).ceil().max(1.0);
        let (w, h) = (pixels(full[0]), pixels(full[1]));
        let mut ctx = RenderContext::new(w as u16, h as u16);
        // L'image est ensuite étirée sur la boîte exacte : on compense l'arrondi.
        ctx.set_transform(
            Affine::scale_non_uniform((w / full[0]) as f64, (h / full[1]) as f64)
                * Affine::translate((margin as f64, margin as f64)),
        );
        let [r, g, b] = self.color;
        ctx.set_paint(AlphaColor::<Srgb>::from_rgba8(r, g, b, 255));
        match stroke {
            Some(stroke) => {
                ctx.set_stroke(stroke);
                ctx.stroke_path(&path);
            }
            None => ctx.fill_path(&path),
        }
        ctx.flush();
        let mut pixmap = Pixmap::new(ctx.width(), ctx.height());
        ctx.render(&mut pixmap, &mut Resources::default());
        Some((
            [pixmap.width() as usize, pixmap.height() as usize],
            pixmap.data_as_u8_slice().to_vec(),
        ))
    }
}

/// Relie les points par des courbes passant par les milieux : le trait est lissé.
fn ink_path(strokes: &[Vec<[f32; 2]>], size: [f32; 2]) -> BezPath {
    let at = |p: &[f32; 2]| Point::new((p[0] * size[0]) as f64, (p[1] * size[1]) as f64);
    let mut path = BezPath::new();
    for stroke in strokes {
        let (Some(first), Some(last)) = (stroke.first(), stroke.last()) else {
            continue;
        };
        path.move_to(at(first));
        for pair in stroke.windows(2).skip(1) {
            let (a, b) = (at(&pair[0]), at(&pair[1]));
            path.quad_to(a, a.midpoint(b));
        }
        // Un simple point doit rester visible.
        let nudge = if stroke.len() == 1 { 0.01 } else { 0.0 };
        path.line_to(at(last) + (nudge, 0.0));
    }
    path
}

pub fn check_mark() -> Kind {
    Kind::Ink {
        strokes: Arc::new(vec![
            vec![[0.08, 0.55], [0.38, 0.88]],
            vec![[0.38, 0.88], [0.94, 0.1]],
        ]),
        thickness: 0.13,
    }
}

pub fn cross_mark() -> Kind {
    Kind::Ink {
        strokes: Arc::new(vec![
            vec![[0.1, 0.1], [0.9, 0.9]],
            vec![[0.9, 0.1], [0.1, 0.9]],
        ]),
        thickness: 0.13,
    }
}

pub struct Fonts {
    sans: Vec<u8>,
    script: Vec<u8>,
    /// La police sans empattement a les mêmes chasses que Helvetica : le texte
    /// peut alors être écrit comme du vrai texte, sans incorporer de police.
    pub helvetica_metrics: bool,
}

impl Fonts {
    pub fn load() -> Self {
        let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let read = |names: &[&str]| {
            names.iter().find_map(|name| {
                let path = name.replace("{win}", &format!("{windows}\\Fonts"));
                let data = std::fs::read(path).ok()?;
                Face::parse(&data, 0).is_ok().then_some(data)
            })
        };
        let sans = read(&[
            "{win}\\arial.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ]);
        let script = read(&[
            "{win}\\segoesc.ttf",
            "{win}\\Inkfree.ttf",
            "/System/Library/Fonts/Supplemental/Bradley Hand Bold.ttf",
        ]);
        let helvetica_metrics = sans.is_some();
        // Dernier recours : la police fournie avec l'interface.
        let sans = sans.unwrap_or_else(|| {
            eframe::egui::FontDefinitions::default().font_data["Ubuntu-Light"]
                .font
                .as_ref()
                .as_ref()
                .to_vec()
        });
        Self {
            script: script.unwrap_or_else(|| sans.clone()),
            sans,
            helvetica_metrics,
        }
    }

    fn face(&self, font: FontKind) -> Face<'_> {
        let data = match font {
            FontKind::Sans => &self.sans,
            FontKind::Script => &self.script,
        };
        Face::parse(data, 0).expect("police vérifiée au chargement")
    }

    /// Distance entre le haut de la première ligne et sa ligne de base.
    pub fn ascent(&self, font: FontKind, size: f32) -> f32 {
        let face = self.face(font);
        face.ascender() as f32 * size / face.units_per_em() as f32
    }

    /// Interligne : au moins la hauteur réelle de la police.
    pub fn line_height(&self, font: FontKind, size: f32) -> f32 {
        let face = self.face(font);
        let natural = (face.ascender() - face.descender()) as f32 / face.units_per_em() as f32;
        natural.max(LINE_HEIGHT) * size
    }

    pub fn measure(&self, text: &str, font: FontKind, size: f32) -> [f32; 2] {
        let face = self.face(font);
        let scale = size / face.units_per_em() as f32;
        let width = text
            .split('\n')
            .map(|line| line.chars().map(|c| advance(&face, c)).sum::<f32>() * scale)
            .fold(size * 0.5, f32::max);
        let lines = text.split('\n').count() as f32;
        [width, lines * self.line_height(font, size)]
    }

    /// Largeur exacte d'une ligne en police courante.
    pub fn width(&self, line: &str, size: f32) -> f32 {
        let face = self.face(FontKind::Sans);
        let units: f32 = line.chars().map(|c| advance(&face, c)).sum();
        units * size / face.units_per_em() as f32
    }

    pub fn outline(&self, text: &str, font: FontKind, size: f32) -> BezPath {
        let face = self.face(font);
        let scale = size / face.units_per_em() as f32;
        let mut pen = Pen {
            path: BezPath::new(),
            x: 0.0,
            y: self.ascent(font, size),
            scale,
        };
        for line in text.split('\n') {
            pen.x = 0.0;
            for c in line.chars() {
                face.outline_glyph(glyph(&face, c), &mut pen);
                pen.x += advance(&face, c) * scale;
            }
            pen.y += self.line_height(font, size);
        }
        pen.path
    }
}

fn glyph(face: &Face, c: char) -> GlyphId {
    face.glyph_index(c).unwrap_or(GlyphId(0))
}

fn advance(face: &Face, c: char) -> f32 {
    face.glyph_hor_advance(glyph(face, c)).unwrap_or(0) as f32
}

struct Pen {
    path: BezPath,
    x: f32,
    y: f32,
    scale: f32,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> Point {
        Point::new(
            (self.x + x * self.scale) as f64,
            (self.y - y * self.scale) as f64,
        )
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.at(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.at(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(self.at(x1, y1), self.at(x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .curve_to(self.at(x1, y1), self.at(x2, y2), self.at(x, y));
    }
    fn close(&mut self) {
        self.path.close_path();
    }
}
