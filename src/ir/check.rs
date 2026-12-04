use std::collections::{HashSet, VecDeque};

use crate::diag::Span;
use crate::eval::Evaluator;
use crate::ir::lower::{LowerError, Lowerer};
use crate::ir::refine::{compute_rpo, singleton};
use crate::ir::specialize::get_or_specialize;
use crate::ir::types::{InstanceId, Op, RegistryMode};
use crate::ir::IrStore;
use crate::model::{Computation, Value};

/// Classification of a remaining Static Chirp verification failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaticViolationKind {
    /// A reachable error-raising `Guard*` instruction was not discharged by refinement.
    UndischargedGuard(&'static str),
    /// A reachable `TrapError` (e.g., non-exhaustive match, disjoint nature, div-by-zero,
    /// provably false `_promise(false)`) was reached.
    ProvableTrapError(String),
    /// A reachable `DynamicCall` could not be statically resolved and verified.
    UnresolvedDynamicCall,
    /// A reachable protocol/trait operation could not be statically resolved and verified.
    UnresolvedTraitDispatch,
}

/// A single Static Chirp error-freedom violation located in a reachable [`Instance`].
#[derive(Debug, Clone)]
pub struct StaticViolation {
    pub instance: InstanceId,
    pub instance_name: String,
    pub span: Option<Span>,
    pub kind: StaticViolationKind,
}

impl std::fmt::Display for StaticViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kind {
            StaticViolationKind::UndischargedGuard(g) => {
                write!(f, "[{}] undischarged guard `{g}`", self.instance_name)
            }
            StaticViolationKind::ProvableTrapError(msg) => {
                write!(f, "[{}] provable error: {msg}", self.instance_name)
            }
            StaticViolationKind::UnresolvedDynamicCall => {
                write!(
                    f,
                    "[{}] unresolved dynamic call cannot be proved error-free",
                    self.instance_name
                )
            }
            StaticViolationKind::UnresolvedTraitDispatch => {
                write!(
                    f,
                    "[{}] unresolved trait dispatch cannot be proved error-free",
                    self.instance_name
                )
            }
        }
    }
}

/// Outcome of snapshot-frozen Static Chirp compilation & verification.
#[derive(Debug, Clone)]
pub struct StaticCheckReport {
    pub entry: InstanceId,
    pub reachable_instances: Vec<InstanceId>,
    pub violations: Vec<StaticViolation>,
}

