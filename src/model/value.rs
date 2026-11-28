use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use crate::model::bigint::ChirpInt;
use crate::model::codepoint::{ChirpString, CodePoint};
use crate::model::nature::{EnumDef, FiniteNature, Nature, RecursiveKey, StructDef};
use crate::model::set::{
    ComposedSet, DerefSet, EnumeratedSet, LabelSet, PredicateSet, RangeSet, Record, RecursiveSet,
    Shape, Signature, StructInputSet, TupleShape,
};
use crate::syntax::{ast, OriginId};

/// Identifier of a built-in native computation or bootstrap intrinsic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeId {
    Import,
    SystemRegister,
    ValuesSame,

    NaturesNatureOf,
    NaturesMintFinite,
    NaturesIsStructNature,
    NaturesConstructionArgs,
    NaturesConstructionDefaults,
    NaturesResultSpace,
    NaturesConstruct,
    NaturesMakeStruct,
    NaturesMakeEnum,

    OriginsMint,
    ShapesMake,

    TraitsMake,
    TraitsInterface,
    TraitsInterfaceCurried,
    TraitsImplement,
    TraitsSeal,
    TraitsExclude,
    TraitsImplements,
    TraitsImplementation,

    ComputeInvoke,
    ComputeParamSpace,
    ComputePromise,
    ComputeIsPure,
    ComputeIsTerminating,
    ComputeIsPredicate,
    ComputeIsRangeProducer,
    ComputePredicates,
    ComputeRangeProducers,
    ComputeLambdaParamSpace,
    ComputeLambdaParamDefaults,
    ComputeLambdaResultSpace,
    ComputeMakeSignature,
    ComputeMakeProcedureSignature,

    IntrinsicSetInterfaceFactory,
    IntrinsicCallableInterfaceFactory,
    IntrinsicCallableInvokePred,

    SetsNaturesInSet,
    SetsEnumerable,
    SetsFinite,
    SetsCoextensive,
    SetsIsSet,

    MathIntLe,
    MathCharLe,
    MathStringLe,
    MathIntAdd,
    MathIntSub,

    StrLen,
    StrCanIndex,
    StrIndex,
    StrSlice,
    ListCanIndex,
    ListIndex,
    TupleCanIndex,
    TupleIndex,
    TraitCanIndex,
    TraitIndex,
    SetsRangeBounds,

    IoPrint,
    IoWrite,
    IoInput,

    TestingExpect,
    TestingExpectStdout,
    TestingExpectStderr,
    TestingExpectExit,
    TestingExpectTestFailure,
    TestingExpectWarning,
    TestingInjectStdin,

    BuiltinSetBelongs,
    BuiltinSetBelongsRange,
}

impl NativeId {
    /// Whether this native computation is intrinsically pure (side-effect free and deterministic
    /// given its argument and current trait registry).
    pub fn is_pure(self) -> bool {
        match self {
            NativeId::Import
            | NativeId::SystemRegister
            | NativeId::NaturesMintFinite
            | NativeId::OriginsMint
            | NativeId::NaturesMakeStruct
            | NativeId::NaturesMakeEnum
            | NativeId::TraitsMake
            | NativeId::TraitsImplement
            | NativeId::TraitsSeal
            | NativeId::TraitsExclude
            | NativeId::IoPrint
            | NativeId::IoWrite
            | NativeId::IoInput
            | NativeId::TestingExpect
            | NativeId::TestingExpectStdout
            | NativeId::TestingExpectStderr
            | NativeId::TestingExpectExit
            | NativeId::TestingExpectTestFailure
            | NativeId::TestingExpectWarning
            | NativeId::TestingInjectStdin => false,

            NativeId::ComputeInvoke => false, // depends on target callable

            NativeId::ValuesSame
            | NativeId::NaturesNatureOf
            | NativeId::NaturesIsStructNature
            | NativeId::NaturesConstructionArgs
            | NativeId::NaturesConstructionDefaults
            | NativeId::NaturesResultSpace
            | NativeId::NaturesConstruct
            | NativeId::ShapesMake
            | NativeId::TraitsInterface
            | NativeId::TraitsInterfaceCurried
            | NativeId::TraitsImplements
            | NativeId::TraitsImplementation
            | NativeId::ComputeParamSpace
            | NativeId::ComputePromise
            | NativeId::ComputeIsPure
            | NativeId::ComputeIsTerminating
            | NativeId::ComputeIsPredicate
            | NativeId::ComputeIsRangeProducer
            | NativeId::ComputePredicates
            | NativeId::ComputeRangeProducers
            | NativeId::ComputeLambdaParamSpace
            | NativeId::ComputeLambdaParamDefaults
            | NativeId::ComputeLambdaResultSpace
            | NativeId::ComputeMakeSignature
            | NativeId::ComputeMakeProcedureSignature
            | NativeId::IntrinsicSetInterfaceFactory
            | NativeId::IntrinsicCallableInterfaceFactory
            | NativeId::IntrinsicCallableInvokePred
            | NativeId::SetsNaturesInSet
            | NativeId::SetsEnumerable
            | NativeId::SetsFinite
            | NativeId::SetsCoextensive
            | NativeId::SetsIsSet
            | NativeId::MathIntLe
            | NativeId::MathCharLe
            | NativeId::MathStringLe
            | NativeId::MathIntAdd
            | NativeId::MathIntSub
            | NativeId::StrLen
            | NativeId::StrCanIndex
            | NativeId::StrIndex
            | NativeId::StrSlice
            | NativeId::ListCanIndex
            | NativeId::ListIndex
            | NativeId::TupleCanIndex
            | NativeId::TupleIndex
            | NativeId::TraitCanIndex
            | NativeId::TraitIndex
            | NativeId::SetsRangeBounds
            | NativeId::BuiltinSetBelongs
            | NativeId::BuiltinSetBelongsRange => true,
        }
    }

