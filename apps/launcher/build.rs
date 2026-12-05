fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/branding/app-icon.ico");
    let icon = icon.canonicalize().unwrap_or_else(|_| icon.clone());
    println!("cargo:rerun-if-changed={}", icon.display());
    let mut res = winres::WindowsResource::new();
    res.set_icon(icon.to_str().expect("icon path must be valid UTF-8"));
    res.set("ProductName", "Space Designer");
    res.set("FileDescription", "Space Designer");
    if let Err(err) = res.compile() {
        panic!("failed embedding Windows icon into InteriorDesigner.exe: {err}");
    }
}