impl StaticCheckReport {
    /// True iff every reachable `InstanceId` satisfies Static Chirp's error-freedom criterion:
    /// zero reachable error-raising guards, zero reachable `TrapError`s, and zero unresolved
    /// dynamic/trait calls.
    pub fn is_error_free(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Refines a staged Chirp function (`Value::Computation(UserLambda)`) in live Dynamic Chirp
/// `Open` mode, using either caller-supplied `arg_constraints` or the lambda's declared
/// parameter constraints.
pub fn refine_open(
    store: &mut IrStore,
    eval: &mut Evaluator,
    name: impl Into<String>,
    entry_val: &Value,
    arg_constraints: Option<Vec<Value>>,
) -> Result<InstanceId, LowerError> {
    let (tid, cap_constraints, eff_args) = prepare_entry(store, name, entry_val, arg_constraints)?;
    let mode = RegistryMode::Open {
        revision: eval.registry.revision(),
    };
    Ok(get_or_specialize(
        store,
        eval,
        tid,
        cap_constraints,
        eff_args,
        mode,
    ))
}

/// Snapshot-freezes the current `TraitRegistry` (leaving the live `Evaluator` open afterward!),
/// lowers and refines `entry_val` and its reachable call graph under `RegistryMode::FrozenSnapshot`,
/// and checks Static Chirp's error-freedom criterion across all reachable instances.
pub fn compile_snapshot(
    store: &mut IrStore,
    eval: &mut Evaluator,
    name: impl Into<String>,
    entry_val: &Value,
    arg_constraints: Option<Vec<Value>>,
) -> Result<StaticCheckReport, LowerError> {
    let (tid, cap_constraints, eff_args) = prepare_entry(store, name, entry_val, arg_constraints)?;

    // Snapshot-freeze: clone the live registry, freeze the working copy, and always restore
    // the live open registry before returning!
    let revision = eval.registry.revision();
    let env_revision = eval.env.env_revision();
    let saved_registry = eval.registry.clone();
    eval.registry.freeze();

    let entry = get_or_specialize(
        store,
        eval,
        tid,
        cap_constraints,
        eff_args,
        RegistryMode::FrozenSnapshot {
            revision,
            env_revision,
        },
    );

    // Restore live staging registry so further staging / `impl`s remain allowed.
    eval.registry = saved_registry;

    Ok(verify_reachable_instances(store, entry))
}

fn prepare_entry(
    store: &mut IrStore,
    name: impl Into<String>,
    entry_val: &Value,
    arg_constraints: Option<Vec<Value>>,
) -> Result<(crate::ir::TemplateId, Vec<Value>, Vec<Value>), LowerError> {
    let Value::Computation(comp) = entry_val else {
        return Err(LowerError::new(
            format!("expected a computation, got {}", entry_val.nature()),
            None,
        ));
    };
    let resolved = match comp.as_ref() {
        Computation::RecursiveKnot { .. } => comp
            .try_target()
            .ok_or_else(|| LowerError::new("unresolved recursive computation", None))?,
        _ => comp.clone(),
    };
    let Computation::UserLambda {
        param_space,
        param_names,
        captures,
        ..
    } = resolved.as_ref()
    else {
        return Err(LowerError::new(
            "entry computation must be a UserLambda",
            None,
        ));
    };

    let tid = Lowerer::lower_user_lambda(store, name, &resolved)?;
    let cap_constraints: Vec<Value> = captures.iter().map(|(_, v)| singleton(v.clone())).collect();
    let eff_args = match arg_constraints {
        Some(args) => {
            if args.len() != param_names.len() {
                return Err(LowerError::new(
                    format!(
                        "entry argument constraint count mismatch: expected {}, got {}",
                        param_names.len(),
                        args.len()
                    ),
                    None,
                ));
            }
            args
        }
        None => param_names
            .iter()
            .map(|p| {
                param_space
                    .fields
                    .get(p)
                    .cloned()
                    .unwrap_or(Value::UniversalSet)
            })
            .collect(),
    };

    Ok((tid, cap_constraints, eff_args))
}

/// Traverses all `InstanceId`s reachable from `entry` via `DirectCall` and checks every
/// reachable basic block for undischarged error guards, `TrapError`s, or unresolved calls.
pub fn verify_reachable_instances(store: &IrStore, entry: InstanceId) -> StaticCheckReport {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut reachable_instances = Vec::new();
    let mut violations = Vec::new();

    visited.insert(entry);
    queue.push_back(entry);

    while let Some(iid) = queue.pop_front() {
        reachable_instances.push(iid);
        let inst = store.instance(iid);
        let rpo = compute_rpo(&inst.blocks);

        for bb_id in rpo {
            let bb = &inst.blocks[bb_id.0 as usize];
            for (inst_idx, instruction) in bb.insts.iter().enumerate() {
                let flow_ok = inst.flow_verified_insts.contains(&(bb_id, inst_idx));
                match &instruction.op {
                    Op::Guard(g) if g.can_raise_error() => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard(g.kind_name()),
                        });
                    }
                    Op::TrapError { message } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::ProvableTrapError(message.clone()),
                        });
                    }
                    Op::DynamicCall { .. } | Op::SpreadCall { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedDynamicCall,
                        });
                    }
                    Op::EnumStart { .. }
                    | Op::EnumLive { .. }
                    | Op::EnumRead { .. }
                    | Op::EnumNext { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedTraitDispatch,
                        });
                    }
                    Op::Unary {
                        op: crate::syntax::ast::UnaryOp::Deref,
                        ..
                    } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedTraitDispatch,
                        });
                    }
                    Op::Binary {
                        op:
                            crate::syntax::ast::BinaryOp::Lt
                            | crate::syntax::ast::BinaryOp::Le
                            | crate::syntax::ast::BinaryOp::Gt
                            | crate::syntax::ast::BinaryOp::Ge,
                        left,
                        right,
                    } if !flow_ok
                        && !matches!(
                            (
                                crate::ir::refine::single_nature_of(inst.constraint_of(*left)),
                                crate::ir::refine::single_nature_of(inst.constraint_of(*right)),
                            ),
                            (
                                Some(crate::model::Nature::Int),
                                Some(crate::model::Nature::Int)
                            ) | (
                                Some(crate::model::Nature::Char),
                                Some(crate::model::Nature::Char)
                            ) | (
                                Some(crate::model::Nature::String),
                                Some(crate::model::Nature::String)
                            )
                        ) =>
                    {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedTraitDispatch,
                        });
                    }
                    Op::Binary {
                        op: crate::syntax::ast::BinaryOp::In | crate::syntax::ast::BinaryOp::NotIn,
                        right,
                        ..
                    } if !flow_ok
                        && !is_pure_builtin_set_val(
                            inst.constraint_of(*right),
                            inst.key.registry_mode.is_frozen(),
                        ) =>
                    {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedTraitDispatch,
                        });
                    }
                    Op::LoadGlobal(_) => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard("LoadGlobal"),
                        });
                    }
                    Op::CheckDecl { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard("CheckDecl"),
                        });
                    }
                    Op::CheckLabel { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard("CheckLabel"),
                        });
                    }
                    Op::MakeEnum { .. }
                    | Op::MakeShape { .. }
                    | Op::MakeStruct { .. }
                    | Op::MakeParamSpace { .. }
                    | Op::MakeSignature { .. }
                    | Op::MakePredicateSet { .. }
                    | Op::MakeTrait { .. }
                    | Op::MakeMutual { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard("DynamicDefinition"),
                        });
                    }
                    Op::ImplTrait { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::ProvableTrapError(
                                "cannot implement trait on frozen registry".to_string(),
                            ),
                        });
                    }
                    Op::Unary {
                        op: crate::syntax::ast::UnaryOp::Neg,
                        operand,
                    } if !flow_ok
                        && !matches!(
                            crate::ir::refine::single_nature_of(inst.constraint_of(*operand)),
                            Some(crate::model::Nature::Int)
                        ) =>
                    {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedTraitDispatch,
                        });
                    }
                    Op::UpdateRecord { base, overrides } => {
                        let mut seen = HashSet::with_capacity(overrides.len());
                        let has_dup = overrides.iter().any(|(k, _)| !seen.insert(k.as_str()));
                        let is_valid_base =
                            flow_ok || is_record_or_struct_constraint(inst.constraint_of(*base));
                        if has_dup {
                            violations.push(StaticViolation {
                                instance: iid,
                                instance_name: inst.name.clone(),
                                span: instruction.span,
                                kind: StaticViolationKind::ProvableTrapError(
                                    "duplicate field in record update".to_string(),
                                ),
                            });
                        } else if !is_valid_base {
                            violations.push(StaticViolation {
                                instance: iid,
                                instance_name: inst.name.clone(),
                                span: instruction.span,
                                kind: StaticViolationKind::UndischargedGuard("UpdateRecord"),
                            });
                        }
                    }
                    Op::SetField { base, .. }
                        if !flow_ok
                            && !matches!(
                                crate::ir::refine::single_nature_of(inst.constraint_of(*base)),
                                Some(crate::model::Nature::Record)
                            ) =>
                    {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard("SetField"),
                        });
                    }
                    Op::NativeCall { id, .. } if !is_error_free_native(*id) => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard(id.name()),
                        });
                    }
                    Op::DefineGlobal { .. }
                    | Op::StoreGlobal { .. }
                    | Op::CheckGlobalMut { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UndischargedGuard("GlobalMutation"),
                        });
                    }
                    Op::DirectCall {
                        instance: callee_id,
                        ..
                    } if visited.insert(*callee_id) => {
                        queue.push_back(*callee_id);
                    }
                    _ => {}
                }
            }
        }
    }

    StaticCheckReport {
        entry,
        reachable_instances,
        violations,
    }
}

