use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::model::nature::{EnumDef, Nature, RecursiveKey, StructDef};
use crate::model::set::{ComposedSet, Record, Shape};
use crate::model::value::{Computation, Value};

pub fn same_recursive_key(a: &RecursiveKey, b: &RecursiveKey) -> bool {
    a.group_origin == b.group_origin
        && a.field == b.field
        && a.captures.len() == b.captures.len()
        && a.captures
            .iter()
            .zip(b.captures.iter())
            .all(|((na, va), (nb, vb))| na == nb && same(va, vb))
}

fn hash_recursive_key<H: Hasher>(k: &RecursiveKey, state: &mut H) {
    k.group_origin.hash(state);
    k.field.hash(state);
    k.captures.len().hash(state);
    for (n, v) in k.captures.iter() {
        n.hash(state);
        same_hash(v, state);
    }
}

/// Intrinsic non-overridable Chirp sameness (`==` / `_same`).
///
/// Pure, always terminates, and independent of the trait registry.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        // Base case for natures to prevent infinite recursion on nature-of-natures.
        (Value::Nature(na), Value::Nature(nb)) => same_nature(na, nb),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Char(x), Value::Char(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Record(x), Value::Record(y)) => same_record(x, y),
        (Value::Seq(x), Value::Seq(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(va, vb)| same(va, vb))
        }
        (Value::EnumerationCursor(a), Value::EnumerationCursor(b)) => Rc::ptr_eq(a, b) || a == b,
        (Value::StructValue(x), Value::StructValue(y)) => {
            same_struct_def(&x.def, &y.def)
                && x.members.len() == y.members.len()
                && x.members
                    .iter()
                    .zip(y.members.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && same(va, vb))
        }

        (Value::EnumValue(x), Value::EnumValue(y)) => {
            x.symbol == y.symbol && same_enum_def(&x.def, &y.def)
        }
        (Value::FiniteValue(x), Value::FiniteValue(y)) => {
            x.nature.id == y.nature.id && x.index == y.index
        }
        (Value::Trait(x), Value::Trait(y)) => same_trait(x, y),
        (Value::TraitDispatcher(x, a), Value::TraitDispatcher(y, b)) => a == b && same_trait(x, y),
        (Value::Computation(x), Value::Computation(y)) => same_computation(x, y),
        (Value::Origin(x), Value::Origin(y)) => x == y,
        (Value::EnumeratedSet(x), Value::EnumeratedSet(y)) => {
            // EnumeratedSet is deduplicated under `same` at construction time.
            x.0.len() == y.0.len() && x.0.iter().all(|ea| y.0.iter().any(|eb| same(ea, eb)))
        }
        (Value::Shape(x), Value::Shape(y)) => same_shape(x, y),
        (Value::TupleShape(x), Value::TupleShape(y)) => {
            x.0.len() == y.0.len() && x.0.iter().zip(y.0.iter()).all(|(ca, cb)| same(ca, cb))
        }
        (Value::SeqOfSet(x), Value::SeqOfSet(y)) => same(&x.0, &y.0),
        (Value::ParamSpace(x), Value::ParamSpace(y)) => {
            same_shape(&x.shape, &y.shape)
                && x.order == y.order
                && same_record(&x.defaults, &y.defaults)
        }
        (Value::Signature(x), Value::Signature(y)) => {
            same_shape(&x.input, &y.input)
                && x.param_order == y.param_order
                && match (&x.result, &y.result) {
                    (None, None) => true,
                    (Some(ra), Some(rb)) => same_result(ra, rb),
                    _ => false,
                }
        }

        (Value::PredicateSet(x), Value::PredicateSet(y)) => same_shape(&x.shape, &y.shape),
        (Value::ComposedSet(x), Value::ComposedSet(y)) => match (x.as_ref(), y.as_ref()) {
            (ComposedSet::Union(a1, b1), ComposedSet::Union(a2, b2))
            | (ComposedSet::Intersection(a1, b1), ComposedSet::Intersection(a2, b2)) => {
                same(a1, a2) && same(b1, b2)
            }
            (ComposedSet::Complement(s1), ComposedSet::Complement(s2)) => same(s1, s2),
            _ => false,
        },
        (Value::RangeSet(x), Value::RangeSet(y)) => {
            same_opt_bound(&x.lower, &y.lower) && same_opt_bound(&x.upper, &y.upper)
        }
        (Value::StructInputSet(x), Value::StructInputSet(y)) => same_struct_def(&x.0, &y.0),
        (Value::DerefSet(x), Value::DerefSet(y)) => same(&x.0, &y.0),
        (Value::LabelSet(x), Value::LabelSet(y)) => x.0 == y.0,
        (Value::RecursiveSet(x), Value::RecursiveSet(y)) => same_recursive_key(&x.key, &y.key),
        (Value::UniversalSet, Value::UniversalSet) => true,
        _ => false,
    }
}

