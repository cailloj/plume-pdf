//! Impression par le système Windows (GDI).
//!
//! Chaque page est rendue en image puis envoyée à l'imprimante, une à la fois
//! pour limiter la mémoire.

use crate::document::{OpenError, load, render_page};
use hayro::RenderCache;
use hayro::hayro_interpret::InterpreterSettings;
use std::ops::RangeInclusive;
use std::ptr::null;
use std::sync::Arc;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE, HDC,
    HORZRES, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY,
    PHYSICALWIDTH, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows_sys::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, PD_ALLPAGES, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC,
    PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

/// Au-delà, le gain est invisible et chaque page pèserait plus de 100 Mo.
const MAX_DPI: f32 = 300.0;

/// Imprimante choisie par l'utilisateur, libérée à la fin.
struct Printer(HDC);

// SAFETY: un contexte d'impression n'est pas lié au fil qui l'a créé ; `Printer`
// n'est pas clonable, il n'est donc utilisé que par un seul fil à la fois.
unsafe impl Send for Printer {}

impl Drop for Printer {
    fn drop(&mut self) {
        // SAFETY: le contexte nous appartient et n'est plus utilisé ensuite.
        unsafe { DeleteDC(self.0) };
    }
}

pub struct Job {
    printer: Printer,
    /// Pages à imprimer, numérotées à partir de 0.
    pages: RangeInclusive<usize>,
}

/// Affiche la boîte d'impression de Windows. `None` si l'utilisateur annule.
pub fn ask(page_count: usize, current: usize) -> Result<Option<Job>, String> {
    let count = page_count.min(u16::MAX as usize) as u16;
    let current = (current + 1).min(count as usize) as u16;
    // SAFETY: structure C dont tous les champs acceptent zéro ; elle reste
    // valide pendant l'appel et les blocs rendus sont libérés une seule fois.
    let dialog = unsafe {
        let mut dialog: PRINTDLGW = std::mem::zeroed();
        dialog.lStructSize = size_of::<PRINTDLGW>() as u32;
        dialog.hwndOwner = GetActiveWindow();
        dialog.Flags = PD_ALLPAGES | PD_NOSELECTION | PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE;
        dialog.nFromPage = current;
        dialog.nToPage = current;
        dialog.nMinPage = 1;
        dialog.nMaxPage = count;
        dialog.nCopies = 1;
        let accepted = PrintDlgW(&mut dialog) != 0;
        let error = if accepted { 0 } else { CommDlgExtendedError() };
        for block in [dialog.hDevMode, dialog.hDevNames] {
            if !block.is_null() {
                GlobalFree(block);
            }
        }
        if !accepted {
            return match error {
                0 => Ok(None),
                code => Err(format!("imprimante indisponible (code {code:#x})")),
            };
        }
        dialog
    };
    if dialog.hDC.is_null() {
        return Err("cette imprimante ne répond pas".into());
    }
    let printer = Printer(dialog.hDC);
    let pages = if dialog.Flags & PD_PAGENUMS != 0 {
        let (a, b) = (dialog.nFromPage as usize, dialog.nToPage as usize);
        a.min(b).clamp(1, page_count) - 1..=a.max(b).clamp(1, page_count) - 1
    } else {
        0..=page_count - 1
    };
    Ok(Some(Job { printer, pages }))
}

