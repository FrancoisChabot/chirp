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
    /// A reachable `TraitDispatch` could not be statically resolved and verified.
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
    let (tid, cap_constraints, eff_args) =
        prepare_entry(store, name, entry_val, arg_constraints)?;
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
    let (tid, cap_constraints, eff_args) =
        prepare_entry(store, name, entry_val, arg_constraints)?;

    // Snapshot-freeze: clone the live registry, freeze the working copy, and always restore
    // the live open registry before returning!
    let revision = eval.registry.revision();
    let saved_registry = eval.registry.clone();
    eval.registry.freeze();

    let entry = get_or_specialize(
        store,
        eval,
        tid,
        cap_constraints,
        eff_args,
        RegistryMode::FrozenSnapshot { revision },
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
            for instruction in &bb.insts {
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
                    Op::TraitDispatch { .. } => {
                        violations.push(StaticViolation {
                            instance: iid,
                            instance_name: inst.name.clone(),
                            span: instruction.span,
                            kind: StaticViolationKind::UnresolvedTraitDispatch,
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
