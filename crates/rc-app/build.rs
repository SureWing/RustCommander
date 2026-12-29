fn main() {
    #[cfg(target_os = "windows")]
    {
        let manifest = std::path::Path::new("assets/app.manifest");
        if manifest.exists() && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            let abs = std::fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());
            println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
            println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", abs.display());
            println!("cargo:rerun-if-changed=assets/app.manifest");
        }
    }
}
