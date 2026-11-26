use std::collections::BTreeMap;
use std::rc::Rc;

use crate::model::nature::StructDef;
use crate::model::same::same;
use crate::model::value::{Computation, Value};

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

/// Set of callables `(params) -> [result]`.
#[derive(Debug, Clone)]
pub struct CallableSet {
    pub input: Rc<Shape>,
    pub result: Option<Value>,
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

/// Interval set `lower .. upper` or `lower ..= upper`.
#[derive(Debug, Clone)]
pub struct RangeSet {
    pub lower: Value,
    pub upper: Value,
    pub kind: RangeKind,
}

/// Set of valid input records for constructing a `StructDef` (including omitted defaulted slots).
#[derive(Debug, Clone)]
pub struct StructInputSet(pub Rc<StructDef>);

/// Prefix dereference set `->S`.
#[derive(Debug, Clone)]
pub struct DerefSet(pub Value);
