use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::{Completion, Evaluator, Signal};
use crate::diag::{FileId, Span, Trap};
use crate::model::{MintId, Nature, Record, StructDef, Trait, Value};
use crate::syntax::{lex, parse, ModuleId, OriginId};
use crate::{PhaseError, RunPhase};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    Boot,
    Snippet,
    Module(ModuleId),
}

#[derive(Clone)]
struct InitializedModule {
    exports: Value,
    completion: Completion,
}

#[derive(Default)]
pub(crate) struct Modules {
    pub(crate) bootstrapping: bool,
    entry: Option<Owner>,
    entry_cwd: Option<PathBuf>,
    sites: HashMap<FileId, Owner>,
    boot_modules: HashSet<ModuleId>,
    snippets: HashSet<ModuleId>,
    ids: HashMap<PathBuf, ModuleId>,
    active: HashSet<PathBuf>,
    loaded: HashMap<(String, PathBuf), InitializedModule>,
    loaded_ffi_libs: Vec<Rc<crate::ffi::LoadedLibrary>>,
    pub(super) minted_owners: HashMap<OriginId, Option<Owner>>,
    pub(super) finite_owners: HashMap<MintId, Option<Owner>>,
}

impl Modules {
    pub(crate) fn register_boot_source(&mut self, file: FileId, module: ModuleId) {
        self.sites.insert(file, Owner::Boot);
        self.boot_modules.insert(module);
    }

    pub(crate) fn register_snippet(&mut self, file: FileId, module: ModuleId) {
        self.entry.get_or_insert(Owner::Snippet);
        self.sites.insert(file, Owner::Snippet);
        self.snippets.insert(module);
        self.record_entry_cwd();
    }

    fn record_entry_cwd(&mut self) {
        if self.entry_cwd.is_none() {
            self.entry_cwd = std::env::current_dir().ok();
        }
    }

    pub(super) fn owner_at(&self, span: Option<Span>) -> Option<Owner> {
        self.sites.get(&span?.file).copied()
    }

    pub(crate) fn is_boot_site(&self, span: Option<Span>) -> bool {
        self.owner_at(span) == Some(Owner::Boot)
    }

    pub(super) fn is_boot_module(&self, module: ModuleId) -> bool {
        self.boot_modules.contains(&module)
    }

    fn origin_owner(&self, origin: OriginId) -> Option<Owner> {
        match origin {
            OriginId::Ast { module, .. } if self.boot_modules.contains(&module) => {
                Some(Owner::Boot)
            }
            OriginId::Ast { module, .. } if self.snippets.contains(&module) => Some(Owner::Snippet),
            OriginId::Ast { module, .. } => Some(Owner::Module(module)),
            OriginId::Builtin(_) => Some(Owner::Boot),
            OriginId::Minted(_) => self.minted_owners.get(&origin).copied().flatten(),
        }
    }

    fn nature_owner(&self, nature: &Nature) -> Option<Owner> {
        match nature {
            Nature::Struct(def) => self.origin_owner(match def.as_ref() {
                StructDef::Standard { origin, .. } => *origin,
                StructDef::Recursive { key, .. } => key.group_origin,
            }),
            Nature::Enum(def) => self.origin_owner(def.origin),
            Nature::Finite(def) => self
                .finite_owners
                .get(&def.id)
                .copied()
                .unwrap_or(Some(Owner::Boot)),
            _ => Some(Owner::Boot),
        }
    }
}

enum ModuleInitError {
    Exit(u8),
    Phase(PhaseError),
}

impl From<PhaseError> for ModuleInitError {
    fn from(err: PhaseError) -> Self {
        Self::Phase(err)
    }
}

impl Evaluator {
    pub(crate) fn check_registry_authority(
        &self,
        tr: &Trait,
        nat: &Nature,
        span: Option<Span>,
    ) -> Result<(), Signal> {
        if let Some(owner) = self.modules.owner_at(span) {
            if Some(owner) == self.modules.origin_owner(tr.origin)
                || Some(owner) == self.modules.nature_owner(nat)
            {
                return Ok(());
            }
        }
        Err(self.trap_error(
            "trait registration or exclusion requires ownership of the trait or nature",
            span,
        ))
    }