    pub fn is_terminating(self) -> bool {
        match self {
            NativeId::Import | NativeId::IoInput | NativeId::ComputeInvoke => false,
            // Interface resolution or custom set belonging inside sets.* / traits.* might call user code
            NativeId::TraitsInterface
            | NativeId::TraitsInterfaceCurried
            | NativeId::NaturesMakeStruct
            | NativeId::NaturesMakeEnum
            | NativeId::SetsCoextensive
            | NativeId::SetsIsSet
            | NativeId::BuiltinSetBelongs
            | NativeId::BuiltinSetBelongsRange
            | NativeId::IntrinsicCallableInvokePred => false,
            _ => true,
        }
    }

    pub fn is_value_producer(self) -> bool {
        !matches!(
            self,
            NativeId::SystemRegister
                | NativeId::TraitsImplement
                | NativeId::TraitsSeal
                | NativeId::TraitsExclude
                | NativeId::ComputePromise
                | NativeId::IoPrint
                | NativeId::IoWrite
                | NativeId::TestingExpect
                | NativeId::TestingExpectStdout
                | NativeId::TestingExpectStderr
                | NativeId::TestingExpectExit
                | NativeId::TestingExpectTestFailure
                | NativeId::TestingExpectWarning
                | NativeId::TestingInjectStdin
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            NativeId::Import => "_import",
            NativeId::SystemRegister => "system.register",
            NativeId::ValuesSame => "_same",
            NativeId::NaturesNatureOf => "_nature_of",
            NativeId::NaturesMintFinite => "_mint_finite",
            NativeId::NaturesIsStructNature => "_is_struct_nature",
            NativeId::NaturesConstructionArgs => "natures.construction_args",
            NativeId::NaturesConstructionDefaults => "natures.construction_defaults",
            NativeId::NaturesResultSpace => "natures.result_space",
            NativeId::NaturesConstruct => "natures.construct",
            NativeId::NaturesMakeStruct => "_make_struct",
            NativeId::NaturesMakeEnum => "_make_enum",
            NativeId::OriginsMint => "_mint_origin",
            NativeId::ShapesMake => "_make_shape",
            NativeId::TraitsMake => "_make_trait",
            NativeId::TraitsInterface => "_interface_of",
            NativeId::TraitsInterfaceCurried => "_interface_of(T)",
            NativeId::TraitsImplement => "_implement",
            NativeId::TraitsSeal => "_seal_trait",
            NativeId::TraitsExclude => "_exclude",
            NativeId::TraitsImplements => "_implements",
            NativeId::TraitsImplementation => "_implementation",
            NativeId::ComputeInvoke => "_invoke",
            NativeId::ComputeParamSpace => "compute.param_space",
            NativeId::ComputePromise => "_promise",
            NativeId::ComputeIsPure => "_is_pure",
            NativeId::ComputeIsTerminating => "_is_terminating",
            NativeId::ComputeIsPredicate => "compute.is_predicate",
            NativeId::ComputeIsRangeProducer => "compute.is_range_producer",
            NativeId::ComputePredicates => "compute.predicates",
            NativeId::ComputeRangeProducers => "compute.range_producers",
            NativeId::ComputeLambdaParamSpace => "compute.lambda_param_space",
            NativeId::ComputeLambdaParamDefaults => "compute.lambda_param_defaults",
            NativeId::ComputeLambdaResultSpace => "compute.lambda_result_space",
            NativeId::ComputeMakeSignature => "_make_signature",
            NativeId::ComputeMakeProcedureSignature => "_make_procedure_signature",
            NativeId::IntrinsicSetInterfaceFactory => "intrinsic.set_interface_factory",
            NativeId::IntrinsicCallableInterfaceFactory => "intrinsic.callable_interface_factory",
            NativeId::IntrinsicCallableInvokePred => "intrinsic.callable_invoke_pred",
            NativeId::SetsNaturesInSet => "_natures_in_set",
            NativeId::SetsEnumerable => "_is_enumerable",
            NativeId::SetsFinite => "_is_finite",
            NativeId::SetsCoextensive => "_coextensive",
            NativeId::SetsIsSet => "sets.is_set",
            NativeId::MathIntLe => "math.int_le",
            NativeId::MathCharLe => "math.char_le",
            NativeId::MathStringLe => "math.string_le",
            NativeId::MathIntAdd => "math.int_add",
            NativeId::MathIntSub => "math.int_sub",
            NativeId::StrLen => "str.len",
            NativeId::StrCanIndex => "str.can_index",
            NativeId::StrIndex => "str.index",
            NativeId::StrSlice => "str.slice",
            NativeId::ListCanIndex => "list.can_index",
            NativeId::ListIndex => "list.index",
            NativeId::TupleCanIndex => "tuple.can_index",
            NativeId::TupleIndex => "tuple.index",
            NativeId::TraitCanIndex => "trait.can_index",
            NativeId::TraitIndex => "trait.index",
            NativeId::SetsRangeBounds => "sets.range_bounds",
            NativeId::IoPrint => "_print",
            NativeId::IoWrite => "_write",
            NativeId::IoInput => "_input",
            NativeId::TestingExpect => "_expect",
            NativeId::TestingExpectStdout => "_expect_stdout",
            NativeId::TestingExpectStderr => "_expect_stderr",
            NativeId::TestingExpectExit => "_expect_exit",
            NativeId::TestingExpectTestFailure => "_expect_test_failure",
            NativeId::TestingExpectWarning => "_expect_warning",
            NativeId::TestingInjectStdin => "_inject_stdin",
            NativeId::BuiltinSetBelongs => "builtin_set.belongs",
            NativeId::BuiltinSetBelongsRange => "builtin_set.belongs_range",
        }
    }
}

