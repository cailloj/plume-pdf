//! Texte des pages : extraction (avec la position de chaque caractère),
//! recherche et sélection.

use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{BezPath, Rect};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

/// Boîte `[x0, y0, x1, y1]` en points, dans le repère affiché de la page.
pub type Box2 = [f32; 4];

/// Nombre maximal de résultats retenus (un mot très courant dans un gros document).
const MAX_MATCHES: usize = 5000;

#[derive(Default, Debug)]
pub struct PageText {
    pub chars: Vec<char>,
    /// Boîte de chaque caractère ; les séparateurs ajoutés reprennent celle du précédent.
    pub boxes: Vec<Box2>,
}

impl PageText {
    /// Texte entre deux positions (dans n'importe quel ordre), bornes comprises.
    pub fn slice(&self, a: usize, b: usize) -> String {
        let (a, b) = (a.min(b), a.max(b).min(self.chars.len().saturating_sub(1)));
        self.chars
            .get(a..=b)
            .map(String::from_iter)
            .unwrap_or_default()
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// Caractère sous le point, ou le plus proche (pour une sélection qui
    /// commence dans une marge).
    pub fn hit(&self, x: f32, y: f32, exact: bool) -> Option<usize> {
        let distance = |b: &Box2| {
            let dx = (b[0] - x).max(x - b[2]).max(0.0);
            let dy = (b[1] - y).max(y - b[3]).max(0.0);
            // Rester sur la même ligne compte davantage que la distance horizontale.
            dx + dy * 4.0
        };
        let (index, best) = self
            .boxes
            .iter()
            .map(distance)
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        (!exact || best == 0.0).then_some(index)
    }

    /// Boîtes à surligner pour les caractères `a..=b`, fusionnées par ligne.
    pub fn highlight(&self, a: usize, b: usize) -> Vec<Box2> {
        let (a, b) = (a.min(b), a.max(b));
        let mut lines: Vec<Box2> = Vec::new();
        for (c, b) in self.chars[a..=b.min(self.chars.len() - 1)]
            .iter()
            .zip(&self.boxes[a..])
        {
            if *c == '\n' {
                continue;
            }
            match lines.last_mut() {
                Some(line) if same_line(line, b) => {
                    *line = [
                        line[0].min(b[0]),
                        line[1].min(b[1]),
                        line[2].max(b[2]),
                        line[3].max(b[3]),
                    ];
                }
                _ => lines.push(*b),
            }
        }
        lines
    }
}

fn same_line(a: &Box2, b: &Box2) -> bool {
    let height = (a[3] - a[1]).max(b[3] - b[1]).max(0.1);
    ((a[1] + a[3]) - (b[1] + b[3])).abs() / 2.0 < height * 0.5
}

/// Lit le texte d'une page. Une page défectueuse donne une page sans texte.
pub fn extract(pdf: &Pdf, index: usize) -> PageText {
    catch_unwind(AssertUnwindSafe(|| {
        let page = &pdf.pages()[index];
        let (w, h) = page.render_dimensions();
        let cache = InterpreterCache::new();
        let mut context = Context::new(
            page.initial_transform(true).to_kurbo(),
            Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
            &cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut collector = Collector::default();
        interpret_page(page, &mut context, &mut collector);
        collector.text
    }))
    .unwrap_or_default()
}

#[derive(Default)]
struct Collector {
    text: PageText,
}

impl Collector {
    fn push(&mut self, c: char, b: Box2) {
        let text = &mut self.text;
        if let Some(previous) = text.boxes.last().copied() {
            let last = *text.chars.last().unwrap_or(&' ');
            let height = (b[3] - b[1]).max(previous[3] - previous[1]);
            let separator = if !same_line(&previous, &b) {
                Some('\n')
            } else if b[0] - previous[2] > height * 0.15 && !c.is_whitespace() {
                Some(' ')
            } else {
                None
            };
            if let Some(separator) = separator
                && !last.is_whitespace()
            {
                text.chars.push(separator);
                text.boxes.push(previous);
            }
        }
        text.chars.push(c);
        text.boxes.push(b);
    }
}

impl<'a> Device<'a> for Collector {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        // Le texte invisible compte aussi : c'est celui des PDF numérisés avec OCR.
        for glyph in run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let advance = match &**glyph {
                hayro::hayro_interpret::font::Glyph::Outline(g) => g.advance_width(),
                hayro::hayro_interpret::font::Glyph::Type3(g) => g.advance_width(),
            }
            .filter(|w| *w > 0.0)
            .unwrap_or(500.0);
            // Glyphe dans un carré de 1000 unités : jambages compris.
            let cell = Rect::new(0.0, -200.0, f64::from(advance), 800.0);
            let r = (props.transform * glyph.transform()).transform_rect_bbox(cell);
            #[allow(clippy::cast_possible_truncation)]
            let b = [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32];
            match unicode {
                BfString::Char(c) => self.push(c, b),
                BfString::String(s) => s.chars().for_each(|c| self.push(c, b)),
            }
        }
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Ramène un caractère à sa forme de recherche : minuscule, sans accent.
fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        '’' | '‘' | 'ʼ' => '\'',
        c if c.is_whitespace() => ' ',
        c => c,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub page: usize,
    pub start: usize,
    pub end: usize,
}

/// Toutes les occurrences, sans tenir compte des majuscules ni des accents.
pub fn find(pages: &[Option<Arc<PageText>>], query: &str) -> Vec<Match> {
    let wanted: Vec<char> = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .map(fold)
        .collect();
    let mut found = Vec::new();
    if wanted.is_empty() {
        return found;
    }
    for (page, text) in pages.iter().enumerate() {
        let Some(text) = text else { continue };
        let folded: Vec<char> = text.chars.iter().map(|c| fold(*c)).collect();
        let mut start = 0;
        while start + wanted.len() <= folded.len() {
            if folded[start..start + wanted.len()] == wanted[..] {
                found.push(Match {
                    page,
                    start,
                    end: start + wanted.len() - 1,
                });
                if found.len() >= MAX_MATCHES {
                    return found;
                }
                start += wanted.len();
            } else {
                start += 1;
            }
        }
    }
    found
}

/// Texte de toutes les pages, lu en arrière-plan à la première demande.
pub struct Index {
    pub pages: Arc<Mutex<Vec<Option<Arc<PageText>>>>>,
}

impl Index {
    pub fn spawn(pdf: Pdf, notify: impl Fn() + Send + 'static) -> Self {
        let count = pdf.pages().len();
        let pages = Arc::new(Mutex::new(vec![None; count]));
        let shared = Arc::downgrade(&pages);
        std::thread::spawn(move || {
            for index in 0..count {
                let text = Arc::new(extract(&pdf, index));
                // Document refermé : on s'arrête.
                let Some(pages) = shared.upgrade() else {
                    return;
                };
                pages.lock().unwrap()[index] = Some(text);
                drop(pages);
                notify();
            }
        });
        Self { pages }
    }

