//! Puts the icon and the version into dash.exe.

fn main() {
    // Windows' own files come from its folder, never from the one dash was started in.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version
        .split('-')
        .next()
        .unwrap_or(version)
        .replace('.', ",");
    let macros = [
        format!("DASH_VERSION=\"{version}\""),
        format!("DASH_NUMBERS={numbers},0"),
    ];
    println!("cargo:rerun-if-changed=resources");
    embed_resource::compile("resources/dash.rc", &macros)
        .manifest_required()
        .expect("the icon and the version are built in");
}
