//! Écriture des éléments dans le PDF.
//!
//! L'enregistrement est incrémental : les octets d'origine sont conservés tels
//! quels et les ajouts sont placés à la suite (chiffrement compris). Chaque page
//! modifiée reçoit un unique objet graphique autonome, sans toucher à ses polices.

use crate::annotation::{FontKind, Fonts, Item, Kind, Picture};
use crate::document::PageInfo;
use crate::form::{self, Form, Values};
use hayro::kurbo::{BezPath, PathEl, Point};
use lopdf::{
    Dictionary, Document, IncrementalDocument, LoadOptions, Object, ObjectId, Stream, dictionary,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

pub fn error(e: impl std::fmt::Display) -> String {
    format!("écriture du PDF impossible : {e}")
}

/// Lit la structure du PDF, déchiffrée au besoin.
pub fn parse(data: &[u8], password: &str) -> Result<Document, String> {
    let options = if password.is_empty() {
        LoadOptions::default()
    } else {
        LoadOptions::with_password(password)
    };
    Document::load_mem_with_options(data, options).map_err(error)
}

/// Ce que l'utilisateur a ajouté au document.
pub struct Edits<'a> {
    pub items: &'a [Item],
    pub form: Option<&'a Form>,
    pub values: &'a Values,
}

pub fn export(
    bytes: &[u8],
    password: &str,
    pages: &[PageInfo],
    edits: &Edits,
    fonts: &Fonts,
) -> Result<Vec<u8>, String> {
    let read = |data: &[u8]| parse(data, password);
    let mut bytes = bytes.to_vec();
    let mut previous = read(&bytes)?;
    if previous.xref_start == 0 && !previous.was_encrypted() {
        // Table des objets endommagée : on repart d'une copie réparée.
        let mut repaired = Vec::new();
        previous.save_to(&mut repaired).map_err(error)?;
        previous = read(&repaired)?;
        bytes = repaired;
    }
    let page_ids: Vec<ObjectId> = previous.get_pages().into_values().collect();
    if page_ids.len() != pages.len() {
        return Err("la structure des pages de ce PDF est endommagée".into());
    }

    let mut by_page: BTreeMap<usize, Vec<&Item>> = BTreeMap::new();
    for item in edits.items {
        by_page.entry(item.page).or_default().push(item);
    }

    let mut doc = IncrementalDocument::create_from(bytes, previous);
    if let Some(form) = edits.form {
        form::write(&mut doc, form, edits.values, fonts)?;
    }
    for (page, items) in by_page {
        let id = page_ids[page];
        let form = build_form(&mut doc.new_document, &pages[page], &items, fonts);
        let name = format!("LecteurPdf{}", form.0);
        doc.add_xobject(id, name.as_str(), form).map_err(error)?;

        // Le contenu existant est isolé entre q et Q pour que notre repère soit intact.
        let before = add_stream(&mut doc.new_document, Dictionary::new(), b"q\n".to_vec());
        let after = add_stream(
            &mut doc.new_document,
            Dictionary::new(),
            format!("\nQ q /{name} Do Q\n").into_bytes(),
        );
        let mut contents: Vec<Object> = vec![before.into()];
        contents.extend(
            doc.get_prev_documents()
                .get_page_contents(id)
                .into_iter()
                .map(Object::Reference),
        );
        contents.push(after.into());
        doc.new_document
            .get_dictionary_mut(id)
            .map_err(error)?
            .set("Contents", contents);
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(error)?;
    Ok(out)
}

/// Écrit d'abord un fichier voisin puis le renomme : une panne en cours
/// d'écriture n'abîme jamais le fichier existant.
pub fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    std::fs::write(&temporary, data)
        .and_then(|()| std::fs::rename(&temporary, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&temporary);
            format!("impossible d'écrire {} : {e}", path.display())
        })
}

pub fn add_stream(doc: &mut Document, dict: Dictionary, data: Vec<u8>) -> ObjectId {
    let mut stream = Stream::new(dict, data);
    let _ = stream.compress();
    doc.add_object(stream)
}

