fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("brand/vela.ico");
        res.set("ProductName", "Vela");
        res.set("FileDescription", "Vela — Weightless Live Wallpaper Engine");
        res.compile().expect("Failed to compile Windows icon resource");
    }
}
