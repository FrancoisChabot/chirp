use std::collections::BTreeMap;
use std::rc::Rc;

use crate::model::nature::{GroupRef, MutualEntrySlot, RecursiveKey, StructDef};
use crate::model::same::same;
use crate::model::value::{upgrade_value_knots, Computation, Value};

/// A finite unordered collection of named field values.
#[derive(Debug, Clone)]
pub struct Record(pub BTreeMap<String, Value>);

impl Record {
    pub fn empty() -> Self {
        Self(BTreeMap::new())
    }
}

/// A finite deduplicated enumerated set `{v1, v2, ...}`.
#[derive(Debug, Clone)]
pub struct EnumeratedSet(pub Vec<Value>);

impl EnumeratedSet {
    pub fn empty() -> Self {
        Self(Vec::new())
    }

    pub fn from_values(values: Vec<Value>) -> Self {
        let mut unique = Vec::with_capacity(values.len());
        for v in values {
            if !unique.iter().any(|existing| same(existing, &v)) {
                unique.push(v);
            }
        }
        Self(unique)
    }

    pub fn contains(&self, candidate: &Value) -> bool {
        self.0.iter().any(|v| same(v, candidate))
    }
}

/// Structural constraint over records and struct-values.
#[derive(Debug, Clone)]
pub struct Shape {
    pub fields: BTreeMap<String, Value>,
    pub predicate: Option<Rc<Computation>>,
}

impl Shape {
    pub fn empty() -> Self {
        Self {
            fields: BTreeMap::new(),
            predicate: None,
        }
    }

    /// Shape without its whole-record predicate (used as parameter space of the predicate itself).
    pub fn without_predicate(&self) -> Self {
        Self {
            fields: self.fields.clone(),
            predicate: None,
        }
    }
}

/// Positional sequence constraint `has [C0, C1, ...]`.
#[derive(Debug, Clone)]
pub struct TupleShape(pub Vec<Value>);

/// Homogeneous sequence constraint `_seq_of(C)`.
#[derive(Debug, Clone)]
pub struct SeqOfSet(pub Value);

/// First-class parameter space `( ... )` (`_param_space` nature, non-set).
#[derive(Debug, Clone)]
pub struct ParamSpace {
    pub shape: Rc<Shape>,
    pub order: Vec<String>,
    pub defaults: Rc<Record>,
}

/// Signature set `(...) -> R` or `fn(P)`.
#[derive(Debug, Clone)]
pub struct Signature {
    pub input: Rc<Shape>,
    pub param_order: Vec<String>,
    pub result: Option<ResultConstraint>,
}

/// A result declaration shared by signatures and computations.
#[derive(Debug, Clone)]
pub enum ResultConstraint {
    Fixed(Value),
    Dependent(DependentResult),
}

impl ResultConstraint {
    pub fn fixed(&self) -> Option<&Value> {
        match self {
            Self::Fixed(set) => Some(set),
            Self::Dependent(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DependentResult {
    pub computation: Rc<Computation>,
}

impl DependentResult {
    pub fn new(computation: Rc<Computation>) -> Self {
        Self { computation }
    }

    pub fn direct_parameter(&self) -> Option<&str> {
        use crate::syntax::ast::{ExprKind, StmtKind};
        let Computation::UserLambda {
            body,
            param_space,
            result_constraint: None,
            ..
        } = self.computation.as_ref()
        else {
            return None;
        };
        let StmtKind::Expr(expr) = &body.kind else {
            return None;
        };
        if let ExprKind::Ident(name) = &expr.kind {
            if param_space.fields.contains_key(name) {
                return Some(name);
            }
        }
        None
    }
}

/// Predicate-defined set `{ x: D | P }`, backed by a one-field shape with invariant.
#[derive(Debug, Clone)]
pub struct PredicateSet {
    pub shape: Rc<Shape>,
}

impl PredicateSet {
    pub fn field_name(&self) -> &str {
        self.shape
            .fields
            .keys()
            .next()
            .expect("predicate set shape always has exactly one field")
    }

    pub fn domain(&self) -> &Value {
        self.shape
            .fields
            .values()
            .next()
            .expect("predicate set shape always has exactly one field")
    }
}

/// Set algebraic composition (`∪`, `∩`, `~`). Difference `A \ B` is `Intersection(A, Complement(B))`.
#[derive(Debug, Clone)]
pub enum ComposedSet {
    Union(Value, Value),
    Intersection(Value, Value),
    Complement(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RangeKind {
    HalfOpen,
    Closed,
}

/// Single endpoint of a [`RangeSet`].
#[derive(Debug, Clone)]
pub struct RangeBound {
    pub value: Value,
    pub inclusive: bool,
}

/// Interval set: two-bound (`lower .. upper`, `lower ..= upper`) or one-bound (`<b`, `<=b`, `>b`, `>=b`).
#[derive(Debug, Clone)]
pub struct RangeSet {
    pub lower: Option<RangeBound>,
    pub upper: Option<RangeBound>,
}

impl RangeSet {
    pub fn two_bounded(lower: Value, upper: Value, kind: RangeKind) -> Self {
        Self {
            lower: Some(RangeBound {
                value: lower,
                inclusive: true,
            }),
            upper: Some(RangeBound {
                value: upper,
                inclusive: kind == RangeKind::Closed,
            }),
        }
    }

    pub fn below(upper: Value, inclusive: bool) -> Self {
        Self {
            lower: None,
            upper: Some(RangeBound {
                value: upper,
                inclusive,
            }),
        }
    }

    pub fn above(lower: Value, inclusive: bool) -> Self {
        Self {
            lower: Some(RangeBound {
                value: lower,
                inclusive,
            }),
            upper: None,
        }
    }

    pub fn bound_nature(&self) -> crate::model::nature::Nature {
        if let Some(lo) = &self.lower {
            lo.value.nature()
        } else if let Some(hi) = &self.upper {
            hi.value.nature()
        } else {
            unreachable!("RangeSet always has at least one bound")
        }
    }

    pub fn is_two_bounded(&self) -> bool {
        self.lower.is_some() && self.upper.is_some()
    }
}

/// Set of valid input records for constructing a `StructDef` (including omitted defaulted slots).
#[derive(Debug, Clone)]
pub struct StructInputSet(pub Rc<StructDef>);

/// Prefix dereference set `@S`.
#[derive(Debug, Clone)]
pub struct DerefSet(pub Value);

/// Structural/enum label set `.L`.
#[derive(Debug, Clone)]
pub struct LabelSet(pub String);

/// Equirecursive set defined by a `_Set` entry of a `mutual { ... }` group.
#[derive(Debug, Clone)]
pub struct RecursiveSet {
    pub key: RecursiveKey,
    pub group: GroupRef,
    pub index: usize,
}

impl RecursiveSet {
    pub fn new(key: RecursiveKey, group: GroupRef, index: usize) -> Self {
        Self { key, group, index }
    }

    pub fn try_target(&self) -> Option<Value> {
        let g = self.group.upgrade()?;
        let entries = g.entries.borrow();
        let MutualEntrySlot::Set { target: Some(t) } = entries.get(self.index)? else {
            return None;
        };
        Some(upgrade_value_knots(t))
    }

    pub fn resolve(&self, target: Value) {
        if let Some(g) = self.group.upgrade() {
            if let Some(MutualEntrySlot::Set { target: slot }) =
                g.entries.borrow_mut().get_mut(self.index)
            {
                *slot = Some(target);
            }
        }
    }
}
