use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;

use crate::model::bigint::ChirpInt;
use crate::model::codepoint::{ChirpString, CodePoint};
use crate::model::nature::{
    EnumDef, FiniteNature, GroupRef, MutualEntrySlot, Nature, RecursiveKey, StructDef,
};
use crate::model::set::{
    ComposedSet, DerefSet, EnumeratedSet, LabelSet, ParamSpace, PredicateSet, RangeBound, RangeSet,
    Record, RecursiveSet, ResultConstraint, SeqOfSet, Shape, Signature, StructInputSet, TupleShape,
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
    NaturesNatureKind,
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
    ComputePanic,
    ComputeIsPure,
    ComputeIsTerminating,
    ComputeIsPredicate,
    ComputeIsRangeProducer,
    ComputePredicates,
    ComputeRangeProducers,
    ComputeLambdaParamSpace,
    ComputeLambdaParamDefaults,
    ComputeLambdaParamOrder,
    ComputeLambdaResultSpace,
    NaturesConstructionOrder,
    CallableDefaultParamOrder,
    ComputeMakeSignature,
    ComputeMakeProcedureSignature,
    ComputeMakeDependentSignature,

    IntrinsicSetInterfaceFactory,
    IntrinsicCallableInterfaceFactory,
    IntrinsicCallableInvokePred,

    SetsNaturesInSet,
    SetsEnumerable,
    SetsFinite,
    SetsIsSet,
    EnumerationCan,
    EnumerationFinite,
    EnumerationStart,
    CursorCanAdvance,
    BuiltinCursorCanDeref,
    BuiltinCursorDeref,
    BuiltinCursorNext,

    MathIntLe,
    MathCharLe,
    MathStringLe,
    MathIntAdd,
    MathIntSub,
    MathIntMul,
    MathIntDiv,
    MathIntRem,
    MathIntNeg,

    StrLen,
    StrCanIndex,
    StrIndex,
    StrSlice,
    StrConcat,
    StrFromChars,
    StrDisplay,
    SeqCanIndex,
    SeqIndex,
    SeqLen,
    SeqOf,
    SeqPush,
    SeqConcat,
    SeqSlice,
    UnicodeIsXidStart,
    UnicodeIsXidContinue,
    UnicodeIsWhitespace,
    UnicodeIsAlphabetic,
    UnicodeIsNumeric,
    UnicodeIsLowercase,
    UnicodeIsUppercase,
    UnicodeIsControl,
    CharCodePoint,
    CharFromCodePoint,
    LabelsName,
    RecordsLabels,
    RecordsHas,
    RecordsGet,
    RecordsWith,
    ShapesFields,
    ParamsStripDefaults,
    TraitCanIndex,
    TraitIndex,
    SetsDescribeRange,

    IoPrint,
    IoWrite,
    IoEprint,
    IoEwrite,
    IoInput,
    IoReadStdin,

    SysArgs,
    SysExit,
    SysProgramFile,

    TestingExpect,
    TestingExpectStdout,
    TestingExpectStderr,
    TestingExpectExit,
    TestingExpectTestFailure,
    TestingExpectWarning,
    TestingInjectStdin,
    TestingReplaceArgs,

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
            | NativeId::IoEprint
            | NativeId::IoEwrite
            | NativeId::IoInput
            | NativeId::IoReadStdin
            | NativeId::SysArgs
            | NativeId::SysExit
            | NativeId::SysProgramFile
            | NativeId::TestingExpect
            | NativeId::TestingExpectStdout
            | NativeId::TestingExpectStderr
            | NativeId::TestingExpectExit
            | NativeId::TestingExpectTestFailure
            | NativeId::TestingExpectWarning
            | NativeId::TestingInjectStdin
            | NativeId::TestingReplaceArgs => false,

            NativeId::ComputeInvoke => false, // depends on target callable

            NativeId::ValuesSame
            | NativeId::NaturesNatureOf
            | NativeId::NaturesNatureKind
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
            | NativeId::ComputePanic
            | NativeId::ComputeIsPure
            | NativeId::ComputeIsTerminating
            | NativeId::ComputeIsPredicate
            | NativeId::ComputeIsRangeProducer
            | NativeId::ComputePredicates
            | NativeId::ComputeRangeProducers
            | NativeId::ComputeLambdaParamSpace
            | NativeId::ComputeLambdaParamDefaults
            | NativeId::ComputeLambdaParamOrder
            | NativeId::ComputeLambdaResultSpace
            | NativeId::NaturesConstructionOrder
            | NativeId::CallableDefaultParamOrder
            | NativeId::ComputeMakeSignature
            | NativeId::ComputeMakeDependentSignature
            | NativeId::ComputeMakeProcedureSignature
            | NativeId::IntrinsicSetInterfaceFactory
            | NativeId::IntrinsicCallableInterfaceFactory
            | NativeId::IntrinsicCallableInvokePred
            | NativeId::SetsNaturesInSet
            | NativeId::SetsEnumerable
            | NativeId::SetsFinite
            | NativeId::SetsIsSet
            | NativeId::EnumerationCan
            | NativeId::EnumerationFinite
            | NativeId::EnumerationStart
            | NativeId::CursorCanAdvance
            | NativeId::BuiltinCursorCanDeref
            | NativeId::BuiltinCursorDeref
            | NativeId::BuiltinCursorNext
            | NativeId::MathIntLe
            | NativeId::MathCharLe
            | NativeId::MathStringLe
            | NativeId::MathIntAdd
            | NativeId::MathIntSub
            | NativeId::MathIntMul
            | NativeId::MathIntDiv
            | NativeId::MathIntRem
            | NativeId::MathIntNeg
            | NativeId::StrLen
            | NativeId::StrCanIndex
            | NativeId::StrIndex
            | NativeId::StrSlice
            | NativeId::StrConcat
            | NativeId::StrFromChars
            | NativeId::StrDisplay
            | NativeId::SeqCanIndex
            | NativeId::SeqIndex
            | NativeId::SeqLen
            | NativeId::SeqOf
            | NativeId::SeqPush
            | NativeId::SeqConcat
            | NativeId::SeqSlice
            | NativeId::UnicodeIsXidStart
            | NativeId::UnicodeIsXidContinue
            | NativeId::UnicodeIsWhitespace
            | NativeId::UnicodeIsAlphabetic
            | NativeId::UnicodeIsNumeric
            | NativeId::UnicodeIsLowercase
            | NativeId::UnicodeIsUppercase
            | NativeId::UnicodeIsControl
            | NativeId::CharCodePoint
            | NativeId::CharFromCodePoint
            | NativeId::LabelsName
            | NativeId::RecordsLabels
            | NativeId::RecordsHas
            | NativeId::RecordsGet
            | NativeId::RecordsWith
            | NativeId::ShapesFields
            | NativeId::ParamsStripDefaults
            | NativeId::TraitCanIndex
            | NativeId::TraitIndex
            | NativeId::SetsDescribeRange
            | NativeId::BuiltinSetBelongs
            | NativeId::BuiltinSetBelongsRange => true,
        }
    }

    pub fn is_terminating(self) -> bool {
        match self {
            NativeId::Import
            | NativeId::IoInput
            | NativeId::IoReadStdin
            | NativeId::ComputeInvoke => false,

            // Interface resolution or custom set belonging inside sets.* / traits.* might call user code
            NativeId::TraitsInterface
            | NativeId::TraitsInterfaceCurried
            | NativeId::EnumerationStart
            | NativeId::BuiltinCursorNext
            | NativeId::CursorCanAdvance
            | NativeId::NaturesMakeStruct
            | NativeId::NaturesMakeEnum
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
                | NativeId::IoEprint
                | NativeId::IoEwrite
                | NativeId::TestingExpect
                | NativeId::TestingExpectStdout
                | NativeId::TestingExpectStderr
                | NativeId::TestingExpectExit
                | NativeId::TestingExpectTestFailure
                | NativeId::TestingExpectWarning
                | NativeId::TestingInjectStdin
                | NativeId::TestingReplaceArgs
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            NativeId::Import => "_import",
            NativeId::SystemRegister => "system.register",
            NativeId::ValuesSame => "_same",
            NativeId::NaturesNatureOf => "_nature_of",
            NativeId::NaturesMintFinite => "_mint_finite",
            NativeId::NaturesNatureKind => "_nature_kind",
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
            NativeId::ComputePanic => "_panic",
            NativeId::ComputeIsPure => "_is_pure",
            NativeId::ComputeIsTerminating => "_is_terminating",
            NativeId::ComputeIsPredicate => "compute.is_predicate",
            NativeId::ComputeIsRangeProducer => "compute.is_range_producer",
            NativeId::ComputePredicates => "compute.predicates",
            NativeId::ComputeRangeProducers => "compute.range_producers",
            NativeId::ComputeLambdaParamSpace => "compute.lambda_param_space",
            NativeId::ComputeLambdaParamDefaults => "compute.lambda_param_defaults",
            NativeId::ComputeLambdaParamOrder => "compute.lambda_param_order",
            NativeId::ComputeLambdaResultSpace => "compute.lambda_result_space",
            NativeId::NaturesConstructionOrder => "natures.construction_order",
            NativeId::CallableDefaultParamOrder => "callable.default_param_order",
            NativeId::ComputeMakeSignature => "_make_signature",
            NativeId::ComputeMakeProcedureSignature => "_make_procedure_signature",
            NativeId::ComputeMakeDependentSignature => "_make_dependent_signature",
            NativeId::IntrinsicSetInterfaceFactory => "intrinsic.set_interface_factory",
            NativeId::IntrinsicCallableInterfaceFactory => "intrinsic.callable_interface_factory",
            NativeId::IntrinsicCallableInvokePred => "intrinsic.callable_invoke_pred",
            NativeId::SetsNaturesInSet => "_natures_in_set",
            NativeId::SetsEnumerable => "_is_enumerable",
            NativeId::SetsFinite => "_is_finite",
            NativeId::SetsIsSet => "sets.is_set",
            NativeId::EnumerationCan => "_Enumerable.can_enumerate",
            NativeId::EnumerationFinite => "_Enumerable.is_finite",
            NativeId::EnumerationStart => "_Enumerable.start",
            NativeId::CursorCanAdvance => "cursor.can_advance",
            NativeId::BuiltinCursorCanDeref => "_Dereferenceable.can_deref",
            NativeId::BuiltinCursorDeref => "_Dereferenceable.deref",
            NativeId::BuiltinCursorNext => "_Cursor.next",
            NativeId::MathIntLe => "math.int_le",
            NativeId::MathCharLe => "math.char_le",
            NativeId::MathStringLe => "math.string_le",
            NativeId::MathIntAdd => "math.int_add",
            NativeId::MathIntSub => "math.int_sub",
            NativeId::MathIntMul => "math.int_mul",
            NativeId::MathIntDiv => "math.int_div",
            NativeId::MathIntRem => "math.int_rem",
            NativeId::MathIntNeg => "math.int_neg",
            NativeId::StrLen => "str.len",
            NativeId::StrCanIndex => "str.can_index",
            NativeId::StrIndex => "str.index",
            NativeId::StrSlice => "str.slice",
            NativeId::StrConcat => "str.concat",
            NativeId::StrFromChars => "str.from_chars",
            NativeId::StrDisplay => "str.display",
            NativeId::SeqCanIndex => "seq.can_index",
            NativeId::SeqIndex => "seq.index",
            NativeId::SeqLen => "_seq_len",
            NativeId::SeqOf => "_seq_of",
            NativeId::SeqPush => "seq.push",
            NativeId::SeqConcat => "seq.concat",
            NativeId::SeqSlice => "seq.slice",
            NativeId::UnicodeIsXidStart => "unicode.is_xid_start",
            NativeId::UnicodeIsXidContinue => "unicode.is_xid_continue",
            NativeId::UnicodeIsWhitespace => "unicode.is_whitespace",
            NativeId::UnicodeIsAlphabetic => "unicode.is_alphabetic",
            NativeId::UnicodeIsNumeric => "unicode.is_numeric",
            NativeId::UnicodeIsLowercase => "unicode.is_lowercase",
            NativeId::UnicodeIsUppercase => "unicode.is_uppercase",
            NativeId::UnicodeIsControl => "unicode.is_control",
            NativeId::CharCodePoint => "char.code_point",
            NativeId::CharFromCodePoint => "char.from_code_point",
            NativeId::LabelsName => "_label_name",
            NativeId::RecordsLabels => "_record_labels",
            NativeId::RecordsHas => "_record_has",
            NativeId::RecordsGet => "_record_get",
            NativeId::RecordsWith => "_record_with",
            NativeId::ShapesFields => "_shape_fields",
            NativeId::ParamsStripDefaults => "_strip_defaults",
            NativeId::TraitCanIndex => "trait.can_index",
            NativeId::TraitIndex => "trait.index",
            NativeId::SetsDescribeRange => "_describe_range",
            NativeId::IoPrint => "_print",
            NativeId::IoWrite => "_write",
            NativeId::IoEprint => "_io_eprint",
            NativeId::IoEwrite => "_io_ewrite",
            NativeId::IoInput => "_input",
            NativeId::IoReadStdin => "_io_read_stdin",
            NativeId::SysArgs => "_sys_args",
            NativeId::SysExit => "_sys_exit",
            NativeId::SysProgramFile => "_sys_program_file",
            NativeId::TestingExpect => "_expect",
            NativeId::TestingExpectStdout => "_expect_stdout",
            NativeId::TestingExpectStderr => "_expect_stderr",
            NativeId::TestingExpectExit => "_expect_exit",
            NativeId::TestingExpectTestFailure => "_expect_test_failure",
            NativeId::TestingExpectWarning => "_expect_warning",
            NativeId::TestingInjectStdin => "_inject_stdin",
            NativeId::TestingReplaceArgs => "_replace_args",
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
        param_order: Vec<String>,
        param_names: Vec<String>,
        captures: Vec<(String, Value)>,
        lexical_finals: Rc<BTreeSet<String>>,
        result_constraint: Option<ResultConstraint>,
        body: Rc<ast::Stmt>,
    },
    PredicateLambda {
        origin: OriginId,
        param_space: Rc<Shape>,
        captures: Vec<(String, Value)>,
        lexical_finals: Rc<BTreeSet<String>>,
        expr: Rc<ast::Expr>,
    },
    Native {
        id: NativeId,
        origin: OriginId,
        param_space: Rc<Shape>,
        param_defaults: Rc<Record>,
        param_order: Vec<String>,
        captures: Vec<Value>,
    },
    Ffi(Rc<crate::ffi::FfiCallable>),
    RecursiveKnot {
        key: RecursiveKey,
        group: GroupRef,
        index: usize,
    },
}

