//! Formulaires PDF : lecture des champs et écriture des valeurs saisies.
//!
//! Chaque valeur est écrite deux fois : dans le champ, pour les logiciels qui
//! relisent le formulaire, et dans son apparence, pour ce que l'on voit et imprime.

use crate::annotation::{Fonts, Kind as ItemKind, check_mark};
use crate::document::PageInfo;
use crate::export::{add_stream, error, win_ansi, write_path};
use hayro::kurbo::{Affine, Point};
use lopdf::{Dictionary, Document, IncrementalDocument, Object, ObjectId, dictionary};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const LINE: f32 = 1.15;
/// Corps le plus grand et le plus petit d'un champ à taille automatique.
const AUTO: (f32, f32) = (12.0, 4.0);
const LIST_SIZE: f32 = 10.0;
/// Profondeur maximale de la hiérarchie des champs (un fichier abîmé peut boucler).
const DEPTH: usize = 32;

/// Valeurs saisies, par numéro de champ.
pub type Values = BTreeMap<usize, Value>;

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    /// Texte, ou valeur d'exportation d'un choix.
    Text(String),
    /// État d'une case ou d'un groupe de boutons ; `Off` si rien n'est coché.
    State(Vec<u8>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Text {
        multiline: bool,
        max: Option<usize>,
        /// Un caractère par case.
        comb: bool,
    },
    /// Case à cocher ou groupe de boutons radio.
    Button {
        radio: bool,
        /// Un nouveau clic décoche.
        clearable: bool,
    },
    Choice {
        /// Valeur d'exportation et libellé.
        options: Vec<(String, String)>,
        /// On peut aussi taper une valeur absente de la liste.
        editable: bool,
        /// Liste toujours visible, et non déroulante.
        list: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Widget {
    id: ObjectId,
    pub page: usize,
    /// Gauche, haut, droite, bas, dans le repère affiché de la page.
    pub rect: [f32; 4],
    /// Nom de l'état coché (cases et boutons).
    pub on: Vec<u8>,
    /// Aucune apparence n'est fournie : il faut dessiner la coche.
    bare: bool,
    /// Le fichier donne une valeur sans la dessiner : c'est à nous de l'afficher.
    pub undrawn: bool,
    pub style: Style,
}

#[derive(Clone, Debug)]
pub struct Style {
    /// Dimensions du champ, dans le sens de lecture.
    pub width: f32,
    pub height: f32,
    /// Corps du texte ; 0 pour une taille automatique.
    size: f32,
    pub color: [f32; 3],
    pub background: Option<[f32; 3]>,
    border: Option<[f32; 3]>,
    border_width: f32,
    /// 0 à gauche, 1 au centre, 2 à droite.
    pub align: i64,
    /// Rotation du champ par rapport à la page, en degrés.
    rotation: i64,
}

#[derive(Clone, Debug)]
pub struct Field {
    id: ObjectId,
    /// Libellé destiné à l'utilisateur, s'il existe.
    pub label: String,
    pub kind: Kind,
    /// Valeur d'origine.
    pub value: Value,
    pub widgets: Vec<Widget>,
}

#[derive(Clone, Debug, Default)]
pub struct Form {
    pub fields: Vec<Field>,
}

/// Texte mis en place : corps, puis pour chaque ligne son abscisse, sa ligne de
/// base mesurée depuis le haut, et son contenu.
pub struct Layout {
    pub size: f32,
    pub lines: Vec<(f32, f32, String)>,
}

// --- Lecture ----------------------------------------------------------------

/// Attribut du champ, éventuellement hérité de ses parents.
fn inherited<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut dict = dict;
    for _ in 0..DEPTH {
        if let Ok(value) = dict.get_deref(key, doc) {
            return Some(value);
        }
        dict = dict.get_deref(b"Parent", doc).ok()?.as_dict().ok()?;
    }
    None
}

fn string(object: &Object) -> Option<String> {
    let text = match object {
        Object::Stream(stream) => {
            let data = stream
                .decompressed_content()
                .unwrap_or_else(|_| stream.content.clone());
            lopdf::decode_text_string(&Object::string_literal(data)).ok()?
        }
        Object::Name(name) => String::from_utf8_lossy(name).into_owned(),
        _ => lopdf::decode_text_string(object).ok()?,
    };
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn numbers(object: &Object, doc: &Document) -> Vec<f32> {
    let Ok(array) = object.as_array() else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|v| doc.dereference(v).ok()?.1.as_float().ok())
        .collect()
}

/// Couleur PDF : gris, RVB ou CMJN selon le nombre de composantes.
fn rgb(v: &[f32]) -> Option<[f32; 3]> {
    match *v {
        [g] => Some([g; 3]),
        [r, g, b] => Some([r, g, b]),
        [c, m, y, k] => Some([c, m, y].map(|v| (1.0 - v) * (1.0 - k))),
        _ => None,
    }
}

/// Corps et couleur de l'apparence par défaut, « /Helv 12 Tf 0 g » par exemple.
fn default_appearance(da: &str) -> (f32, [f32; 3]) {
    let (mut size, mut color) = (0.0, [0.0; 3]);
    let mut operands: Vec<f32> = Vec::new();
    for token in da.split_ascii_whitespace() {
        match token {
            "Tf" => size = operands.last().copied().unwrap_or(0.0),
            "g" | "rg" | "k" => color = rgb(&operands).unwrap_or(color),
            _ => {
                if let Ok(v) = token.parse() {
                    operands.push(v);
                }
                continue;
            }
        }
        operands.clear();
    }
    // Un corps négatif ou démesuré vient d'un fichier abîmé : taille automatique.
    (
        if (1.0..=300.0).contains(&size) {
            size
        } else {
            0.0
        },
        color,
    )
}

fn on_state(doc: &Document, widget: &Dictionary) -> Option<Vec<u8>> {
    let normal = doc
        .get_dict_in_dict(widget, b"AP")
        .ok()?
        .get_deref(b"N", doc)
        .ok()?
        .as_dict()
        .ok()?;
    let mut states = normal.iter().map(|(name, _)| name.clone());
    states.find(|name| name != b"Off")
}

fn style(doc: &Document, form: &Dictionary, widget: &Dictionary, info: &PageInfo) -> Style {
    let da = inherited(doc, widget, b"DA").or_else(|| form.get_deref(b"DA", doc).ok());
    let (size, color) = default_appearance(&da.and_then(string).unwrap_or_default());
    let look = doc.get_dict_in_dict(widget, b"MK").ok();
    let look_color = |key: &[u8]| rgb(&numbers(look?.get_deref(key, doc).ok()?, doc));
    let border = look_color(b"BC");
    let width = doc
        .get_dict_in_dict(widget, b"BS")
        .ok()
        .and_then(|bs| bs.get_deref(b"W", doc).ok()?.as_float().ok());
    let rotation = look
        .and_then(|look| look.get_deref(b"R", doc).ok()?.as_i64().ok())
        .unwrap_or(0)
        .rem_euclid(360);
    let rect = widget
        .get_deref(b"Rect", doc)
        .map(|r| numbers(r, doc))
        .unwrap_or_default();
    let (mut w, mut h) = match rect[..] {
        [a, b, c, d] => ((c - a).abs(), (d - b).abs()),
        _ => (info.width, info.height),
    };
    if rotation % 180 == 90 {
        (w, h) = (h, w);
    }
    Style {
        width: w,
        height: h,
        size,
        color,
        background: look_color(b"BG"),
        border,
        border_width: width.unwrap_or(1.0).clamp(0.0, 10.0),
        align: inherited(doc, widget, b"Q")
            .or_else(|| form.get_deref(b"Q", doc).ok())
            .and_then(|q| q.as_i64().ok())
            .unwrap_or(0),
        rotation,
    }
}

/// Nature et valeur du champ, ou `None` s'il ne se remplit pas ici.
fn describe(doc: &Document, dict: &Dictionary) -> Option<(Kind, Value)> {
    let flags = inherited(doc, dict, b"Ff").and_then(|f| f.as_i64().ok());
    // Les bits sont numérotés à partir de 1 dans la norme.
    let flag = |bit: u32| flags.unwrap_or(0) >> (bit - 1) & 1 == 1;
    if flag(1) {
        return None; // Lecture seule.
    }
    let value = inherited(doc, dict, b"V");
    match inherited(doc, dict, b"FT")?.as_name().ok()? {
        // Ni mot de passe (jamais enregistré), ni choix de fichier.
        b"Tx" if !flag(14) && !flag(21) => {
            let max = inherited(doc, dict, b"MaxLen")
                .and_then(|m| usize::try_from(m.as_i64().ok()?).ok())
                .filter(|m| *m > 0);
            let kind = Kind::Text {
                multiline: flag(13),
                max,
                comb: flag(25) && !flag(13) && max.is_some(),
            };
            let text = value.and_then(string).unwrap_or_default();
            Some((kind, Value::Text(text)))
        }
        b"Btn" if !flag(17) => {
            let state = value.and_then(|v| v.as_name().ok()).unwrap_or(b"Off");
            let kind = Kind::Button {
                radio: flag(16),
                clearable: !flag(16) || !flag(15),
            };
            Some((kind, Value::State(state.to_vec())))
        }
        // Les choix multiples ne sont pas gérés : on n'y touche pas.
        b"Ch" if !flag(22) => {
            let options = inherited(doc, dict, b"Opt")?.as_array().ok()?;
            let options: Vec<(String, String)> = options
                .iter()
                .filter_map(|option| {
                    let option = doc.dereference(option).ok()?.1;
                    if let Ok(pair) = option.as_array() {
                        let part = |i: usize| string(doc.dereference(pair.get(i)?).ok()?.1);
                        Some((part(0)?, part(1)?))
                    } else {
                        let text = string(option)?;
                        Some((text.clone(), text))
                    }
                })
                .collect();
            let value = value.and_then(|v| match v.as_array() {
                Ok(array) => string(doc.dereference(array.first()?).ok()?.1),
                Err(_) => string(v),
            });
            let kind = Kind::Choice {
                options,
                editable: flag(18) && flag(19),
                list: !flag(18),
            };
            Some((kind, Value::Text(value.unwrap_or_default())))
        }
        _ => None,
    }
}

impl Form {
    pub fn read(doc: &Document, pages: &[PageInfo]) -> Self {
        let mut form = Self::default();
        let Some(root) = doc
            .catalog()
            .ok()
            .and_then(|catalog| doc.get_dict_in_dict(catalog, b"AcroForm").ok())
        else {
            return form;
        };
        let mut known: BTreeMap<ObjectId, Option<usize>> = BTreeMap::new();
        for ((page, id), info) in doc.get_pages().into_values().enumerate().zip(pages) {
            let annotations = doc
                .get_dictionary(id)
                .and_then(|page| page.get_deref(b"Annots", doc)?.as_array());
            let Ok(annotations) = annotations else {
                continue;
            };
            for id in annotations.iter().filter_map(|a| a.as_reference().ok()) {
                let Ok(widget) = doc.get_dictionary(id) else {
                    continue;
                };
                let hidden = widget.get_deref(b"F", doc).and_then(Object::as_i64);
                // Champ caché, ou jamais affiché à l'écran.
                if !matches!(
                    widget.get(b"Subtype").and_then(Object::as_name),
                    Ok(b"Widget")
                ) || hidden.unwrap_or(0) & (1 << 1 | 1 << 5) != 0
                {
                    continue;
                }
                // Un champ à plusieurs emplacements les regroupe sous un parent.
                let parent = widget.get(b"Parent").and_then(Object::as_reference).ok();
                let field_id = match parent {
                    Some(parent) if !widget.has(b"T") => parent,
                    _ => id,
                };
                let index = *known.entry(field_id).or_insert_with(|| {
                    let dict = doc.get_dictionary(field_id).ok()?;
                    let (kind, value) = describe(doc, widget)?;
                    let label = dict.get_deref(b"TU", doc).ok().and_then(string);
                    form.fields.push(Field {
                        id: field_id,
                        label: label.unwrap_or_default(),
                        kind,
                        value,
                        widgets: Vec::new(),
                    });
                    Some(form.fields.len() - 1)
                });
                let rect = widget
                    .get_deref(b"Rect", doc)
                    .map(|r| numbers(r, doc))
                    .unwrap_or_default();
                let (Some(index), &[a, b, c, d]) = (index, &rect[..]) else {
                    continue;
                };
                let shown = info.to_user.inverse();
                let p = shown * Point::new(a as f64, b as f64);
                let q = shown * Point::new(c as f64, d as f64);
                let rect = [p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y)];
                let on = on_state(doc, widget);
                let field = &mut form.fields[index];
                let bare = on.is_none();
                // Sans apparence, chaque bouton du groupe doit rester distinct.
                let on = on.unwrap_or_else(|| match &field.kind {
                    Kind::Button { radio: true, .. } => {
                        field.widgets.len().to_string().into_bytes()
                    }
                    _ => b"Yes".to_vec(),
                });
                let drawn = doc
                    .get_dict_in_dict(widget, b"AP")
                    .is_ok_and(|look| look.has(b"N"));
                let undrawn = !drawn && matches!(&field.value, Value::Text(t) if !t.is_empty());
                field.widgets.push(Widget {
                    undrawn,
                    id,
                    page,
                    rect: rect.map(|v| v as f32),
                    on,
                    bare,
                    style: style(doc, root, widget, info),
                });
            }
        }
        form.fields.retain(|field| !field.widgets.is_empty());
        form
    }

    pub fn value<'a>(&'a self, values: &'a Values, field: usize) -> &'a Value {
        values.get(&field).unwrap_or(&self.fields[field].value)
    }
}

