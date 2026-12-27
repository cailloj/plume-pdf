//! Interface : barre d'outils, pages défilantes, pose et modification des éléments.

use crate::annotation::{FontKind, Fonts, Item, Kind, check_mark, cross_mark};
use crate::document::{Document, OpenError, Renderer};
use crate::export;
use crate::form::{self, Form, Value, Values};
use crate::history::History;
use crate::signature::{BLACK, BLUE, Dialog, Outcome, Signature};
use crate::text::{self, Box2, Match};
use crate::theme;
use chrono::{Datelike, Local};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Key, KeyboardShortcut, Modifiers, Pos2, Rect, Sense,
    Stroke, StrokeKind, TextureHandle, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Points d'écran par point PDF à 100 %.
const ACTUAL_SIZE: f32 = 96.0 / 72.0;
const MIN_ZOOM: f32 = 0.2 * ACTUAL_SIZE;
const MAX_ZOOM: f32 = 6.0 * ACTUAL_SIZE;
const GAP: f32 = 20.0;
/// Espace entre deux groupes de la barre d'outils (pas de trait : de l'air).
const GROUP: f32 = 16.0;
/// Largeur des petites fenêtres de dialogue.
const DIALOG_WIDTH: f32 = 360.0;
/// Hauteur fixe de la deuxième barre : la page ne bouge pas quand on sélectionne un élément.
const PROPERTIES_HEIGHT: f32 = 24.0;
const RED: [u8; 3] = [200, 30, 30];
const UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Signature,
    Date(DateFormat),
    /// Texte prérempli ; vide pour une saisie libre.
    Text(&'static str),
    Check,
    Cross,
}

#[derive(Clone, Copy, PartialEq)]
enum DateFormat {
    Short,
    Long,
    Iso,
}

impl DateFormat {
    fn today(self) -> String {
        const MONTHS: [&str; 12] = [
            "janvier",
            "février",
            "mars",
            "avril",
            "mai",
            "juin",
            "juillet",
            "août",
            "septembre",
            "octobre",
            "novembre",
            "décembre",
        ];
        let now = Local::now();
        let (y, m, d) = (now.year(), now.month(), now.day());
        match self {
            Self::Short => format!("{d:02}/{m:02}/{y}"),
            Self::Long => {
                let day = if d == 1 { "1er".into() } else { d.to_string() };
                format!("{day} {} {y}", MONTHS[m as usize - 1])
            }
            Self::Iso => format!("{y}-{m:02}-{d:02}"),
        }
    }
}

/// Action retardée tant que l'utilisateur n'a pas décidé du sort de ses modifications.
#[derive(Clone)]
enum Pending {
    Close,
    Open(PathBuf),
}

struct PasswordPrompt {
    path: PathBuf,
    password: String,
    wrong: bool,
}

/// Avancement de l'impression, partagé avec le fil qui l'exécute.
#[derive(Default)]
struct Printing {
    busy: bool,
    /// Dernier message et s'il signale une erreur.
    message: Option<(String, bool)>,
}

/// Barre de recherche et ses résultats.
#[derive(Default)]
struct Search {
    open: bool,
    query: String,
    focus: bool,
    matches: Vec<Match>,
    current: usize,
    /// Recherche et nombre de pages lues lors du dernier calcul.
    computed: Option<(String, usize)>,
    /// Aller au premier résultat dès qu'il est trouvé.
    jump: bool,
}

/// Texte sélectionné à la souris, sur une page.
#[derive(Clone, Copy)]
struct Selection {
    page: usize,
    anchor: usize,
    head: usize,
}

struct ItemTexture {
    item: Item,
    scale: f32,
    texture: TextureHandle,
}

/// Aperçu des pages avec les valeurs saisies dans le formulaire. Il est refait
/// en arrière-plan : d'ici là, le texte saisi est peint par-dessus la page.
#[derive(Default)]
struct Preview {
    /// Valeurs visibles sur les pages, et celles d'avant le dernier changement.
    applied: Values,
    previous: Values,
    /// Pages dont l'image date d'avant le dernier changement.
    stale: HashSet<usize>,
    job: Option<Receiver<(Values, Option<Renderer>)>>,
}

pub struct App {
    fonts: Arc<Fonts>,
    doc: Option<Document>,
    items: Vec<Item>,
    history: History<(Vec<Item>, Values)>,
    /// Valeurs saisies dans les champs du formulaire.
    values: Values,
    preview: Preview,
    /// Champ de texte en cours de saisie : champ et emplacement.
    active: Option<(usize, usize)>,
    focus_field: bool,
    /// Zone à rendre visible une fois la page dessinée.
    show_area: Option<(usize, Box2)>,
    selected: Option<u64>,
    next_id: u64,
    tool: Tool,
    text_color: [u8; 3],
    text_size: f32,
    focus_text: bool,
    signature: Option<Signature>,
    dialog: Option<Dialog>,
    password: Option<PasswordPrompt>,
    pending: Option<Pending>,
    closing: bool,
    /// Fermeture demandée pendant une impression : elle attend la fin.
    close_after_print: bool,
    printing: Arc<Mutex<Printing>>,
    dirty: bool,
    saved_path: Option<PathBuf>,
    status: String,
    error: bool,
    /// Moment du dernier message, pour l'effacer de lui-même.
    status_at: Instant,
    zoom: f32,
    fit_width: bool,
    offset: Vec2,
    scroll_to: Option<Vec2>,
    view: Rect,
    page_input: String,
    page_textures: HashMap<usize, (f32, TextureHandle)>,
    item_textures: HashMap<u64, ItemTexture>,
    text: Option<text::Index>,
    search: Search,
    selection: Option<Selection>,
}

impl App {
    pub fn new(ctx: &egui::Context, file: Option<PathBuf>) -> Self {
        // Ctrl + et Ctrl - agrandissent le document, pas l'interface.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        theme::install(ctx);
        let mut app = Self {
            fonts: Arc::new(Fonts::load()),
            doc: None,
            items: Vec::new(),
            history: History::default(),
            values: Values::new(),
            preview: Preview::default(),
            active: None,
            focus_field: false,
            show_area: None,
            selected: None,
            next_id: 1,
            tool: Tool::Select,
            text_color: BLACK,
            text_size: 12.0,
            focus_text: false,
            signature: Signature::load(),
            dialog: None,
            password: None,
            pending: None,
            closing: false,
            close_after_print: false,
            printing: Arc::default(),
            dirty: false,
            saved_path: None,
            status: String::new(),
            error: false,
            status_at: Instant::now(),
            zoom: ACTUAL_SIZE,
            fit_width: true,
            offset: Vec2::ZERO,
            scroll_to: None,
            view: Rect::ZERO,
            page_input: String::new(),
            page_textures: HashMap::new(),
            item_textures: HashMap::new(),
            text: None,
            search: Search::default(),
            selection: None,
        };
        if let Some(file) = file {
            app.open(ctx, file, "");
        }
        app
    }

    fn info(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.error = false;
        self.status_at = Instant::now();
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.error = true;
        self.status_at = Instant::now();
    }

    // --- Fichiers -----------------------------------------------------------

    fn open(&mut self, ctx: &egui::Context, path: PathBuf, password: &str) {
        // Chemin complet et normalisé : la fenêtre d'enregistrement s'ouvre à côté du fichier.
        let path = std::path::absolute(&path).unwrap_or(path);
        let repaint = ctx.clone();
        match Document::open(path.clone(), password, move || repaint.request_repaint()) {
            Ok(doc) => {
                let name = file_name(&doc.path);
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{name} – Plume PDF")));
                if doc.digitally_signed {
                    self.info(
                        "Ce PDF porte déjà une signature électronique : tout ajout la fera \
                         apparaître comme modifiée.",
                    );
                } else {
                    self.info("");
                }
                self.doc = Some(doc);
                self.items.clear();
                self.history = History::default();
                self.values.clear();
                self.preview = Preview::default();
                self.active = None;
                self.show_area = None;
                self.selected = None;
                self.tool = Tool::Select;
                self.dirty = false;
                self.saved_path = None;
                self.password = None;
                self.fit_width = true;
                self.scroll_to = Some(Vec2::ZERO);
                self.page_textures.clear();
                self.selection = None;
                self.search.matches.clear();
                self.search.computed = None;
                self.search.jump = true;
                // Le texte est lu en arrière-plan, pour la recherche et la sélection.
                self.text = self.doc.as_ref().and_then(|doc| {
                    let pdf = crate::document::load(doc.bytes.clone(), &doc.password).ok()?;
                    let repaint = ctx.clone();
                    Some(text::Index::spawn(pdf, move || repaint.request_repaint()))
                });
                self.item_textures.clear();
            }
            Err(OpenError::Password) => {
                self.password = Some(PasswordPrompt {
                    path,
                    password: String::new(),
                    wrong: !password.is_empty(),
                });
            }
            Err(OpenError::Invalid(reason)) => {
                self.password = None;
                self.fail(format!("{} : {reason}", file_name(&path)));
            }
        }
    }

    /// Ouvre un fichier, ou le demande, après avoir protégé le travail en cours.
    /// Le fichier est choisi d'abord : renoncer à ce choix ne touche pas au travail en cours.
    fn request_open(&mut self, ctx: &egui::Context, path: Option<PathBuf>) {
        let path = path.or_else(|| {
            rfd::FileDialog::new()
                .add_filter("Documents PDF", &["pdf"])
                .pick_file()
        });
        let Some(path) = path else { return };
        if self.dirty {
            self.pending = Some(Pending::Open(path));
        } else {
            self.open(ctx, path, "");
        }
    }