impl Computation {
    pub fn new_recursive_knot(key: RecursiveKey, group: GroupRef, index: usize) -> Self {
        Self::RecursiveKnot { key, group, index }
    }

    pub fn resolve_knot(&self, resolved: Rc<Computation>) {
        if let Computation::RecursiveKnot { group, index, .. } = self {
            if let Some(g) = group.upgrade() {
                if let Some(MutualEntrySlot::Computation { target, .. }) =
                    g.entries.borrow_mut().get_mut(*index)
                {
                    *target = Some(resolved);
                }
            }
        }
    }

    pub fn set_declared_constraint(&self, constraint: Option<Value>) {
        if let Computation::RecursiveKnot { group, index, .. } = self {
            if let Some(g) = group.upgrade() {
                if let Some(MutualEntrySlot::Computation {
                    declared_constraint,
                    ..
                }) = g.entries.borrow_mut().get_mut(*index)
                {
                    *declared_constraint = constraint;
                }
            }
        }
    }

    pub fn declared_constraint(&self) -> Option<Value> {
        match self {
            Computation::RecursiveKnot { group, index, .. } => {
                let g = group.upgrade()?;
                let entries = g.entries.borrow();
                let MutualEntrySlot::Computation {
                    declared_constraint: Some(dc),
                    ..
                } = entries.get(*index)?
                else {
                    return None;
                };
                Some(upgrade_value_knots(dc))
            }

            _ => None,
        }
    }

