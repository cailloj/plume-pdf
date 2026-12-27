//! Ouverture d'un PDF et rendu des pages dans un fil d'exécution séparé.

use crate::export;
use crate::form::Form;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Nombre maximal de pixels d'une page rendue (borne la mémoire aux forts zooms).
const MAX_PIXELS: f32 = 24_000_000.0;
const MAX_SIDE: f32 = 8192.0;

pub enum OpenError {
    Password,
    Invalid(String),
}

#[derive(Clone, Debug)]
pub struct PageInfo {
    /// Dimensions affichées (rotation comprise), en points PDF.
    pub width: f32,
    pub height: f32,
    /// Passage du repère affiché (origine en haut à gauche) au repère PDF.
    pub to_user: Affine,
}

pub struct Document {
    pub path: PathBuf,
    /// Octets d'origine : l'enregistrement repart toujours d'eux.
    pub bytes: Arc<Vec<u8>>,
    pub password: String,
    pub pages: Vec<PageInfo>,
    /// Le fichier contient déjà une signature numérique (certificat).
    pub digitally_signed: bool,
    pub renderer: Renderer,
    /// Champs à remplir, lus en arrière-plan ; vide si ce n'est pas un formulaire.
    form: Arc<OnceLock<Form>>,
}

impl Document {
    pub fn open(
        path: PathBuf,
        password: &str,
        notify: impl Fn() + Clone + Send + 'static,
    ) -> Result<Self, OpenError> {
        let bytes = Arc::new(std::fs::read(&path).map_err(|e| OpenError::Invalid(e.to_string()))?);
        let pdf = load(bytes.clone(), password)?;
        let pages = page_infos(&pdf);
        if pages.is_empty() {
            return Err(OpenError::Invalid(
                "le document ne contient aucune page".into(),
            ));
        }
        let form = Arc::new(OnceLock::new());
        if has_form(&pdf) {
            let (form, bytes, pages) = (form.clone(), bytes.clone(), pages.clone());
            let (password, notify) = (password.to_owned(), notify.clone());
            std::thread::spawn(move || {
                let read = catch_unwind(AssertUnwindSafe(|| {
                    let doc = export::parse(&bytes, &password).ok()?;
                    Some(Form::read(&doc, &pages))
                }));
                if let Ok(Some(found)) = read
                    && !found.fields.is_empty()
                {
                    let _ = form.set(found);
                    notify();
                }
            });
        }
        Ok(Self {
            path,
            form,
            digitally_signed: bytes.windows(10).any(|w| w == b"/ByteRange"),
            bytes,
            password: password.to_owned(),
            pages,
            renderer: Renderer::spawn(pdf, notify),
        })
    }

    pub fn form(&self) -> Option<&Form> {
        self.form.get()
    }
}

fn has_form(pdf: &Pdf) -> bool {
    let xref = pdf.xref();
    xref.get::<Dict<'_>>(xref.root_id())
        .is_some_and(|root| root.contains_key(b"AcroForm"))
}

pub fn load(bytes: Arc<Vec<u8>>, password: &str) -> Result<Pdf, OpenError> {
    match catch_unwind(AssertUnwindSafe(|| Pdf::new_with_password(bytes, password))) {
        Ok(Ok(pdf)) => Ok(pdf),
        Ok(Err(LoadPdfError::Decryption(_))) => Err(OpenError::Password),
        _ => Err(OpenError::Invalid(
            "fichier PDF illisible ou endommagé".into(),
        )),
    }
}

pub fn page_infos(pdf: &Pdf) -> Vec<PageInfo> {
    pdf.pages()
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            PageInfo {
                width,
                height,
                to_user: page.initial_transform(true).to_kurbo().inverse(),
            }
        })
        .collect()
}

pub struct Rendered {
    pub page: usize,
    /// Échelle demandée (avant plafonnement).
    pub scale: f32,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

#[derive(Default)]
struct Queue {
    wanted: VecDeque<(usize, f32)>,
    in_flight: Option<(usize, f32)>,
    done: Vec<Rendered>,
    quit: bool,
}

/// Fil de rendu : l'interface publie à chaque image la liste des pages voulues,
/// ce qui annule d'office les demandes devenues inutiles.
pub struct Renderer {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl Renderer {
    pub fn spawn(pdf: Pdf, notify: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let worker = shared.clone();
        std::thread::spawn(move || {
            let cache = RenderCache::new();
            let settings = InterpreterSettings::default();
            let (lock, signal) = &*worker;
            loop {
                let (page, scale) = {
                    let mut queue = lock.lock().unwrap();
                    loop {
                        if queue.quit {
                            return;
                        }
                        if let Some(job) = queue.wanted.pop_front() {
                            queue.in_flight = Some(job);
                            break job;
                        }
                        queue = signal.wait(queue).unwrap();
                    }
                };
                let (size, rgba) = render_page(&pdf, &cache, &settings, page, scale);
                let mut queue = lock.lock().unwrap();
                queue.in_flight = None;
                queue.done.push(Rendered {
                    page,
                    scale,
                    size,
                    rgba,
                });
                drop(queue);
                notify();
            }
        });
        Self { shared }
    }

    pub fn take_done(&self) -> Vec<Rendered> {
        std::mem::take(&mut self.shared.0.lock().unwrap().done)
    }

    pub fn request(&self, wanted: Vec<(usize, f32)>) {
        let mut queue = self.shared.0.lock().unwrap();
        let in_flight = queue.in_flight;
        queue.wanted = wanted
            .into_iter()
            .filter(|job| Some(*job) != in_flight)
            .collect();
        self.shared.1.notify_one();
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().quit = true;
        self.shared.1.notify_one();
    }
}

/// Rend une page sur fond blanc. Une page défectueuse donne une page blanche
/// au lieu de faire tomber l'application.
pub fn render_page<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    settings: &InterpreterSettings,
    index: usize,
    scale: f32,
) -> ([usize; 2], Vec<u8>) {
    let page = &pdf.pages()[index];
    let (w, h) = page.render_dimensions();
    let scale = scale
        .min((MAX_PIXELS / (w * h)).sqrt())
        .min(MAX_SIDE / w.max(h));
    // `render` tronque les dimensions : on vise un nombre entier de pixels, au moins 1.
    let (px, py) = ((w * scale).round().max(1.0), (h * scale).round().max(1.0));
    let pixmap_settings = PixmapSettings {
        x_scale: (px + 0.01) / w,
        y_scale: (py + 0.01) / h,
        bg_color: WHITE,
    };
    catch_unwind(AssertUnwindSafe(|| {
        let pixmap = hayro::render(
            page,
            cache,
            settings,
            &RenderSettings::default(),
            &pixmap_settings,
        );
        (
            [pixmap.width() as usize, pixmap.height() as usize],
            pixmap.data_as_u8_slice().to_vec(),
        )
    }))
    .unwrap_or_else(|_| ([1, 1], vec![255; 4]))
}
