fn main() {
    // Embed the Seekr icon into the Windows executables.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/seekr.ico");
        res.set("ProductName", "Seekr");
        res.set("FileDescription", "Seekr - local file content search");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the icon: {e}");
        }
    }
}
