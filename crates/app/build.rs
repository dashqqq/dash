//! Puts the icon and the version into dash.exe.

fn main() {
    // Windows' own files come from its folder, never from the one dash was started in.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // That counts only for what dash itself asks for. A library of Windows asks for others, or passes
    // its functions on to others, and Windows looks for those beside dash.exe first. So at the start
    // come only the libraries that Windows never takes from there (its list "KnownDLLs"). All others
    // come later, after `load_only_from_windows`. `scripts/check-package.ps1` finds a new one.
    for name in [
        "bcrypt",
        "bcryptprimitives",
        "comctl32",
        "crypt32",
        "d3d11",
        "dcomp",
        "dwmapi",
        "dwrite",
        "dxgi",
        "icuuc",
        "iphlpapi",
        "rstrtmgr",
        "uiautomationcore",
        "userenv",
        "winhttp",
        "winmm",
        "wtsapi32",
    ] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{name}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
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
