//! For Windows, embeds the icon in the executable. Elsewhere the desktop entry names the icon.
//!
//! The target decides, not the system that builds: a build script runs on the latter, so
//! `cfg(windows)` here would leave the icon out of an executable built on Linux.

fn main() {
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        embed_resource::compile("assets/windows.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("the icon resource compiles");
    }
}