/// First-class executable computation (`_lambda` nature).
#[derive(Debug, Clone)]
pub enum Computation {
    UserLambda {
        origin: OriginId,
        param_space: Rc<Shape>,
        param_defaults: Rc<Record>,
        param_names: Vec<String>,
        captures: Vec<(String, Value)>,
        result_constraint: Option<Box<Value>>,
        body: Rc<ast::Stmt>,
    },
    PredicateLambda {
        origin: OriginId,
        param_space: Rc<Shape>,
        captures: Vec<(String, Value)>,
        expr: Rc<ast::Expr>,
    },
    Native {
        id: NativeId,
        origin: OriginId,
        param_space: Rc<Shape>,
        param_defaults: Rc<Record>,
        captures: Vec<Value>,
    },
    RecursiveKnot {
        key: RecursiveKey,
        target: Rc<RefCell<Option<Rc<Computation>>>>,
        declared_constraint: Rc<RefCell<Option<Value>>>,
    },
}

impl Computation {
    pub fn new_recursive_knot(key: RecursiveKey) -> Self {
        Self::RecursiveKnot {
            key,
            target: Rc::new(RefCell::new(None)),
            declared_constraint: Rc::new(RefCell::new(None)),
        }
    }

    pub fn resolve_knot(&self, resolved: Rc<Computation>) {
        if let Computation::RecursiveKnot { target, .. } = self {
            *target.borrow_mut() = Some(resolved);
        }
    }

    pub fn set_declared_constraint(&self, constraint: Option<Value>) {
        if let Computation::RecursiveKnot {
            declared_constraint,
            ..
        } = self
        {
            *declared_constraint.borrow_mut() = constraint;
        }
    }

    pub fn declared_constraint(&self) -> Option<Value> {
        match self {
            Computation::RecursiveKnot {
                declared_constraint,
                ..
            } => declared_constraint.borrow().clone(),
            _ => None,
        }
    }

    pub fn try_target(&self) -> Option<Rc<Computation>> {
        match self {
            Computation::RecursiveKnot { target, .. } => target.borrow().clone(),
            _ => None,
        }
    }

