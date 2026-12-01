use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn all_examples_execute_successfully() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let examples_dir = manifest_dir.join("examples");
    let bin = env!("CARGO_BIN_EXE_chirp");

    let mut files: Vec<PathBuf> = fs::read_dir(&examples_dir)
        .expect("read examples dir")
        .map(|e| e.expect("examples dir entry").path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("chirp"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "examples/ should contain .chirp files");

    for path in files {
        let output = Command::new(bin)
            .current_dir(&manifest_dir)
            .arg(&path)
            .output()
            .unwrap_or_else(|e| panic!("failed to run {}: {e}", path.display()));
        assert!(
            output.status.success(),
            "example {} failed (status={:?}):\nstdout:\n{}\nstderr:\n{}",
            path.display(),
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(
            !output.stdout.is_empty(),
            "example {} produced no stdout",
            path.display()
        );
        assert!(
            output.stderr.is_empty(),
            "example {} unexpectedly wrote to stderr:\n{}",
            path.display(),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}