    /// Le PDF avec les éléments ajoutés.
    fn signed_bytes(&self, doc: &Document) -> Result<Vec<u8>, String> {
        // Un texte laissé vide ne doit rien écrire.
        let items: Vec<Item> = self
            .items
            .iter()
            .filter(|item| !is_blank(item))
            .cloned()
            .collect();
        let edits = export::Edits {
            items: &items,
            form: doc.form(),
            values: &self.values,
        };
        export::export(&doc.bytes, &doc.password, &doc.pages, &edits, &self.fonts)
    }

    /// Imprime le document tel qu'affiché, ajouts non enregistrés compris.
    #[cfg(windows)]
    fn print(&mut self, ctx: &egui::Context) {
        let Some(doc) = &self.doc else { return };
        if self.printing.lock().unwrap().busy {
            self.info("Une impression est déjà en cours.");
            return;
        }
        let bytes = if self.items.is_empty() && self.values.is_empty() {
            Ok(doc.bytes.clone())
        } else {
            self.signed_bytes(doc).map(Arc::new)
        };
        let (password, title) = (doc.password.clone(), file_name(&doc.path));
        let job = bytes.and_then(|bytes| {
            let job = crate::print::ask(doc.pages.len(), self.current_page())?;
            Ok(job.map(|job| (job, bytes)))
        });
        let (job, bytes) = match job {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(reason) => return self.fail(format!("Impression : {reason}")),
        };
        self.printing.lock().unwrap().busy = true;
        let (shared, ctx) = (self.printing.clone(), ctx.clone());
        std::thread::spawn(move || {
            let report = |message: String, error: bool, busy: bool| {
                *shared.lock().unwrap() = Printing {
                    busy,
                    message: Some((message, error)),
                };
                ctx.request_repaint();
            };
            let run = std::panic::AssertUnwindSafe(|| {
                job.run(bytes, &password, &title, None, |page, total| {
                    report(
                        format!("Impression : page {page} sur {total}…"),
                        false,
                        true,
                    );
                })
            });
            match std::panic::catch_unwind(run) {
                Ok(Ok(1)) => report("1 page envoyée à l'imprimante.".into(), false, false),
                Ok(Ok(n)) => report(format!("{n} pages envoyées à l'imprimante."), false, false),
                Ok(Err(reason)) => report(format!("Impression : {reason}"), true, false),
                Err(_) => report("Impression : erreur inattendue".into(), true, false),
            }
        });
    }

    /// Renvoie `true` si le fichier a été écrit.
    fn save(&mut self, ask: bool) -> bool {
        let Some(doc) = &self.doc else { return false };
        let suffix = if self.items.is_empty() && !self.values.is_empty() {
            "rempli"
        } else {
            "signé"
        };
        let target = self.saved_path.clone().filter(|_| !ask).or_else(|| {
            let stem = doc.path.file_stem().unwrap_or_default().to_string_lossy();
            rfd::FileDialog::new()
                .add_filter("Documents PDF", &["pdf"])
                .set_directory(doc.path.parent().unwrap_or(Path::new(".")))
                .set_file_name(format!("{stem}-{suffix}.pdf"))
                .save_file()
        });
        let Some(target) = target else { return false };
        let result = self
            .signed_bytes(doc)
            .and_then(|data| export::write_file(&target, &data));
        match result {
            Ok(()) => {
                self.info(format!("Enregistré : {}", target.display()));
                self.saved_path = Some(target);
                self.dirty = false;
                true
            }
            Err(reason) => {
                self.fail(reason);
                false
            }
        }
    }

    // --- Modifications ------------------------------------------------------

    /// À appeler avec l'état précédent une fois la modification faite.
    /// Les changements rapprochés d'un même élément forment une seule étape.
    fn record(&mut self, before: Vec<Item>, merge: Option<u64>) {
        let before = (before, self.values.clone());
        self.history.record(before, merge, Instant::now());
        self.dirty = true;
    }

    /// Change la valeur d'un champ du formulaire.
    fn set_value(&mut self, form: &Form, field: usize, value: Value) {
        let before = self.values.clone();
        // Revenir à la valeur d'origine, c'est ne plus rien changer.
        if form.fields[field].value == value {
            self.values.remove(&field);
        } else {
            self.values.insert(field, value);
        }
        if self.values != before {
            // Numéros pris par la fin, pour ne pas croiser ceux des éléments.
            let merge = Some(u64::MAX - field as u64);
            let before = (self.items.clone(), before);
            self.history.record(before, merge, Instant::now());
            self.dirty = true;
        }
    }

    fn step(&mut self, backwards: bool) {
        let mut state = (
            std::mem::take(&mut self.items),
            std::mem::take(&mut self.values),
        );
        let changed = self.history.step(&mut state, backwards);
        (self.items, self.values) = state;
        if changed {
            self.active = None;
            self.dirty = true;
            if self.selected_index().is_none() {
                self.selected = None;
            }
        }
    }

    fn selected_index(&self) -> Option<usize> {
        let id = self.selected?;
        self.items.iter().position(|item| item.id == id)
    }