impl Job {
    /// Imprime et renvoie le nombre de pages. `output` impose un fichier de
    /// sortie (imprimantes virtuelles) ; `progress` reçoit (page en cours, total).
    pub fn run(
        self,
        bytes: Arc<Vec<u8>>,
        password: &str,
        title: &str,
        output: Option<&str>,
        progress: impl Fn(usize, usize),
    ) -> Result<usize, String> {
        let pdf = load(bytes, password).map_err(|e| match e {
            OpenError::Password => "mot de passe refusé".to_owned(),
            OpenError::Invalid(reason) => reason,
        })?;
        let cache = RenderCache::new();
        let settings = InterpreterSettings::default();
        let total = self.pages.clone().count();

        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (title, output) = (wide(title), output.map(wide));
        let info = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: title.as_ptr(),
            lpszOutput: output.as_ref().map_or(null(), |o| o.as_ptr()),
            lpszDatatype: null(),
            fwType: 0,
        };
        let dc = self.printer.0;
        // SAFETY: `dc` est valide tant que `self` existe, et les chaînes pointées
        // par `info` vivent jusqu'à la fin de la fonction.
        if unsafe { StartDocW(dc, &info) } <= 0 {
            return Err("l'impression n'a pas pu démarrer (ou a été annulée)".into());
        }
        for (done, index) in self.pages.clone().enumerate() {
            progress(done + 1, total);
            let page = pdf.pages()[index].render_dimensions();
            // SAFETY: simple lecture des caractéristiques de l'imprimante. Elles
            // sont relues car certains pilotes les changent d'une page à l'autre.
            let sheet = unsafe { Sheet::read(dc) };
            let place = sheet.place(page);
            let scale = place.zoom * sheet.dpi[0].min(sheet.dpi[1]).min(MAX_DPI) / 72.0;
            let (size, rgba) = render_page(&pdf, &cache, &settings, index, scale);
            let image = Dib::new(size, &rgba, place.rotated);
            drop(rgba);
            // SAFETY: `dc` est valide et le document est commencé.
            let printed =
                unsafe { StartPage(dc) > 0 && image.draw(dc, place.rect) && EndPage(dc) > 0 };
            if !printed {
                // SAFETY: idem ; met fin au document commencé.
                unsafe { AbortDoc(dc) };
                return Err(format!("échec à la page {}", index + 1));
            }
        }
        // SAFETY: idem.
        if unsafe { EndDoc(dc) } <= 0 {
            return Err("l'imprimante a interrompu le travail".into());
        }
        Ok(total)
    }
}

/// Feuille de l'imprimante, en pixels d'impression.
struct Sheet {
    dpi: [f32; 2],
    paper: [f32; 2],
    /// Zone que l'imprimante peut atteindre, et sa position sur la feuille.
    area: [f32; 2],
    offset: [f32; 2],
}

struct Placement {
    /// Réduction appliquée à la page (1 = taille réelle).
    zoom: f32,
    /// Page tournée d'un quart de tour pour suivre le sens de la feuille.
    rotated: bool,
    /// x, y, largeur, hauteur dans la zone imprimable.
    rect: [i32; 4],
}

impl Sheet {
    /// # Safety
    /// `dc` doit être un contexte d'imprimante valide.
    unsafe fn read(dc: HDC) -> Self {
        // SAFETY: garanti par l'appelant.
        let cap = |index| unsafe { GetDeviceCaps(dc, index as i32) }.max(0) as f32;
        Self {
            dpi: [cap(LOGPIXELSX).max(72.0), cap(LOGPIXELSY).max(72.0)],
            paper: [cap(PHYSICALWIDTH), cap(PHYSICALHEIGHT)],
            area: [cap(HORZRES).max(1.0), cap(VERTRES).max(1.0)],
            offset: [cap(PHYSICALOFFSETX), cap(PHYSICALOFFSETY)],
        }
    }

    /// Taille réelle si la page tient dans la zone imprimable, sinon réduite
    /// pour que rien ne soit coupé ; centrée sur la feuille.
    fn place(&self, (width, height): (f32, f32)) -> Placement {
        let available = [
            self.area[0] / self.dpi[0] * 72.0,
            self.area[1] / self.dpi[1] * 72.0,
        ];
        let rotated = (width > height) != (available[0] > available[1]) && width != height;
        let page = if rotated {
            [height, width]
        } else {
            [width, height]
        };
        let zoom = (available[0] / page[0])
            .min(available[1] / page[1])
            .min(1.0);
        let mut rect = [0; 4];
        for axis in 0..2 {
            let length = (page[axis] * zoom / 72.0 * self.dpi[axis]).min(self.area[axis]);
            let centered = (self.paper[axis] - length) / 2.0 - self.offset[axis];
            let start = centered.clamp(0.0, self.area[axis] - length);
            rect[axis] = start.round() as i32;
            rect[axis + 2] = length.round().max(1.0) as i32;
        }
        Placement {
            zoom,
            rotated,
            rect,
        }
    }
}

