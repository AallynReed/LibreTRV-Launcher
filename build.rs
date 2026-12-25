fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=LIBRETRV_SERVER");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = winresource::WindowsResource::new();
    resources.set_icon("assets/icon.ico");
    resources.set("ProductName", "LibreTRV Launcher");
    resources.set("FileDescription", "LibreTRV Launcher");
    resources.set("OriginalFilename", "LibreTRV-Launcher.exe");
    resources.compile().expect("the Windows resources compile");
}
