fn main() {
    println!("cargo:rustc-link-arg=-T{}/boot.x", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed=boot.x");
}
