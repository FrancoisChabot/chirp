use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use crate::model::set::{Record, Shape};
use crate::model::value::Value;
use crate::syntax::OriginId;

/// Identity key for a value defined by a `mutual { ... }` recursive group.
#[derive(Debug, Clone)]
pub struct RecursiveKey {
    pub group_origin: OriginId,
    pub field: String,
    pub captures: Rc<Vec<(String, Value)>>,
}

/// Unique identifier for a minted finite nature (`_mint_finite`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MintId(pub u64);

impl MintId {
    /// Reserved internal finite-nature ID for the private `<fresh>` origin sentinel.
    pub const FRESH_ORIGIN_SENTINEL: MintId = MintId(u64::MAX);
    /// Reserved internal finite-nature ID for the private `<absent>` invariant sentinel.
    pub const ABSENT_INVARIANT_SENTINEL: MintId = MintId(u64::MAX - 1);
}

#[derive(Debug, Clone)]
pub struct StructDefBody {
    pub shape: Rc<Shape>,
    pub defaults: Rc<Record>,
}

/// A `struct` definition nature.
#[derive(Debug, Clone)]
pub enum StructDef {
    Standard {
        origin: OriginId,
        shape: Rc<Shape>,
        defaults: Rc<Record>,
    },
    Recursive {
        key: RecursiveKey,
        body: Rc<RefCell<Option<StructDefBody>>>,
        validating: Rc<RefCell<bool>>,
    },
}

impl StructDef {
    pub fn standard(origin: OriginId, shape: Rc<Shape>, defaults: Rc<Record>) -> Self {
        Self::Standard {
            origin,
            shape,
            defaults,
        }
    }

    pub fn new_recursive(key: RecursiveKey) -> Self {
        Self::Recursive {
            key,
            body: Rc::new(RefCell::new(None)),
            validating: Rc::new(RefCell::new(false)),
        }
    }

    pub fn try_shape(&self) -> Option<Rc<Shape>> {
        match self {
            StructDef::Standard { shape, .. } => Some(shape.clone()),
            StructDef::Recursive { body, .. } => body.borrow().as_ref().map(|b| b.shape.clone()),
        }
    }

    pub fn try_defaults(&self) -> Option<Rc<Record>> {
        match self {
            StructDef::Standard { defaults, .. } => Some(defaults.clone()),
            StructDef::Recursive { body, .. } => body.borrow().as_ref().map(|b| b.defaults.clone()),
        }
    }

    pub fn is_validating(&self) -> bool {
        match self {
            StructDef::Standard { .. } => false,
            StructDef::Recursive { validating, .. } => *validating.borrow(),
        }
    }

    pub fn set_validating(&self, v: bool) {
        if let StructDef::Recursive { validating, .. } = self {
            *validating.borrow_mut() = v;
        }
    }

    pub fn resolve_recursive(&self, shape: Rc<Shape>, defaults: Rc<Record>) {
        if let StructDef::Recursive { body, .. } = self {
            *body.borrow_mut() = Some(StructDefBody { shape, defaults });
        }
    }
}

/// An `enum` definition nature.
#[derive(Debug, Clone)]
pub struct EnumDef {
    pub origin: OriginId,
    pub symbols: BTreeSet<String>,
}

/// A finite opaque nature created by `_mint_finite(n)`.
#[derive(Debug, Clone)]
pub struct FiniteNature {
    pub id: MintId,
    pub count: usize,
}

/// The single immutable intrinsic nature of every Chirp value.
#[derive(Debug, Clone)]
pub enum Nature {
    // Core scalar & sequence natures
    Bool,
    Int,
    Char,
    String,
    Record,
    Nature,
    Trait,
    Computation,
    Origin,
    List,
    Tuple(usize),

    // Built-in set natures
    EnumeratedSet,
    Shape,
    TupleShape,
    Signature,
    PredicateSet,
    ComposedSet,
    RangeSet,
    StructInputSet,
    DerefSet,
    LabelSet,
    RecursiveSet,
    UniversalSet,

    // User-defined / minted natures
    Struct(Rc<StructDef>),
    Enum(Rc<EnumDef>),
    Finite(Rc<FiniteNature>),
}

impl Nature {
    pub fn is_struct(&self) -> bool {
        matches!(self, Nature::Struct(_))
    }

    pub fn is_builtin_set_nature(&self) -> bool {
        matches!(
            self,
            Nature::EnumeratedSet
                | Nature::Shape
                | Nature::TupleShape
                | Nature::Signature
                | Nature::PredicateSet
                | Nature::ComposedSet
                | Nature::RangeSet
                | Nature::StructInputSet
                | Nature::DerefSet
                | Nature::LabelSet
                | Nature::RecursiveSet
                | Nature::UniversalSet
        )
    }

    /// All built-in set natures (for wiring `_Set` during bootstrap protocol registration).
    pub fn all_builtin_set_natures() -> [Nature; 12] {
        [
            Nature::EnumeratedSet,
            Nature::Shape,
            Nature::TupleShape,
            Nature::Signature,
            Nature::PredicateSet,
            Nature::ComposedSet,
            Nature::RangeSet,
            Nature::StructInputSet,
            Nature::DerefSet,
            Nature::LabelSet,
            Nature::RecursiveSet,
            Nature::UniversalSet,
        ]
    }
}

impl fmt::Display for Nature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Nature::Bool => write!(f, "bool"),
            Nature::Int => write!(f, "int"),
            Nature::Char => write!(f, "char"),
            Nature::String => write!(f, "string"),
            Nature::Record => write!(f, "_record"),
            Nature::Nature => write!(f, "_nature"),
            Nature::Trait => write!(f, "_trait"),
            Nature::Computation => write!(f, "_lambda"),
            Nature::Origin => write!(f, "_origin"),
            Nature::List => write!(f, "_list"),
            Nature::Tuple(n) => write!(f, "_tuple({n})"),
            Nature::EnumeratedSet => write!(f, "_enumerated_set"),
            Nature::Shape => write!(f, "_shape"),
            Nature::TupleShape => write!(f, "_tuple_shape"),
            Nature::Signature => write!(f, "_signature"),
            Nature::PredicateSet => write!(f, "_predicate_set"),
            Nature::ComposedSet => write!(f, "_composed_set"),
            Nature::RangeSet => write!(f, "_range_set"),
            Nature::StructInputSet => write!(f, "_struct_input_set"),
            Nature::DerefSet => write!(f, "_deref_set"),
            Nature::LabelSet => write!(f, "_label"),
            Nature::RecursiveSet => write!(f, "_recursive_set"),
            Nature::UniversalSet => write!(f, "_universal_set"),
            Nature::Struct(s) => match s.as_ref() {
                StructDef::Standard { origin, .. } => write!(f, "struct@{origin}"),
                StructDef::Recursive { key, .. } => {
                    write!(f, "struct@{}.{}", key.group_origin, key.field)
                }
            },
            Nature::Enum(e) => write!(f, "enum@{}", e.origin),
            Nature::Finite(fin) => write!(f, "finite#{}", fin.id.0),
        }
    }
}
