fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "Wallpaper Creator")
            .set("FileDescription", "Wallpaper Creator")
            .set("OriginalFilename", "Wallpaper Creator.exe")
            .compile()
            .expect("embedding the icon and version details");
    }
}