fn build_form(doc: &mut Document, page: &PageInfo, items: &[&Item], fonts: &Fonts) -> ObjectId {
    let mut ops = String::new();
    let mut xobjects = Dictionary::new();
    for item in items {
        let [x, y] = item.pos;
        let [w, h] = item.size;
        let [r, g, b] = item.color.map(|c| c as f32 / 255.0);
        let _ = writeln!(ops, "q 1 0 0 1 {x:.3} {y:.3} cm");
        let _ = writeln!(ops, "{r:.3} {g:.3} {b:.3} rg {r:.3} {g:.3} {b:.3} RG");
        match &item.kind {
            Kind::Image(picture) => {
                let id = add_picture(doc, picture);
                let name = format!("Im{}", id.0);
                // Une image PDF occupe un carré unité, y vers le haut.
                let _ = writeln!(ops, "{w:.3} 0 0 {:.3} 0 {h:.3} cm /{name} Do", -h);
                xobjects.set(name, id);
            }
            Kind::Text {
                text,
                font: FontKind::Sans,
                size,
            } if fonts.helvetica_metrics && win_ansi(text).is_some() => {
                let mut baseline = fonts.ascent(FontKind::Sans, *size);
                for line in text.split('\n') {
                    let hex: String = win_ansi(line)
                        .unwrap_or_default()
                        .iter()
                        .map(|byte| format!("{byte:02X}"))
                        .collect();
                    let _ = writeln!(
                        ops,
                        "BT /F1 {size:.3} Tf 1 0 0 -1 0 {baseline:.3} Tm <{hex}> Tj ET"
                    );
                    baseline += fonts.line_height(FontKind::Sans, *size);
                }
            }
            _ => {
                if let Some((path, stroke)) = item.path(fonts) {
                    if let Some(stroke) = &stroke {
                        let _ = writeln!(ops, "{:.3} w 1 J 1 j", stroke.width);
                    }
                    write_path(&mut ops, &path);
                    ops.push_str(if stroke.is_some() { "S\n" } else { "f\n" });
                }
            }
        }
        ops.push_str("Q\n");
    }

    let matrix: Vec<Object> = page
        .to_user
        .as_coeffs()
        .iter()
        .map(|v| Object::Real(*v))
        .collect();
    let form = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), page.width.into(), page.height.into()],
        "Matrix" => matrix,
        "Resources" => dictionary! {
            "Font" => dictionary! {
                "F1" => dictionary! {
                    "Type" => "Font",
                    "Subtype" => "Type1",
                    "BaseFont" => "Helvetica",
                    "Encoding" => "WinAnsiEncoding",
                },
            },
            "XObject" => xobjects,
        },
    };
    add_stream(doc, form, ops.into_bytes())
}

pub fn write_path(ops: &mut String, path: &BezPath) {
    let mut last = Point::ZERO;
    for element in path.elements() {
        let _ = match *element {
            PathEl::MoveTo(p) => writeln!(ops, "{:.3} {:.3} m", p.x, p.y),
            PathEl::LineTo(p) => writeln!(ops, "{:.3} {:.3} l", p.x, p.y),
            PathEl::QuadTo(c, p) => {
                // PDF ne connaît que les courbes cubiques.
                let (a, b) = (last.lerp(c, 2.0 / 3.0), p.lerp(c, 2.0 / 3.0));
                writeln!(
                    ops,
                    "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
                    a.x, a.y, b.x, b.y, p.x, p.y
                )
            }
            PathEl::CurveTo(a, b, p) => writeln!(
                ops,
                "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
                a.x, a.y, b.x, b.y, p.x, p.y
            ),
            PathEl::ClosePath => writeln!(ops, "h"),
        };
        if let Some(p) = element.end_point() {
            last = p;
        }
    }
}

fn add_picture(doc: &mut Document, picture: &Picture) -> ObjectId {
    let dict = |space: &str| {
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => picture.width as i64,
            "Height" => picture.height as i64,
            "ColorSpace" => Object::Name(space.as_bytes().to_vec()),
            "BitsPerComponent" => 8,
        }
    };
    let alpha: Vec<u8> = picture
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .collect();
    let rgb: Vec<u8> = picture
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mask = add_stream(doc, dict("DeviceGray"), alpha);
    let mut image = dict("DeviceRGB");
    image.set("SMask", mask);
    add_stream(doc, image, rgb)
}