    pub fn try_target(&self) -> Option<Rc<Computation>> {
        match self {
            Computation::RecursiveKnot { group, index, .. } => {
                let g = group.upgrade()?;
                let entries = g.entries.borrow();
                let MutualEntrySlot::Computation {
                    target: Some(t), ..
                } = entries.get(*index)?
                else {
                    return None;
                };
                Some(t.clone())
            }

            _ => None,
        }
    }

    pub fn origin(&self) -> OriginId {
        match self {
            Computation::UserLambda { origin, .. }
            | Computation::PredicateLambda { origin, .. }
            | Computation::Native { origin, .. } => *origin,
            Computation::Ffi(ffi) => ffi.origin,
            Computation::RecursiveKnot { key, .. } => key.group_origin,
        }
    }

    pub fn try_param_space(&self) -> Option<Rc<Shape>> {
        match self {
            Computation::UserLambda { param_space, .. }
            | Computation::PredicateLambda { param_space, .. }
            | Computation::Native { param_space, .. } => Some(upgrade_shape_knots(param_space)),
            Computation::Ffi(ffi) => Some(ffi.param_space.clone()),
            Computation::RecursiveKnot { .. } => {
                self.try_target().and_then(|t| t.try_param_space())
            }
        }
    }

    pub fn try_param_defaults(&self) -> Option<Rc<Record>> {
        match self {
            Computation::UserLambda { param_defaults, .. }
            | Computation::Native { param_defaults, .. } => {
                Some(upgrade_record_knots(param_defaults))
            }
            Computation::PredicateLambda { .. } | Computation::Ffi(_) => {
                Some(Rc::new(Record::empty()))
            }
            Computation::RecursiveKnot { .. } => {
                self.try_target().and_then(|t| t.try_param_defaults())
            }
        }
    }

