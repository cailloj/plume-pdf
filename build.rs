//! Intègre l'icône à l'exécutable Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/icone.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/icone.ico")
            .compile()
            .expect("intégration de l'icône impossible");
    }
}
