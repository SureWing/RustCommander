fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=resources/windows/app.rc");
    println!("cargo:rerun-if-changed=resources/windows/app.ico");

    // Embed ONLY the application icon resource (`1 ICON "app.ico"`).
    // `gpui 0.3.0` already embeds `gpui.manifest.xml` (RT_MANIFEST) via its
    // default `windows-manifest` feature; keeping RT_MANIFEST out of `app.rc`
    // prevents CVTRES CVT1100 duplicate resource errors on MSVC.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/windows/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
