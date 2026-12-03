use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use serde::Deserialize;
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::model::{ChirpInt, Nature, RangeBound, RangeSet, SeqOfSet, Shape, Value};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FfiMode {
    #[default]
    Hybrid,
    StaticOnly,
    DynamicOnly,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: String,
    pub abi: String,
    #[serde(default)]
    pub mode: FfiMode,
    pub library: LibrarySpec,
    pub symbols: Vec<SymbolSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySpec {
    pub name: String,
    pub linux: Option<String>,
    pub macos: Option<String>,
    pub windows: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolSpec {
    pub name: String,
    pub symbol: Option<String>,
    pub mode: Option<FfiMode>,
    pub params: Vec<ParamSpec>,
    pub result: String,
    #[serde(default)]
    pub pure: bool,
    #[serde(default)]
    pub terminating: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    pub name: String,
    pub constraint: String,
}

/// Validated Phase 1 symbol ready to be materialized as an `FfiCallable`.
pub struct ValidatedSymbol {
    pub name: String,
    pub symbol: String,
    pub mode: FfiMode,
    pub param_space: Rc<Shape>,
    pub param_order: Vec<String>,
    pub result_constraint: Option<Value>,
    pub is_pure: bool,
    pub is_terminating: bool,
}

impl LibrarySpec {
    /// Returns the dynamic library filename or relative path for the current OS,
    /// falling back to platform-conventional naming from `self.name`.
    pub fn dynamic_filename(&self) -> String {
        #[cfg(target_os = "linux")]
        {
            self.linux
                .clone()
                .unwrap_or_else(|| format!("lib{}.so", self.name))
        }
        #[cfg(target_os = "macos")]
        {
            self.macos
                .clone()
                .unwrap_or_else(|| format!("lib{}.dylib", self.name))
        }
        #[cfg(target_os = "windows")]
        {
            self.windows
                .clone()
                .unwrap_or_else(|| format!("{}.dll", self.name))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            self.linux
                .clone()
                .unwrap_or_else(|| format!("lib{}.so", self.name))
        }
    }
}

/// Returns true iff `s` is a valid ordinary Chirp identifier (does not start with `_`
/// and is not a reserved keyword).
pub fn is_ordinary_chirp_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first == '_' || !is_xid_start(first) {
        return false;
    }
    if !chars.all(is_xid_continue) {
        return false;
    }
    !matches!(
        s,
        "let"
            | "pub"
            | "mut"
            | "final"
            | "struct"
            | "enum"
            | "has"
            | "trait"
            | "impl"
            | "fn"
            | "mutual"
            | "do"
            | "if"
            | "else"
            | "match"
            | "for"
            | "in"
            | "while"
            | "break"
            | "continue"
            | "return"
    )
}

fn int_range(lo: i128, hi: i128) -> Value {
    let lo_int = if let Ok(v) = i64::try_from(lo) {
        ChirpInt::from_i64(v)
    } else {
        ChirpInt::from_bigint(num_bigint::BigInt::from(lo))
    };
    let hi_int = if let Ok(v) = i64::try_from(hi) {
        ChirpInt::from_i64(v)
    } else if let Ok(v) = u64::try_from(hi) {
        ChirpInt::from_u64(v)
    } else {
        ChirpInt::from_bigint(num_bigint::BigInt::from(hi))
    };
    Value::RangeSet(Rc::new(RangeSet {
        lower: Some(RangeBound {
            value: Value::Int(lo_int),
            inclusive: true,
        }),
        upper: Some(RangeBound {
            value: Value::Int(hi_int),
            inclusive: true,
        }),
    }))
}

pub fn resolve_chirp_descriptor(desc: &str) -> Option<Value> {
    match desc {
        "any" => Some(Value::UniversalSet),
        "bool" => Some(Value::Nature(Nature::Bool)),
        "int" => Some(Value::Nature(Nature::Int)),
        "i8" => Some(int_range(i8::MIN as i128, i8::MAX as i128)),
        "i16" => Some(int_range(i16::MIN as i128, i16::MAX as i128)),
        "i32" => Some(int_range(i32::MIN as i128, i32::MAX as i128)),
        "i64" => Some(int_range(i64::MIN as i128, i64::MAX as i128)),
        "u8" => Some(int_range(0, u8::MAX as i128)),
        "u16" => Some(int_range(0, u16::MAX as i128)),
        "u32" => Some(int_range(0, u32::MAX as i128)),
        "u64" => Some(int_range(0, u64::MAX as i128)),
        "char" => Some(Value::Nature(Nature::Char)),
        "string" => Some(Value::Nature(Nature::String)),
        "seq" => Some(Value::Nature(Nature::Seq)),
        "seq_of_string" => Some(Value::SeqOfSet(Rc::new(SeqOfSet(Value::Nature(
            Nature::String,
        ))))),
        "record" => Some(Value::Nature(Nature::Record)),
        _ => None,
    }
}

pub fn parse_and_validate(src: &str) -> Result<(Manifest, Vec<ValidatedSymbol>), String> {
    let manifest: Manifest =
        serde_json::from_str(src).map_err(|e| format!("invalid FFI manifest JSON: {e}"))?;

    if manifest.schema != "chirp-ffi/v1" {
        return Err(format!(
            "unsupported FFI manifest schema `{}` (expected `chirp-ffi/v1`)",
            manifest.schema
        ));
    }

    match manifest.abi.as_str() {
        "chirp" => {}
        "c" => {
            return Err(
                "FFI ABI `\"c\"` is not yet implemented in Phase 1 (only `\"chirp\"` is supported)"
                    .to_owned(),
            );
        }
        other => {
            return Err(format!("unsupported FFI ABI `{other}`"));
        }
    }

    if manifest.library.name.trim().is_empty() {
        return Err("FFI manifest `library.name` must not be empty".to_owned());
    }

    let mut seen_symbols = HashSet::new();
    let mut validated = Vec::with_capacity(manifest.symbols.len());

    for sym in &manifest.symbols {
        if !is_ordinary_chirp_ident(&sym.name) {
            return Err(format!(
                "FFI symbol name `{}` is not a valid Chirp identifier",
                sym.name
            ));
        }
        if !seen_symbols.insert(sym.name.clone()) {
            return Err(format!("duplicate FFI symbol `{}` in manifest", sym.name));
        }

        let c_symbol = sym.symbol.clone().unwrap_or_else(|| sym.name.clone());
        if c_symbol.is_empty() || c_symbol.contains('\0') {
            return Err(format!(
                "invalid native symbol name `{c_symbol}` for `{}`",
                sym.name
            ));
        }

        let mode = sym.mode.unwrap_or(manifest.mode);

        let mut fields = BTreeMap::new();
        let mut order = Vec::with_capacity(sym.params.len());
        let mut seen_params = HashSet::new();
        for p in &sym.params {
            if !is_ordinary_chirp_ident(&p.name) {
                return Err(format!(
                    "FFI parameter name `{}` in symbol `{}` is not a valid Chirp identifier",
                    p.name, sym.name
                ));
            }
            if !seen_params.insert(p.name.clone()) {
                return Err(format!(
                    "duplicate FFI parameter `{}` in symbol `{}`",
                    p.name, sym.name
                ));
            }
            let Some(constraint) = resolve_chirp_descriptor(&p.constraint) else {
                return Err(format!(
                    "unknown FFI parameter descriptor `{}` for parameter `{}` in symbol `{}`",
                    p.constraint, p.name, sym.name
                ));
            };
            fields.insert(p.name.clone(), constraint);
            order.push(p.name.clone());
        }

        let result_constraint = if sym.result == "void" {
            None
        } else {
            let Some(c) = resolve_chirp_descriptor(&sym.result) else {
                return Err(format!(
                    "unknown FFI result descriptor `{}` in symbol `{}`",
                    sym.result, sym.name
                ));
            };
            Some(c)
        };

        validated.push(ValidatedSymbol {
            name: sym.name.clone(),
            symbol: c_symbol,
            mode,
            param_space: Rc::new(Shape {
                fields,
                predicate: None,
            }),
            param_order: order,
            result_constraint,
            is_pure: sym.pure,
            is_terminating: sym.terminating,
        });
    }

    Ok((manifest, validated))
}