impl Field {
    /// Texte affiché pour une valeur : le libellé, dans le cas d'un choix.
    pub fn shown(&self, value: &Value) -> String {
        let Value::Text(text) = value else {
            return String::new();
        };
        if let Kind::Choice { options, .. } = &self.kind
            && let Some((_, label)) = options.iter().find(|(export, _)| export == text)
        {
            return label.clone();
        }
        text.clone()
    }

    /// Valeur après un clic sur l'un des boutons, ou `None` si rien ne change.
    pub fn toggled(&self, value: &Value, widget: usize) -> Option<Value> {
        let Kind::Button { clearable, .. } = self.kind else {
            return None;
        };
        let on = Value::State(self.widgets[widget].on.clone());
        if *value != on {
            Some(on)
        } else {
            clearable.then(|| Value::State(b"Off".to_vec()))
        }
    }
}

// --- Mise en page -----------------------------------------------------------

fn wrap(text: &str, width: f32, size: f32, fonts: &Fonts) -> Vec<String> {
    let fits = |line: &str| fonts.width(line, size) <= width;
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            if !line.is_empty() && !fits(&format!("{line}{}", word.trim_end())) {
                lines.push(std::mem::take(&mut line));
            }
            if fits(word.trim_end()) {
                line.push_str(word);
                continue;
            }
            // Mot plus long que la ligne : on le coupe.
            for c in word.chars() {
                line.push(c);
                if line.chars().count() > 1 && !fits(line.trim_end()) {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        lines.push(line);
    }
    lines
}

impl Style {
    pub fn padding(&self) -> f32 {
        let border = if self.border.is_some() {
            self.border_width
        } else {
            0.0
        };
        border + 2.0
    }

    pub fn layout(&self, text: &str, kind: &Kind, fonts: &Fonts) -> Layout {
        let text = text.replace('\t', " ");
        let padding = self.padding();
        let width = (self.width - 2.0 * padding).max(1.0);
        let start = |line: &str, size: f32| {
            let room = self.width - 2.0 * padding - fonts.width(line, size);
            match self.align {
                1 => padding + room / 2.0,
                2 => padding + room,
                _ => padding,
            }
        };
        if let Kind::Text {
            multiline: true, ..
        } = kind
        {
            let height = self.height - 2.0 * padding;
            let mut size = if self.size > 0.0 { self.size } else { AUTO.0 };
            let mut lines = wrap(&text, width, size, fonts);
            while self.size == 0.0 && size > AUTO.1 && lines.len() as f32 * size * LINE > height {
                size -= 0.5;
                lines = wrap(&text, width, size, fonts);
            }
            let lines = lines.into_iter().enumerate();
            return Layout {
                size,
                lines: lines
                    .map(|(i, line)| {
                        let line = line.trim_end().to_owned();
                        let y = padding + size * 0.92 + i as f32 * size * LINE;
                        (start(&line, size), y, line)
                    })
                    .collect(),
            };
        }

        let text = text.replace('\n', " ");
        let mut size = self.size;
        if size == 0.0 {
            size = ((self.height - padding) / LINE).clamp(AUTO.1, AUTO.0);
            let needed = fonts.width(&text, size);
            if needed > width {
                size = (size * width / needed).max(AUTO.1);
            }
        }
        // Les capitales sont centrées en hauteur.
        let baseline = (self.height + 0.718 * size) / 2.0;
        let lines = match kind {
            Kind::Text {
                comb: true,
                max: Some(max),
                ..
            } => {
                let cell = self.width / *max as f32;
                let used = text.chars().count().min(*max);
                let first = match self.align {
                    1 => (max - used) / 2,
                    2 => max - used,
                    _ => 0,
                };
                text.chars()
                    .take(*max)
                    .enumerate()
                    .map(|(i, c)| {
                        let c = c.to_string();
                        let x = (first + i) as f32 * cell + (cell - fonts.width(&c, size)) / 2.0;
                        (x, baseline, c)
                    })
                    .collect()
            }
            _ => vec![(start(&text, size), baseline, text)],
        };
        Layout { size, lines }
    }
}

// --- Écriture ---------------------------------------------------------------

fn color_ops([r, g, b]: [f32; 3], operator: &str) -> String {
    format!("{r:.3} {g:.3} {b:.3} {operator}\n")
}

/// Fond et bordure du champ.
fn decoration(style: &Style) -> String {
    let mut ops = String::new();
    let (w, h, line) = (style.width, style.height, style.border_width);
    if let Some(color) = style.background {
        let _ = writeln!(ops, "{}0 0 {w:.3} {h:.3} re f", color_ops(color, "rg"));
    }
    if let Some(color) = style.border.filter(|_| line > 0.0) {
        let _ = writeln!(
            ops,
            "{}{line:.3} w {:.3} {:.3} {:.3} {:.3} re S",
            color_ops(color, "RG"),
            line / 2.0,
            line / 2.0,
            w - line,
            h - line
        );
    }
    ops
}

/// Une ligne de texte ; les caractères absents de WinAnsi sont tracés.
fn text_ops(ops: &mut String, (x, y): (f32, f32), size: f32, line: &str, fonts: &Fonts) {
    match win_ansi(line).filter(|_| fonts.helvetica_metrics) {
        Some(bytes) => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
            let _ = writeln!(
                ops,
                "BT /Helv {size:.3} Tf 1 0 0 1 {x:.3} {y:.3} Tm <{hex}> Tj ET"
            );
        }
        None => {
            // Les contours ont l'axe vertical vers le bas.
            let top = y + fonts.ascent(crate::annotation::FontKind::Sans, size);
            let _ = writeln!(ops, "q 1 0 0 -1 {x:.3} {top:.3} cm");
            let sans = crate::annotation::FontKind::Sans;
            write_path(ops, &fonts.outline(line, sans, size));
            ops.push_str("f Q\n");
        }
    }
}

