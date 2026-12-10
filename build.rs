fn main() {
    println!("cargo:rerun-if-changed=assets/neardrop.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") {
        let mut res = winres::WindowsResource::new();
        if target.contains("gnu") {
            res.set_windres_path("x86_64-w64-mingw32-windres");
            res.set_ar_path("x86_64-w64-mingw32-ar");
        }
        res.set_icon("assets/neardrop.ico");
        res.set("ProductName", "NearDrop");
        res.set("FileDescription", "NearDrop");
        res.set("LegalCopyright", "MIT");
        res.set("OriginalFilename", "neardrop.exe");
        res.set_manifest(include_str!("assets/app.manifest"));
        if let Err(err) = res.compile() {
            println!("cargo:warning=winres: {err}");
        }
    }
}
