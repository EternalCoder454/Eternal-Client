//! Eternal: the OpenAL embedding moved here from the client's build.rs with
//! the audio code (2026-12-15 crate split).

use std::fs;
use std::path::Path;

fn main() {
    let out_dir = std::env::var("OUT_DIR").unwrap();
    embed_openal(Path::new(&out_dir));
}

/// Release builds carry OpenAL Soft inside the binary: `POMME_EMBED_OPENAL`
/// names the folder `tools/fetch_openal.py` staged the library alone into.
/// Other builds carry nothing and load the copy `just openal` stages beside
/// them.
fn embed_openal(out_dir: &Path) {
    println!("cargo:rerun-if-env-changed=POMME_EMBED_OPENAL");
    let (bytes, name) = match std::env::var_os("POMME_EMBED_OPENAL") {
        Some(dir) => {
            let mut files = fs::read_dir(&dir)
                .expect("POMME_EMBED_OPENAL isn't a folder")
                .map(|entry| entry.expect("POMME_EMBED_OPENAL unreadable").path());
            let (Some(path), None) = (files.next(), files.next()) else {
                panic!("POMME_EMBED_OPENAL should hold the library alone");
            };
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = fs::read(&path).expect("POMME_EMBED_OPENAL library unreadable");
            let name = path.file_name().and_then(|name| name.to_str());
            (bytes, name.expect("non-UTF-8 library name").to_owned())
        }
        None => (Vec::new(), String::new()),
    };
    fs::write(out_dir.join("openal-embedded"), &bytes).expect("failed to write openal-embedded");
    // FNV-1a, naming the folder each build of the library unpacks into.
    let key = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    println!("cargo:rustc-env=POMME_OPENAL_NAME={name}");
    println!("cargo:rustc-env=POMME_OPENAL_KEY={key:016x}");
}