/// Image au format attendu par Windows : BGR, lignes de bas en haut, alignées sur 4 octets.
struct Dib {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Dib {
    fn new([w, h]: [usize; 2], rgba: &[u8], rotated: bool) -> Self {
        let (width, height) = if rotated { (h, w) } else { (w, h) };
        let stride = (width * 3).next_multiple_of(4);
        let mut pixels = vec![255; stride * height];
        for (row, line) in pixels.chunks_exact_mut(stride).enumerate() {
            let y = height - 1 - row;
            for (x, out) in line[..width * 3]
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .enumerate()
            {
                // Quart de tour dans le sens horaire.
                let (sx, sy) = if rotated { (y, h - 1 - x) } else { (x, y) };
                let at = (sy * w + sx) * 4;
                *out = [rgba[at + 2], rgba[at + 1], rgba[at]];
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// # Safety
    /// `dc` doit être un contexte d'imprimante valide, page commencée.
    unsafe fn draw(&self, dc: HDC, [x, y, width, height]: [i32; 4]) -> bool {
        // SAFETY: structure C dont tous les champs acceptent zéro.
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = self.width as i32;
        info.bmiHeader.biHeight = self.height as i32;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 24;
        info.bmiHeader.biCompression = BI_RGB as _;
        // SAFETY: `pixels` contient exactement l'image décrite par `info` ;
        // la validité de `dc` est garantie par l'appelant.
        unsafe {
            SetStretchBltMode(dc, HALFTONE);
            StretchDIBits(
                dc,
                x,
                y,
                width,
                height,
                0,
                0,
                self.width as i32,
                self.height as i32,
                self.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            ) > 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::CreateDCW;

    /// A4 à 600 ppp avec 3 mm de marge matérielle.
    const A4: Sheet = Sheet {
        dpi: [600.0, 600.0],
        paper: [4960.0, 7016.0],
        area: [4818.0, 6874.0],
        offset: [71.0, 71.0],
    };

    #[test]
    fn une_page_a4_est_reduite_sans_etre_coupee() {
        let place = A4.place((595.0, 842.0));
        assert!(!place.rotated);
        assert!((0.96..0.98).contains(&place.zoom), "{}", place.zoom);
        let [x, y, w, h] = place.rect;
        assert!(x >= 0 && y >= 0 && x + w <= 4818 && y + h <= 6874);
    }

    #[test]
    fn une_petite_page_garde_sa_taille_et_est_centree() {
        let place = A4.place((300.0, 400.0));
        assert_eq!(place.zoom, 1.0);
        assert_eq!(place.rect[2..], [2500, 3333]);
        // Même marge de chaque côté de la feuille.
        assert!((place.rect[0] + 71 - (4960 - 2500) / 2).abs() <= 1);
    }

    #[test]
    fn une_page_en_paysage_est_tournee() {
        let place = A4.place((842.0, 595.0));
        assert!(place.rotated);
        assert!(place.rect[3] > place.rect[2]);
    }

    #[test]
    fn conversion_et_rotation_de_l_image() {
        // Deux pixels côte à côte : rouge puis bleu.
        let rgba = [255, 0, 0, 255, 0, 0, 255, 255];
        let flat = Dib::new([2, 1], &rgba, false);
        assert_eq!(flat.pixels, [0, 0, 255, 255, 0, 0, 255, 255]);
        // Tournée en sens horaire, la gauche passe en haut, donc en dernière ligne.
        let turned = Dib::new([2, 1], &rgba, true);
        assert_eq!((turned.width, turned.height), (1, 2));
        assert_eq!(turned.pixels, [255, 0, 0, 255, 0, 0, 255, 255]);
    }

    /// Imprime réellement vers « Microsoft Print to PDF ». À lancer à la main :
    /// `PDF_SOURCE=… PDF_SORTIE=… cargo test --release -- --ignored impression`
    #[test]
    #[ignore]
    fn impression_vers_un_fichier_pdf() {
        let source = std::env::var("PDF_SOURCE").unwrap();
        let output = std::env::var("PDF_SORTIE").unwrap();
        let name: Vec<u16> = "Microsoft Print to PDF\0".encode_utf16().collect();
        // SAFETY: `name` est une chaîne terminée par zéro.
        let dc = unsafe { CreateDCW(null(), name.as_ptr(), null(), null()) };
        assert!(!dc.is_null(), "imprimante absente");
        let bytes = Arc::new(std::fs::read(source).unwrap());
        let Ok(pdf) = load(bytes.clone(), "") else {
            panic!("PDF illisible")
        };
        let job = Job {
            printer: Printer(dc),
            pages: 0..=pdf.pages().len() - 1,
        };
        let count = job.run(bytes, "", "essai", Some(&output), |_, _| {});
        assert_eq!(count, Ok(pdf.pages().len()));
    }
}