    fn delete_selected(&mut self) {
        if let Some(index) = self.selected_index() {
            let before = self.items.clone();
            self.items.remove(index);
            self.selected = None;
            self.record(before, None);
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Recopie l'élément au même endroit des autres pages (paraphe).
    fn copy_to_all_pages(&mut self, index: usize) {
        let Some(doc) = self.doc.as_ref().filter(|doc| doc.pages.len() > 1) else {
            return self.info("Le document n'a qu'une page.");
        };
        let sizes: Vec<_> = doc.pages.iter().map(|p| [p.width, p.height]).collect();
        let before = self.items.clone();
        let source = self.items[index].clone();
        for (page, size) in sizes.into_iter().enumerate() {
            if page != source.page {
                let mut item = source.clone();
                item.id = self.new_id();
                item.page = page;
                keep_inside(&mut item, size);
                self.items.push(item);
            }
        }
        self.record(before, None);
        self.info("Élément copié sur toutes les pages.");
    }

    /// Élément que l'outil actif va poser.
    fn prototype(&self) -> Option<Item> {
        let mark = |kind, color| Item {
            id: 0,
            page: 0,
            pos: [0.0; 2],
            size: [12.0; 2],
            color,
            kind,
        };
        let text = |text: &str| {
            let mut item = mark(
                Kind::Text {
                    text: text.to_owned(),
                    font: FontKind::Sans,
                    size: self.text_size,
                },
                self.text_color,
            );
            item.refit(&self.fonts);
            item
        };
        match self.tool {
            Tool::Select => None,
            Tool::Signature => Some(self.signature.as_ref()?.to_item(&self.fonts)),
            Tool::Date(format) => Some(text(&format.today())),
            Tool::Text(preset) => Some(text(preset)),
            Tool::Check => Some(mark(check_mark(), self.text_color)),
            Tool::Cross => Some(mark(cross_mark(), self.text_color)),
        }
    }

    fn place(&mut self, mut item: Item) {
        let before = self.items.clone();
        item.id = self.new_id();
        self.selected = Some(item.id);
        self.items.push(item);
        self.record(before, None);
        // On coche souvent plusieurs cases d'affilée : l'outil reste actif.
        if !matches!(self.tool, Tool::Check | Tool::Cross) {
            self.focus_text = self.tool == Tool::Text("");
            self.tool = Tool::Select;
        }
    }

    // --- Texte : recherche et copie -----------------------------------------

    fn page_text(&self, page: usize) -> Option<Arc<text::PageText>> {
        self.text.as_ref()?.page(page)
    }

    fn open_search(&mut self) {
        // Un court passage sélectionné devient la recherche.
        if let Some(sel) = self.selection
            && let Some(text) = self.page_text(sel.page)
        {
            let selected = text.slice(sel.anchor, sel.head);
            if !selected.contains('\n') && selected.chars().count() <= 80 {
                self.search.query = selected.trim().to_owned();
            }
        }
        self.search.open = true;
        self.search.focus = true;
        self.search.jump = true;
        self.search.computed = None;
    }

    fn close_search(&mut self) {
        self.search.open = false;
        self.search.matches.clear();
        self.search.computed = None;
    }

    /// Recalcule les résultats quand la recherche change ou que d'autres pages ont été lues.
    fn update_search(&mut self) {
        if !self.search.open {
            return;
        }
        let Some(index) = &self.text else { return };
        let key = (self.search.query.clone(), index.ready());
        if self.search.computed.as_ref() == Some(&key) {
            return;
        }
        if self.search.computed.as_ref().map(|c| &c.0) != Some(&key.0) {
            self.search.jump = true;
        }
        self.search.matches = text::find(&index.snapshot(), &self.search.query);
        self.search.computed = Some(key);
        if self.search.jump && !self.search.matches.is_empty() {
            // Premier résultat à partir de la page affichée.
            let page = self.current_page();
            self.search.current = self
                .search
                .matches
                .iter()
                .position(|m| m.page >= page)
                .unwrap_or(0);
            self.search.jump = false;
            self.reveal_match();
        }
        self.search.current = self
            .search
            .current
            .min(self.search.matches.len().saturating_sub(1));
    }

    fn next_match(&mut self, backwards: bool) {
        let count = self.search.matches.len();
        if count == 0 {
            return;
        }
        self.search.current = if backwards {
            (self.search.current + count - 1) % count
        } else {
            (self.search.current + 1) % count
        };
        self.reveal_match();
    }

    fn reveal_match(&mut self) {
        let Some(found) = self.search.matches.get(self.search.current).cloned() else {
            return;
        };
        if let Some(first) = self
            .page_text(found.page)
            .and_then(|text| text.highlight(found.start, found.end).first().copied())
        {
            self.reveal(found.page, first);
        }
    }

    /// Fait défiler jusqu'à la zone de la page, si elle n'est pas déjà visible.
    fn reveal(&mut self, page: usize, b: Box2) {
        let Some(doc) = &self.doc else { return };
        let tops = self.page_tops();
        let (Some(top), Some(info)) = (tops.get(page), doc.pages.get(page)) else {
            return;
        };
        let widest = doc.pages.iter().map(|p| p.width).fold(1.0, f32::max);
        let width = (widest * self.zoom + 2.0 * GAP).max(self.view.width());
        let left = ((width - info.width * self.zoom) / 2.0).round();
        let target = Rect::from_min_max(
            Pos2::new(left + b[0] * self.zoom, top + b[1] * self.zoom),
            Pos2::new(left + b[2] * self.zoom, top + b[3] * self.zoom),
        );
        let visible = Rect::from_min_size(self.offset.to_pos2(), self.view.size());
        if !visible.contains_rect(target) {
            let x = if target.left() < visible.left() || target.right() > visible.right() {
                target.left() - self.view.width() * 0.3
            } else {
                self.offset.x
            };
            let y = target.top() - self.view.height() * 0.3;
            self.scroll_to = Some(Vec2::new(x, y).max(Vec2::ZERO));
        }
    }

    fn copy_page_text(&mut self, ctx: &egui::Context) {
        let page = self.current_page();
        match self.page_text(page) {
            None => self.info("Lecture du texte en cours, réessayez dans un instant."),
            Some(text) if text.chars.iter().all(|c| c.is_whitespace()) => self.info(format!(
                "La page {} ne contient pas de texte (image numérisée ?).",
                page + 1
            )),
            Some(text) => {
                ctx.copy_text(text.text());
                self.info(format!("Texte de la page {} copié.", page + 1));
            }
        }
    }

    fn copy_selection(&mut self, ctx: &egui::Context) -> bool {
        let Some(sel) = self.selection else {
            return false;
        };
        let Some(text) = self.page_text(sel.page) else {
            return false;
        };
        ctx.copy_text(text.slice(sel.anchor, sel.head));
        self.info("Texte copié.");
        true
    }

    fn search_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.set_min_height(PROPERTIES_HEIGHT);
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.search.query)
                    .desired_width(240.0)
                    .hint_text("Rechercher dans le document"),
            );
            if std::mem::take(&mut self.search.focus) {
                field.request_focus();
            }
            if field.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.close_search();
                    return;
                }
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    let backwards = ui.input(|i| i.modifiers.shift);
                    self.next_match(backwards);
                    field.request_focus();
                }
            }
            let any = !self.search.matches.is_empty();
            if icon_button(ui, Icon::Up, false, any)
                .on_hover_text("Résultat précédent (Maj+Entrée)")
                .clicked()
            {
                self.next_match(true);
            }
            if icon_button(ui, Icon::Down, false, any)
                .on_hover_text("Résultat suivant (Entrée, F3)")
                .clicked()
            {
                self.next_match(false);
            }
            let (ready, total) = self.text.as_ref().map_or((0, 0), |index| {
                (
                    index.ready(),
                    self.doc.as_ref().map_or(0, |d| d.pages.len()),
                )
            });
            if self.search.query.trim().is_empty() {
                ui.weak("Sans tenir compte des majuscules ni des accents");
            } else if any {
                ui.label(format!(
                    "{} sur {}",
                    self.search.current + 1,
                    self.search.matches.len()
                ));
            } else if ready < total {
                ui.weak(format!("Lecture du texte… {ready} / {total} pages"));
            } else {
                ui.colored_label(ui.visuals().error_fg_color, "Aucun résultat");
            }
            if ready < total && any {
                ui.weak(format!("(lecture : {ready} / {total} pages)"));
            }
            ui.add_space(GROUP);
            if bar_button(ui, "Copier le texte de la page", false)
                .on_hover_text("Tout le texte de la page affichée")
                .clicked()
            {
                self.copy_page_text(&ctx);
            }
            if bar_button(ui, "Terminé", false)
                .on_hover_text("Fermer la recherche (Échap)")
                .clicked()
            {
                self.close_search();
            }
        });
    }

    // --- Navigation ---------------------------------------------------------

    /// Ordonnée du haut de chaque page dans le contenu défilant.
    fn page_tops(&self) -> Vec<f32> {
        let mut y = GAP;
        self.doc
            .iter()
            .flat_map(|doc| &doc.pages)
            .map(|page| {
                let top = y;
                y += page.height * self.zoom + GAP;
                top
            })
            .collect()
    }

    fn current_page(&self) -> usize {
        let middle = self.offset.y + self.view.height() * 0.4;
        self.page_tops()
            .partition_point(|top| *top <= middle)
            .saturating_sub(1)
    }

    fn go_to(&mut self, page: usize) {
        let tops = self.page_tops();
        if let Some(top) = tops.get(page.min(tops.len().saturating_sub(1))) {
            self.scroll_to = Some(Vec2::new(self.offset.x, top - GAP));
        }
    }

    /// Change le zoom en gardant fixe le point `anchor` de la zone visible.
    fn set_zoom(&mut self, zoom: f32, anchor: Vec2) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let ratio = zoom / self.zoom;
        if (ratio - 1.0).abs() > 1e-4 {
            let offset = self.scroll_to.unwrap_or(self.offset);
            self.scroll_to = Some(((offset + anchor) * ratio - anchor).max(Vec2::ZERO));
            self.zoom = zoom;
        }
    }

    fn zoom_by(&mut self, factor: f32) {
        self.fit_width = false;
        self.set_zoom(self.zoom * factor, self.view.size() / 2.0);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() || self.password.is_some() || self.pending.is_some() {
            return;
        }
        let pressed = |modifiers, key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };
        if pressed(Modifiers::COMMAND, Key::O) {
            self.request_open(ctx, None);
        }
        if self.doc.is_none() {
            return;
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
            self.save(true);
        }
        if pressed(Modifiers::COMMAND, Key::S) {
            self.save(false);
        }
        #[cfg(windows)]
        if pressed(Modifiers::COMMAND, Key::P) {
            self.print(ctx);
        }
        if pressed(Modifiers::COMMAND, Key::Plus) || pressed(Modifiers::COMMAND, Key::Equals) {
            self.zoom_by(1.2);
        }
        if pressed(Modifiers::COMMAND, Key::Minus) {
            self.zoom_by(1.0 / 1.2);
        }
        if pressed(Modifiers::COMMAND, Key::Num0) {
            self.fit_width = true;
        }
        if pressed(Modifiers::COMMAND, Key::F) {
            self.open_search();
        }
        if pressed(Modifiers::SHIFT, Key::F3) {
            self.next_match(true);
        }
        if pressed(Modifiers::NONE, Key::F3) {
            self.next_match(false);
        }
        // Le reste ne doit pas gêner la saisie de texte.
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if pressed(Modifiers::COMMAND, Key::Z) {
            self.step(true);
        }
        if pressed(Modifiers::COMMAND, Key::Y) {
            self.step(false);
        }
        // Ctrl+C arrive sous forme d'événement « copier », pas de touche.
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            self.copy_selection(ctx);
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            if self.tool == Tool::Select && self.selected.is_none() && self.selection.is_none() {
                self.close_search();
            }
            self.tool = Tool::Select;
            self.selected = None;
            self.selection = None;
        }
        if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
            self.delete_selected();
        }
        let page = self.current_page();
        if pressed(Modifiers::NONE, Key::PageDown) {
            self.go_to(page + 1);
        }
        if pressed(Modifiers::NONE, Key::PageUp) {
            self.go_to(page.saturating_sub(1));
        }
        if pressed(Modifiers::NONE, Key::Home) {
            self.go_to(0);
        }
        if pressed(Modifiers::NONE, Key::End) {
            self.go_to(usize::MAX);
        }
        for (key, direction) in [
            (Key::ArrowLeft, Vec2::LEFT),
            (Key::ArrowRight, Vec2::RIGHT),
            (Key::ArrowUp, Vec2::UP),
            (Key::ArrowDown, Vec2::DOWN),
        ] {
            if !pressed(Modifiers::NONE, key) {
                continue;
            }
            if let (Some(index), Some(doc)) = (self.selected_index(), &self.doc) {
                // Ajustement fin de l'élément sélectionné.
                let page = &doc.pages[self.items[index].page];
                let size = [page.width, page.height];
                let before = self.items.clone();
                let item = &mut self.items[index];
                item.pos = [item.pos[0] + direction.x, item.pos[1] + direction.y];
                keep_inside(item, size);
                let id = item.id;
                self.record(before, Some(id));
            } else {
                let target = self.offset + direction * 60.0;
                self.scroll_to = Some(target.max(Vec2::ZERO));
            }
        }
    }

    // --- Affichage ----------------------------------------------------------

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            if bar_button(ui, "Ouvrir", false)
                .on_hover_text("Ctrl+O")
                .clicked()
            {
                self.request_open(&ctx, None);
            }
            let Some(pages) = self.doc.as_ref().map(|doc| doc.pages.len()) else {
                return;
            };
            if bar_button(ui, "Enregistrer", false)
                .on_hover_text("Ctrl+S")
                .clicked()
            {
                self.save(false);
            }
            if bar_button(ui, "Enregistrer sous…", false)
                .on_hover_text("Ctrl+Maj+S")
                .clicked()
            {
                self.save(true);
            }
            #[cfg(windows)]
            if bar_button(ui, "Imprimer", false)
                .on_hover_text("Ctrl+P")
                .clicked()
            {
                self.print(&ctx);
            }
            ui.add_space(GROUP);

            if bar_button(ui, "Signer", self.tool == Tool::Signature)
                .on_hover_text("Poser ma signature")
                .clicked()
            {
                if self.signature.is_some() {
                    self.tool = Tool::Signature;
                } else {
                    self.dialog = Some(Dialog::new());
                }
            }
            if icon_button(ui, Icon::Chevron, false, true)
                .on_hover_text("Créer ou changer ma signature")
                .clicked()
            {
                self.dialog = Some(Dialog::new());
            }
            let date = matches!(self.tool, Tool::Date(_));
            menu(ui, "Date", date, |ui| {
                for format in [DateFormat::Short, DateFormat::Long, DateFormat::Iso] {
                    if ui.button(format.today()).clicked() {
                        self.tool = Tool::Date(format);
                    }
                }
            });
            let text = matches!(self.tool, Tool::Text(_));
            menu(ui, "Texte", text, |ui| {
                if ui.button("Texte libre").clicked() {
                    self.tool = Tool::Text("");
                }
                ui.separator();
                for preset in ["Lu et approuvé", "Bon pour accord", "Fait à "] {
                    if ui.button(preset).clicked() {
                        self.tool = Tool::Text(preset);
                    }
                }
            });
            for (tool, label) in [(Tool::Check, "Coche"), (Tool::Cross, "Croix")] {
                if bar_button(ui, label, self.tool == tool).clicked() {
                    self.tool = if self.tool == tool {
                        Tool::Select
                    } else {
                        tool
                    };
                }
            }
            ui.add_space(GROUP);
            if icon_button(ui, Icon::Undo, false, self.history.can_undo())
                .on_hover_text("Annuler (Ctrl+Z)")
                .clicked()
            {
                self.step(true);
            }
            if icon_button(ui, Icon::Redo, false, self.history.can_redo())
                .on_hover_text("Rétablir (Ctrl+Y)")
                .clicked()
            {
                self.step(false);
            }

            // Navigation, alignée à droite comme dans les visionneuses du système.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Search, self.search.open, true)
                    .on_hover_text("Rechercher (Ctrl+F)")
                    .clicked()
                {
                    if self.search.open {
                        self.close_search();
                    } else {
                        self.open_search();
                    }
                }
                ui.add_space(GROUP);
                if bar_button(ui, "Largeur", self.fit_width)
                    .on_hover_text("Ajuster à la largeur (Ctrl+0)")
                    .clicked()
                {
                    self.fit_width = !self.fit_width;
                }
                if bar_button(ui, "+", false)
                    .on_hover_text("Zoom avant")
                    .clicked()
                {
                    self.zoom_by(1.2);
                }
                if bar_button(
                    ui,
                    &format!("{:.0} %", self.zoom / ACTUAL_SIZE * 100.0),
                    false,
                )
                .on_hover_text("Revenir à 100 %")
                .clicked()
                {
                    self.zoom_by(ACTUAL_SIZE / self.zoom);
                }
                if bar_button(ui, "−", false)
                    .on_hover_text("Zoom arrière")
                    .clicked()
                {
                    self.zoom_by(1.0 / 1.2);
                }
                ui.add_space(GROUP);
                ui.weak(format!("sur {pages}"));
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.page_input)
                        .desired_width(30.0)
                        .align(Align2::CENTER_CENTER),
                );
                if response.lost_focus() {
                    if ui.input(|i| i.key_pressed(Key::Enter))
                        && let Ok(page) = self.page_input.trim().parse::<usize>()
                    {
                        self.go_to(page.saturating_sub(1));
                    }
                } else if !response.has_focus() {
                    self.page_input = (self.current_page() + 1).to_string();
                }
                ui.weak("Page");
            });
        });
    }

    /// Réglages de l'élément sélectionné.
    fn properties(&mut self, ui: &mut egui::Ui, index: usize) {
        let before = self.items.clone();
        let fonts = &self.fonts;
        let item = &mut self.items[index];
        let (mut delete, mut copy) = (false, false);
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(PROPERTIES_HEIGHT);
            if let Kind::Text { text, size, font } = &mut item.kind {
                let response = ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_rows(1)
                        .desired_width(260.0)
                        .hint_text("Votre texte (Entrée : nouvelle ligne)"),
                );
                if std::mem::take(&mut self.focus_text) {
                    response.request_focus();
                }
                ui.label("Taille");
                ui.add(
                    egui::DragValue::new(size)
                        .range(4.0..=200.0)
                        .speed(0.2)
                        .max_decimals(1),
                );
                if *font == FontKind::Sans {
                    self.text_size = *size;
                }
            }
            if !matches!(item.kind, Kind::Image(_)) {
                for (color, name) in [(BLACK, "Noir"), (BLUE, "Bleu"), (RED, "Rouge")] {
                    let [r, g, b] = color;
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                    ui.painter()
                        .circle_filled(rect.center(), 7.0, Color32::from_rgb(r, g, b));
                    let outline = if item.color == color {
                        ui.visuals().selection.stroke.color
                    } else {
                        Color32::GRAY
                    };
                    let width = if item.color == color { 2.0 } else { 0.5 };
                    ui.painter()
                        .circle_stroke(rect.center(), 9.0, Stroke::new(width, outline));
                    if response.on_hover_text(name).clicked() {
                        item.color = color;
                        self.text_color = color;
                    }
                }
            }
            ui.separator();
            copy = ui
                .button("Copier sur toutes les pages")
                .on_hover_text("Pratique pour parapher un contrat")
                .clicked();
            let red = ui.visuals().error_fg_color;
            delete = ui
                .button(egui::RichText::new("Supprimer").color(red))
                .on_hover_text("Suppr")
                .clicked();
        });
        if *item != before[index] {
            item.refit(fonts);
            let id = item.id;
            self.record(before, Some(id));
        }
        if copy {
            self.copy_to_all_pages(index);
        }
        if delete {
            self.delete_selected();
        }
    }

    fn pages(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(mut doc) = self.doc.take() else {
            return;
        };
        self.refresh_preview(&ctx, &mut doc);
        for page in doc.renderer.take_done() {
            let image = egui::ColorImage::from_rgba_premultiplied(page.size, &page.rgba);
            let texture = ctx.load_texture("page", image, egui::TextureOptions::LINEAR);
            self.page_textures.insert(page.page, (page.scale, texture));
            self.preview.stale.remove(&page.page);
        }

        self.view = ui.available_rect_before_wrap();
        let widest = doc.pages.iter().map(|p| p.width).fold(1.0, f32::max);
        if self.fit_width {
            let available = self.view.width() - 2.0 * GAP - 12.0;
            self.set_zoom((available / widest).min(2.5 * ACTUAL_SIZE), Vec2::ZERO);
        }
        let factor = ctx.input(|i| i.zoom_delta());
        let pointer = ctx.pointer_hover_pos();
        if factor != 1.0
            && self.dialog.is_none()
            && let Some(p) = pointer.filter(|p| self.view.contains(*p))
        {
            self.fit_width = false;
            self.set_zoom(self.zoom * factor, p - self.view.min);
        }

        self.doc = Some(doc);
        let tops = self.page_tops();
        let doc = self.doc.take().expect("document remis juste au-dessus");
        let last = doc.pages.len() - 1;
        let zoom = self.zoom;
        let content = Vec2::new(
            widest * zoom + 2.0 * GAP,
            tops[last] + doc.pages[last].height * zoom + GAP,
        );

        let mut area = egui::ScrollArea::both().auto_shrink(false);
        if let Some(offset) = self.scroll_to.take() {
            area = area.scroll_offset(offset);
        }
        let output = area.show_viewport(ui, |ui, viewport| {
            let origin = ui.max_rect().min;
            let width = content.x.max(viewport.width());
            ui.set_min_size(Vec2::new(width, content.y));
            let rect_of = |page: usize| {
                let size = Vec2::new(doc.pages[page].width, doc.pages[page].height) * zoom;
                let left = ((width - size.x) / 2.0).round();
                Rect::from_min_size(origin + Vec2::new(left, tops[page]), size)
            };
            let first = tops
                .partition_point(|top| *top <= viewport.top())
                .saturating_sub(1);
            let end = tops
                .partition_point(|top| *top < viewport.bottom())
                .clamp(first + 1, doc.pages.len());

            // Pages visibles d'abord, puis les voisines ; les autres sont libérées.
            let scale = zoom * ctx.pixels_per_point();
            let mut wanted: Vec<usize> = (first..end).collect();
            wanted.extend((end < doc.pages.len()).then_some(end));
            wanted.extend(first.checked_sub(1));
            self.page_textures.retain(|page, _| wanted.contains(page));
            doc.renderer.request(
                wanted
                    .into_iter()
                    .filter(|page| {
                        self.preview.stale.contains(page)
                            || self.page_textures.get(page).is_none_or(|t| t.0 != scale)
                    })
                    .map(|page| (page, scale))
                    .collect(),
            );

            let page_shadow = egui::Shadow {
                offset: [0, 4],
                blur: 18,
                spread: 0,
                color: Color32::from_black_alpha(if ui.visuals().dark_mode { 110 } else { 30 }),
            };
            for (page, info) in doc.pages.iter().enumerate().take(end).skip(first) {
                let rect = rect_of(page);
                let painter = ui.painter();
                // La page flotte : une ombre large et douce, un filet presque invisible.
                painter.add(page_shadow.as_shape(rect, 0));
                painter.rect_filled(rect, 0.0, Color32::WHITE);
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(0.5, Color32::from_black_alpha(28)),
                    StrokeKind::Outside,
                );
                if let Some((_, texture)) = self.page_textures.get(&page) {
                    painter.image(texture.id(), rect, UV, Color32::WHITE);
                }
                self.paint_highlights(ui, page, rect);
                let size = [info.width, info.height];
                self.page_items(ui, doc.form(), page, rect, size, scale);
            }
        });
        self.offset = output.state.clamped_offset();
        self.doc = Some(doc);
        if let Some((page, area)) = self.show_area.take() {
            self.reveal(page, area);
        }
    }

    /// Résultats de recherche et texte sélectionné.
    fn paint_highlights(&self, ui: &egui::Ui, page: usize, rect: Rect) {
        let selection = self.selection.filter(|s| s.page == page);
        let has_match = self.search.matches.iter().any(|m| m.page == page);
        if selection.is_none() && !has_match {
            return;
        }
        let Some(text) = self.page_text(page) else {
            return;
        };
        let zoom = self.zoom;
        let paint = |a: usize, b: usize, color: Color32| {
            for b in text.highlight(a, b) {
                let area = Rect::from_min_max(
                    rect.min + Vec2::new(b[0], b[1]) * zoom,
                    rect.min + Vec2::new(b[2], b[3]) * zoom,
                );
                ui.painter().rect_filled(area, 1.0, color);
            }
        };
        for (i, found) in self.search.matches.iter().enumerate() {
            if found.page == page {
                let current = i == self.search.current;
                let color = if current {
                    Color32::from_rgba_unmultiplied(255, 120, 0, 110)
                } else {
                    Color32::from_rgba_unmultiplied(255, 215, 0, 90)
                };
                paint(found.start, found.end, color);
            }
        }
        if let Some(sel) = selection {
            paint(
                sel.anchor,
                sel.head,
                Color32::from_rgba_unmultiplied(40, 120, 230, 70),
            );
        }
    }

    /// Dessine les éléments d'une page et gère les gestes de la souris.
    fn page_items(
        &mut self,
        ui: &mut egui::Ui,
        form: Option<&Form>,
        page: usize,
        rect: Rect,
        size: [f32; 2],
        scale: f32,
    ) {
        let background = ui.interact(rect, Id::unique(("page", page)), Sense::click_and_drag());
        let placing = self.tool != Tool::Select;
        if background.clicked() && !placing {
            self.selected = None;
            self.selection = None;
        }
        // Sélection du texte en glissant sur la page.
        if !placing && let Some(text) = self.page_text(page) {
            let at = |p: Pos2| {
                let p = (p - rect.min) / self.zoom;
                (p.x, p.y)
            };
            if let Some((x, y)) = background.hover_pos().map(at)
                && text.hit(x, y, true).is_some()
            {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            }
            if background.drag_started()
                && let Some((x, y)) = ui.input(|i| i.pointer.press_origin()).map(at)
                && let Some(index) = text.hit(x, y, false)
            {
                ui.ctx().memory_mut(|memory| memory.stop_text_input());
                self.selected = None;
                self.selection = Some(Selection {
                    page,
                    anchor: index,
                    head: index,
                });
            }
            if background.dragged()
                && let Some((x, y)) = background.interact_pointer_pos().map(at)
                && let Some(sel) = self.selection.as_mut().filter(|s| s.page == page)
                && let Some(index) = text.hit(x, y, false)
            {
                sel.head = index;
            }
        }
        if let Some(form) = form {
            self.form_fields(ui, form, page, rect);
        }

        for index in 0..self.items.len() {
            if self.items[index].page != page {
                continue;
            }
            self.paint_item(ui, &self.items[index].clone(), rect, scale, 1.0);
            if placing {
                continue;
            }
            let id = self.items[index].id;
            let bounds = item_rect(&self.items[index], rect, self.zoom);
            // Les petits éléments gardent une zone de clic confortable.
            let response = ui.interact(
                bounds.expand(4.0),
                Id::unique(("item", id)),
                Sense::click_and_drag(),
            );
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            if response.drag_started() || response.clicked() {
                // Suppr et les flèches agissent sur l'élément, pas sur le champ de texte.
                ui.ctx().memory_mut(|memory| memory.stop_text_input());
                self.selected = Some(id);
            }
            if response.double_clicked() {
                self.focus_text = matches!(self.items[index].kind, Kind::Text { .. });
            }
            if response.drag_started() {
                let before = self.items.clone();
                self.record(before, None);
            }
            if response.dragged() {
                let delta = response.drag_delta() / self.zoom;
                let item = &mut self.items[index];
                item.pos = [item.pos[0] + delta.x, item.pos[1] + delta.y];
                keep_inside(item, size);
            }
            if self.selected != Some(id) {
                continue;
            }

            let bounds = item_rect(&self.items[index], rect, self.zoom).expand(3.0);
            let accent = theme::palette(ui.ctx()).accent;
            ui.painter()
                .rect_stroke(bounds, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
            let corner = Rect::from_center_size(bounds.max, Vec2::splat(10.0));
            ui.painter().rect_filled(corner, 2.0, accent);
            let handle = ui.interact(corner.expand(4.0), Id::unique(("coin", id)), Sense::drag());
            if handle.hovered() || handle.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            }
            if handle.drag_started() {
                let before = self.items.clone();
                self.record(before, None);
            }
            if handle.dragged()
                && let Some(pointer) = handle.interact_pointer_pos()
            {
                let item = &mut self.items[index];
                let wished = (pointer - rect.min) / self.zoom - Vec2::from(item.pos);
                // La direction dominante commande ; la page borne la taille.
                let ratio = (wished.x / item.size[0]).max(wished.y / item.size[1]);
                let room = ((size[0] - item.pos[0]) / item.size[0])
                    .min((size[1] - item.pos[1]) / item.size[1]);
                item.scale_to_height(item.size[1] * ratio.min(room), &self.fonts);
            }
        }

        if placing && let Some(pointer) = background.hover_pos() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if let Some(mut item) = self.prototype() {
                let at = (pointer - rect.min) / self.zoom;
                item.page = page;
                // Le texte part du pointeur ; le reste est centré dessus.
                let typed = matches!(
                    &item.kind,
                    Kind::Text {
                        font: FontKind::Sans,
                        ..
                    }
                );
                let shift = if typed { 0.0 } else { 0.5 };
                item.pos = [at.x - item.size[0] * shift, at.y - item.size[1] * 0.5];
                keep_inside(&mut item, size);
                self.paint_item(ui, &item, rect, scale, 0.6);
                if background.clicked() {
                    self.place(item);
                }
            }
        }
    }

    /// Refait l'aperçu quand les valeurs du formulaire ont changé, sauf pendant
    /// la saisie d'un texte.
    fn refresh_preview(&mut self, ctx: &egui::Context, doc: &mut Document) {
        if let Some(job) = &self.preview.job {
            match job.try_recv() {
                Ok((values, renderer)) => {
                    self.preview.job = None;
                    self.preview.previous = std::mem::replace(&mut self.preview.applied, values);
                    match renderer {
                        Some(renderer) => {
                            doc.renderer = renderer;
                            self.preview.stale = (0..doc.pages.len()).collect();
                        }
                        None => self.fail("L'aperçu du formulaire n'a pas pu être mis à jour."),
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    // Le calcul a échoué : on ne le relance pas en boucle.
                    self.preview.job = None;
                    self.preview.applied = self.values.clone();
                }
            }
        }
        if self.active.is_some() || self.preview.applied == self.values {
            return;
        }
        let Some(form) = doc.form().cloned() else {
            return;
        };
        let (sender, receiver) = channel();
        self.preview.job = Some(receiver);
        let (bytes, password) = (doc.bytes.clone(), doc.password.clone());
        let (pages, values) = (doc.pages.clone(), self.values.clone());
        let (fonts, ctx) = (self.fonts.clone(), ctx.clone());
        std::thread::spawn(move || {
            let edits = export::Edits {
                items: &[],
                form: Some(&form),
                values: &values,
            };
            let repaint = ctx.clone();
            let renderer = export::export(&bytes, &password, &pages, &edits, &fonts)
                .ok()
                .and_then(|data| crate::document::load(Arc::new(data), &password).ok())
                .map(|pdf| Renderer::spawn(pdf, move || repaint.request_repaint()));
            let _ = sender.send((values, renderer));
            ctx.request_repaint();
        });
    }

    /// Champs du formulaire : repérés par une teinte, remplis d'un clic.
    fn form_fields(&mut self, ui: &mut egui::Ui, form: &Form, page: usize, rect: Rect) {
        let placing = self.tool != Tool::Select;
        if placing {
            self.active = None;
        }
        for (f, field) in form.fields.iter().enumerate() {
            for (w, widget) in field.widgets.iter().enumerate() {
                if widget.page != page {
                    continue;
                }
                let [left, top, right, bottom] = widget.rect.map(|v| v * self.zoom);
                let area = Rect::from_min_max(
                    rect.min + Vec2::new(left, top),
                    rect.min + Vec2::new(right, bottom),
                );
                if !ui.is_rect_visible(area) {
                    continue;
                }
                let value = form.value(&self.values, f).clone();
                let button = matches!(field.kind, form::Kind::Button { .. });
                let editing = self.active == Some((f, w)) && !placing;
                let preview = &self.preview;
                let late = self.values.get(&f) != preview.applied.get(&f)
                    || (preview.stale.contains(&page)
                        && preview.previous.get(&f) != preview.applied.get(&f));
                if !button && (late || editing || widget.undrawn) {
                    self.paint_value(ui, field, widget, &value, area, editing);
                }
                if editing {
                    self.edit_field(ui, form, (f, w), area);
                    continue;
                }
                ui.painter().rect_filled(
                    area,
                    1.0,
                    Color32::from_rgba_unmultiplied(40, 120, 230, 26),
                );
                if placing {
                    continue;
                }
                let id = Id::unique(("champ", f, w));
                let mut response = ui.interact(area, id, Sense::click());
                if response.hovered() {
                    let text = matches!(field.kind, form::Kind::Text { .. });
                    ui.ctx().set_cursor_icon(if text {
                        CursorIcon::Text
                    } else {
                        CursorIcon::PointingHand
                    });
                    let accent = theme::palette(ui.ctx()).accent;
                    ui.painter().rect_stroke(
                        area,
                        1.0,
                        Stroke::new(1.0, accent),
                        StrokeKind::Outside,
                    );
                }
                if !field.label.is_empty() {
                    response = response.on_hover_text(&field.label);
                }
                if response.clicked() {
                    self.selected = None;
                    self.selection = None;
                }
                match &field.kind {
                    form::Kind::Text { .. } => {
                        if response.clicked() {
                            self.active = Some((f, w));
                            self.focus_field = true;
                        }
                    }
                    form::Kind::Button { .. } => {
                        if response.clicked()
                            && let Some(value) = field.toggled(&value, w)
                        {
                            self.set_value(form, f, value);
                        }
                    }
                    form::Kind::Choice {
                        options, editable, ..
                    } => {
                        let chosen = egui::Popup::menu(&response)
                            .width(area.width().max(120.0))
                            .show(|ui| choices(ui, options, *editable, &value))
                            .and_then(|shown| shown.inner);
                        match chosen {
                            Some(Choice::Option(export)) => {
                                self.set_value(form, f, Value::Text(export));
                            }
                            Some(Choice::Other) => {
                                self.active = Some((f, w));
                                self.focus_field = true;
                            }
                            None => {}
                        }
                    }
                }
            }
        }
    }

    /// Peint la valeur d'un champ que l'image de la page ne montre pas encore.
    fn paint_value(
        &self,
        ui: &egui::Ui,
        field: &form::Field,
        widget: &form::Widget,
        value: &Value,
        area: Rect,
        editing: bool,
    ) {
        let style = &widget.style;
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(area));
        let background = style.background.map_or(Color32::WHITE, color32);
        let inside = area.shrink((style.padding() - 2.0) * self.zoom);
        painter.rect_filled(inside, 0.0, background);
        if editing {
            return;
        }
        let layout = style.layout(&field.shown(value), &field.kind, &self.fonts);
        let font = egui::FontId::proportional(layout.size * self.zoom);
        for (x, baseline, line) in layout.lines {
            let galley = painter.layout_no_wrap(line, font.clone(), color32(style.color));
            let ascent = galley.rows.first().map_or(0.0, |row| {
                row.glyphs.first().map_or(0.0, |glyph| glyph.pos.y)
            });
            let at = area.min + Vec2::new(x, baseline) * self.zoom - Vec2::new(0.0, ascent);
            painter.galley(at, galley, Color32::BLACK);
        }
    }

    /// Saisie dans le champ actif ; Tab passe au champ de texte suivant.
    fn edit_field(&mut self, ui: &mut egui::Ui, form: &Form, (f, w): (usize, usize), area: Rect) {
        let field = &form.fields[f];
        let style = &field.widgets[w].style;
        let value = form.value(&self.values, f).clone();
        let mut text = field.shown(&value);
        let layout = style.layout(&text, &field.kind, &self.fonts);
        let (multiline, max) = match field.kind {
            form::Kind::Text { multiline, max, .. } => (multiline, max),
            _ => (false, None),
        };

        let backwards = ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab));
        let forwards = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab));

        let id = Id::unique(("saisie", f, w));
        let padding = Vec2::splat(style.padding() * self.zoom);
        let inside = Rect::from_min_max(area.min + padding, area.max - padding);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(if multiline {
            inside
        } else {
            // Une ligne plus haute que son champ doit rester centrée.
            inside.expand2(Vec2::new(0.0, padding.y))
        }));
        child.set_clip_rect(ui.clip_rect().intersect(area));
        let color = color32(style.color);
        child.visuals_mut().text_cursor.stroke.color = color;
        let mut edit = if multiline {
            egui::TextEdit::multiline(&mut text)
        } else {
            egui::TextEdit::singleline(&mut text)
        }
        .id(id)
        .frame(egui::Frame::NONE)
        .font(egui::FontId::proportional(layout.size * self.zoom))
        .text_color(color)
        .align(egui::Align2([
            match style.align {
                1 => egui::Align::Center,
                2 => egui::Align::Max,
                _ => egui::Align::Min,
            },
            if multiline {
                egui::Align::Min
            } else {
                egui::Align::Center
            },
        ]))
        .desired_width(f32::INFINITY)
        // Sinon Tab changerait de bouton au lieu de changer de champ.
        .lock_focus(true);
        if let Some(max) = max {
            edit = edit.char_limit(max);
        }
        let size = child.available_size();
        let response = child.add_sized(size, edit);
        let accent = theme::palette(ui.ctx()).accent;
        ui.painter()
            .rect_stroke(area, 1.0, Stroke::new(1.5, accent), StrokeKind::Outside);
        if std::mem::take(&mut self.focus_field) {
            response.request_focus();
            // Tout sélectionner : retaper remplace l'ancienne valeur.
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let end = egui::text::CCursor::new(text.chars().count());
            let all = egui::text::CCursorRange::two(egui::text::CCursor::default(), end);
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
        } else if response.lost_focus() || !response.has_focus() {
            self.active = None;
        }
        if response.changed() {
            self.set_value(form, f, Value::Text(text));
        }

        if backwards || forwards {
            let fields: Vec<(usize, usize)> = form
                .fields
                .iter()
                .enumerate()
                .filter(|(_, field)| matches!(field.kind, form::Kind::Text { .. }))
                .flat_map(|(f, field)| (0..field.widgets.len()).map(move |w| (f, w)))
                .collect();
            if let Some(i) = fields.iter().position(|at| *at == (f, w)) {
                let step = if backwards { fields.len() - 1 } else { 1 };
                let next = fields[(i + step) % fields.len()];
                let widget = &form.fields[next.0].widgets[next.1];
                self.active = Some(next);
                self.focus_field = true;
                self.show_area = Some((widget.page, widget.rect));
                ui.ctx().request_repaint();
            }
        }
    }

    fn paint_item(&mut self, ui: &egui::Ui, item: &Item, page: Rect, scale: f32, opacity: f32) {
        let bounds = item_rect(item, page, self.zoom);
        if is_blank(item) {
            // Emplacement d'un texte encore vide.
            ui.painter().rect_stroke(
                bounds,
                0.0,
                Stroke::new(1.0, Color32::GRAY),
                StrokeKind::Outside,
            );
            return;
        }
        let fresh = self.item_textures.get(&item.id).is_some_and(|cached| {
            let old = &cached.item;
            old.kind == item.kind
                && (matches!(item.kind, Kind::Image(_))
                    || (old.color == item.color && old.size == item.size && cached.scale == scale))
        });
        if !fresh {
            let image = match &item.kind {
                Kind::Image(picture) => egui::ColorImage::from_rgba_unmultiplied(
                    [picture.width as usize, picture.height as usize],
                    &picture.rgba,
                ),
                _ => match item.rasterize(&self.fonts, scale) {
                    Some((size, rgba)) => egui::ColorImage::from_rgba_premultiplied(size, &rgba),
                    None => return,
                },
            };
            let options = egui::TextureOptions {
                mipmap_mode: Some(egui::TextureFilter::Linear),
                ..egui::TextureOptions::LINEAR
            };
            let texture = ui.ctx().load_texture("item", image, options);
            self.item_textures.insert(
                item.id,
                ItemTexture {
                    item: item.clone(),
                    scale,
                    texture,
                },
            );
        }
        if let Some(cached) = self.item_textures.get(&item.id) {
            ui.painter().image(
                cached.texture.id(),
                bounds.expand(item.margin() * self.zoom),
                UV,
                Color32::WHITE.gamma_multiply(opacity),
            );
        }
    }

    /// Écran d'accueil : un document, une phrase, un bouton.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let palette = theme::palette(ui.ctx());
        let top = (ui.available_height() / 2.0 - 120.0).max(20.0);
        ui.vertical_centered(|ui| {
            ui.add_space(top);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(78.0, 100.0), Sense::hover());
            paint_document(ui, rect, &palette);
            ui.add_space(22.0);
            ui.label(theme_text(
                "Ouvrez un PDF",
                theme::semibold(20.0),
                palette.text,
            ));
            ui.add_space(6.0);
            ui.label(theme_text(
                "Pour le lire, le signer, le dater ou l'imprimer.",
                egui::FontId::proportional(13.0),
                palette.secondary,
            ));
            ui.add_space(20.0);
            let open =
                egui::Button::new(egui::RichText::new("Ouvrir un PDF…").color(Color32::WHITE))
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .corner_radius(7)
                    .min_size(Vec2::new(150.0, 32.0));
            if ui.add(open).clicked() {
                self.request_open(&ui.ctx().clone(), None);
            }
            ui.add_space(10.0);
            ui.label(theme_text(
                "ou glissez-le dans cette fenêtre",
                egui::FontId::proportional(11.5),
                palette.secondary,
            ));
        });
    }

    /// Message en bulle, en bas de la fenêtre. Les informations s'effacent
    /// d'elles-mêmes ; les erreurs restent jusqu'à ce qu'on les ferme.
    fn toast(&mut self, ctx: &egui::Context) {
        if self.status.is_empty() {
            return;
        }
        let lifetime = std::time::Duration::from_millis(3500 + 45 * self.status.len() as u64);
        let busy = self.printing.lock().unwrap().busy;
        if !self.error && !busy {
            let elapsed = self.status_at.elapsed();
            if elapsed >= lifetime {
                self.status.clear();
                return;
            }
            ctx.request_repaint_after(lifetime - elapsed);
        }
        let palette = theme::palette(ctx);
        let mut close = false;
        egui::Area::new(Id::unique("bulle"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -18.0))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(palette.chrome)
                    .stroke(Stroke::new(1.0, palette.hairline))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .shadow(ui.visuals().popup_shadow)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let color = if self.error {
                                ui.visuals().error_fg_color
                            } else {
                                palette.text
                            };
                            ui.label(egui::RichText::new(&self.status).color(color));
                            if self.error {
                                close = bar_button(ui, "Fermer", false).clicked();
                            }
                        });
                    });
            });
        if close {
            self.status.clear();
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(dialog) = &mut self.dialog {
            match dialog.show(ctx, &self.fonts) {
                Outcome::Pending => {}
                Outcome::Cancelled => self.dialog = None,
                Outcome::Accepted(signature) => {
                    self.signature = Some(signature);
                    self.dialog = None;
                    self.tool = Tool::Signature;
                }
            }
        }

        if let Some(mut prompt) = self.password.take() {
            let (mut submit, mut cancel) = (false, false);
            egui::Modal::new(Id::unique("mot de passe"))
                .frame(theme::dialog(ctx))
                .show(ctx, |ui| {
                    ui.set_width(DIALOG_WIDTH);
                    ui.heading("PDF protégé");
                    ui.label(format!("Mot de passe de {} :", file_name(&prompt.path)));
                    let field =
                        ui.add(egui::TextEdit::singleline(&mut prompt.password).password(true));
                    submit = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if !submit {
                        field.request_focus();
                    }
                    if prompt.wrong {
                        ui.colored_label(ui.visuals().error_fg_color, "Mot de passe incorrect.");
                    }
                    theme::buttons(ui, DIALOG_WIDTH, |ui| {
                        submit |= ui.add(theme::primary(ui, "Ouvrir")).clicked();
                        cancel = ui.button("Annuler").clicked();
                    });
                });
            if submit {
                self.open(ctx, prompt.path, &prompt.password);
            } else if !cancel {
                self.password = Some(prompt);
            }
        }

        if let Some(pending) = self.pending.clone() {
            let (mut proceed, mut cancel) = (false, false);
            egui::Modal::new(Id::unique("non enregistré"))
                .frame(theme::dialog(ctx))
                .show(ctx, |ui| {
                    ui.set_width(DIALOG_WIDTH);
                    ui.heading("Modifications non enregistrées");
                    ui.label("Voulez-vous enregistrer vos ajouts avant de continuer ?");
                    theme::buttons(ui, DIALOG_WIDTH, |ui| {
                        if ui.add(theme::primary(ui, "Enregistrer")).clicked() {
                            proceed = self.save(false);
                            cancel = !proceed;
                        }
                        cancel |= ui.button("Annuler").clicked();
                        proceed |= ui.button("Ne pas enregistrer").clicked();
                    });
                });
            if cancel {
                self.pending = None;
            }
            if proceed {
                self.pending = None;
                match pending {
                    Pending::Close => {
                        self.dirty = false;
                        self.closing = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    // Si le fichier ne s'ouvre pas, le travail en cours reste protégé.
                    Pending::Open(path) => self.open(ctx, path, ""),
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl App {
    /// Une image de l'interface.
    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Close);
        }
        let (busy, message) = {
            let mut printing = self.printing.lock().unwrap();
            (printing.busy, printing.message.take())
        };
        if let Some((message, error)) = message {
            (self.status, self.error) = (message, error);
        }
        if busy && ctx.input(|i| i.viewport().close_requested()) {
            // Quitter maintenant ferait perdre les pages restantes.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_after_print = !self.dirty || self.closing;
        }
        if self.close_after_print && !busy {
            self.close_after_print = false;
            if !self.error {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        let dropped = ctx.input(|i| {
            let file = i.raw.dropped_files.first()?;
            Some(file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            self.request_open(&ctx, Some(path));
        }
        self.shortcuts(&ctx);
        self.update_search();
        // Un texte abandonné sans rien saisir disparaît.
        let selected = self.selected;
        self.items
            .retain(|item| Some(item.id) == selected || !is_blank(item));
        // Libère les images des éléments supprimés (0 : aperçu de l'outil actif).
        let items = &self.items;
        self.item_textures
            .retain(|id, _| *id == 0 || items.iter().any(|item| item.id == *id));

        let palette = theme::palette(&ctx);
        let bar = egui::Frame::new()
            .fill(palette.chrome)
            .inner_margin(egui::Margin::symmetric(10, 5));
        // Sans document, l'écran d'accueil suffit : pas de barre d'outils.
        if self.doc.is_some() {
            egui::Panel::top("outils").frame(bar).show(ui, |ui| {
                self.toolbar(ui);
                if self.doc.is_some() && self.search.open {
                    ui.separator();
                    self.search_bar(ui);
                }
                if self.doc.is_some() {
                    ui.separator();
                    if let Some(index) = self.selected_index() {
                        self.properties(ui, index);
                    } else {
                        ui.horizontal(|ui| {
                            ui.set_min_height(PROPERTIES_HEIGHT);
                            let form = self.doc.as_ref().is_some_and(|doc| doc.form().is_some());
                            let hint = if self.selection.is_some() {
                                "Texte sélectionné : Ctrl+C pour le copier, Ctrl+F pour le rechercher."
                            } else if self.tool == Tool::Select && form {
                                "Formulaire : cliquez dans un champ bleuté pour le remplir, Tab \
                                 pour passer au suivant."
                            } else if self.tool == Tool::Select {
                                "Cliquez sur un élément ajouté pour le modifier, ou glissez sur le \
                                 texte pour le sélectionner."
                            } else {
                                "Cliquez dans la page pour poser l'élément. Échap pour annuler."
                            };
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(hint).small().weak());
                        });
                    }
                }
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.canvas))
            .show(ui, |ui| {
                if self.doc.is_some() {
                    self.pages(ui);
                } else {
                    self.welcome(ui);
                }
            });
        self.toast(&ctx);
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("dépôt"),
            ));
            painter.rect_filled(screen, 0.0, Color32::from_black_alpha(150));
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Déposez le PDF pour l'ouvrir",
                egui::FontId::proportional(26.0),
                Color32::WHITE,
            );
        }
        self.dialogs(&ctx);
    }
}

/// Bouton de barre d'outils : sans cadre au repos, un fond arrondi au survol,
/// teinté d'accent quand l'outil est actif.
fn bar_button(ui: &mut egui::Ui, text: &str, selected: bool) -> egui::Response {
    ui.add(
        egui::Button::new(text)
            .selected(selected)
            .frame_when_inactive(selected),
    )
}

/// Menu de la barre d'outils, au même aspect que ses boutons.
fn menu(ui: &mut egui::Ui, text: &str, selected: bool, content: impl FnOnce(&mut egui::Ui)) {
    let button = egui::Button::new(text)
        .selected(selected)
        .frame_when_inactive(selected);
    egui::containers::menu::MenuButton::from_button(button).ui(ui, content);
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, selected: bool, enabled: bool) -> egui::Response {
    let button = egui::Button::new(if matches!(icon, Icon::Chevron) {
        " "
    } else {
        "   "
    })
    .selected(selected)
    .frame_when_inactive(selected);
    let response = ui.add_enabled(enabled, button);
    let color = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().widgets.style(&response).fg_stroke.color
    };
    paint_icon(ui, &response, icon, color);
    response
}

fn theme_text(text: &str, font: egui::FontId, color: Color32) -> egui::RichText {
    egui::RichText::new(text).font(font).color(color)
}

/// Feuille au coin replié, avec un trait de signature à l'accent.
fn paint_document(ui: &egui::Ui, rect: Rect, palette: &theme::Palette) {
    let painter = ui.painter();
    let fold = 18.0;
    let shadow = egui::Shadow {
        offset: [0, 6],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(if ui.visuals().dark_mode { 120 } else { 34 }),
    };
    painter.add(shadow.as_shape(rect, 4));
    let outline = vec![
        rect.left_top(),
        rect.right_top() - Vec2::new(fold, 0.0),
        rect.right_top() + Vec2::new(0.0, fold),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    painter.add(egui::Shape::convex_polygon(
        outline,
        Color32::WHITE,
        Stroke::new(1.0, palette.hairline_strong),
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            rect.right_top() - Vec2::new(fold, 0.0),
            rect.right_top() + Vec2::new(-fold, fold),
            rect.right_top() + Vec2::new(0.0, fold),
        ],
        palette.hover,
        Stroke::new(1.0, palette.hairline_strong),
    ));
    let line = Stroke::new(2.0, Color32::from_gray(222));
    for (i, width) in [44.0, 52.0, 36.0].into_iter().enumerate() {
        let y = rect.top() + 26.0 + i as f32 * 10.0;
        painter.line_segment(
            [
                Pos2::new(rect.left() + 12.0, y),
                Pos2::new(rect.left() + 12.0 + width, y),
            ],
            line,
        );
    }
    // Paraphe : une courbe tracée d'un seul geste.
    let base = Pos2::new(rect.left() + 14.0, rect.bottom() - 22.0);
    let signature = egui::epaint::CubicBezierShape::from_points_stroke(
        [
            base,
            base + Vec2::new(14.0, -22.0),
            base + Vec2::new(24.0, 16.0),
            base + Vec2::new(48.0, -8.0),
        ],
        false,
        Color32::TRANSPARENT,
        Stroke::new(1.8, palette.accent),
    );
    painter.add(signature);
}

#[derive(Clone, Copy)]
enum Icon {
    Search,
    Up,
    Down,
    Undo,
    Redo,
    Chevron,
}

/// Dessine un pictogramme sur un bouton (la police de l'interface n'en a pas).
fn paint_icon(ui: &egui::Ui, button: &egui::Response, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let c = button.rect.center();
    let painter = ui.painter();
    match icon {
        Icon::Chevron => {
            painter.line(
                vec![
                    c + Vec2::new(-3.0, -1.5),
                    c + Vec2::new(0.0, 1.5),
                    c + Vec2::new(3.0, -1.5),
                ],
                stroke,
            );
        }
        Icon::Undo | Icon::Redo => {
            // Demi-cercle par-dessus, flèche vers le bas à son extrémité.
            let side = if matches!(icon, Icon::Undo) {
                -1.0
            } else {
                1.0
            };
            let center = c + Vec2::new(0.0, 1.5);
            let radius = 4.5;
            let arc: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let angle = std::f32::consts::PI * i as f32 / 10.0;
                    center + Vec2::new(-side * radius * angle.cos(), -radius * angle.sin())
                })
                .collect();
            let tip = center + Vec2::new(side * radius, 2.5);
            painter.line(arc, stroke);
            painter.line_segment([center + Vec2::new(side * radius, 0.0), tip], stroke);
            painter.line(
                vec![tip + Vec2::new(-2.5, -2.5), tip, tip + Vec2::new(2.5, -2.5)],
                stroke,
            );
        }
        Icon::Search => {
            painter.circle_stroke(c - Vec2::splat(1.5), 4.2, stroke);
            painter.line_segment([c + Vec2::splat(1.6), c + Vec2::splat(5.0)], stroke);
        }
        Icon::Up | Icon::Down => {
            let dy = if matches!(icon, Icon::Up) { 2.0 } else { -2.0 };
            painter.line(
                vec![
                    c + Vec2::new(-4.5, dy),
                    c + Vec2::new(0.0, -dy),
                    c + Vec2::new(4.5, dy),
                ],
                stroke,
            );
        }
    }
}