pub(crate) fn is_pure_builtin_set_val(constraint: &Value, allow_traits: bool) -> bool {
    let Some(set_val) = crate::ir::refine::as_singleton(constraint) else {
        return false;
    };
    is_pure_builtin_set_value(set_val, allow_traits)
}

fn is_pure_builtin_set_value(v: &Value, allow_traits: bool) -> bool {
    match v {
        Value::Nature(_) | Value::UniversalSet | Value::EnumeratedSet(_) | Value::LabelSet(_) => {
            true
        }
        Value::Trait(_) => allow_traits,
        Value::RangeSet(rs) => matches!(
            rs.bound_nature(),
            crate::model::Nature::Int | crate::model::Nature::Char | crate::model::Nature::String
        ),
        Value::SeqOfSet(ss) => is_pure_builtin_set_value(&ss.0, allow_traits),
        Value::TupleShape(ts) => {
            ts.0.iter()
                .all(|elem| is_pure_builtin_set_value(elem, allow_traits))
        }
        Value::Shape(sh) => {
            sh.predicate.is_none()
                && sh
                    .fields
                    .values()
                    .all(|field| is_pure_builtin_set_value(field, allow_traits))
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            crate::model::ComposedSet::Union(a, b)
            | crate::model::ComposedSet::Intersection(a, b) => {
                is_pure_builtin_set_value(a, allow_traits)
                    && is_pure_builtin_set_value(b, allow_traits)
            }
            crate::model::ComposedSet::Complement(s) => is_pure_builtin_set_value(s, allow_traits),
        },
        _ => false,
    }
}

