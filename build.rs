use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn collect_chirp_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = fs::read_dir(dir).unwrap_or_else(|e| {
        panic!("failed to read {}: {e}", dir.display());
    });
    for entry in entries {
        let entry = entry.expect("failed to read directory entry");
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("chirp") {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let boot_dir = manifest_dir.join("lib").join("chirp").join("boot");
    let std_dir = manifest_dir.join("lib").join("chirp").join("std");

    println!("cargo:rerun-if-changed={}", boot_dir.display());
    println!("cargo:rerun-if-changed={}", std_dir.display());

    let boot_files = collect_chirp_files(&boot_dir);
    let std_files = collect_chirp_files(&std_dir);

    for p in boot_files.iter().chain(std_files.iter()) {
        println!("cargo:rerun-if-changed={}", p.display());
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let out_file = out_dir.join("bundled_chirp.rs");
    let mut f = fs::File::create(&out_file).expect("failed to create bundled_chirp.rs");

    writeln!(f, "pub const BUNDLED_BOOT: &[(&str, &str)] = &[").unwrap();
    for path in &boot_files {
        let name = path.file_name().unwrap().to_str().unwrap();
        let abs = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        writeln!(
            f,
            "    ({name:?}, include_str!({:?})),",
            abs.to_str().unwrap()
        )
        .unwrap();
    }
    writeln!(f, "];\n").unwrap();

    writeln!(f, "pub const BUNDLED_STD: &[(&str, &str)] = &[").unwrap();
    for path in &std_files {
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let key = format!("std/{stem}");
        let abs = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        writeln!(
            f,
            "    ({key:?}, include_str!({:?})),",
            abs.to_str().unwrap()
        )
        .unwrap();
    }
    writeln!(f, "];").unwrap();
}