    pub fn snapshot(&self) -> Vec<Option<Arc<PageText>>> {
        self.pages.lock().unwrap().clone()
    }

    pub fn page(&self, index: usize) -> Option<Arc<PageText>> {
        self.pages.lock().unwrap().get(index).cloned().flatten()
    }

    /// Pages déjà lues.
    pub fn ready(&self) -> usize {
        self.pages
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.is_some())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::load;

    /// Une page A4 avec deux lignes de texte en Helvetica.
    fn sample() -> Vec<u8> {
        let content = b"BT /F1 12 Tf 60 780 Td (Lu et approuv\xe9, le contrat) Tj ET \
                        BT /F1 12 Tf 60 760 Td (Fait \xe0 N\xeemes) Tj ET";
        let objects: [&[u8]; 5] = [
            b"<</Type/Catalog/Pages 2 0 R>>",
            b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Resources<</Font<</F1 5 0 R>>>>/Contents 4 0 R>>",
            &[],
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        ];
        let stream = [
            format!("<</Length {}>>stream\n", content.len()).into_bytes(),
            content.to_vec(),
            b"\nendstream".to_vec(),
        ]
        .concat();
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n", i + 1).bytes());
            pdf.extend_from_slice(if i == 3 { &stream } else { object });
            pdf.extend(b"\nendobj\n");
        }
        let xref = pdf.len();
        pdf.extend(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").bytes());
        pdf
    }

    fn page() -> PageText {
        let Ok(pdf) = load(Arc::new(sample()), "") else {
            panic!("PDF illisible")
        };
        extract(&pdf, 0)
    }

    #[test]
    fn le_texte_est_lu_ligne_par_ligne() {
        assert_eq!(page().text(), "Lu et approuvé, le contrat\nFait à Nîmes");
    }

    #[test]
    fn les_caracteres_sont_a_leur_place() {
        let text = page();
        // « L » en haut à gauche : 60 pt du bord, ligne de base à 842 − 780 = 62 pt.
        let l = text.boxes[0];
        assert!((l[0] - 60.0).abs() < 0.5, "{l:?}");
        assert!(l[1] < 62.0 && l[3] > 62.0, "{l:?}");
        assert_eq!(text.hit(l[0] + 1.0, 58.0, true), Some(0));
        // La deuxième ligne est 20 pt plus bas.
        let f = text.boxes[text.chars.iter().position(|c| *c == 'F').unwrap()];
        assert!((f[1] - l[1] - 20.0).abs() < 0.5, "{f:?}");
    }

    #[test]
    fn recherche_sans_accents_ni_majuscules() {
        let pages = vec![Some(Arc::new(page())), None];
        let found = find(&pages, "nimes");
        assert_eq!(found.len(), 1);
        let text = pages[0].as_ref().unwrap();
        assert_eq!(text.slice(found[0].start, found[0].end), "Nîmes");
        assert_eq!(find(&pages, "APPROUVE").len(), 1);
        // Un espace dans la recherche correspond aussi à un passage à la ligne.
        assert_eq!(find(&pages, "contrat   fait").len(), 1);
        assert!(find(&pages, "   ").is_empty());
    }

    #[test]
    fn surlignage_par_ligne() {
        let text = page();
        let lines = text.highlight(0, text.chars.len() - 1);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0][2] > lines[1][2],
            "la première ligne est plus longue"
        );
    }
}
