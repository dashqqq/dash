//! `scripts/package.ps1` sets `DASH_PAYLOAD` to the folder that the installer carries.
//! Without it, the installer is empty and refuses to install.

use std::{env, fs, path::Path};

#[allow(dead_code, reason = "only packs")]
#[path = "src/pack.rs"]
mod pack;

fn main() {
    // Windows' own files come from its folder. Setup often runs in a folder full of
    // downloads, where a page may have placed a file with the same name.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // At the start come only the libraries that Windows never takes from there either way. See the
    // `build.rs` of dash. The others come after `load_only_from_windows`.
    for name in [
        "bcrypt",
        "bcryptprimitives",
        "cabinet",
        "comctl32",
        "crypt32",
        "dwmapi",
        "rstrtmgr",
        "uiautomationcore",
        "winhttp",
        "wintrust",
    ] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{name}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    // Not every one of these programs needs all of them.
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    println!("cargo:rerun-if-env-changed=DASH_PAYLOAD");
    println!("cargo:rerun-if-changed=src/pack.rs");
    let out = env::var_os("OUT_DIR").expect("cargo sets OUT_DIR");
    let mut list = String::from("&[\n");
    if let Some(folder) = env::var_os("DASH_PAYLOAD") {
        let mut files: Vec<_> = fs::read_dir(&folder)
            .expect("DASH_PAYLOAD is a folder")
            .map(|file| file.expect("a readable folder").path())
            .collect();
        files.sort();
        for file in files {
            println!("cargo:rerun-if-changed={}", file.display());
            let name = file.file_name().unwrap_or_default();
            let data = fs::read(&file).expect("a readable file");
            let mut parts = String::new();
            for (number, part) in data.chunks(pack::PART).enumerate() {
                let packed = Path::new(&out).join(format!("{}.{number}", name.display()));
                fs::write(&packed, pack::pack(part).expect("Windows can pack")).expect("a file");
                parts += &format!("include_bytes!({packed:?}), ");
            }
            let (size, hash) = (data.len(), pack::hash(&data));
            list += &format!(
                "    Packed {{ name: {name:?}, size: {size}, hash: {hash:?}, parts: &[{parts}] }},\n"
            );
        }
    }
    list += "]\n";
    fs::write(Path::new(&out).join("payload.rs"), list).expect("OUT_DIR can be written");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.split('-').next().unwrap_or(version);
    let macros = [
        format!("DASH_VERSION=\"{version}\""),
        format!("DASH_NUMBERS={},0", numbers.replace('.', ",")),
    ];
    println!("cargo:rerun-if-changed=setup.rc");
    println!("cargo:rerun-if-changed=setup.manifest.xml");
    embed_resource::compile("setup.rc", &macros)
        .manifest_required()
        .expect("the icon and the manifest are built in");
}
