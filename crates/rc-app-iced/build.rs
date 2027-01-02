fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=resources/windows/app.rc");
    println!("cargo:rerun-if-changed=resources/windows/app.ico");
    println!("cargo:rerun-if-changed=resources/windows/app.manifest");

    // Embed the application icon (RT_ICON) and the application manifest
    // (RT_MANIFEST). Unlike GPUI, iced/winit does not embed a manifest, so we
    // have to ship our own: it declares Per-Monitor-V2 DPI awareness and
    // `longPathAware`, both of which the file manager needs on Windows.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/windows/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