pub fn same_nature(a: &Nature, b: &Nature) -> bool {
    match (a, b) {
        (Nature::Bool, Nature::Bool)
        | (Nature::Int, Nature::Int)
        | (Nature::Char, Nature::Char)
        | (Nature::String, Nature::String)
        | (Nature::Record, Nature::Record)
        | (Nature::Nature, Nature::Nature)
        | (Nature::Trait, Nature::Trait)
        | (Nature::TraitDispatcher, Nature::TraitDispatcher)
        | (Nature::Computation, Nature::Computation)
        | (Nature::Origin, Nature::Origin)
        | (Nature::Seq, Nature::Seq)
        | (Nature::ParamSpace, Nature::ParamSpace)
        | (Nature::EnumerationCursor, Nature::EnumerationCursor)
        | (Nature::EnumeratedSet, Nature::EnumeratedSet)
        | (Nature::Shape, Nature::Shape)
        | (Nature::TupleShape, Nature::TupleShape)
        | (Nature::SeqOfSet, Nature::SeqOfSet)
        | (Nature::Signature, Nature::Signature)
        | (Nature::PredicateSet, Nature::PredicateSet)
        | (Nature::ComposedSet, Nature::ComposedSet)
        | (Nature::RangeSet, Nature::RangeSet)
        | (Nature::StructInputSet, Nature::StructInputSet)
        | (Nature::DerefSet, Nature::DerefSet)
        | (Nature::LabelSet, Nature::LabelSet)
        | (Nature::RecursiveSet, Nature::RecursiveSet)
        | (Nature::UniversalSet, Nature::UniversalSet) => true,
        (Nature::Struct(sa), Nature::Struct(sb)) => same_struct_def(sa, sb),
        (Nature::Enum(ea), Nature::Enum(eb)) => same_enum_def(ea, eb),
        (Nature::Finite(fa), Nature::Finite(fb)) => fa.id == fb.id,
        _ => false,
    }
}

pub fn same_struct_def(a: &StructDef, b: &StructDef) -> bool {
    match (a, b) {
        (
            StructDef::Standard {
                origin: oa,
                shape: sa,
                defaults: da,
                param_order: poa,
            },
            StructDef::Standard {
                origin: ob,
                shape: sb,
                defaults: db,
                param_order: pob,
            },
        ) => oa == ob && same_shape(sa, sb) && same_record(da, db) && poa == pob,
        (StructDef::Recursive { key: ka, .. }, StructDef::Recursive { key: kb, .. }) => {
            same_recursive_key(ka, kb)
        }
        _ => false,
    }
}

pub fn same_enum_def(a: &EnumDef, b: &EnumDef) -> bool {
    a.origin == b.origin && a.symbols == b.symbols
}

pub fn same_trait(a: &crate::model::value::Trait, b: &crate::model::value::Trait) -> bool {
    a.origin == b.origin && same_computation(&a.factory, &b.factory)
}