fn text_appearance(field: &Field, widget: &Widget, value: &Value, fonts: &Fonts) -> String {
    let style = &widget.style;
    let (w, h) = (style.width, style.height);
    let mut ops = decoration(style);
    let inset = style.padding() - 1.0;
    let _ = writeln!(
        ops,
        "/Tx BMC q {inset:.3} {inset:.3} {:.3} {:.3} re W n",
        (w - 2.0 * inset).max(0.0),
        (h - 2.0 * inset).max(0.0)
    );
    if let Kind::Choice {
        options,
        list: true,
        ..
    } = &field.kind
    {
        let size = if style.size > 0.0 {
            style.size
        } else {
            LIST_SIZE
        };
        let row = size * LINE;
        let chosen = options
            .iter()
            .position(|(export, _)| *value == Value::Text(export.clone()));
        let rows = (((h - 2.0 * inset) / row) as usize).max(1);
        // La ligne choisie doit rester visible.
        let first = chosen.map_or(0, |i| (i + 1).saturating_sub(rows));
        for (i, (_, label)) in options.iter().enumerate().skip(first).take(rows + 1) {
            let top = h - inset - (i - first) as f32 * row;
            if chosen == Some(i) {
                let _ = writeln!(
                    ops,
                    "0.600 0.757 0.855 rg {inset:.3} {:.3} {:.3} {row:.3} re f",
                    top - row,
                    w - 2.0 * inset
                );
            }
            ops.push_str(&color_ops(style.color, "rg"));
            let at = (style.padding(), top - size * 0.92);
            text_ops(&mut ops, at, size, label, fonts);
        }
    } else {
        ops.push_str(&color_ops(style.color, "rg"));
        let layout = style.layout(&field.shown(value), &field.kind, fonts);
        for (x, y, line) in layout.lines {
            if !line.is_empty() {
                text_ops(&mut ops, (x, h - y), layout.size, &line, fonts);
            }
        }
    }
    ops.push_str("Q EMC\n");
    ops
}

