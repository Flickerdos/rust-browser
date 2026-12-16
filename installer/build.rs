//! Встраивает в установщик готовый rust_browser.exe (release) и иконку.
//! Порядок сборки: сначала браузер, потом установщик — см. build.ps1 в корне.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest.join("..").join("target"));
    let exe = target.join("release").join("rust_browser.exe");
    if !exe.exists() {
        panic!(
            "Не найден {}.\nСначала соберите браузер: cargo build --release (или запустите build.ps1)",
            exe.display()
        );
    }
    println!("cargo:rerun-if-changed={}", exe.display());
    println!("cargo:rustc-env=RB_BROWSER_EXE={}", exe.display());

    println!("cargo:rerun-if-changed=installer.rc");
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    embed_resource::compile("installer.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("не удалось встроить иконку установщика");
}
