//! Intègre l'icône et la fiche d'identité (éditeur, description,
//! copyright) à l'exécutable Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/icone.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/icone.ico")
            .set("CompanyName", "cailloj")
            .set("FileDescription", "Lecteur PDF")
            .set("ProductName", "Lecteur PDF")
            .set("LegalCopyright", "© 2026 cailloj. Licence MIT.")
            .set("OriginalFilename", "lecteur-pdf.exe")
            .compile()
            .expect("intégration de l'icône et de la fiche impossible");
    }
}