    pub fn origin(&self) -> OriginId {
        match self {
            Computation::UserLambda { origin, .. }
            | Computation::PredicateLambda { origin, .. }
            | Computation::Native { origin, .. } => *origin,
            Computation::RecursiveKnot { key, .. } => key.group_origin,
        }
    }

    pub fn try_param_space(&self) -> Option<Rc<Shape>> {
        match self {
            Computation::UserLambda { param_space, .. }
            | Computation::PredicateLambda { param_space, .. }
            | Computation::Native { param_space, .. } => Some(param_space.clone()),
            Computation::RecursiveKnot { target, .. } => target
                .borrow()
                .as_ref()
                .and_then(|t| t.try_param_space()),
        }
    }

    pub fn try_param_defaults(&self) -> Option<Rc<Record>> {
        match self {
            Computation::UserLambda { param_defaults, .. }
            | Computation::Native { param_defaults, .. } => Some(param_defaults.clone()),
            Computation::PredicateLambda { .. } => Some(Rc::new(Record::empty())),
            Computation::RecursiveKnot { target, .. } => target
                .borrow()
                .as_ref()
                .and_then(|t| t.try_param_defaults()),
        }
    }

    pub fn result_constraint(&self) -> Option<Value> {
        match self {
            Computation::UserLambda {
                result_constraint, ..
            } => result_constraint.as_deref().cloned(),
            Computation::PredicateLambda { .. } | Computation::Native { .. } => None,
            Computation::RecursiveKnot { target, .. } => target
                .borrow()
                .as_ref()
                .and_then(|t| t.result_constraint()),
        }
    }
}

/// A first-class trait descriptor (`_trait` nature).
#[derive(Debug, Clone)]
pub struct Trait {
    pub origin: OriginId,
    pub factory: Rc<Computation>,
}

/// An instance of a `struct` definition.
#[derive(Debug, Clone)]
pub struct StructValue {
    pub def: Rc<StructDef>,
    pub members: BTreeMap<String, Value>,
}

/// An instance of an `enum` definition.
#[derive(Debug, Clone)]
pub struct EnumValue {
    pub def: Rc<EnumDef>,
    pub symbol: String,
}

/// An instance of a `_mint_finite` nature.
#[derive(Debug, Clone)]
pub struct FiniteValue {
    pub nature: Rc<FiniteNature>,
    pub index: usize,
}

/// Any Chirp data-model value.
#[derive(Debug, Clone)]
pub enum Value {
    Bool(bool),
    Int(ChirpInt),
    Char(CodePoint),
    String(ChirpString),
    Record(Rc<Record>),
    List(Rc<[Value]>),
    Tuple(Rc<[Value]>),
    StructValue(Rc<StructValue>),
    EnumValue(Rc<EnumValue>),
    FiniteValue(Rc<FiniteValue>),
    Nature(Nature),
    Trait(Rc<Trait>),
    Computation(Rc<Computation>),
    Origin(OriginId),
    EnumeratedSet(Rc<EnumeratedSet>),
    Shape(Rc<Shape>),
    TupleShape(Rc<TupleShape>),
    Signature(Rc<Signature>),
    PredicateSet(Rc<PredicateSet>),
    ComposedSet(Rc<ComposedSet>),
    RangeSet(Rc<RangeSet>),
    StructInputSet(Rc<StructInputSet>),
    DerefSet(Rc<DerefSet>),
    LabelSet(Rc<LabelSet>),
    RecursiveSet(Rc<RecursiveSet>),
    UniversalSet,
}

impl Value {
    pub fn nature(&self) -> Nature {
        match self {
            Value::Bool(_) => Nature::Bool,
            Value::Int(_) => Nature::Int,
            Value::Char(_) => Nature::Char,
            Value::String(_) => Nature::String,
            Value::Record(_) => Nature::Record,
            Value::List(_) => Nature::List,
            Value::Tuple(items) => Nature::Tuple(items.len()),
            Value::StructValue(s) => Nature::Struct(s.def.clone()),
            Value::EnumValue(e) => Nature::Enum(e.def.clone()),
            Value::FiniteValue(f) => Nature::Finite(f.nature.clone()),
            Value::Nature(_) => Nature::Nature,
            Value::Trait(_) => Nature::Trait,
            Value::Computation(_) => Nature::Computation,
            Value::Origin(_) => Nature::Origin,
            Value::EnumeratedSet(_) => Nature::EnumeratedSet,
            Value::Shape(_) => Nature::Shape,
            Value::TupleShape(_) => Nature::TupleShape,
            Value::Signature(_) => Nature::Signature,
            Value::PredicateSet(_) => Nature::PredicateSet,
            Value::ComposedSet(_) => Nature::ComposedSet,
            Value::RangeSet(_) => Nature::RangeSet,
            Value::StructInputSet(_) => Nature::StructInputSet,
            Value::DerefSet(_) => Nature::DerefSet,
            Value::LabelSet(_) => Nature::LabelSet,
            Value::RecursiveSet(_) => Nature::RecursiveSet,
            Value::UniversalSet => Nature::UniversalSet,
        }
    }

