pub mod intrinsics;

use std::fs;
use std::path::{Path, PathBuf};

use crate::diag::Trap;
use crate::eval::env::Binding;
use crate::eval::Evaluator;
use crate::model::{Nature, Value};
use crate::syntax::{lex, parse};

include!(concat!(env!("OUT_DIR"), "/bundled_chirp.rs"));

/// Looks up a bundled standard-library module (e.g. `"std/io"` or `"std/io.chirp"`).
/// Returns `(canonical_key, source)` if found.
pub fn lookup_bundled_std(key: &str) -> Option<(&'static str, &'static str)> {
    let normalized = key.strip_suffix(".chirp").unwrap_or(key);
    BUNDLED_STD.iter().find(|(k, _)| *k == normalized).copied()
}

/// Looks up a bundled standard-library FFI manifest (e.g. `"std/io.ffi.json"`).
pub fn lookup_bundled_std_ffi(key: &str) -> Option<(&'static str, &'static str)> {
    BUNDLED_STD_FFI.iter().find(|(k, _)| *k == key).copied()
}

struct BootSource {
    display_name: String,
    path: Option<PathBuf>,
    src: String,
}

fn collect_boot_sources(boot_dir: Option<&Path>) -> Result<Vec<BootSource>, Trap> {
    let Some(boot_dir) = boot_dir else {
        return Ok(BUNDLED_BOOT
            .iter()
            .map(|(name, src)| BootSource {
                display_name: format!("<boot>/{name}"),
                path: None,
                src: (*src).to_string(),
            })
            .collect());
    };

    if !boot_dir.is_dir() {
        return Err(Trap::error(
            format!("bootstrap directory not found: {}", boot_dir.display()),
            None,
        ));
    }

    let mut files = Vec::new();
    let entries = fs::read_dir(boot_dir).map_err(|e| {
        Trap::error(
            format!(
                "failed to read bootstrap directory {}: {e}",
                boot_dir.display()
            ),
            None,
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| Trap::error(format!("bootstrap dir error: {e}"), None))?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("chirp") {
            files.push(path);
        }
    }
    files.sort();

    let mut sources = Vec::with_capacity(files.len());
    for path in files {
        let src = fs::read_to_string(&path).map_err(|e| {
            Trap::error(
                format!("failed to read boot file {}: {e}", path.display()),
                None,
            )
        })?;
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        sources.push(BootSource {
            display_name: path.display().to_string(),
            path: Some(canonical),
            src,
        });
    }
    Ok(sources)
}

/// Loads and executes all bootstrap `*.chirp` files in lexicographical order
/// under privileged bootstrap mode. When `boot_dir` is `None`, uses the
/// bootstrap files embedded in the binary.
pub fn load_bootstrap(eval: &mut Evaluator, boot_dir: Option<&Path>) -> Result<(), Trap> {
    let sources = collect_boot_sources(boot_dir)?;

    // Seed initial boot scope with ONLY `_import`.
    let import_val = intrinsics::make_import_value();
    eval.env.declare_internal(
        "_import".to_string(),
        Binding {
            value: import_val,
            constraint: Value::Nature(Nature::Computation),
            is_mut: false,
            is_final: true,
            is_pub: true,
        },
    );

    eval.modules.bootstrapping = true;
    let run_res: Result<(), Trap> = (|| {
        for item in &sources {
            let fid = eval
                .sources
                .add_file(&item.display_name, item.path.clone(), &item.src);
            let tokens = lex(fid, &item.src)?;
            let mod_id = eval.alloc_module_id();
            eval.modules.register_boot_source(fid, mod_id);
            let module = parse(mod_id, &tokens)?;
            eval.eval_module(&module)
                .map_err(|sig| eval.finish_trap(sig))?;
        }
        Ok(())
    })();

    eval.modules.bootstrapping = false;
    run_res?;

    // Promote `pub` top-level bindings to `globals` and replace the boot frame
    // with a clean user frame so private boot bindings stay hidden.
    eval.env.promote_pub_to_globals();
    eval.env.pop_frame();
    eval.env.push_frame();

    Ok(())
}