pub fn same_record(a: &Record, b: &Record) -> bool {
    a.0.len() == b.0.len()
        && a.0
            .iter()
            .zip(b.0.iter())
            .all(|((ka, va), (kb, vb))| ka == kb && same(va, vb))
}

fn same_opt_bound(
    a: &Option<crate::model::set::RangeBound>,
    b: &Option<crate::model::set::RangeBound>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(ba), Some(bb)) => ba.inclusive == bb.inclusive && same(&ba.value, &bb.value),
        _ => false,
    }
}

pub fn same_shape(a: &Shape, b: &Shape) -> bool {
    if a.fields.len() != b.fields.len() {
        return false;
    }
    let fields_same = a
        .fields
        .iter()
        .zip(b.fields.iter())
        .all(|((ka, va), (kb, vb))| ka == kb && same(va, vb));
    if !fields_same {
        return false;
    }
    match (&a.predicate, &b.predicate) {
        (None, None) => true,
        (Some(pa), Some(pb)) => same_computation(pa, pb),
        _ => false,
    }
}

fn same_result(a: &crate::model::ResultConstraint, b: &crate::model::ResultConstraint) -> bool {
    use crate::model::ResultConstraint::*;
    match (a, b) {
        (Fixed(a), Fixed(b)) => same(a, b),
        (Dependent(a), Dependent(b)) => same_computation(&a.computation, &b.computation),
        _ => false,
    }
}

fn hash_result<H: Hasher>(result: &Option<crate::model::ResultConstraint>, state: &mut H) {
    use crate::model::ResultConstraint::*;
    match result {
        None => 0u8.hash(state),
        Some(Fixed(set)) => {
            1u8.hash(state);
            same_hash(set, state);
        }
        Some(Dependent(result)) => {
            2u8.hash(state);
            hash_computation(&result.computation, state);
        }
    }
}

pub fn same_computation(a: &Computation, b: &Computation) -> bool {
    match (a, b) {
        (
            Computation::UserLambda {
                origin: oa,
                param_space: psa,
                param_defaults: pda,
                param_order: poa,
                captures: ca,
                result_constraint: rca,
                ..
            },
            Computation::UserLambda {
                origin: ob,
                param_space: psb,
                param_defaults: pdb,
                param_order: pob,
                captures: cb,
                result_constraint: rcb,
                ..
            },
        ) => {
            oa == ob
                && same_shape(psa, psb)
                && same_record(pda, pdb)
                && poa == pob
                && ca.len() == cb.len()
                && ca
                    .iter()
                    .zip(cb.iter())
                    .all(|((na, va), (nb, vb))| na == nb && same(va, vb))
                && match (rca, rcb) {
                    (None, None) => true,
                    (Some(ra), Some(rb)) => same_result(ra, rb),
                    _ => false,
                }
        }

        (
            Computation::PredicateLambda {
                origin: oa,
                param_space: psa,
                captures: ca,
                ..
            },
            Computation::PredicateLambda {
                origin: ob,
                param_space: psb,
                captures: cb,
                ..
            },
        ) => {
            oa == ob
                && same_shape(psa, psb)
                && ca.len() == cb.len()
                && ca
                    .iter()
                    .zip(cb.iter())
                    .all(|((na, va), (nb, vb))| na == nb && same(va, vb))
        }

        (
            Computation::Native {
                id: ida,
                origin: oa,
                param_space: psa,
                param_defaults: pda,
                param_order: poa,
                captures: ca,
            },
            Computation::Native {
                id: idb,
                origin: ob,
                param_space: psb,
                param_defaults: pdb,
                param_order: pob,
                captures: cb,
            },
        ) => {
            ida == idb
                && oa == ob
                && same_shape(psa, psb)
                && same_record(pda, pdb)
                && poa == pob
                && ca.len() == cb.len()
                && ca.iter().zip(cb.iter()).all(|(va, vb)| same(va, vb))
        }

        (Computation::Ffi(fa), Computation::Ffi(fb)) => {
            fa.manifest_id == fb.manifest_id
                && fa.name == fb.name
                && fa.symbol == fb.symbol
                && fa.mode == fb.mode
                && fa.is_pure == fb.is_pure
                && fa.is_terminating == fb.is_terminating
                && same_shape(&fa.param_space, &fb.param_space)
                && fa.param_order == fb.param_order
                && match (&fa.result_constraint, &fb.result_constraint) {
                    (None, None) => true,
                    (Some(ra), Some(rb)) => same(ra, rb),
                    _ => false,
                }
        }

        (
            Computation::RecursiveKnot { key: ka, .. },
            Computation::RecursiveKnot { key: kb, .. },
        ) => same_recursive_key(ka, kb),
        _ => false,
    }
}

