use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::{Rc, Weak};

use crate::model::set::{Record, Shape};
use crate::model::value::{upgrade_record_knots, upgrade_shape_knots, Computation, Value};
use crate::syntax::OriginId;

/// Shared backing store for all resolved entries of a single `mutual { ... }` group.
///
/// External handles hold `GroupRef::Strong(Rc<MutualGroup>)`, keeping the entire group
/// alive as long as any entry is reachable from outside. Internal back-references
/// captured inside the group's own bodies hold `GroupRef::Weak(Weak<MutualGroup>)`,
/// breaking strong reference cycles so discarded recursive values are reclaimed.
#[derive(Debug, Default)]
pub struct MutualGroup {
    pub entries: RefCell<Vec<MutualEntrySlot>>,
}

#[derive(Debug, Clone)]
pub enum MutualEntrySlot {
    Struct {
        body: Option<StructDefBody>,
        validating: bool,
    },
    Computation {
        target: Option<Rc<Computation>>,
        declared_constraint: Option<Value>,
    },
    Set {
        target: Option<Value>,
    },
}

#[derive(Debug, Clone)]
pub enum GroupRef {
    Strong(Rc<MutualGroup>),
    Weak(Weak<MutualGroup>),
}

impl GroupRef {
    pub fn upgrade(&self) -> Option<Rc<MutualGroup>> {
        match self {
            GroupRef::Strong(rc) => Some(rc.clone()),
            GroupRef::Weak(w) => w.upgrade(),
        }
    }

    pub fn is_weak(&self) -> bool {
        matches!(self, GroupRef::Weak(_))
    }

    pub fn to_strong(&self) -> Option<Self> {
        self.upgrade().map(GroupRef::Strong)
    }
}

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
    pub param_order: Vec<String>,
}

/// A `struct` definition nature.
#[derive(Debug, Clone)]
pub enum StructDef {
    Standard {
        origin: OriginId,
        shape: Rc<Shape>,
        defaults: Rc<Record>,
        param_order: Vec<String>,
    },
    Recursive {
        key: RecursiveKey,
        group: GroupRef,
        index: usize,
    },
}

impl StructDef {
    pub fn standard(origin: OriginId, shape: Rc<Shape>, defaults: Rc<Record>) -> Self {
        Self::Standard {
            origin,
            shape,
            defaults,
            param_order: Vec::new(),
        }
    }

    pub fn standard_with_order(
        origin: OriginId,
        shape: Rc<Shape>,
        defaults: Rc<Record>,
        param_order: Vec<String>,
    ) -> Self {
        Self::Standard {
            origin,
            shape,
            defaults,
            param_order,
        }
    }

    pub fn new_recursive(key: RecursiveKey, group: GroupRef, index: usize) -> Self {
        Self::Recursive { key, group, index }
    }

    pub fn try_shape(&self) -> Option<Rc<Shape>> {
        match self {
            StructDef::Standard { shape, .. } => Some(shape.clone()),
            StructDef::Recursive { group, index, .. } => {
                let g = group.upgrade()?;
                let entries = g.entries.borrow();
                let MutualEntrySlot::Struct { body: Some(b), .. } = entries.get(*index)? else {
                    return None;
                };
                Some(upgrade_shape_knots(&b.shape))
            }
        }
    }

    pub fn try_defaults(&self) -> Option<Rc<Record>> {
        match self {
            StructDef::Standard { defaults, .. } => Some(defaults.clone()),
            StructDef::Recursive { group, index, .. } => {
                let g = group.upgrade()?;
                let entries = g.entries.borrow();
                let MutualEntrySlot::Struct { body: Some(b), .. } = entries.get(*index)? else {
                    return None;
                };
                Some(upgrade_record_knots(&b.defaults))
            }
        }
    }

    pub fn try_param_order(&self) -> Option<Vec<String>> {
        match self {
            StructDef::Standard { param_order, .. } => Some(param_order.clone()),
            StructDef::Recursive { group, index, .. } => {
                let g = group.upgrade()?;
                let entries = g.entries.borrow();
                let MutualEntrySlot::Struct { body: Some(b), .. } = entries.get(*index)? else {
                    return None;
                };
                Some(b.param_order.clone())
            }
        }
    }

    pub fn is_validating(&self) -> bool {
        match self {
            StructDef::Standard { .. } => false,
            StructDef::Recursive { group, index, .. } => {
                let Some(g) = group.upgrade() else {
                    return false;
                };
                let entries = g.entries.borrow();
                matches!(
                    entries.get(*index),
                    Some(MutualEntrySlot::Struct {
                        validating: true,
                        ..
                    })
                )
            }
        }
    }

    pub fn set_validating(&self, v: bool) {
        if let StructDef::Recursive { group, index, .. } = self {
            if let Some(g) = group.upgrade() {
                if let Some(MutualEntrySlot::Struct { validating, .. }) =
                    g.entries.borrow_mut().get_mut(*index)
                {
                    *validating = v;
                }
            }
        }
    }

    pub fn resolve_recursive(
        &self,
        shape: Rc<Shape>,
        defaults: Rc<Record>,
        param_order: Vec<String>,
    ) {
        if let StructDef::Recursive { group, index, .. } = self {
            if let Some(g) = group.upgrade() {
                if let Some(MutualEntrySlot::Struct { body, .. }) =
                    g.entries.borrow_mut().get_mut(*index)
                {
                    *body = Some(StructDefBody {
                        shape,
                        defaults,
                        param_order,
                    });
                }
            }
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
    TraitDispatcher,
    Computation,
    Origin,
    Seq,
    ParamSpace,
    EnumerationCursor,

    // Built-in set natures
    EnumeratedSet,
    Shape,
    TupleShape,
    SeqOfSet,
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
    pub(crate) fn kind_enum() -> Rc<EnumDef> {
        thread_local! {
            static KIND: Rc<EnumDef> = Rc::new(EnumDef {
                origin: OriginId::Builtin(96),
                symbols: ["builtin", "structure", "enumeration", "minted"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            });
        }
        KIND.with(Rc::clone)
    }

    pub fn is_struct(&self) -> bool {
        matches!(self, Nature::Struct(_))
    }

    pub fn is_builtin_set_nature(&self) -> bool {
        matches!(
            self,
            Nature::EnumeratedSet
                | Nature::Shape
                | Nature::TupleShape
                | Nature::SeqOfSet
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
    pub fn all_builtin_set_natures() -> [Nature; 13] {
        [
            Nature::EnumeratedSet,
            Nature::Shape,
            Nature::TupleShape,
            Nature::SeqOfSet,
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
            Nature::TraitDispatcher => write!(f, "_trait_dispatcher"),
            Nature::Computation => write!(f, "_lambda"),
            Nature::Origin => write!(f, "_origin"),
            Nature::EnumerationCursor => write!(f, "_enumeration_cursor"),
            Nature::Seq => write!(f, "_seq"),
            Nature::ParamSpace => write!(f, "_param_space"),
            Nature::EnumeratedSet => write!(f, "_enumerated_set"),
            Nature::Shape => write!(f, "_shape"),
            Nature::TupleShape => write!(f, "_tuple_shape"),
            Nature::SeqOfSet => write!(f, "_seq_of_set"),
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