    pub(super) fn seal_trait(&mut self, tr: &Rc<Trait>, span: Option<Span>) -> Result<(), Signal> {
        if let Some(owner) = self.modules.owner_at(span) {
            if Some(owner) == self.modules.entry
                || Some(owner) == self.modules.origin_owner(tr.origin)
            {
                self.registry.seal_trait(tr);
                return Ok(());
            }
        }
        Err(self.trap_error("sealing requires the trait owner or entry module", span))
    }

    pub(crate) fn run_entry_file(&mut self, path: &Path) -> Result<crate::RunOutcome, PhaseError> {
        self.modules.record_entry_cwd();
        let canonical = fs::canonicalize(path).map_err(|e| PhaseError {
            phase: RunPhase::Load,
            trap: Trap::error(format!("could not read {}: {e}", path.display()), None),
        })?;
        let id = self.module_id_for_path(&canonical);
        self.modules.entry.get_or_insert(Owner::Module(id));
        match self.initialize_file(&canonical, &path.display().to_string(), None) {
            Ok(module) => Ok(crate::RunOutcome {
                last_value: match module.completion {
                    Completion::Value(v) => Some(v.to_string()),
                    Completion::NoValue => None,
                },
                exit_code: None,
            }),
            Err(ModuleInitError::Exit(code)) => Ok(crate::RunOutcome {
                last_value: None,
                exit_code: Some(code),
            }),
            Err(ModuleInitError::Phase(err)) => Err(err),
        }
    }

    pub(crate) fn import_chirp_module(
        &mut self,
        key: &str,
        span: Option<Span>,
    ) -> Result<Value, Signal> {
        let init_res = if let Some(selected) = self.resolve_module_path(key, span) {
            let path = fs::canonicalize(&selected).map_err(|e| {
                self.trap_error(
                    format!(
                        "failed to canonicalize module `{}`: {e}",
                        selected.display()
                    ),
                    span,
                )
            })?;
            self.initialize_file(&path, &path.display().to_string(), span)
        } else if key.starts_with("std/") {
            let Some((canonical_key, src)) = crate::boot::lookup_bundled_std(key) else {
                return Err(self.trap_error(format!("could not locate Chirp module `{key}`"), span));
            };
            let virtual_path = PathBuf::from(format!("<bundled>/{canonical_key}.chirp"));
            let display_name = format!("<bundled>/{canonical_key}.chirp");
            self.initialize_source(&virtual_path, &display_name, None, src, span)
        } else {
            return Err(self.trap_error(format!("could not locate Chirp module `{key}`"), span));
        };

        init_res
            .map(|module| module.exports)
            .map_err(|error| match error {
                ModuleInitError::Exit(code) => Signal::Exit(code),
                ModuleInitError::Phase(pe) => Signal::Trap(pe.trap),
            })
    }