/// Computes a hash strictly consistent with [`same`].
pub fn same_hash<H: Hasher>(v: &Value, state: &mut H) {
    match v {
        Value::Bool(b) => {
            1u8.hash(state);
            b.hash(state);
        }
        Value::Int(i) => {
            2u8.hash(state);
            i.hash(state);
        }
        Value::Char(c) => {
            3u8.hash(state);
            c.hash(state);
        }
        Value::String(s) => {
            4u8.hash(state);
            s.hash(state);
        }
        Value::Record(r) => {
            5u8.hash(state);
            hash_record(r, state);
        }
        Value::Seq(items) => {
            6u8.hash(state);
            items.len().hash(state);
            for item in items.iter() {
                same_hash(item, state);
            }
        }

        Value::EnumerationCursor(cursor) => {
            29u8.hash(state);
            cursor.hash(state);
        }
        Value::StructValue(s) => {
            7u8.hash(state);
            hash_struct_def(&s.def, state);
            s.members.len().hash(state);
            for (k, val) in &s.members {
                k.hash(state);
                same_hash(val, state);
            }
        }

        Value::EnumValue(e) => {
            8u8.hash(state);
            hash_enum_def(&e.def, state);
            e.symbol.hash(state);
        }

        Value::FiniteValue(f) => {
            9u8.hash(state);
            f.nature.id.hash(state);
            f.index.hash(state);
        }

        Value::Nature(n) => {
            10u8.hash(state);
            hash_nature(n, state);
        }
        Value::Trait(t) => {
            11u8.hash(state);
            t.origin.hash(state);
            hash_computation(&t.factory, state);
        }

        Value::TraitDispatcher(t, field) => {
            28u8.hash(state);
            t.origin.hash(state);
            hash_computation(&t.factory, state);
            field.hash(state);
        }

        Value::Computation(c) => {
            12u8.hash(state);
            hash_computation(c, state);
        }
        Value::Origin(o) => {
            25u8.hash(state);
            o.hash(state);
        }
        Value::EnumeratedSet(s) => {
            13u8.hash(state);
            s.0.len().hash(state);

            // Encode unordered entries in canonical order, including nested sets.
            let mut keys: Vec<_> = s.0.iter().map(canonical_key).collect();
            keys.sort_unstable();
            keys.hash(state);
        }

        Value::Shape(sh) => {
            14u8.hash(state);
            hash_shape(sh, state);
        }
        Value::ParamSpace(ps) => {
            29u8.hash(state);
            hash_shape(&ps.shape, state);
            ps.order.hash(state);
            hash_record(&ps.defaults, state);
        }
        Value::Signature(cs) => {
            15u8.hash(state);
            hash_shape(&cs.input, state);
            cs.param_order.hash(state);
            hash_result(&cs.result, state);
        }

        Value::PredicateSet(ps) => {
            16u8.hash(state);
            hash_shape(&ps.shape, state);
        }
        Value::ComposedSet(c) => {
            17u8.hash(state);
            match c.as_ref() {
                ComposedSet::Union(a, b) => {
                    0u8.hash(state);
                    same_hash(a, state);
                    same_hash(b, state);
                }

                ComposedSet::Intersection(a, b) => {
                    1u8.hash(state);
                    same_hash(a, state);
                    same_hash(b, state);
                }

                ComposedSet::Complement(s) => {
                    2u8.hash(state);
                    same_hash(s, state);
                }
            }
        }

        Value::RangeSet(r) => {
            18u8.hash(state);
            match &r.lower {
                None => 0u8.hash(state),
                Some(lo) => {
                    1u8.hash(state);
                    lo.inclusive.hash(state);
                    same_hash(&lo.value, state);
                }
            }
            match &r.upper {
                None => 0u8.hash(state),
                Some(hi) => {
                    1u8.hash(state);
                    hi.inclusive.hash(state);
                    same_hash(&hi.value, state);
                }
            }
        }

        Value::StructInputSet(s) => {
            19u8.hash(state);
            hash_struct_def(&s.0, state);
        }
        Value::DerefSet(inner) => {
            20u8.hash(state);
            same_hash(&inner.0, state);
        }
        Value::LabelSet(ls) => {
            22u8.hash(state);
            ls.0.hash(state);
        }
        Value::RecursiveSet(rs) => {
            26u8.hash(state);
            hash_recursive_key(&rs.key, state);
        }
        Value::UniversalSet => 21u8.hash(state),
        Value::TupleShape(ts) => {
            24u8.hash(state);
            ts.0.len().hash(state);
            for c in &ts.0 {
                same_hash(c, state);
            }
        }

        Value::SeqOfSet(sos) => {
            27u8.hash(state);
            same_hash(&sos.0, state);
        }
    }
}

