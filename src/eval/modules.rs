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
    loaded: HashMap<PathBuf, InitializedModule>,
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
    pub(super) fn check_registry_authority(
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
        let selected = self.resolve_module_path(key, span).ok_or_else(|| {
            self.trap_error(format!("could not locate Chirp module `{key}`"), span)
        })?;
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
            .map(|module| module.exports)
            .map_err(|error| match error {
                ModuleInitError::Exit(code) => Signal::Exit(code),
                ModuleInitError::Phase(pe) => Signal::Trap(pe.trap),
            })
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
            resolve_at(&cwd.join(&self.config.library_root))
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
        if let Some(cached) = self.modules.loaded.get(path) {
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
        let file = self
            .sources
            .add_file(display_name, Some(path.to_path_buf()), &src);
        let id = self.module_id_for_path(path);
        self.modules.sites.insert(file, Owner::Module(id));
        let syntax_error = |trap| PhaseError {
            phase: RunPhase::Syntax,
            trap,
        };
        let tokens = lex(file, &src).map_err(syntax_error)?;
        let module = parse(id, &tokens).map_err(syntax_error)?;

        self.modules.active.insert(path.to_path_buf());

        // During bootstrap the public prelude still lives in the bootstrap frame.
        let saved_globals = self.modules.bootstrapping.then(|| {
            let mut visible = self.env.globals.clone();
            visible.extend(self.env.bootstrap_pub_bindings());
            std::mem::replace(&mut self.env.globals, visible)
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
        }
        self.modules.active.remove(path);
        let initialized = result.map_err(|signal| match signal {
            Signal::Exit(code) => ModuleInitError::Exit(code),
            other => ModuleInitError::Phase(PhaseError {
                phase: RunPhase::Eval,
                trap: self.finish_trap(other),
            }),
        })?;
        self.modules
            .loaded
            .insert(path.to_path_buf(), initialized.clone());
        Ok(initialized)
    }
}
