//! Встраивает в .exe иконку (assets/icon.ico) и сведения о версии через app.rc.
//! Иконка с ID 1 используется и проводником, и окном (tao `Icon::from_resource(1, ..)`).

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(windows)]
    embed_resource::compile("app.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("не удалось встроить ресурсы (app.rc)");
}