fn mark_appearance(style: &Style) -> String {
    let mut ops = decoration(style);
    let side = style.width.min(style.height) * 0.7;
    if let ItemKind::Ink { strokes, thickness } = check_mark() {
        ops.push_str(&color_ops(style.color, "RG"));
        let _ = writeln!(ops, "{:.3} w 1 J 1 j", thickness * side);
        let (left, top) = ((style.width - side) / 2.0, (style.height + side) / 2.0);
        for stroke in strokes.iter() {
            for (i, [x, y]) in stroke.iter().enumerate() {
                let operator = if i == 0 { "m" } else { "l" };
                let _ = writeln!(
                    ops,
                    "{:.3} {:.3} {operator}",
                    left + x * side,
                    top - y * side
                );
            }
            ops.push_str("S\n");
        }
    }
    ops
}

fn appearance(doc: &mut Document, style: &Style, ops: String) -> ObjectId {
    let (w, h) = (style.width as f64, style.height as f64);
    // Le contenu est écrit dans le sens de lecture, puis tourné avec le champ.
    let matrix = match style.rotation {
        90 => Affine::new([0.0, 1.0, -1.0, 0.0, h, 0.0]),
        180 => Affine::new([-1.0, 0.0, 0.0, -1.0, w, h]),
        270 => Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, w]),
        _ => Affine::IDENTITY,
    };
    let matrix: Vec<Object> = matrix
        .as_coeffs()
        .iter()
        .map(|v| Object::Real(*v as _))
        .collect();
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), style.width.into(), style.height.into()],
        "Matrix" => matrix,
        "Resources" => dictionary! {
            "Font" => dictionary! {
                "Helv" => dictionary! {
                    "Type" => "Font",
                    "Subtype" => "Type1",
                    "BaseFont" => "Helvetica",
                    "Encoding" => "WinAnsiEncoding",
                },
            },
        },
    };
    add_stream(doc, dict, ops.into_bytes())
}

