fn main() {
    println!("cargo::rerun-if-changed=src/seen.c");
    cc::Build::new().file("src/seen.c").compile("seen");
}