    pub fn try_param_order(&self) -> Option<Vec<String>> {
        match self {
            Computation::UserLambda { param_order, .. }
            | Computation::Native { param_order, .. } => Some(param_order.clone()),
            Computation::Ffi(ffi) => Some(ffi.param_order.clone()),
            Computation::PredicateLambda { .. } => Some(Vec::new()),
            Computation::RecursiveKnot { .. } => {
                self.try_target().and_then(|t| t.try_param_order())
            }
        }
    }

    pub fn result_constraint(&self) -> Option<ResultConstraint> {
        match self {
            Computation::UserLambda {
                result_constraint, ..
            } => result_constraint.clone(),
            Computation::Ffi(ffi) => ffi
                .result_constraint
                .clone()
                .map(ResultConstraint::Fixed),
            Computation::PredicateLambda { .. } | Computation::Native { .. } => None,
            Computation::RecursiveKnot { .. } => {
                self.try_target().and_then(|t| t.result_constraint())
            }
        }
    }
}

/// Upgrades any `GroupRef::Weak` handles reachable from `val` (without recursing into
/// `MutualGroup` bodies) into `GroupRef::Strong` handles so values escaping a `mutual`
/// group keep their owning group alive. Allocates nothing when no weak handles are present.
pub fn upgrade_value_knots(val: &Value) -> Value {
    try_upgrade_value(val).unwrap_or_else(|| val.clone())
}

