pub mod intrinsics;

use std::fs;
use std::path::Path;

use crate::diag::Trap;
use crate::eval::env::Binding;
use crate::eval::Evaluator;
use crate::model::{Nature, Value};
use crate::syntax::{lex, parse};

/// Loads and executes all `*.chirp` files in `boot_dir` in lexicographical order
/// under privileged bootstrap mode.
pub fn load_bootstrap(eval: &mut Evaluator, boot_dir: &Path) -> Result<(), Trap> {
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
        for path in &files {
            let src = fs::read_to_string(path).map_err(|e| {
                Trap::error(
                    format!("failed to read boot file {}: {e}", path.display()),
                    None,
                )
            })?;
            let fid = eval.sources.add_file(
                path.display().to_string(),
                Some(fs::canonicalize(path).unwrap_or_else(|_| path.clone())),
                &src,
            );
            let tokens = lex(fid, &src)?;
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