    pub(crate) fn import_ffi_manifest(
        &mut self,
        key: &str,
        span: Option<Span>,
    ) -> Result<Value, Signal> {
        use std::collections::BTreeMap;
        use crate::ffi::{FfiCallable, FfiMode, FfiSymbolTarget, LoadedLibrary};
        use crate::model::Computation;

        let (cache_path, manifest_id, manifest_dir, src): (PathBuf, String, Option<PathBuf>, String) =
            if let Some(selected) = self.resolve_ffi_manifest_path(key, span) {
                let canonical = fs::canonicalize(&selected).map_err(|e| {
                    self.trap_error(
                        format!(
                            "failed to canonicalize FFI manifest `{}`: {e}",
                            selected.display()
                        ),
                        span,
                    )
                })?;
                let cache_key = ("ffi".to_owned(), canonical.clone());
                if let Some(cached) = self.modules.loaded.get(&cache_key) {
                    return Ok(cached.exports.clone());
                }
                let bytes = fs::read(&canonical).map_err(|e| {
                    self.trap_error(
                        format!("could not read FFI manifest `{}`: {e}", canonical.display()),
                        span,
                    )
                })?;
                let src = String::from_utf8(bytes).map_err(|e| {
                    self.trap_error(
                        format!(
                            "invalid UTF-8 in FFI manifest `{}`: {}",
                            canonical.display(),
                            e.utf8_error()
                        ),
                        span,
                    )
                })?;
                let dir = canonical.parent().map(Path::to_path_buf);
                let id = canonical.display().to_string();
                (canonical, id, dir, src)
            } else if key.starts_with("std/") {
                let Some((canonical_key, bundled_src)) = crate::boot::lookup_bundled_std_ffi(key)
                else {
                    return Err(
                        self.trap_error(format!("could not locate FFI manifest `{key}`"), span)
                    );
                };
                let virtual_path = PathBuf::from(format!("<bundled>/{canonical_key}"));
                let cache_key = ("ffi".to_owned(), virtual_path.clone());
                if let Some(cached) = self.modules.loaded.get(&cache_key) {
                    return Ok(cached.exports.clone());
                }
                let id = format!("<bundled>/{canonical_key}");
                (virtual_path, id, None, bundled_src.to_owned())
            } else {
                return Err(
                    self.trap_error(format!("could not locate FFI manifest `{key}`"), span)
                );
            };

        let (manifest, symbols) = crate::ffi::manifest::parse_and_validate(&src)
            .map_err(|msg| self.trap_error(msg, span))?;

        let needs_runtime_lib = symbols.iter().any(|s| s.mode != FfiMode::StaticOnly);
        let std_override = std::env::var_os("CHIRP_STD_LIB");
        let use_static_std =
            manifest.library.name == "chirp_std" && std_override.is_none();

        let loaded_lib: Option<Rc<LoadedLibrary>> = if needs_runtime_lib && !use_static_std {
            let lib_path: PathBuf = if manifest.library.name == "chirp_std" {
                PathBuf::from(std_override.unwrap())
            } else {
                let dyn_name = manifest.library.dynamic_filename();
                if let Some(ref dir) = manifest_dir {
                    let local = dir.join(&dyn_name);
                    if local.is_file() {
                        local
                    } else {
                        PathBuf::from(dyn_name)
                    }
                } else {
                    PathBuf::from(dyn_name)
                }
            };
            let lib = unsafe { LoadedLibrary::open(&lib_path) }.map_err(|e| {
                self.trap_error(
                    format!(
                        "failed to load FFI library `{}` (for manifest `{manifest_id}`): {e}",
                        lib_path.display()
                    ),
                    span,
                )
            })?;
            let rc_lib = Rc::new(lib);
            self.modules.loaded_ffi_libs.push(rc_lib.clone());
            Some(rc_lib)
        } else {
            None
        };

        let mut exports = BTreeMap::new();
        for sym in symbols {
            let target = if sym.mode == FfiMode::StaticOnly {
                FfiSymbolTarget::StaticOnlyStub
            } else if use_static_std {
                let Some(func) = crate::ffi::std_lib::lookup_static_std_symbol(&sym.symbol) else {
                    return Err(self.trap_error(
                        format!(
                            "symbol `{}` not found in statically linked `libchirp_std`",
                            sym.symbol
                        ),
                        span,
                    ));
                };
                FfiSymbolTarget::StaticBuiltin(func)
            } else {
                let lib = loaded_lib.as_ref().expect("dynamic library loaded");
                let func = unsafe { lib.get_chirp_fn(&sym.symbol) }.map_err(|e| {
                    self.trap_error(
                        format!(
                            "failed to resolve FFI symbol `{}` (for `{}` in `{manifest_id}`): {e}",
                            sym.symbol, sym.name
                        ),
                        span,
                    )
                })?;
                FfiSymbolTarget::Dynamic {
                    _lib: lib.clone(),
                    func,
                }
            };

            let origin = self.mint_origin(span);
            let callable = FfiCallable {
                origin,
                manifest_id: manifest_id.clone(),
                name: sym.name.clone(),
                symbol: sym.symbol,
                mode: sym.mode,
                param_space: sym.param_space,
                param_order: sym.param_order,
                result_constraint: sym.result_constraint,
                is_pure: sym.is_pure,
                is_terminating: sym.is_terminating,
                target,
            };
            exports.insert(sym.name, Value::Computation(Rc::new(Computation::Ffi(Rc::new(callable)))));
        }

        let exports_val = Value::Record(Rc::new(Record(exports)));
        self.modules.loaded.insert(
            ("ffi".to_owned(), cache_path),
            InitializedModule {
                exports: exports_val.clone(),
                completion: Completion::NoValue,
            },
        );
        Ok(exports_val)
    }