pub fn upgrade_shape_knots(shape: &Rc<Shape>) -> Rc<Shape> {
    try_upgrade_shape(shape).unwrap_or_else(|| shape.clone())
}

pub fn upgrade_record_knots(rec: &Rc<Record>) -> Rc<Record> {
    try_upgrade_record(rec).unwrap_or_else(|| rec.clone())
}

fn try_upgrade_recursive_key(key: &RecursiveKey) -> Option<RecursiveKey> {
    let mut changed = false;
    let mut out = Vec::with_capacity(key.captures.len());
    for (k, v) in key.captures.iter() {
        if let Some(uv) = try_upgrade_value(v) {
            changed = true;
            out.push((k.clone(), uv));
        } else {
            out.push((k.clone(), v.clone()));
        }
    }
    changed.then(|| RecursiveKey {
        group_origin: key.group_origin,
        field: key.field.clone(),
        captures: Rc::new(out),
    })
}

fn try_upgrade_struct_def(def: &Rc<StructDef>) -> Option<Rc<StructDef>> {
    match def.as_ref() {
        StructDef::Standard {
            origin,
            shape,
            defaults,
            param_order,
        } => {
            let us = try_upgrade_shape(shape);
            let ud = try_upgrade_record(defaults);
            if us.is_none() && ud.is_none() {
                return None;
            }
            Some(Rc::new(StructDef::Standard {
                origin: *origin,
                shape: us.unwrap_or_else(|| shape.clone()),
                defaults: ud.unwrap_or_else(|| defaults.clone()),
                param_order: param_order.clone(),
            }))
        }

        StructDef::Recursive { key, group, index } => {
            let uk = try_upgrade_recursive_key(key);
            let ug = if group.is_weak() {
                group.to_strong()
            } else {
                None
            };
            if uk.is_none() && ug.is_none() {
                return None;
            }
            Some(Rc::new(StructDef::Recursive {
                key: uk.unwrap_or_else(|| key.clone()),
                group: ug.unwrap_or_else(|| group.clone()),
                index: *index,
            }))
        }
    }
}