/// Copie modifiable d'un dictionnaire du document d'origine.
fn edit(doc: &mut IncrementalDocument, id: ObjectId) -> Result<&mut Dictionary, String> {
    doc.opt_clone_object_to_new_document(id).map_err(error)?;
    doc.new_document.get_dictionary_mut(id).map_err(error)
}

/// Écrit les valeurs dans le document et refait l'apparence des champs modifiés.
pub fn write(
    doc: &mut IncrementalDocument,
    form: &Form,
    values: &Values,
    fonts: &Fonts,
) -> Result<(), String> {
    if values.is_empty() {
        return Ok(());
    }
    for (index, value) in values {
        let Some(field) = form.fields.get(*index) else {
            continue;
        };
        for widget in &field.widgets {
            match value {
                Value::State(state) => {
                    if widget.bare {
                        let target = &mut doc.new_document;
                        let on = mark_appearance(&widget.style);
                        let on = appearance(target, &widget.style, on);
                        let off = decoration(&widget.style);
                        let off = appearance(target, &widget.style, off);
                        let mut states = Dictionary::new();
                        states.set(widget.on.clone(), on);
                        states.set("Off", off);
                        edit(doc, widget.id)?.set("AP", dictionary! { "N" => states });
                    }
                    let shown = if *state == widget.on {
                        state.clone()
                    } else {
                        b"Off".to_vec()
                    };
                    edit(doc, widget.id)?.set("AS", Object::Name(shown));
                }
                Value::Text(_) => {
                    let ops = text_appearance(field, widget, value, fonts);
                    let normal = appearance(&mut doc.new_document, &widget.style, ops);
                    edit(doc, widget.id)?.set("AP", dictionary! { "N" => normal });
                }
            }
        }
        let dict = edit(doc, field.id)?;
        match value {
            Value::State(state) => dict.set("V", Object::Name(state.clone())),
            Value::Text(text) => {
                dict.set("V", lopdf::text_string(&text.replace('\n', "\r")));
                // L'ancienne version enrichie contredirait la nouvelle valeur.
                dict.remove(b"RV");
                dict.remove(b"I");
                if let Kind::Choice { options, .. } = &field.kind
                    && let Some(i) = options.iter().position(|(export, _)| export == text)
                {
                    dict.set("I", vec![(i as i64).into()]);
                }
            }
        }
    }

    // Champs déjà remplis mais jamais dessinés.
    for (index, field) in form.fields.iter().enumerate() {
        for widget in field.widgets.iter().filter(|w| w.undrawn) {
            if !values.contains_key(&index) {
                let ops = text_appearance(field, widget, &field.value, fonts);
                let normal = appearance(&mut doc.new_document, &widget.style, ops);
                edit(doc, widget.id)?.set("AP", dictionary! { "N" => normal });
            }
        }
    }

    // La version XFA du même formulaire garderait les anciennes valeurs, et
    // Adobe Reader la préfère : on la retire.
    let previous = doc.get_prev_documents();
    let root = previous
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(error)?;
    let form_id = previous
        .get_dictionary(root)
        .and_then(|catalog| catalog.get(b"AcroForm")?.as_reference())
        .ok();
    let has_xfa = previous
        .get_dictionary(root)
        .and_then(|catalog| previous.get_dict_in_dict(catalog, b"AcroForm"))
        .is_ok_and(|form| form.has(b"XFA"));
    if has_xfa {
        match form_id {
            Some(id) => edit(doc, id)?.remove(b"XFA"),
            None => edit(doc, root)?
                .get_mut(b"AcroForm")
                .and_then(Object::as_dict_mut)
                .map_err(error)?
                .remove(b"XFA"),
        };
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::document::{load, page_infos, render_page};
    use crate::export::{Edits, export, parse};
    use hayro::RenderCache;
    use hayro::hayro_interpret::InterpreterSettings;
    use lopdf::Stream;
    use std::sync::Arc;

    /// Formulaire d'une page de 300 × 400 points.
    pub fn sample(rotate: i64) -> Vec<u8> {
        let mut doc = Document::with_version("1.6");
        let (pages, page) = (doc.new_object_id(), doc.new_object_id());
        let mut mark = |ops: &str| {
            doc.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Form",
                    "BBox" => vec![0.into(), 0.into(), 20.into(), 20.into()],
                },
                ops.as_bytes().to_vec(),
            ))
        };
        let on = mark("1 0 0 rg 4 4 12 12 re f");
        let off = mark("");
        let mut fields: Vec<Object> = Vec::new();
        let mut kids: Vec<Object> = Vec::new();
        let rect = |x: i64, y: i64, w: i64, h: i64| -> Vec<Object> {
            vec![x.into(), y.into(), (x + w).into(), (y + h).into()]
        };
        let mut add = |doc: &mut Document, name: &str, rect: Vec<Object>, more: Dictionary| {
            let mut dict = dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "P" => page, "F" => 4,
                "T" => Object::string_literal(name), "Rect" => rect,
                "MK" => dictionary! { "R" => rotate },
            };
            dict.extend(&more);
            let id = doc.add_object(dict);
            fields.push(id.into());
            kids.push(id.into());
        };
        // 0 : nom ; 1 : adresse ; 2 : case ; 3 : pays ; 4 : liste.
        add(
            &mut doc,
            "nom",
            // Sur une page couchée, un champ large est haut dans le repère du PDF.
            if rotate % 180 == 90 {
                rect(250, 100, 20, 200)
            } else {
                rect(20, 340, 200, 20)
            },
            dictionary! {
                "FT" => "Tx", "V" => Object::string_literal("Ancien"),
                "TU" => Object::string_literal("Votre nom"),
                "DA" => Object::string_literal("/Helv 0 Tf 0 0 1 rg"),
            },
        );
        add(
            &mut doc,
            "adresse",
            rect(20, 260, 200, 60),
            dictionary! { "FT" => "Tx", "Ff" => 1 << 12 },
        );
        add(
            &mut doc,
            "accord",
            rect(20, 220, 20, 20),
            dictionary! {
                "FT" => "Btn", "AS" => "Off",
                "AP" => dictionary! { "N" => dictionary! { "Oui" => on, "Off" => off } },
            },
        );
        let options: Vec<Object> = vec![
            vec![
                Object::string_literal("FR"),
                Object::string_literal("France"),
            ]
            .into(),
            vec![
                Object::string_literal("BE"),
                Object::string_literal("Belgique"),
            ]
            .into(),
        ];
        add(
            &mut doc,
            "pays",
            rect(20, 180, 100, 20),
            dictionary! { "FT" => "Ch", "Ff" => 1 << 17, "Opt" => options.clone() },
        );
        add(
            &mut doc,
            "liste",
            rect(20, 100, 100, 60),
            dictionary! { "FT" => "Ch", "Opt" => options },
        );
        add(
            &mut doc,
            "bloque",
            rect(20, 70, 100, 20),
            dictionary! { "FT" => "Tx", "Ff" => 1 },
        );
        // 5 : groupe de deux boutons, sans aucune apparence fournie.
        let group = doc.new_object_id();
        let mut buttons: Vec<Object> = Vec::new();
        for x in [150, 200] {
            let id = doc.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "Parent" => group, "F" => 4,
                "Rect" => rect(x, 100, 20, 20),
            });
            buttons.push(id.into());
            kids.push(id.into());
        }
        doc.set_object(
            group,
            dictionary! {
                "FT" => "Btn", "Ff" => 1 << 15 | 1 << 14, "Kids" => buttons,
                "T" => Object::string_literal("choix"),
            },
        );
        fields.push(group.into());

        doc.set_object(
            page,
            dictionary! {
                "Type" => "Page", "Parent" => pages, "Rotate" => rotate, "Annots" => kids,
                "MediaBox" => vec![0.into(), 0.into(), 300.into(), 400.into()],
            },
        );
        doc.set_object(
            pages,
            dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] },
        );
        let form = doc.add_object(dictionary! {
            "Fields" => fields, "DA" => Object::string_literal("/Helv 10 Tf 0 g"),
            "XFA" => Object::string_literal("ancien"),
        });
        let root = doc.add_object(dictionary! {
            "Type" => "Catalog", "Pages" => pages, "AcroForm" => form,
        });
        doc.trailer.set("Root", root);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    fn infos(bytes: &[u8]) -> Vec<PageInfo> {
        match load(Arc::new(bytes.to_vec()), "") {
            Ok(pdf) => page_infos(&pdf),
            Err(_) => panic!("PDF illisible"),
        }
    }

    pub fn read(bytes: &[u8]) -> Form {
        Form::read(&parse(bytes, "").unwrap(), &infos(bytes))
    }

    fn fill(source: &[u8], values: &[(usize, Value)]) -> Vec<u8> {
        let edits = Edits {
            items: &[],
            form: Some(&read(source)),
            values: &values.iter().cloned().collect(),
        };
        export(source, "", &infos(source), &edits, &Fonts::load()).unwrap()
    }

    fn text(value: &str) -> Value {
        Value::Text(value.into())
    }

    fn state(value: &str) -> Value {
        Value::State(value.as_bytes().to_vec())
    }

    /// Boîte, en points, de ce qui est dessiné dans une zone de la page.
    fn drawn(bytes: &[u8], zone: [f32; 4]) -> Option<[f32; 4]> {
        let Ok(pdf) = load(Arc::new(bytes.to_vec()), "") else {
            panic!("PDF illisible");
        };
        let settings = InterpreterSettings::default();
        let (size, rgba) = render_page(&pdf, &RenderCache::new(), &settings, 0, 2.0);
        let mut found: Option<[f32; 4]> = None;
        for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = ((i % size[0]) as f32 / 2.0, (i / size[0]) as f32 / 2.0);
            let inside = x >= zone[0] && y >= zone[1] && x <= zone[2] && y <= zone[3];
            if inside && pixel[..3].iter().any(|v| *v < 128) {
                let b = found.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
        found
    }

    #[test]
    fn les_champs_sont_lus() {
        let form = read(&sample(0));
        assert_eq!(form.fields.len(), 6, "le champ en lecture seule est ignoré");
        assert_eq!(form.fields[0].label, "Votre nom");
        assert_eq!(form.fields[0].value, text("Ancien"));
        assert_eq!(form.fields[0].widgets[0].rect, [20.0, 40.0, 220.0, 60.0]);
        assert_eq!(form.fields[2].widgets[0].on, b"Oui");
        assert_eq!(form.fields[5].widgets.len(), 2);
        assert_eq!(form.fields[3].shown(&text("BE")), "Belgique");
    }

    #[test]
    fn les_valeurs_sont_relues_a_l_identique() {
        let source = sample(0);
        let values = [
            (0, text("Élodie Łuczak")),
            (1, text("1 rue des Lilas\n69000 Lyon")),
            (2, state("Oui")),
            (3, text("BE")),
            (4, text("FR")),
            (5, state("1")),
        ];
        let out = fill(&source, &values);
        assert!(out.starts_with(&source), "l'original doit être conservé");
        let form = read(&out);
        for (index, value) in values {
            assert_eq!(form.fields[index].value, value);
        }
        let doc = parse(&out, "").unwrap();
        let form = doc
            .get_dict_in_dict(doc.catalog().unwrap(), b"AcroForm")
            .unwrap();
        assert!(!form.has(b"XFA"), "l'ancienne version du formulaire reste");
    }

    #[test]
    fn les_valeurs_sont_visibles_dans_leur_champ() {
        let source = sample(0);
        let out = fill(
            &source,
            &[
                (0, text("Dupont")),
                (1, text("un\ndeux")),
                (2, state("Oui")),
                (3, text("BE")),
                (4, text("BE")),
                (5, state("1")),
            ],
        );
        let form = read(&source);
        for field in &form.fields[..5] {
            let zone = field.widgets[0].rect;
            assert_eq!(drawn(&source, zone), None);
            assert!(drawn(&out, zone).is_some());
        }
        // Un seul bouton du groupe est coché.
        assert_eq!(drawn(&out, form.fields[5].widgets[0].rect), None);
        assert!(drawn(&out, form.fields[5].widgets[1].rect).is_some());
        // Rien ne déborde des champs.
        assert_eq!(drawn(&out, [0.0, 0.0, 300.0, 39.0]), None);
        assert_eq!(drawn(&out, [230.0, 0.0, 300.0, 400.0]), None);
    }

    #[test]
    fn une_valeur_sans_dessin_est_dessinee() {
        let source = sample(0);
        let field = &read(&source).fields[0];
        assert!(field.widgets[0].undrawn);
        let out = fill(&source, &[(2, state("Oui"))]);
        assert!(drawn(&out, field.widgets[0].rect).is_some());
        assert!(!read(&out).fields[0].widgets[0].undrawn);
    }

    #[test]
    fn le_texte_reste_droit_sur_une_page_tournee() {
        for rotate in [90, 180, 270] {
            let source = sample(rotate);
            let out = fill(&source, &[(0, text("Dupont Dupont"))]);
            let zone = read(&source).fields[0].widgets[0].rect;
            let b = drawn(&out, zone).expect("texte absent");
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            // Le champ suit la rotation : son contenu va dans le sens de lecture.
            let style = &read(&source).fields[0].widgets[0].style;
            let shown = [zone[2] - zone[0], zone[3] - zone[1]];
            assert_eq!([style.width, style.height], shown);
            assert!(w > h * 3.0, "rotation {rotate} : {w} × {h}");
        }
    }

    #[test]
    fn une_case_se_decoche_mais_pas_un_bouton_obligatoire() {
        let form = read(&sample(0));
        let off = state("Off");
        assert_eq!(form.fields[2].toggled(&off, 0), Some(state("Oui")));
        assert_eq!(form.fields[2].toggled(&state("Oui"), 0), Some(off.clone()));
        assert_eq!(form.fields[5].toggled(&off, 1), Some(state("1")));
        assert_eq!(form.fields[5].toggled(&state("1"), 1), None);
    }

    #[test]
    fn un_texte_long_est_reduit_ou_coupe() {
        let form = read(&sample(0));
        let fonts = Fonts::load();
        let name = &form.fields[0];
        let style = &name.widgets[0].style;
        let long = style.layout(&"mot ".repeat(15), &name.kind, &fonts);
        assert!(long.size < style.layout("mot", &name.kind, &fonts).size);
        let address = &form.fields[1];
        let style = &address.widgets[0].style;
        let lines = style
            .layout(&"mot ".repeat(30), &address.kind, &fonts)
            .lines;
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|(_, _, l)| fonts.width(l, 10.0) <= 200.0));
        // Un mot interminable ne bloque pas la mise en page.
        let lines = style.layout(&"m".repeat(90), &address.kind, &fonts).lines;
        assert_eq!(lines.iter().map(|l| l.2.len()).sum::<usize>(), 90);
    }

    #[test]
    fn couleur_et_corps_par_defaut() {
        assert_eq!(
            default_appearance("/Helv 9 Tf 0 0 1 rg"),
            (9.0, [0.0, 0.0, 1.0])
        );
        assert_eq!(default_appearance("0.5 g /F 0 Tf"), (0.0, [0.5; 3]));
        assert_eq!(default_appearance("n'importe quoi"), (0.0, [0.0; 3]));
    }
}
