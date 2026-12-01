//! Compiles the `GSettings` schema into `OUT_DIR` so development builds (`cargo run`) can
//! persist settings without installing anything. Packaged builds use the installed schema.
//! If `glib-compile-schemas` is missing, the app falls back to in-memory defaults.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let schema = manifest.join("../../data/io.github.chethankailash.Mimamori.gschema.xml");
    println!("cargo::rerun-if-changed={}", schema.display());

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("schemas");
    if std::fs::create_dir_all(&out).is_err()
        || std::fs::copy(&schema, out.join("schema.gschema.xml")).is_err()
    {
        return;
    }
    let ok = Command::new("glib-compile-schemas")
        .arg("--strict")
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo::rustc-env=MIMAMORI_DEV_SCHEMA_DIR={}", out.display());
    } else {
        println!(
            "cargo::warning=glib-compile-schemas failed; settings will not persist in dev builds"
        );
    }
}