    fn resolve_ffi_manifest_path(&self, key: &str, span: Option<Span>) -> Option<PathBuf> {
        if key.is_empty() {
            return None;
        }
        let resolve_at = |dir: &Path| {
            let exact = dir.join(key);
            exact.is_file().then_some(exact)
        };

        if Path::new(key).is_absolute() {
            return resolve_at(Path::new(""));
        }

        let (first, _) = key.split_once('/').unwrap_or((key, ""));
        let cwd = self
            .modules
            .entry_cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())?;
        let source_path = span
            .and_then(|s| self.sources.get(s.file))
            .and_then(|s| s.path.as_deref());
        let base = source_path
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| {
                self.config
                    .entry_base_dir
                    .as_ref()
                    .map(|path| cwd.join(path))
            })
            .unwrap_or_else(|| cwd.clone());
        if matches!(first, "." | "..") {
            resolve_at(&base)
        } else if key.starts_with("std/") {
            self.config
                .library_root
                .as_ref()
                .and_then(|root| resolve_at(&cwd.join(root)))
        } else {
            resolve_at(&base)
                .or_else(|| {
                    self.config
                        .search_paths
                        .iter()
                        .find_map(|root| resolve_at(&cwd.join(root)))
                })
                .or_else(|| resolve_at(&cwd))
        }
    }

    fn resolve_module_path(&self, key: &str, span: Option<Span>) -> Option<PathBuf> {
        if key.is_empty() {
            return None;
        }
        let resolve_at = |dir: &Path| {
            let exact = dir.join(key);
            if exact.is_file() {
                return Some(exact);
            }
            if !key.ends_with(".chirp") {
                let suffixed = dir.join(format!("{key}.chirp"));
                if suffixed.is_file() {
                    return Some(suffixed);
                }
            }
            None
        };

        if Path::new(key).is_absolute() {
            return resolve_at(Path::new(""));
        }

        let (first, _) = key.split_once('/').unwrap_or((key, ""));
        let cwd = self
            .modules
            .entry_cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())?;
        let source_path = span
            .and_then(|s| self.sources.get(s.file))
            .and_then(|s| s.path.as_deref());
        let base = source_path
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| {
                self.config
                    .entry_base_dir
                    .as_ref()
                    .map(|path| cwd.join(path))
            })
            .unwrap_or_else(|| cwd.clone());
        if matches!(first, "." | "..") {
            resolve_at(&base)
        } else if key.starts_with("std/") {
            self.config
                .library_root
                .as_ref()
                .and_then(|root| resolve_at(&cwd.join(root)))
        } else {
            resolve_at(&base)
                .or_else(|| {
                    self.config
                        .search_paths
                        .iter()
                        .find_map(|root| resolve_at(&cwd.join(root)))
                })
                .or_else(|| resolve_at(&cwd))
        }
    }

    fn module_id_for_path(&mut self, path: &Path) -> ModuleId {
        if let Some(id) = self.modules.ids.get(path) {
            return *id;
        }
        let id = self.alloc_module_id();
        self.modules.ids.insert(path.to_path_buf(), id);
        id
    }

    fn initialize_file(
        &mut self,
        path: &Path,
        display_name: &str,
        site: Option<Span>,
    ) -> Result<InitializedModule, ModuleInitError> {
        if let Some(cached) = self.modules.loaded.get(&("chirp".to_owned(), path.to_path_buf())) {
            return Ok(cached.clone());
        }
        if self.modules.active.contains(path) {
            return Err(ModuleInitError::Phase(PhaseError {
                phase: RunPhase::Eval,
                trap: self.finish_trap(self.trap_error(
                    format!("cyclic module import detected for `{}`", path.display()),
                    site,
                )),
            }));
        }
        let bytes = fs::read(path).map_err(|e| {
            ModuleInitError::Phase(PhaseError {
                phase: RunPhase::Load,
                trap: self.finish_trap(
                    self.trap_error(format!("could not read {}: {e}", path.display()), site),
                ),
            })
        })?;
        let src = String::from_utf8(bytes).map_err(|e| {
            ModuleInitError::Phase(PhaseError {
                phase: RunPhase::Syntax,
                trap: Trap::error(
                    format!("invalid UTF-8 in {}: {}", path.display(), e.utf8_error()),
                    site,
                ),
            })
        })?;
        self.initialize_source(path, display_name, Some(path.to_path_buf()), &src, site)
    }

    fn initialize_source(
        &mut self,
        cache_key: &Path,
        display_name: &str,
        source_path: Option<PathBuf>,
        src: &str,
        site: Option<Span>,
    ) -> Result<InitializedModule, ModuleInitError> {
        if let Some(cached) = self
            .modules
            .loaded
            .get(&("chirp".to_owned(), cache_key.to_path_buf()))
        {
            return Ok(cached.clone());
        }
        if self.modules.active.contains(cache_key) {
            return Err(ModuleInitError::Phase(PhaseError {
                phase: RunPhase::Eval,
                trap: self.finish_trap(self.trap_error(
                    format!(
                        "cyclic module import detected for `{}`",
                        cache_key.display()
                    ),
                    site,
                )),
            }));
        }
        let file = self.sources.add_file(display_name, source_path, src);
        let id = self.module_id_for_path(cache_key);
        self.modules.sites.insert(file, Owner::Module(id));
        let syntax_error = |trap| PhaseError {
            phase: RunPhase::Syntax,
            trap,
        };
        let tokens = lex(file, src).map_err(syntax_error)?;
        let module = parse(id, &tokens).map_err(syntax_error)?;

        self.modules.active.insert(cache_key.to_path_buf());

        // During bootstrap the public prelude still lives in the bootstrap frame.
        let saved_globals = self.modules.bootstrapping.then(|| {
            let mut visible = self.env.globals.clone();
            visible.extend(self.env.bootstrap_pub_bindings());
            let prev = std::mem::replace(&mut self.env.globals, visible);
            self.env.bump_revision();
            prev
        });
        self.env.push_frame();
        let result = self
            .eval_module(&module)
            .map(|completion| InitializedModule {
                completion,
                exports: Value::Record(Rc::new(Record(
                    self.env
                        .current_module_pub_bindings()
                        .into_iter()
                        .map(|(name, b)| (name, b.value))
                        .collect(),
                ))),
            });
        self.env.pop_frame();
        if let Some(globals) = saved_globals {
            self.env.globals = globals;
            self.env.bump_revision();
        }
        self.modules.active.remove(cache_key);
        let initialized = result.map_err(|signal| match signal {
            Signal::Exit(code) => ModuleInitError::Exit(code),
            other => ModuleInitError::Phase(PhaseError {
                phase: RunPhase::Eval,
                trap: self.finish_trap(other),
            }),
        })?;
        self.modules.loaded.insert(
            ("chirp".to_owned(), cache_key.to_path_buf()),
            initialized.clone(),
        );
        Ok(initialized)
    }
}
