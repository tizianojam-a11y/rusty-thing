//! I file che `reel` mette sulla microSD: quelli della cartella `REEL`, se c'è. `REEL=-` toglie quelli messi prima.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=REEL");
    let from = env::var("REEL").unwrap_or_default();
    let mut rows = String::new();
    if !matches!(&*from, "" | "-") {
        println!("cargo:rerun-if-changed={from}");
        let mut all: Vec<PathBuf> = fs::read_dir(&from).expect("la cartella REEL").flatten().map(|f| f.path()).collect();
        all.sort();
        for path in all {
            rows += &format!("    ({:?}, include_bytes!({:?})),\n", path.file_name().unwrap().to_str().unwrap(), path.to_str().unwrap());
        }
    }
    let text = format!("const FILES: &[(&str, &[u8])] = &[\n{rows}];\nconst CLEAN: bool = {};\n", from == "-");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("reel.rs"), text).unwrap();
}
