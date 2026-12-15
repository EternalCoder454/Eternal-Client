//! Eternal: the block data compression moved here from the client's
//! build.rs with the block tables (2026-12-15 crate split).

use std::fs;
use std::path::Path;

fn main() {
    let out_dir = std::env::var("OUT_DIR").unwrap();
    compress_block_data(Path::new(&out_dir));
}

/// Deflates every block data table into `OUT_DIR/block-data/`, which
/// `block` embeds: the JSON is mostly repeated shape and state data
/// and compresses about twentyfold.
fn compress_block_data(out_dir: &Path) {
    use std::io::Read;

    let data_dir = Path::new("src/block/data");
    println!("cargo:rerun-if-changed={}", data_dir.display());
    let out = out_dir.join("block-data");
    fs::create_dir_all(&out).expect("failed to create the block data dir");
    for entry in fs::read_dir(data_dir).expect("failed to read the block data dir") {
        let path = entry.expect("failed to read a block data entry").path();
        let out_path = out.join(path.file_name().expect("block data file name"));
        // Eternal: deflated once; a later build script run keeps an output
        // newer than its JSON instead of deflating it again at level 9.
        let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
        if let (Some(src), Some(dst)) = (modified(&path), modified(&out_path))
            && dst >= src
        {
            continue;
        }
        let json =
            fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let mut deflated = Vec::new();
        flate2::read::DeflateEncoder::new(&json[..], flate2::Compression::best())
            .read_to_end(&mut deflated)
            .expect("failed to deflate block data");
        fs::write(&out_path, deflated)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
    }
}
