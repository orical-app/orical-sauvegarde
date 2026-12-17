fn main() {
    println!("cargo:rerun-if-changed=assets/logo.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").ok().as_deref() != Some("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    res.set("ProductName", "Orical Sauvegarde");
    res.set("FileDescription", "Sauvegarde offline des dossiers Windows");
    res.set("FileVersion", "0.2.1.0");
    res.set("ProductVersion", "0.2.1.0");
    res.compile().expect("icône Windows");
}