pub(crate) fn is_record_or_struct_constraint(set: &Value) -> bool {
    match set {
        Value::Nature(crate::model::Nature::Record | crate::model::Nature::Struct(_))
        | Value::Shape(_) => true,
        Value::PredicateSet(ps) => is_record_or_struct_constraint(ps.domain()),
        Value::EnumeratedSet(es) => {
            !es.0.is_empty()
                && es
                    .0
                    .iter()
                    .all(|v| matches!(v, Value::Record(_) | Value::StructValue(_)))
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            crate::model::ComposedSet::Intersection(a, b) => {
                is_record_or_struct_constraint(a) || is_record_or_struct_constraint(b)
            }
            crate::model::ComposedSet::Union(a, b) => {
                is_record_or_struct_constraint(a) && is_record_or_struct_constraint(b)
            }
            crate::model::ComposedSet::Complement(_) => false,
        },
        _ => false,
    }
}

/// Returns true iff the native intrinsic is guaranteed not to raise a Chirp **error**
/// (and not to mutate a frozen trait registry) once its parameter constraints are satisfied.
fn is_error_free_native(id: crate::model::NativeId) -> bool {
    use crate::model::NativeId;
    matches!(
        id,
        NativeId::ValuesSame
            | NativeId::NaturesNatureOf
            | NativeId::NaturesNatureKind
            | NativeId::TraitsImplements
            | NativeId::ComputeIsPure
            | NativeId::ComputeIsTerminating
            | NativeId::ComputeIsPredicate
            | NativeId::ComputeIsRangeProducer
            | NativeId::SetsIsSet
            | NativeId::MathIntLe
            | NativeId::MathCharLe
            | NativeId::MathStringLe
            | NativeId::MathIntAdd
            | NativeId::MathIntSub
            | NativeId::MathIntMul
            | NativeId::MathIntNeg
            | NativeId::StrLen
            | NativeId::StrCanIndex
            | NativeId::StrConcat
            | NativeId::StrFromChars
            | NativeId::StrDisplay
            | NativeId::SeqCanIndex
            | NativeId::SeqLen
            | NativeId::SeqOf
            | NativeId::SeqPush
            | NativeId::SeqConcat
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
            | NativeId::RecordsWith
            | NativeId::ShapesFields
            | NativeId::ParamsStripDefaults
            | NativeId::TraitCanIndex
            | NativeId::IoPrint
            | NativeId::IoWrite
            | NativeId::IoEprint
            | NativeId::IoEwrite
            | NativeId::IoInput
            | NativeId::IoReadStdin
            | NativeId::SysArgs
            | NativeId::SysExit
            | NativeId::SysProgramFile
    )
}