/// A structural key for ordering otherwise unordered values by sameness.
pub(crate) fn canonical_key(value: &Value) -> Vec<u8> {
    #[derive(Default)]
    struct Encoding(Vec<u8>);

    impl Hasher for Encoding {
        fn write(&mut self, bytes: &[u8]) {
            self.0
                .extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            self.0.extend_from_slice(bytes);
        }

        fn finish(&self) -> u64 {
            let mut hash = DefaultHasher::new();
            hash.write(&self.0);
            hash.finish()
        }
    }

    let mut key = Encoding::default();
    same_hash(value, &mut key);
    key.0
}

fn hash_nature<H: Hasher>(n: &Nature, state: &mut H) {
    match n {
        Nature::Bool => 0u8.hash(state),
        Nature::Int => 1u8.hash(state),
        Nature::Char => 2u8.hash(state),
        Nature::String => 3u8.hash(state),
        Nature::Record => 4u8.hash(state),
        Nature::Nature => 5u8.hash(state),
        Nature::Trait => 6u8.hash(state),
        Nature::TraitDispatcher => 27u8.hash(state),
        Nature::Computation => 7u8.hash(state),
        Nature::Origin => 24u8.hash(state),
        Nature::Seq => 8u8.hash(state),
        Nature::ParamSpace => 29u8.hash(state),
        Nature::EnumerationCursor => 28u8.hash(state),
        Nature::EnumeratedSet => 9u8.hash(state),
        Nature::Shape => 10u8.hash(state),
        Nature::Signature => 11u8.hash(state),
        Nature::PredicateSet => 12u8.hash(state),
        Nature::ComposedSet => 13u8.hash(state),
        Nature::RangeSet => 14u8.hash(state),
        Nature::StructInputSet => 15u8.hash(state),
        Nature::DerefSet => 16u8.hash(state),
        Nature::LabelSet => 21u8.hash(state),
        Nature::RecursiveSet => 25u8.hash(state),
        Nature::UniversalSet => 20u8.hash(state),
        Nature::TupleShape => 23u8.hash(state),
        Nature::SeqOfSet => 26u8.hash(state),
        Nature::Struct(s) => {
            17u8.hash(state);
            hash_struct_def(s, state);
        }
        Nature::Enum(e) => {
            18u8.hash(state);
            hash_enum_def(e, state);
        }
        Nature::Finite(f) => {
            19u8.hash(state);
            f.id.hash(state);
        }
    }
}

