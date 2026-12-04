pub mod abi;
pub mod manifest;
pub mod std_lib;

use std::fmt;
use std::path::Path;
use std::rc::Rc;

use crate::model::{Shape, Value};
use crate::syntax::OriginId;

pub use abi::{
    ChirpCtx, ChirpFfiFn, ChirpStatus, ChirpVal, ChirpValKind, CHIRP_ABI_VERSION, CHIRP_VAL_INVALID,
};
pub use manifest::{FfiMode, Manifest};

/// Keeps a dynamically loaded native library alive as long as any FFI callable references it.
pub struct LoadedLibrary {
    _lib: libloading::Library,
}

impl fmt::Debug for LoadedLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LoadedLibrary(..)")
    }
}

impl LoadedLibrary {
    /// Opens a shared library at `path` via `dlopen` / `LoadLibrary`.
    ///
    /// # Safety
    /// Loading an arbitrary shared library executes its platform initializers.
    pub unsafe fn open(path: &Path) -> Result<Self, String> {
        let lib = libloading::Library::new(path).map_err(|e| format!("{e}"))?;
        Ok(Self { _lib: lib })
    }

    /// Resolves a `ChirpFfiFn` symbol by C name.
    ///
    /// # Safety
    /// The resolved symbol must match the `ChirpFfiFn` C signature.
    pub unsafe fn get_chirp_fn(&self, symbol: &str) -> Result<ChirpFfiFn, String> {
        let sym: libloading::Symbol<'_, ChirpFfiFn> = self
            ._lib
            .get(symbol.as_bytes())
            .map_err(|e| format!("{e}"))?;
        Ok(*sym)
    }
}

/// Runtime dispatch target of an FFI callable.
#[derive(Clone)]
pub enum FfiSymbolTarget {
    Dynamic {
        _lib: Rc<LoadedLibrary>,
        func: ChirpFfiFn,
    },
    StaticBuiltin(ChirpFfiFn),
    StaticOnlyStub,
}

impl fmt::Debug for FfiSymbolTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dynamic { .. } => f.write_str("Dynamic(..)"),
            Self::StaticBuiltin(_) => f.write_str("StaticBuiltin(..)"),
            Self::StaticOnlyStub => f.write_str("StaticOnlyStub"),
        }
    }
}

/// First-class FFI callable backing `Computation::Ffi`.
#[derive(Debug, Clone)]
pub struct FfiCallable {
    pub origin: OriginId,
    pub manifest_id: String,
    pub name: String,
    pub symbol: String,
    pub mode: FfiMode,
    pub param_space: Rc<Shape>,
    pub param_order: Vec<String>,
    /// `None` for `"void"` procedures; `Some(constraint)` for value-producing symbols.
    pub result_constraint: Option<Value>,
    pub is_pure: bool,
    pub is_terminating: bool,
    pub target: FfiSymbolTarget,
}