fn try_upgrade_record(rec: &Rc<Record>) -> Option<Rc<Record>> {
    let mut changed = false;
    let mut out = BTreeMap::new();
    for (k, v) in &rec.0 {
        if let Some(uv) = try_upgrade_value(v) {
            changed = true;
            out.insert(k.clone(), uv);
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    changed.then(|| Rc::new(Record(out)))
}

fn try_upgrade_shape(shape: &Rc<Shape>) -> Option<Rc<Shape>> {
    let mut changed = false;
    let mut fields = BTreeMap::new();
    for (k, v) in &shape.fields {
        if let Some(uv) = try_upgrade_value(v) {
            changed = true;
            fields.insert(k.clone(), uv);
        } else {
            fields.insert(k.clone(), v.clone());
        }
    }
    let pred = match &shape.predicate {
        Some(p) => {
            if let Some(up) = try_upgrade_computation(p) {
                changed = true;
                Some(up)
            } else {
                Some(p.clone())
            }
        }

        None => None,
    };
    changed.then(|| {
        Rc::new(Shape {
            fields,
            predicate: pred,
        })
    })
}

fn try_upgrade_captures(caps: &[(String, Value)]) -> Option<Vec<(String, Value)>> {
    let mut changed = false;
    let mut out = Vec::with_capacity(caps.len());
    for (k, v) in caps {
        if let Some(uv) = try_upgrade_value(v) {
            changed = true;
            out.push((k.clone(), uv));
        } else {
            out.push((k.clone(), v.clone()));
        }
    }
    changed.then_some(out)
}

fn try_upgrade_computation(comp: &Rc<Computation>) -> Option<Rc<Computation>> {
    match comp.as_ref() {
        Computation::RecursiveKnot { key, group, index } => {
            let uk = try_upgrade_recursive_key(key);
            let ug = if group.is_weak() {
                group.to_strong()
            } else {
                None
            };
            if uk.is_none() && ug.is_none() {
                return None;
            }
            Some(Rc::new(Computation::RecursiveKnot {
                key: uk.unwrap_or_else(|| key.clone()),
                group: ug.unwrap_or_else(|| group.clone()),
                index: *index,
            }))
        }

        Computation::UserLambda {
            origin,
            param_space,
            param_defaults,
            param_order,
            param_names,
            captures,
            lexical_finals,
            result_constraint,
            body,
        } => {
            let ups = try_upgrade_shape(param_space);
            let upd = try_upgrade_record(param_defaults);
            let ucaps = try_upgrade_captures(captures);
            let urc = result_constraint.as_ref().and_then(try_upgrade_result);
            if ups.is_none() && upd.is_none() && ucaps.is_none() && urc.is_none() {
                return None;
            }
            Some(Rc::new(Computation::UserLambda {
                origin: *origin,
                param_space: ups.unwrap_or_else(|| param_space.clone()),
                param_defaults: upd.unwrap_or_else(|| param_defaults.clone()),
                param_order: param_order.clone(),
                param_names: param_names.clone(),
                captures: ucaps.unwrap_or_else(|| captures.clone()),
                lexical_finals: lexical_finals.clone(),
                result_constraint: urc.or_else(|| result_constraint.clone()),
                body: body.clone(),
            }))
        }

        Computation::PredicateLambda {
            origin,
            param_space,
            captures,
            lexical_finals,
            expr,
        } => {
            let ups = try_upgrade_shape(param_space);
            let ucaps = try_upgrade_captures(captures);
            if ups.is_none() && ucaps.is_none() {
                return None;
            }
            Some(Rc::new(Computation::PredicateLambda {
                origin: *origin,
                param_space: ups.unwrap_or_else(|| param_space.clone()),
                captures: ucaps.unwrap_or_else(|| captures.clone()),
                lexical_finals: lexical_finals.clone(),
                expr: expr.clone(),
            }))
        }

        Computation::Native {
            id,
            origin,
            param_space,
            param_defaults,
            param_order,
            captures,
        } => {
            let ups = try_upgrade_shape(param_space);
            let upd = try_upgrade_record(param_defaults);
            let mut caps_changed = false;
            let mut new_caps = Vec::with_capacity(captures.len());
            for v in captures {
                if let Some(uv) = try_upgrade_value(v) {
                    caps_changed = true;
                    new_caps.push(uv);
                } else {
                    new_caps.push(v.clone());
                }
            }
            if ups.is_none() && upd.is_none() && !caps_changed {
                return None;
            }
            Some(Rc::new(Computation::Native {
                id: *id,
                origin: *origin,
                param_space: ups.unwrap_or_else(|| param_space.clone()),
                param_defaults: upd.unwrap_or_else(|| param_defaults.clone()),
                param_order: param_order.clone(),
                captures: new_caps,
            }))
        }

        Computation::Ffi(_) => None,
    }
}

fn try_upgrade_slice(items: &[Value]) -> Option<Rc<[Value]>> {
    let mut changed = false;
    let mut out = Vec::with_capacity(items.len());
    for v in items {
        if let Some(uv) = try_upgrade_value(v) {
            changed = true;
            out.push(uv);
        } else {
            out.push(v.clone());
        }
    }
    changed.then(|| Rc::from(out))
}

fn try_upgrade_result(result: &ResultConstraint) -> Option<ResultConstraint> {
    match result {
        ResultConstraint::Fixed(set) => try_upgrade_value(set).map(ResultConstraint::Fixed),
        ResultConstraint::Dependent(dependent) => try_upgrade_computation(&dependent.computation)
            .map(crate::model::DependentResult::new)
            .map(ResultConstraint::Dependent),
    }
}

pub(super) fn try_upgrade_value(val: &Value) -> Option<Value> {
    match val {
        Value::Bool(_)
        | Value::Int(_)
        | Value::Char(_)
        | Value::String(_)
        | Value::EnumValue(_)
        | Value::FiniteValue(_)
        | Value::Origin(_)
        | Value::LabelSet(_)
        | Value::UniversalSet => None,
        Value::Nature(Nature::Struct(def)) => {
            try_upgrade_struct_def(def).map(|d| Value::Nature(Nature::Struct(d)))
        }
        Value::Nature(_) => None,
        Value::Record(r) => try_upgrade_record(r).map(Value::Record),
        Value::EnumerationCursor(cursor) => cursor.upgrade_knots().map(Value::EnumerationCursor),
        Value::Seq(items) => try_upgrade_slice(items).map(Value::Seq),
        Value::StructValue(sv) => {
            let udef = try_upgrade_struct_def(&sv.def);
            let mut changed = udef.is_some();
            let mut members = BTreeMap::new();
            for (k, v) in &sv.members {
                if let Some(uv) = try_upgrade_value(v) {
                    changed = true;
                    members.insert(k.clone(), uv);
                } else {
                    members.insert(k.clone(), v.clone());
                }
            }
            changed.then(|| {
                Value::StructValue(Rc::new(StructValue {
                    def: udef.unwrap_or_else(|| sv.def.clone()),
                    members,
                }))
            })
        }

        Value::Trait(tr) => try_upgrade_computation(&tr.factory).map(|f| {
            Value::Trait(Rc::new(Trait {
                origin: tr.origin,
                factory: f,
            }))
        }),
        Value::TraitDispatcher(tr, field) => try_upgrade_computation(&tr.factory).map(|factory| {
            Value::TraitDispatcher(
                Rc::new(Trait {
                    origin: tr.origin,
                    factory,
                }),
                field.clone(),
            )
        }),
        Value::Computation(c) => try_upgrade_computation(c).map(Value::Computation),
        Value::EnumeratedSet(es) => {
            let mut changed = false;
            let mut out = Vec::with_capacity(es.0.len());
            for v in &es.0 {
                if let Some(uv) = try_upgrade_value(v) {
                    changed = true;
                    out.push(uv);
                } else {
                    out.push(v.clone());
                }
            }
            changed.then(|| Value::EnumeratedSet(Rc::new(EnumeratedSet(out))))
        }

        Value::Shape(sh) => try_upgrade_shape(sh).map(Value::Shape),
        Value::TupleShape(ts) => {
            let mut changed = false;
            let mut out = Vec::with_capacity(ts.0.len());
            for v in &ts.0 {
                if let Some(uv) = try_upgrade_value(v) {
                    changed = true;
                    out.push(uv);
                } else {
                    out.push(v.clone());
                }
            }
            changed.then(|| Value::TupleShape(Rc::new(TupleShape(out))))
        }

        Value::SeqOfSet(sos) => {
            try_upgrade_value(&sos.0).map(|u| Value::SeqOfSet(Rc::new(SeqOfSet(u))))
        }
        Value::ParamSpace(ps) => {
            let us = try_upgrade_shape(&ps.shape);
            let ud = try_upgrade_record(&ps.defaults);
            if us.is_none() && ud.is_none() {
                return None;
            }
            Some(Value::ParamSpace(Rc::new(ParamSpace {
                shape: us.unwrap_or_else(|| ps.shape.clone()),
                order: ps.order.clone(),
                defaults: ud.unwrap_or_else(|| ps.defaults.clone()),
            })))
        }
        Value::Signature(sig) => {
            let ui = try_upgrade_shape(&sig.input);
            let ur = sig.result.as_ref().and_then(try_upgrade_result);
            if ui.is_none() && ur.is_none() {
                return None;
            }
            Some(Value::Signature(Rc::new(Signature {
                input: ui.unwrap_or_else(|| sig.input.clone()),
                param_order: sig.param_order.clone(),
                result: ur.or_else(|| sig.result.clone()),
            })))
        }

        Value::PredicateSet(ps) => try_upgrade_shape(&ps.shape)
            .map(|s| Value::PredicateSet(Rc::new(PredicateSet { shape: s }))),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => {
                let ua = try_upgrade_value(a);
                let ub = try_upgrade_value(b);
                if ua.is_none() && ub.is_none() {
                    return None;
                }
                Some(Value::ComposedSet(Rc::new(ComposedSet::Union(
                    ua.unwrap_or_else(|| a.clone()),
                    ub.unwrap_or_else(|| b.clone()),
                ))))
            }

            ComposedSet::Intersection(a, b) => {
                let ua = try_upgrade_value(a);
                let ub = try_upgrade_value(b);
                if ua.is_none() && ub.is_none() {
                    return None;
                }
                Some(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    ua.unwrap_or_else(|| a.clone()),
                    ub.unwrap_or_else(|| b.clone()),
                ))))
            }

            ComposedSet::Complement(a) => try_upgrade_value(a)
                .map(|ua| Value::ComposedSet(Rc::new(ComposedSet::Complement(ua)))),
        },
        Value::RangeSet(rs) => {
            let ul = rs.lower.as_ref().and_then(|b| {
                try_upgrade_value(&b.value).map(|v| RangeBound {
                    value: v,
                    inclusive: b.inclusive,
                })
            });
            let uu = rs.upper.as_ref().and_then(|b| {
                try_upgrade_value(&b.value).map(|v| RangeBound {
                    value: v,
                    inclusive: b.inclusive,
                })
            });
            if ul.is_none() && uu.is_none() {
                return None;
            }
            Some(Value::RangeSet(Rc::new(RangeSet {
                lower: ul.or_else(|| rs.lower.clone()),
                upper: uu.or_else(|| rs.upper.clone()),
            })))
        }

        Value::StructInputSet(sis) => try_upgrade_struct_def(&sis.0)
            .map(|d| Value::StructInputSet(Rc::new(StructInputSet(d)))),
        Value::DerefSet(ds) => {
            try_upgrade_value(&ds.0).map(|v| Value::DerefSet(Rc::new(DerefSet(v))))
        }
        Value::RecursiveSet(rs) => {
            let uk = try_upgrade_recursive_key(&rs.key);
            let ug = if rs.group.is_weak() {
                rs.group.to_strong()
            } else {
                None
            };
            if uk.is_none() && ug.is_none() {
                return None;
            }
            Some(Value::RecursiveSet(Rc::new(RecursiveSet {
                key: uk.unwrap_or_else(|| rs.key.clone()),
                group: ug.unwrap_or_else(|| rs.group.clone()),
                index: rs.index,
            })))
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
    Seq(Rc<[Value]>),
    EnumerationCursor(Rc<crate::model::EnumerationCursor>),
    StructValue(Rc<StructValue>),
    EnumValue(Rc<EnumValue>),
    FiniteValue(Rc<FiniteValue>),
    Nature(Nature),
    Trait(Rc<Trait>),
    TraitDispatcher(Rc<Trait>, Rc<str>),
    Computation(Rc<Computation>),
    Origin(OriginId),
    EnumeratedSet(Rc<EnumeratedSet>),
    Shape(Rc<Shape>),
    TupleShape(Rc<TupleShape>),
    SeqOfSet(Rc<SeqOfSet>),
    ParamSpace(Rc<ParamSpace>),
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
            Value::Seq(_) => Nature::Seq,
            Value::EnumerationCursor(_) => Nature::EnumerationCursor,
            Value::StructValue(s) => Nature::Struct(s.def.clone()),
            Value::EnumValue(e) => Nature::Enum(e.def.clone()),
            Value::FiniteValue(f) => Nature::Finite(f.nature.clone()),
            Value::Nature(_) => Nature::Nature,
            Value::Trait(_) => Nature::Trait,
            Value::TraitDispatcher(..) => Nature::TraitDispatcher,
            Value::Computation(_) => Nature::Computation,
            Value::Origin(_) => Nature::Origin,
            Value::EnumeratedSet(_) => Nature::EnumeratedSet,
            Value::Shape(_) => Nature::Shape,
            Value::TupleShape(_) => Nature::TupleShape,
            Value::SeqOfSet(_) => Nature::SeqOfSet,
            Value::ParamSpace(_) => Nature::ParamSpace,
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

            Value::EnumerationCursor(_) => write!(f, "<enumeration cursor>"),
            Value::Seq(items) => {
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
            Value::TraitDispatcher(t, field) => write!(f, "<trait@{}.{field}>", t.origin),
            Value::Computation(c) => match c.as_ref() {
                Computation::Native { id, .. } => write!(f, "<native {}>", id.name()),
                Computation::Ffi(ffi) => write!(f, "<ffi {}::{}>", ffi.manifest_id, ffi.name),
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
                write!(f, "has {{")?;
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
                write!(f, "has [")?;
                for (idx, c) in ts.0.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{c}")?;
                }
                write!(f, "]")
            }

            Value::SeqOfSet(sos) => write!(f, "_seq_of({})", sos.0),
            Value::ParamSpace(ps) => {
                write!(f, "(")?;
                for (idx, (k, v)) in ps.shape.fields.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    if ps.order.iter().any(|p| p == k) {
                        write!(f, "pos ")?;
                    }
                    write!(f, "{k}: {v}")?;
                    if let Some(d) = ps.defaults.0.get(k) {
                        write!(f, " = {d}")?;
                    }
                }
                if ps.shape.predicate.is_some() {
                    write!(f, " | <pred>")?;
                }
                write!(f, ")")
            }
            Value::Signature(sig) => {
                if sig.result.is_none() {
                    write!(f, "fn(")?;
                }
                write!(f, "(")?;
                for (idx, (k, v)) in sig.input.fields.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    if sig.param_order.iter().any(|p| p == k) {
                        write!(f, "pos ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                if sig.input.predicate.is_some() {
                    write!(f, " | <pred>")?;
                }
                write!(f, ")")?;
                match &sig.result {
                    Some(ResultConstraint::Fixed(set)) => write!(f, " -> {set}"),
                    Some(ResultConstraint::Dependent(result)) => {
                        write!(f, " -> <result@{}>", result.computation.origin())
                    }
                    None => write!(f, ")"),
                }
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