fn hash_struct_def<H: Hasher>(s: &StructDef, state: &mut H) {
    match s {
        StructDef::Standard {
            origin,
            shape,
            defaults,
            param_order,
        } => {
            0u8.hash(state);
            origin.hash(state);
            hash_shape(shape, state);
            hash_record(defaults, state);
            param_order.hash(state);
        }

        StructDef::Recursive { key, .. } => {
            1u8.hash(state);
            hash_recursive_key(key, state);
        }
    }
}

fn hash_enum_def<H: Hasher>(e: &EnumDef, state: &mut H) {
    e.origin.hash(state);
    e.symbols.hash(state);
}

fn hash_record<H: Hasher>(r: &Record, state: &mut H) {
    r.0.len().hash(state);
    for (k, v) in &r.0 {
        k.hash(state);
        same_hash(v, state);
    }
}

fn hash_shape<H: Hasher>(sh: &Shape, state: &mut H) {
    sh.fields.len().hash(state);
    for (k, v) in &sh.fields {
        k.hash(state);
        same_hash(v, state);
    }
    match &sh.predicate {
        None => 0u8.hash(state),
        Some(p) => {
            1u8.hash(state);
            hash_computation(p, state);
        }
    }
}

fn hash_computation<H: Hasher>(c: &Computation, state: &mut H) {
    c.origin().hash(state);
    match c {
        Computation::UserLambda {
            param_space,
            param_defaults,
            param_order,
            captures,
            result_constraint,
            ..
        } => {
            0u8.hash(state);
            hash_shape(param_space, state);
            hash_record(param_defaults, state);
            param_order.hash(state);
            captures.len().hash(state);
            for (n, v) in captures {
                n.hash(state);
                same_hash(v, state);
            }
            hash_result(result_constraint, state);
        }

        Computation::PredicateLambda {
            param_space,
            captures,
            ..
        } => {
            1u8.hash(state);
            hash_shape(param_space, state);
            captures.len().hash(state);
            for (n, v) in captures {
                n.hash(state);
                same_hash(v, state);
            }
        }

        Computation::Native {
            id,
            param_space,
            param_defaults,
            param_order,
            captures,
            ..
        } => {
            2u8.hash(state);
            id.hash(state);
            hash_shape(param_space, state);
            hash_record(param_defaults, state);
            param_order.hash(state);
            captures.len().hash(state);
            for v in captures {
                same_hash(v, state);
            }
        }

        Computation::Ffi(ffi) => {
            4u8.hash(state);
            ffi.manifest_id.hash(state);
            ffi.name.hash(state);
            ffi.symbol.hash(state);
            ffi.mode.hash(state);
            ffi.is_pure.hash(state);
            ffi.is_terminating.hash(state);
            hash_shape(&ffi.param_space, state);
            ffi.param_order.hash(state);
            match &ffi.result_constraint {
                None => 0u8.hash(state),
                Some(r) => {
                    1u8.hash(state);
                    same_hash(r, state);
                }
            }
        }

        Computation::RecursiveKnot { key, .. } => {
            3u8.hash(state);
            hash_recursive_key(key, state);
        }
    }
}

/// Hashable key wrapper comparing values via intrinsic Chirp [`same`].
#[derive(Debug, Clone)]
pub struct SameKey(pub Value);

impl PartialEq for SameKey {
    fn eq(&self, other: &Self) -> bool {
        same(&self.0, &other.0)
    }
}

impl Eq for SameKey {}

impl Hash for SameKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        same_hash(&self.0, state);
    }
}
