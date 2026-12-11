//! Embeds the application icon, version info and manifest into `InputDeviceInterceptor.exe`.

fn main() {
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    println!("cargo:rerun-if-changed=assets/App.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("failed to compile Windows resources (app.rc)");

        // Rune's view building and layout run on the main thread; unoptimised debug frames
        // overflow Windows' default 1 MB main-thread stack (seen with `--snap`). Reserve 8 MB
        // (committed on demand) for the executable only.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/STACK:8388608");
        }
    }
}