fn color32(color: [f32; 3]) -> Color32 {
    let [r, g, b] = color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// Décision prise dans la liste d'un champ à choix.
enum Choice {
    Option(String),
    /// Taper une valeur absente de la liste.
    Other,
}

fn choices(
    ui: &mut egui::Ui,
    options: &[(String, String)],
    editable: bool,
    value: &Value,
) -> Option<Choice> {
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .max_height(260.0)
        .show(ui, |ui| {
            for (export, label) in options {
                let current = *value == Value::Text(export.clone());
                // Une option vide sert à effacer le choix.
                let label = if label.trim().is_empty() {
                    "–"
                } else {
                    label
                };
                if ui.selectable_label(current, label).clicked() {
                    chosen = Some(Choice::Option(export.clone()));
                }
            }
        });
    if editable {
        ui.separator();
        if ui.button("Autre…").clicked() {
            chosen = Some(Choice::Other);
        }
    }
    chosen
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn is_blank(item: &Item) -> bool {
    matches!(&item.kind, Kind::Text { text, .. } if text.trim().is_empty())
}

fn item_rect(item: &Item, page: Rect, zoom: f32) -> Rect {
    Rect::from_min_size(
        page.min + Vec2::from(item.pos) * zoom,
        Vec2::from(item.size) * zoom,
    )
}

/// Garde l'élément dans la page (calé en haut à gauche s'il est trop grand).
fn keep_inside(item: &mut Item, page: [f32; 2]) {
    for ((pos, size), page) in item.pos.iter_mut().zip(item.size).zip(page) {
        *pos = pos.clamp(0.0, (page - size).max(0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_element_ne_sort_pas_de_la_page() {
        let mut item = Item {
            id: 1,
            page: 0,
            pos: [-5.0, 190.0],
            size: [20.0, 20.0],
            color: BLACK,
            kind: check_mark(),
        };
        keep_inside(&mut item, [300.0, 200.0]);
        assert_eq!(item.pos, [0.0, 180.0]);
        item.size = [400.0, 20.0];
        keep_inside(&mut item, [300.0, 200.0]);
        assert_eq!(item.pos, [0.0, 180.0]);
    }

    /// Interface pilotée sans fenêtre.
    struct Robot {
        ctx: egui::Context,
        app: App,
        time: f64,
    }

    impl Robot {
        fn open(path: PathBuf) -> Self {
            let ctx = egui::Context::default();
            let app = App::new(&ctx, Some(path));
            let mut robot = Self {
                ctx,
                app,
                time: 0.0,
            };
            robot.until(|app| app.doc.as_ref().is_some_and(|doc| doc.form().is_some()));
            robot.app.fit_width = false;
            robot.app.zoom = 1.5;
            robot.frame(vec![]);
            robot
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let output = self.ctx.run_ui(input, |ui| self.app.draw(ui));
            output.drop_without_applying_deltas();
        }

        fn until(&mut self, done: impl Fn(&App) -> bool) {
            let start = Instant::now();
            while !done(&self.app) {
                assert!(start.elapsed().as_secs() < 20, "attente trop longue");
                std::thread::sleep(std::time::Duration::from_millis(10));
                self.frame(vec![]);
            }
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            self.frame(vec![]);
        }

        fn write(&mut self, text: &str) {
            self.frame(vec![egui::Event::Text(text.into())]);
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        fn area(&self, field: usize, widget: usize) -> Rect {
            let app = &self.app;
            let doc = app.doc.as_ref().unwrap();
            let page = &doc.pages[0];
            let width = (page.width * app.zoom + 2.0 * GAP).max(app.view.width());
            let left = ((width - page.width * app.zoom) / 2.0).round();
            let origin = app.view.min + Vec2::new(left, app.page_tops()[0]) - app.offset;
            let b = doc.form().unwrap().fields[field].widgets[widget].rect;
            Rect::from_min_max(
                origin + Vec2::new(b[0], b[1]) * app.zoom,
                origin + Vec2::new(b[2], b[3]) * app.zoom,
            )
        }

        fn value(&self, field: usize) -> Option<&Value> {
            self.app.values.get(&field)
        }
    }

    #[test]
    fn un_formulaire_se_remplit_a_la_souris_et_au_clavier() {
        let path = std::env::temp_dir().join(format!("plume-pdf-{}.pdf", std::process::id()));
        std::fs::write(&path, crate::form::tests::sample(0)).unwrap();
        let mut robot = Robot::open(path.clone());
        let _ = std::fs::remove_file(&path);
        let text = |v: &str| Value::Text(v.into());
        let state = |v: &str| Value::State(v.into());

        // Le texte tapé remplace l'ancienne valeur, puis Tab change de champ.
        robot.click(robot.area(0, 0).center());
        robot.write("Dupont");
        assert_eq!(robot.value(0), Some(&text("Dupont")));
        robot.key(Key::Tab);
        assert_eq!(robot.app.active, Some((1, 0)));
        robot.write("Lyon");
        assert_eq!(robot.value(1), Some(&text("Lyon")));
        assert_eq!(robot.value(0), Some(&text("Dupont")));

        // Cocher termine la saisie ; un second clic décoche.
        robot.click(robot.area(2, 0).center());
        assert_eq!(robot.value(2), Some(&state("Oui")));
        assert_eq!(robot.app.active, None);
        robot.click(robot.area(2, 0).center());
        assert_eq!(robot.value(2), None);
        robot.click(robot.area(5, 1).center());
        assert_eq!(robot.value(5), Some(&state("1")));

        // La liste s'ouvre sous le champ.
        let country = robot.area(3, 0);
        robot.click(country.center());
        robot.click(country.left_bottom() + Vec2::new(25.0, 20.0));
        assert_eq!(robot.value(3), Some(&text("FR")));

        // L'image de la page finit par montrer toutes les valeurs.
        robot.until(|app| app.preview.applied == app.values && !app.preview.stale.contains(&0));

        let doc = robot.app.doc.as_ref().unwrap();
        let saved = crate::form::tests::read(&robot.app.signed_bytes(doc).unwrap());
        assert_eq!(saved.fields[0].value, text("Dupont"));
        assert_eq!(saved.fields[3].value, text("FR"));

        robot.app.step(true);
        assert_eq!(robot.value(3), None);
        assert_eq!(robot.value(5), Some(&state("1")));
        robot.app.step(false);
        assert_eq!(robot.value(3), Some(&text("FR")));
    }
}