/// Encode en WinAnsi, ou `None` si un caractère n'y existe pas
/// (le texte est alors tracé sous forme de contours).
pub fn win_ansi(text: &str) -> Option<Vec<u8>> {
    const HIGH: &str = "€\u{0}‚ƒ„…†‡ˆ‰Š‹Œ\u{0}Ž\u{0}\u{0}‘’“”•–—˜™š›œ\u{0}žŸ";
    text.chars()
        .map(|c| match c {
            '\n' => Some(b'\n'),
            ' '..='~' | '\u{a0}'..='\u{ff}' => Some(c as u32 as u8),
            '\u{0}'..='\u{9f}' => None,
            _ => HIGH.chars().position(|h| h == c).map(|i| 0x80 + i as u8),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{check_mark, cross_mark};
    use crate::document::{load, page_infos, render_page};
    use hayro::RenderCache;
    use hayro::hayro_interpret::InterpreterSettings;
    use std::sync::Arc;

    type Bitmap = ([usize; 2], Vec<u8>);

    /// Enregistrement d'éléments seuls, sans formulaire.
    fn export(
        bytes: &[u8],
        password: &str,
        pages: &[PageInfo],
        items: &[Item],
        fonts: &Fonts,
    ) -> Result<Vec<u8>, String> {
        let edits = Edits {
            items,
            form: None,
            values: &Values::new(),
        };
        super::export(bytes, password, pages, &edits, fonts)
    }

    /// PDF de deux pages ; ressources héritées et contenu laissant le repère modifié.
    fn sample(rotate: i64, modern: bool) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut kids: Vec<Object> = Vec::new();
        for _ in 0..2 {
            let content = doc.add_object(Stream::new(
                dictionary! {},
                b"BT /F0 12 Tf 60 120 Td (Contrat) Tj ET 0.5 0 0 0.5 30 30 cm".to_vec(),
            ));
            let page = doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "Contents" => content,
                "Rotate" => rotate,
            });
            kids.push(page.into());
        }
        doc.set_object(
            pages_id,
            dictionary! {
                "Type" => "Pages", "Count" => 2, "Kids" => kids,
                // Origine décalée : le repère ne commence pas à zéro.
                "MediaBox" => vec![10.into(), 20.into(), 310.into(), 220.into()],
                "Resources" => dictionary! { "Font" => dictionary! { "F0" => dictionary! {
                    "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" } } },
            },
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        if modern {
            doc.save_modern(&mut out).unwrap();
        } else {
            doc.save_to(&mut out).unwrap();
        }
        out
    }

    fn item(kind: Kind, pos: [f32; 2], size: [f32; 2], color: [u8; 3]) -> Item {
        Item {
            id: 0,
            page: 0,
            pos,
            size,
            color,
            kind,
        }
    }

    fn open(bytes: &[u8], password: &str) -> hayro::hayro_syntax::Pdf {
        match load(Arc::new(bytes.to_vec()), password) {
            Ok(pdf) => pdf,
            Err(_) => panic!("PDF illisible"),
        }
    }

    fn pages(bytes: &[u8]) -> Vec<PageInfo> {
        page_infos(&open(bytes, ""))
    }

    /// Rendu à 2 px par point.
    fn render(bytes: &[u8], password: &str, page: usize) -> Bitmap {
        let pdf = open(bytes, password);
        let settings = InterpreterSettings::default();
        render_page(&pdf, &RenderCache::new(), &settings, page, 2.0)
    }

    /// Boîte (en points) des pixels satisfaisant le critère.
    fn bounds((size, rgba): &Bitmap, test: impl Fn(&[u8]) -> bool) -> Option<[f32; 4]> {
        let mut found: Option<[f32; 4]> = None;
        for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            if test(pixel) {
                let (x, y) = ((i % size[0]) as f32 / 2.0, (i / size[0]) as f32 / 2.0);
                let b = found.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
        found
    }

    fn red(p: &[u8]) -> bool {
        p[0] > 180 && p[1] < 128 && p[2] < 128
    }

    fn blue(p: &[u8]) -> bool {
        p[2] > 180 && p[0] < 128 && p[1] < 128
    }

    #[track_caller]
    fn near(found: Option<[f32; 4]>, expected: [f32; 4], tolerance: f32) {
        let found = found.expect("élément absent du rendu");
        for (a, b) in found.iter().zip(expected) {
            assert!(
                (a - b).abs() <= tolerance,
                "{found:?} au lieu de {expected:?}"
            );
        }
    }

    #[test]
    fn image_a_la_bonne_place_pour_toutes_les_rotations() {
        let fonts = Fonts::load();
        // Moitié haute rouge, moitié basse bleue : vérifie aussi le sens.
        let picture = Arc::new(Picture {
            width: 1,
            height: 2,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        });
        for rotate in [0, 90, 180, 270] {
            for modern in [false, true] {
                let source = sample(rotate, modern);
                let kind = Kind::Image(picture.clone());
                let items = [item(kind, [20.0, 30.0], [40.0, 60.0], [0; 3])];
                let out = export(&source, "", &pages(&source), &items, &fonts).unwrap();
                assert!(out.starts_with(&source), "l'original doit être conservé");
                let image = render(&out, "", 0);
                near(bounds(&image, red), [20.0, 30.0, 60.0, 60.0], 1.5);
                near(bounds(&image, blue), [20.0, 60.0, 60.0, 90.0], 1.5);
                assert!(
                    render(&out, "", 1) == render(&source, "", 1),
                    "page 2 modifiée"
                );
            }
        }
    }

    #[test]
    fn le_contenu_existant_reste_visible() {
        let source = sample(0, false);
        let items = [item(check_mark(), [200.0, 10.0], [20.0, 20.0], [255, 0, 0])];
        let out = export(&source, "", &pages(&source), &items, &Fonts::load()).unwrap();
        let dark = |p: &[u8]| p[0] < 90 && p[1] < 90 && p[2] < 90;
        let before = bounds(&render(&source, "", 0), dark);
        assert!(before.is_some());
        assert_eq!(before, bounds(&render(&out, "", 0), dark));
        near(
            bounds(&render(&out, "", 0), red),
            [200.5, 11.0, 219.5, 28.5],
            2.0,
        );
    }

    #[test]
    fn l_apercu_correspond_au_pdf() {
        let fonts = Fonts::load();
        let source = sample(0, false);
        let mut kinds = vec![cross_mark()];
        for (text, font) in [
            ("Payé le 12 décembre – 40 €\nFait à Nîmes", FontKind::Sans),
            ("Łódź", FontKind::Sans), // hors WinAnsi : contours
            ("Jeanne Dupré", FontKind::Script),
        ] {
            kinds.push(Kind::Text {
                text: text.into(),
                font,
                size: 16.0,
            });
        }
        for kind in kinds {
            let mut item = item(kind, [30.0, 40.0], [20.0, 20.0], [255, 0, 0]);
            item.refit(&fonts);
            let items = [item.clone()];
            let out = export(&source, "", &pages(&source), &items, &fonts).unwrap();
            let preview = item.rasterize(&fonts, 2.0).unwrap();
            let shown = bounds(&preview, |p| p[3] > 130).unwrap();
            let (dx, dy) = (30.0 - item.margin(), 40.0 - item.margin());
            near(
                bounds(&render(&out, "", 0), red),
                [shown[0] + dx, shown[1] + dy, shown[2] + dx, shown[3] + dy],
                1.5,
            );
        }
    }

    #[test]
    fn encodage_du_texte() {
        assert_eq!(win_ansi("é€œ’"), Some(vec![0xE9, 0x80, 0x9C, 0x92]));
        assert_eq!(win_ansi("Ł"), None);
    }

    #[test]
    fn deux_enregistrements_successifs() {
        let fonts = Fonts::load();
        let source = sample(90, true);
        let first = [item(check_mark(), [20.0, 20.0], [20.0, 20.0], [255, 0, 0])];
        let once = export(&source, "", &pages(&source), &first, &fonts).unwrap();
        let second = [item(cross_mark(), [100.0, 20.0], [20.0, 20.0], [0, 0, 255])];
        let twice = export(&once, "", &pages(&once), &second, &fonts).unwrap();
        let image = render(&twice, "", 0);
        assert!(bounds(&image, red).is_some());
        near(bounds(&image, blue), [101.0, 21.0, 119.0, 39.0], 2.0);
    }

    /// PDF chiffré ; un mot de passe d'ouverture vide donne un PDF qui s'ouvre
    /// sans rien demander mais dont la modification est restreinte.
    fn encrypted(user_password: &str) -> Vec<u8> {
        use lopdf::{EncryptionState, EncryptionVersion, Permissions};
        let mut doc = Document::load_mem(&sample(0, false)).unwrap();
        let id = Object::string_literal("0123456789abcdef");
        doc.trailer.set("ID", vec![id.clone(), id]);
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &doc,
            owner_password: "chef",
            user_password,
            key_length: 128,
            permissions: Permissions::PRINTABLE,
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
        let mut source = Vec::new();
        doc.save_to(&mut source).unwrap();
        source
    }

    #[test]
    fn un_pdf_a_modification_restreinte_s_enregistre() {
        let source = encrypted("");
        let infos = page_infos(&open(&source, ""));
        let items = [item(check_mark(), [20.0, 20.0], [20.0, 20.0], [255, 0, 0])];
        let out = export(&source, "", &infos, &items, &Fonts::load()).unwrap();
        assert!(out.starts_with(&source), "l'original doit être conservé");
        assert!(bounds(&render(&out, "", 0), red).is_some());
    }

    #[test]
    fn un_pdf_protege_reste_protege() {
        let source = encrypted("secret");
        assert!(load(Arc::new(source.clone()), "").is_err());

        let infos = page_infos(&open(&source, "secret"));
        let items = [item(check_mark(), [20.0, 20.0], [20.0, 20.0], [255, 0, 0])];
        let out = export(&source, "secret", &infos, &items, &Fonts::load()).unwrap();
        assert!(
            load(Arc::new(out.clone()), "").is_err(),
            "protection perdue"
        );
        assert!(bounds(&render(&out, "secret", 0), red).is_some());
    }
}
