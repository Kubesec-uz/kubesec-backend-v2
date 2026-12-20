//! Embeds every lab of `labs/` (`*.yaml`, sorted by file name) as the seed labs (D-181): a new
//! file there is a new seed lab without a code change. Writes `$OUT_DIR/seed_labs.rs`.
#![expect(
    clippy::expect_used,
    reason = "a build script reports a problem by failing the build with the message"
)]

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let labs = manifest.join("../../labs");
    println!("cargo:rerun-if-changed={}", labs.display());
    let mut files: Vec<PathBuf> = fs::read_dir(&labs)
        .expect("labs/ is readable")
        .map(|entry| entry.expect("labs/ is readable").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();
    let mut out = String::from(
        "/// The seed labs, embedded in the binary: `(file name, YAML)`, sorted by file name.\n\
         pub const SEED_LABS: &[(&str, &str)] = &[\n",
    );
    for path in &files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("lab file names are UTF-8");
        let path = path.canonicalize().expect("a lab file resolves to a path");
        writeln!(
            out,
            "    ({name:?}, include_str!({:?})),",
            path.display().to_string()
        )
        .expect("writing to a String cannot fail");
    }
    out.push_str("];\n");
    let target = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo")).join("seed_labs.rs");
    fs::write(target, out).expect("OUT_DIR is writable");
}
