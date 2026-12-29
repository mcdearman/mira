//! Puts the built script inside the program: the library `ROME_PLUGIN` names, built from
//! examples/rome/Rome.idl with Idyll for the machine the program is for. Without it the
//! program builds the script itself when it starts, as `mira-play` does, which wants Idyll.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=ROME_PLUGIN");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let carried = match std::env::var_os("ROME_PLUGIN") {
        Some(path) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&path).display());
            std::fs::read(&path).unwrap_or_else(|err| panic!("ROME_PLUGIN ({}) can't be read: {err}", PathBuf::from(&path).display()))
        }
        None => Vec::new(),
    };
    std::fs::write(out.join("rome-plugin.bin"), carried).expect("writing the carried plugin");
}