    pub fn is_empty_enumerated_set(&self) -> bool {
        matches!(self, Value::EnumeratedSet(s) if s.0.is_empty())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Char(c) => write!(f, "{c}"),
            Value::String(s) => write!(f, "{s}"),
            Value::Record(r) => {
                write!(f, "{{")?;
                for (idx, (k, v)) in r.0.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k} = {v}")?;
                }
                write!(f, "}}")
            }
            Value::List(items) | Value::Tuple(items) => {
                write!(f, "[")?;
                for (idx, v) in items.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{v}")?;
                }
                write!(f, "]")
            }
            Value::StructValue(s) => {
                write!(f, "{}{{", Nature::Struct(s.def.clone()))?;
                for (idx, (k, v)) in s.members.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k} = {v}")?;
                }
                write!(f, "}}")
            }
            Value::EnumValue(e) => write!(f, "{}.{}", Nature::Enum(e.def.clone()), e.symbol),
            Value::FiniteValue(fv) => write!(f, "finite#{}[{}]", fv.nature.id.0, fv.index),
            Value::Nature(n) => write!(f, "{n}"),
            Value::Trait(t) => write!(f, "trait@{}", t.origin),
            Value::Computation(c) => match c.as_ref() {
                Computation::Native { id, .. } => write!(f, "<native {}>", id.name()),
                Computation::RecursiveKnot { key, .. } => {
                    write!(f, "<lambda@{}.{}>", key.group_origin, key.field)
                }
                _ => write!(f, "<lambda@{}>", c.origin()),
            },
            Value::Origin(id) => write!(f, "<origin:{id}>"),
            Value::EnumeratedSet(s) => {
                write!(f, "{{")?;
                for (idx, v) in s.0.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{v}")?;
                }
                write!(f, "}}")
            }
            Value::Shape(sh) => {
                write!(f, "shape {{")?;
                for (idx, (k, v)) in sh.fields.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                if sh.predicate.is_some() {
                    write!(f, " | <pred>")?;
                }
                write!(f, "}}")
            }
            Value::TupleShape(ts) => {
                write!(f, "shape [")?;
                for (idx, c) in ts.0.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{c}")?;
                }
                write!(f, "]")
            }
            Value::Signature(sig) => {
                write!(f, "sig(")?;
                for (idx, (k, v)) in sig.input.fields.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                if sig.input.predicate.is_some() {
                    write!(f, " | <pred>")?;
                }
                if let Some(r) = &sig.result {
                    if sig.input.fields.is_empty() && sig.input.predicate.is_none() {
                        write!(f, "-> {r}")?;
                    } else {
                        write!(f, " -> {r}")?;
                    }
                }
                write!(f, ")")
            }
            Value::PredicateSet(ps) => {
                write!(f, "{{ {}: {} | <pred> }}", ps.field_name(), ps.domain())
            }
            Value::ComposedSet(c) => match c.as_ref() {
                ComposedSet::Union(a, b) => write!(f, "({a} ∪ {b})"),
                ComposedSet::Intersection(a, b) => write!(f, "({a} ∩ {b})"),
                ComposedSet::Complement(s) => write!(f, "(~{s})"),
            },
            Value::RangeSet(r) => match (&r.lower, &r.upper) {
                (Some(lo), Some(hi)) => {
                    let op = if hi.inclusive { "..=" } else { ".." };
                    write!(f, "{}{op}{}", lo.value, hi.value)
                }
                (None, Some(hi)) => {
                    let op = if hi.inclusive { "<=" } else { "<" };
                    write!(f, "{op}{}", hi.value)
                }
                (Some(lo), None) => {
                    let op = if lo.inclusive { ">=" } else { ">" };
                    write!(f, "{op}{}", lo.value)
                }
                (None, None) => unreachable!("RangeSet always has at least one bound"),
            },
            Value::StructInputSet(s) => write!(f, "input_args({})", Nature::Struct(s.0.clone())),
            Value::DerefSet(inner) => write!(f, "@{}", inner.0),
            Value::LabelSet(ls) => write!(f, ".{}", ls.0),
            Value::RecursiveSet(rs) => {
                write!(f, "rec_set@{}.{}", rs.key.group_origin, rs.key.field)
            }
            Value::UniversalSet => write!(f, "_any"),
        }
    }
}
