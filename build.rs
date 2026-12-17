fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=brand/vela.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("brand/vela.ico");
        res.set("ProductName", "Vela");
        res.set("FileDescription", "Vela — Weightless Live Wallpaper Engine");
        res.compile().expect("Failed to compile Windows icon resource");
    }
}
