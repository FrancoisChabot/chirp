use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use crate::eval::{sets, Evaluator};
use crate::ir::types::{
    BasicBlock, BlockId, GuardOp, Inst, InstanceId, InstanceSummary, IrResultClause, Op,
    RefineStats, RegistryMode, Terminator, ValId,
};
use crate::ir::IrStore;
use crate::model::set::DerefSet;
use crate::model::{
    same, same_nature, ChirpInt, ComposedSet, Computation, EnumeratedSet, LabelSet, NativeId,
    Nature, RangeKind, RangeSet, Record, ResultConstraint, Shape, TupleShape, Value,
};
use crate::syntax::ast::{BinaryOp, UnaryOp};

/// Integer interval abstraction for range propagation & branch narrowing.
#[derive(Debug, Clone)]
enum IntInterval {
    Empty,
    Range {
        lo: Option<ChirpInt>,
        hi: Option<ChirpInt>,
    },
    NotInt,
}

impl IntInterval {
    fn from_set(set: &Value) -> Self {
        match set {
            Value::Nature(Nature::Int) => IntInterval::Range { lo: None, hi: None },
            Value::PredicateSet(ps) => Self::from_set(ps.domain()),
            Value::EnumeratedSet(es) => {
                if es.0.is_empty() {
                    return IntInterval::Empty;
                }
                let mut lo: Option<ChirpInt> = None;
                let mut hi: Option<ChirpInt> = None;
                for item in &es.0 {
                    let Value::Int(i) = item else {
                        return IntInterval::NotInt;
                    };
                    lo = Some(match lo {
                        None => i.clone(),
                        Some(m) => m.min(i.clone()),
                    });
                    hi = Some(match hi {
                        None => i.clone(),
                        Some(m) => m.max(i.clone()),
                    });
                }
                IntInterval::Range { lo, hi }
            }
            Value::RangeSet(rs) => {
                if !matches!(rs.bound_nature(), Nature::Int) {
                    return IntInterval::NotInt;
                }
                let one = ChirpInt::from_i64(1);
                let lo = rs.lower.as_ref().and_then(|b| match &b.value {
                    Value::Int(i) => Some(if b.inclusive { i.clone() } else { i.add(&one) }),
                    _ => None,
                });
                let hi = rs.upper.as_ref().and_then(|b| match &b.value {
                    Value::Int(i) => Some(if b.inclusive { i.clone() } else { i.sub(&one) }),
                    _ => None,
                });
                if let (Some(l), Some(u)) = (&lo, &hi) {
                    if l > u {
                        return IntInterval::Empty;
                    }
                }
                IntInterval::Range { lo, hi }
            }
            Value::ComposedSet(cs) => match cs.as_ref() {
                ComposedSet::Intersection(a, b) => {
                    let ia = Self::from_set(a);
                    let ib = Self::from_set(b);
                    let ia = if matches!(ia, IntInterval::NotInt)
                        && matches!(ib, IntInterval::Range { .. })
                    {
                        Self::from_complement_range(a).unwrap_or(ia)
                    } else {
                        ia
                    };
                    let ib = if matches!(ib, IntInterval::NotInt)
                        && matches!(ia, IntInterval::Range { .. })
                    {
                        Self::from_complement_range(b).unwrap_or(ib)
                    } else {
                        ib
                    };
                    match (&ia, &ib) {
                        (IntInterval::NotInt, IntInterval::NotInt) => IntInterval::NotInt,
                        (IntInterval::NotInt, _) => ib,
                        (_, IntInterval::NotInt) => ia,
                        _ => ia.intersect(&ib),
                    }
                }
                ComposedSet::Union(a, b) => {
                    let ia = Self::from_set(a);
                    let ib = Self::from_set(b);
                    ia.join(&ib)
                }
                _ => IntInterval::NotInt,
            },
            _ => IntInterval::NotInt,
        }
    }

    fn from_complement_range(v: &Value) -> Option<Self> {
        let Value::ComposedSet(cs) = v else {
            return None;
        };
        let ComposedSet::Complement(inner) = cs.as_ref() else {
            return None;
        };
        if let Value::RangeSet(rs) = inner {
            if !matches!(rs.bound_nature(), Nature::Int) {
                return None;
            }
            let one = ChirpInt::from_i64(1);
            return match (&rs.lower, &rs.upper) {
                (None, Some(hi)) => {
                    let Value::Int(u) = &hi.value else {
                        return None;
                    };
                    let lo = if hi.inclusive { u.add(&one) } else { u.clone() };
                    Some(IntInterval::Range {
                        lo: Some(lo),
                        hi: None,
                    })
                }
                (Some(lo), None) => {
                    let Value::Int(l) = &lo.value else {
                        return None;
                    };
                    let hi = if lo.inclusive { l.sub(&one) } else { l.clone() };
                    Some(IntInterval::Range {
                        lo: None,
                        hi: Some(hi),
                    })
                }
                _ => Some(IntInterval::Range { lo: None, hi: None }),
            };
        }
        None
    }

    fn intersect(&self, other: &Self) -> Self {
        match (self, other) {
            (IntInterval::Empty, _) | (_, IntInterval::Empty) => IntInterval::Empty,
            (
                IntInterval::Range { lo: l1, hi: u1 },
                IntInterval::Range { lo: l2, hi: u2 },
            ) => {
                let lo = match (l1, l2) {
                    (Some(a), Some(b)) => Some(a.clone().max(b.clone())),
                    (Some(a), None) | (None, Some(a)) => Some(a.clone()),
                    (None, None) => None,
                };
                let hi = match (u1, u2) {
                    (Some(a), Some(b)) => Some(a.clone().min(b.clone())),
                    (Some(a), None) | (None, Some(a)) => Some(a.clone()),
                    (None, None) => None,
                };
                if let (Some(l), Some(u)) = (&lo, &hi) {
                    if l > u {
                        return IntInterval::Empty;
                    }
                }
                IntInterval::Range { lo, hi }
            }
            _ => IntInterval::NotInt,
        }
    }

    fn join(&self, other: &Self) -> Self {
        match (self, other) {
            (IntInterval::Empty, x) | (x, IntInterval::Empty) => x.clone(),
            (
                IntInterval::Range { lo: l1, hi: u1 },
                IntInterval::Range { lo: l2, hi: u2 },
            ) => {
                let lo = match (l1, l2) {
                    (Some(a), Some(b)) => Some(a.clone().min(b.clone())),
                    _ => None,
                };
                let hi = match (u1, u2) {
                    (Some(a), Some(b)) => Some(a.clone().max(b.clone())),
                    _ => None,
                };
                IntInterval::Range { lo, hi }
            }
            _ => IntInterval::NotInt,
        }
    }

    fn to_set(&self) -> Value {
        match self {
            IntInterval::Empty => empty_set(),
            IntInterval::NotInt => Value::Nature(Nature::Int),
            IntInterval::Range { lo, hi } => match (lo, hi) {
                (Some(l), Some(u)) => {
                    if l > u {
                        empty_set()
                    } else if l == u {
                        singleton(Value::Int(l.clone()))
                    } else {
                        Value::RangeSet(Rc::new(RangeSet::two_bounded(
                            Value::Int(l.clone()),
                            Value::Int(u.clone()),
                            RangeKind::Closed,
                        )))
                    }
                }
                (Some(l), None) => Value::RangeSet(Rc::new(RangeSet::above(
                    Value::Int(l.clone()),
                    true,
                ))),
                (None, Some(u)) => Value::RangeSet(Rc::new(RangeSet::below(
                    Value::Int(u.clone()),
                    true,
                ))),
                (None, None) => Value::Nature(Nature::Int),
            },
        }
    }

    fn excludes_zero(&self) -> bool {
        let zero = ChirpInt::from_i64(0);
        match self {
            IntInterval::Empty => true,
            IntInterval::Range { lo, hi } => {
                lo.as_ref().is_some_and(|l| l > &zero) || hi.as_ref().is_some_and(|u| u < &zero)
            }
            IntInterval::NotInt => false,
        }
    }
}

fn empty_set() -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
}

pub(crate) fn singleton(v: Value) -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])))
}

pub(crate) fn as_singleton(set: &Value) -> Option<&Value> {
    match set {
        Value::EnumeratedSet(es) if es.0.len() == 1 => Some(&es.0[0]),
        _ => None,
    }
}

fn is_empty_set(set: &Value) -> bool {
    if set.is_empty_enumerated_set() {
        return true;
    }
    matches!(IntInterval::from_set(set), IntInterval::Empty)
}

fn set_excludes_zero(set: &Value) -> bool {
    let zero = Value::Int(ChirpInt::from_i64(0));
    match set {
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => set_excludes_zero(a) || set_excludes_zero(b),
            ComposedSet::Complement(Value::EnumeratedSet(es)) => es.contains(&zero),
            _ => false,
        },
        Value::EnumeratedSet(es) => !es.contains(&zero),
        _ => IntInterval::from_set(set).excludes_zero(),
    }
}

/// Refines an [`Instance`] in place within `store`, propagating constraints, narrowing branches
/// and `_promise` facts, applying loop-header widening, eliminating proved guards, folding
/// provably-failing guards to `TrapError`, pruning dead branches, and computing `InstanceSummary`.
pub fn refine_instance(
    store: &mut IrStore,
    eval: &mut Evaluator,
    instance_id: InstanceId,
) -> RefineStats {
    let mut total_stats = RefineStats::default();
    let max_iters = 6;

    let mut last_may_be_no_value = Vec::new();
    let mut last_return_constraints = Vec::new();
    let mut last_flow_verified = HashSet::new();
    let mut converged = false;
    for iter in 0..max_iters {
        total_stats.iterations += 1;
        let allow_inline = iter + 1 < max_iters;
        let pass = run_single_pass(store, eval, instance_id, allow_inline);
        last_may_be_no_value = pass.may_be_no_value;
        last_return_constraints = pass.return_constraints;
        last_flow_verified = pass.flow_verified_insts;
        total_stats.guards_eliminated += pass.stats.guards_eliminated;
        total_stats.guards_folded_to_trap += pass.stats.guards_folded_to_trap;
        total_stats.branches_pruned += pass.stats.branches_pruned;
        total_stats.blocks_removed += pass.stats.blocks_removed;
        total_stats.calls_devirtualized += pass.stats.calls_devirtualized;
        total_stats.calls_inlined += pass.stats.calls_inlined;
        total_stats.copies_propagated += pass.stats.copies_propagated;
        if !pass.changed {
            converged = true;
            break;
        }
    }

    // Recompute final summary on the refined instance.
    let registry_mode = store.instance(instance_id).key.registry_mode;
    let summary = compute_summary(
        store,
        eval,
        instance_id,
        registry_mode,
        &last_may_be_no_value,
        &last_return_constraints,
    );
    let inst = store.instance_mut(instance_id);
    inst.flow_verified_insts = if converged {
        last_flow_verified
    } else {
        HashSet::new()
    };
    inst.summary = summary;
    inst.refine_stats = total_stats.clone();
    inst.refined = true;

    total_stats
}

#[derive(Clone)]
struct AbsEnv {
    vals: Vec<Value>,
    may_be_no_value: Vec<bool>,
}

struct PassResult {
    changed: bool,
    stats: RefineStats,
    may_be_no_value: Vec<bool>,
    return_constraints: Vec<(Value, bool)>,
    flow_verified_insts: HashSet<(BlockId, usize)>,
}

fn run_single_pass(
    store: &mut IrStore,
    eval: &mut Evaluator,
    instance_id: InstanceId,
    allow_inline: bool,
) -> PassResult {
    let mut stats = RefineStats::default();
    let mut changed = false;

    // Extract snapshot of CFG & key to analyze without holding borrow on `store`.
    let (mut blocks, next_val, key, mut val_constraints) = {
        let inst = store.instance(instance_id);
        (
            inst.blocks.clone(),
            inst.next_val,
            inst.key.clone(),
            inst.val_constraints.clone(),
        )
    };
    if val_constraints.len() < next_val as usize {
        val_constraints.resize(next_val as usize, Value::UniversalSet);
    }
    let mut val_may_be_no_value = vec![false; next_val as usize];

    // 1. Copy propagation map (`Copy(src)` -> `src`).
    let mut copy_map: HashMap<ValId, ValId> = HashMap::new();
    for bb in &blocks {
        for inst in &bb.insts {
            if let (Some(res), Op::Copy(src)) = (inst.result, &inst.op) {
                copy_map.insert(res, *src);
            }
        }
    }
    if !copy_map.is_empty() {
        let try_resolve = |orig: ValId| -> (ValId, bool) {
            let mut v = orig;
            let mut visited = HashSet::new();
            while let Some(&next) = copy_map.get(&v) {
                if !visited.insert(v) || next == v {
                    return (orig, false);
                }
                v = next;
            }
            (v, true)
        };
        let resolve = |v: ValId| -> ValId { try_resolve(v).0 };
        for bb in &mut blocks {
            for p in &mut bb.params {
                if let Some(dc) = &mut p.declared_constraint {
                    *dc = resolve(*dc);
                }
            }
            let before = bb.insts.len();
            bb.insts.retain(|i| match (i.result, &i.op) {
                (Some(res), Op::Copy(_)) => !try_resolve(res).1,
                _ => true,
            });
            stats.copies_propagated += before - bb.insts.len();
            for inst in &mut bb.insts {
                remap_op_vals(&mut inst.op, &resolve);
            }
            remap_term_vals(&mut bb.term, &resolve);
        }
        if stats.copies_propagated > 0 {
            changed = true;
        }
    }

    // 2. Build def map for branch / promise condition inspection.
    let mut def_ops: HashMap<ValId, Op> = HashMap::new();
    for bb in &blocks {
        for inst in &bb.insts {
            if let Some(res) = inst.result {
                def_ops.insert(res, inst.op.clone());
            }
        }
    }

    // 3. Compute RPO from bb0.
    let rpo = compute_rpo(&blocks);
    let reachable_set: HashSet<BlockId> = rpo.iter().copied().collect();

    // Per-block entry environments and incoming edge argument ValIds.
    let mut block_in_envs: HashMap<BlockId, Vec<AbsEnv>> = HashMap::new();
    let mut block_in_args: HashMap<BlockId, Vec<Vec<ValId>>> = HashMap::new();
    let mut entry_env = AbsEnv {
        vals: vec![Value::UniversalSet; next_val as usize],
        may_be_no_value: vec![false; next_val as usize],
    };
    for (p, c) in blocks[0]
        .params
        .iter()
        .zip(key.capture_constraints.iter().chain(key.arg_constraints.iter()))
    {
        entry_env.vals[p.val.0 as usize] = c.clone();
        val_constraints[p.val.0 as usize] = c.clone();
    }
    block_in_envs.insert(BlockId(0), vec![entry_env]);
    block_in_args.insert(BlockId(0), vec![Vec::new()]);

    let frozen_mode = key.registry_mode.is_frozen();
    let inst_lexical_finals = store.instance(instance_id).lexical_finals.clone();
    let mut return_constraints: Vec<(Value, bool)> = Vec::new();
    let mut flow_verified_insts: HashSet<(BlockId, usize)> = HashSet::new();

    // 4. Walk blocks in RPO, refining instructions, eliminating guards, and pruning branches.
    for &bb_id in &rpo {
        let Some(incoming) = block_in_envs.get(&bb_id).cloned() else {
            continue;
        };
        if incoming.is_empty() {
            continue;
        }
        let mut env = merge_envs(&incoming);

        // Apply loop-header widening (proof floor) for loop-carried `mut` block params.
        if blocks[bb_id.0 as usize].is_loop_header {
            // In Open mode, any RegistryBarrier later in the loop body could invalidate
            // open-trait negative facts on outer SSA values across the back-edge.
            if !frozen_mode {
                for c in &mut env.vals {
                    if sets::constraint_depends_on_open_trait(eval, c) {
                        *c = widen_away_open_traits(eval, c);
                    }
                }
            }
            for p in &blocks[bb_id.0 as usize].params {
                if let Some(dc_val) = p.declared_constraint {
                    if let Some(dc_set) = as_singleton(&env.vals[dc_val.0 as usize]).cloned() {
                        env.vals[p.val.0 as usize] = dc_set;
                    } else {
                        env.vals[p.val.0 as usize] = Value::UniversalSet;
                    }
                } else {
                    env.vals[p.val.0 as usize] = Value::UniversalSet;
                }
                env.may_be_no_value[p.val.0 as usize] = false;
            }
        }
        for p in &blocks[bb_id.0 as usize].params {
            val_constraints[p.val.0 as usize] = env.vals[p.val.0 as usize].clone();
            val_may_be_no_value[p.val.0 as usize] = env.may_be_no_value[p.val.0 as usize];
        }

        let old_insts = std::mem::take(&mut blocks[bb_id.0 as usize].insts);
        let mut new_insts = Vec::with_capacity(old_insts.len());
        let mut block_trapped = false;

        for mut inst in old_insts {
            if block_trapped {
                break;
            }
            match &inst.op {
                Op::Guard(guard) => {
                    match eval_guard(eval, guard, &env, &def_ops, frozen_mode) {
                        GuardOutcome::Eliminate => {
                            stats.guards_eliminated += 1;
                            changed = true;
                            continue;
                        }
                        GuardOutcome::FoldTrap(msg) => {
                            stats.guards_folded_to_trap += 1;
                            changed = true;
                            new_insts.push(Inst {
                                result: None,
                                span: inst.span,
                                op: Op::TrapError { message: msg },
                            });
                            blocks[bb_id.0 as usize].term = Terminator::Unreachable;
                            block_trapped = true;
                            continue;
                        }
                        GuardOutcome::Keep => {
                            // Apply post-guard narrowing facts!
                            apply_guard_post_refinement(
                                guard,
                                &def_ops,
                                &mut env,
                                eval,
                                frozen_mode,
                            );
                            new_insts.push(inst);
                            continue;
                        }
                    }
                }
                Op::TrapError { .. } | Op::Panic { .. } => {
                    new_insts.push(inst);
                    blocks[bb_id.0 as usize].term = Terminator::Unreachable;
                    block_trapped = true;
                    continue;
                }
                Op::RegistryBarrier => {
                    if frozen_mode {
                        changed = true;
                        continue;
                    }
                    for c in &mut env.vals {
                        if sets::constraint_depends_on_open_trait(eval, c) {
                            *c = widen_away_open_traits(eval, c);
                        }
                    }
                    new_insts.push(inst);
                    continue;
                }
                Op::CheckDecl { name } if frozen_mode => {
                    let violates = inst_lexical_finals.contains(name)
                        || eval
                            .env
                            .check_declaration(
                                name,
                                eval.modules.is_boot_site(inst.span),
                                inst.span,
                            )
                            .is_err();
                    if violates {
                        inst.op = Op::TrapError {
                            message: format!("invalid declaration `{name}`"),
                        };
                        inst.result = None;
                        new_insts.push(inst);
                        blocks[bb_id.0 as usize].term = Terminator::Unreachable;
                        block_trapped = true;
                        changed = true;
                        continue;
                    }
                    changed = true;
                    continue;
                }
                Op::CheckLabel { label } if frozen_mode => {
                    if label.starts_with('_') && !eval.modules.is_boot_site(inst.span) {
                        inst.op = Op::TrapError {
                            message: format!(
                                "cannot use reserved underscore-prefixed label `#{label}` outside bootstrap"
                            ),
                        };
                        inst.result = None;
                        new_insts.push(inst);
                        blocks[bb_id.0 as usize].term = Terminator::Unreachable;
                        block_trapped = true;
                        changed = true;
                        continue;
                    }
                    changed = true;
                    continue;
                }
                _ => {}
            }

            // Evaluate abstract constraint & optional constant folding / call devirtualization.
            let (out_c, out_nv, rewritten_op) =
                abstract_eval_op(store, eval, &inst.op, &env, key.registry_mode, &mut stats);
            if let Some(new_op) = rewritten_op {
                inst.op = new_op;
                changed = true;
                if matches!(inst.op, Op::TrapError { .. } | Op::Panic { .. }) {
                    inst.result = None;
                    new_insts.push(inst);
                    blocks[bb_id.0 as usize].term = Terminator::Unreachable;
                    block_trapped = true;
                    continue;
                }
                if let Some(res) = inst.result {
                    def_ops.insert(res, inst.op.clone());
                }
            }
            if let Some(res) = inst.result {
                env.vals[res.0 as usize] = out_c.clone();
                env.may_be_no_value[res.0 as usize] = out_nv;
                val_constraints[res.0 as usize] = out_c;
                val_may_be_no_value[res.0 as usize] = out_nv;
            }
            if is_op_flow_verified(&inst.op, &env.vals, key.registry_mode.is_frozen()) {
                flow_verified_insts.insert((bb_id, new_insts.len()));
            }
            new_insts.push(inst);
        }

        blocks[bb_id.0 as usize].insts = new_insts;

        if block_trapped {
            continue;
        }

        // Propagate environment across terminator & prune provable branches.
        let term = blocks[bb_id.0 as usize].term.clone();
        match term {
            Terminator::Jump { target, args } => {
                let mut edge_env = env;
                bind_edge_args(&blocks[target.0 as usize], &args, &mut edge_env);
                block_in_envs.entry(target).or_default().push(edge_env);
                block_in_args.entry(target).or_default().push(args);
            }
            Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
            } => {
                let cond_c = &env.vals[cond.0 as usize];
                if let Some(Value::Bool(b)) = as_singleton(cond_c) {
                    stats.branches_pruned += 1;
                    changed = true;
                    let (target, args) = if *b {
                        (then_bb, then_args)
                    } else {
                        (else_bb, else_args)
                    };
                    blocks[bb_id.0 as usize].term = Terminator::Jump {
                        target,
                        args: args.clone(),
                    };
                    let mut edge_env = env;
                    bind_edge_args(&blocks[target.0 as usize], &args, &mut edge_env);
                    block_in_envs.entry(target).or_default().push(edge_env);
                    block_in_args.entry(target).or_default().push(args);
                } else {
                    // Narrow `then` edge with `cond == true`, `else` edge with `cond == false`.
                    let phi_cond_idx = if !blocks[bb_id.0 as usize].is_loop_header
                        && blocks[bb_id.0 as usize].insts.iter().all(|i| {
                            matches!(
                                i.op,
                                Op::StabilityPush
                                    | Op::StabilityMergeTop
                                    | Op::StabilityMergeShortCircuit { .. }
                                    | Op::Guard(GuardOp::RequireBool { .. })
                            )
                        }) {
                        blocks[bb_id.0 as usize]
                            .params
                            .iter()
                            .position(|p| p.val == cond)
                    } else {
                        None
                    };
                    let incoming_args = block_in_args.get(&bb_id).cloned().unwrap_or_default();

                    let refine_branch_side = |truth: bool,
                                              base_env: &AbsEnv,
                                              eval: &mut Evaluator|
                     -> (AbsEnv, bool) {
                        if let Some(pi) = phi_cond_idx {
                            if incoming.len() == incoming_args.len() {
                                let mut refined_edges = Vec::new();
                                for (pred_env, pred_args) in
                                    incoming.iter().zip(incoming_args.iter())
                                {
                                    let Some(&pred_cond) = pred_args.get(pi) else {
                                        continue;
                                    };
                                    if let Some(Value::Bool(b)) =
                                        as_singleton(&pred_env.vals[pred_cond.0 as usize])
                                    {
                                        if *b != truth {
                                            continue;
                                        }
                                    }
                                    let mut pe = pred_env.clone();
                                    refine_condition_in_env(
                                        pred_cond,
                                        truth,
                                        &def_ops,
                                        &mut pe.vals,
                                        eval,
                                        frozen_mode,
                                    );
                                    pe.vals[cond.0 as usize] = singleton(Value::Bool(truth));
                                    if !env_has_contradiction(&pe.vals) {
                                        refined_edges.push(pe);
                                    }
                                }
                                if refined_edges.is_empty() {
                                    return (base_env.clone(), false);
                                }
                                return (merge_envs(&refined_edges), true);
                            }
                        }
                        let mut side_env = base_env.clone();
                        refine_condition_in_env(
                            cond,
                            truth,
                            &def_ops,
                            &mut side_env.vals,
                            eval,
                            frozen_mode,
                        );
                        let feasible = !env_has_contradiction(&side_env.vals);
                        (side_env, feasible)
                    };

                    let (mut then_env, then_feasible) = refine_branch_side(true, &env, eval);
                    let (mut else_env, else_feasible) = refine_branch_side(false, &env, eval);

                    if then_feasible && !else_feasible {
                        stats.branches_pruned += 1;
                        changed = true;
                        blocks[bb_id.0 as usize].term = Terminator::Jump {
                            target: then_bb,
                            args: then_args.clone(),
                        };
                        bind_edge_args(&blocks[then_bb.0 as usize], &then_args, &mut then_env);
                        block_in_envs.entry(then_bb).or_default().push(then_env);
                        block_in_args.entry(then_bb).or_default().push(then_args);
                    } else if !then_feasible && else_feasible {
                        stats.branches_pruned += 1;
                        changed = true;
                        blocks[bb_id.0 as usize].term = Terminator::Jump {
                            target: else_bb,
                            args: else_args.clone(),
                        };
                        bind_edge_args(&blocks[else_bb.0 as usize], &else_args, &mut else_env);
                        block_in_envs.entry(else_bb).or_default().push(else_env);
                        block_in_args.entry(else_bb).or_default().push(else_args);
                    } else if !then_feasible && !else_feasible {
                        stats.branches_pruned += 1;
                        changed = true;
                        blocks[bb_id.0 as usize].term = Terminator::Unreachable;
                    } else {
                        bind_edge_args(&blocks[then_bb.0 as usize], &then_args, &mut then_env);
                        block_in_envs.entry(then_bb).or_default().push(then_env);
                        block_in_args.entry(then_bb).or_default().push(then_args);
                        bind_edge_args(&blocks[else_bb.0 as usize], &else_args, &mut else_env);
                        block_in_envs.entry(else_bb).or_default().push(else_env);
                        block_in_args.entry(else_bb).or_default().push(else_args);
                    }
                }
            }
            Terminator::Return(opt_v) => match opt_v {
                Some(v) => {
                    let c = env.vals[v.0 as usize].clone();
                    let nv = env.may_be_no_value[v.0 as usize];
                    return_constraints.push((c, nv));
                }
                None => {
                    return_constraints.push((empty_set(), true));
                }
            },
            Terminator::Unreachable => {}
        }
    }

    // Count newly unreachable blocks (for stats; we keep BlockId indices stable in `blocks`).
    let new_rpo = compute_rpo(&blocks);
    let new_reachable: HashSet<BlockId> = new_rpo.iter().copied().collect();
    if new_reachable.len() < reachable_set.len() {
        stats.blocks_removed += reachable_set.len() - new_reachable.len();
        changed = true;
    }

    // Write refined blocks and constraints back to the instance.
    let inst = store.instance_mut(instance_id);
    inst.blocks = blocks;
    inst.val_constraints = val_constraints;

    // 5. Try inlining small/trivial DirectCall sites (skipped on the final iteration so
    // `val_constraints` and `val_may_be_no_value` always reflect the final CFG).
    if allow_inline {
        let inlined = inline_trivial_direct_calls(store, instance_id);
        if inlined > 0 {
            stats.calls_inlined += inlined;
            changed = true;
        }
    }

    PassResult {
        changed,
        stats,
        may_be_no_value: val_may_be_no_value,
        return_constraints,
        flow_verified_insts,
    }
}

fn is_op_flow_verified(op: &Op, env_vals: &[Value], is_frozen: bool) -> bool {
    let c_of = |v: ValId| env_vals.get(v.0 as usize).unwrap_or(&Value::UniversalSet);
    match op {
        Op::Binary {
            op: BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge,
            left,
            right,
        } => matches!(
            (single_nature_of(c_of(*left)), single_nature_of(c_of(*right))),
            (Some(Nature::Int), Some(Nature::Int))
                | (Some(Nature::Char), Some(Nature::Char))
                | (Some(Nature::String), Some(Nature::String))
        ),
        Op::Binary {
            op: BinaryOp::In | BinaryOp::NotIn,
            right,
            ..
        } => crate::ir::check::is_pure_builtin_set_val(c_of(*right), is_frozen),
        Op::Unary {
            op: UnaryOp::Neg,
            operand,
        } => matches!(single_nature_of(c_of(*operand)), Some(Nature::Int)),
        Op::UpdateRecord { base, .. } => {
            crate::ir::check::is_record_or_struct_constraint(c_of(*base))
        }
        Op::SetField { base, .. } => matches!(single_nature_of(c_of(*base)), Some(Nature::Record)),
        _ => false,
    }
}

#[derive(Debug)]
enum GuardOutcome {
    Eliminate,
    FoldTrap(String),
    Keep,
}

fn eval_guard(
    eval: &mut Evaluator,
    guard: &GuardOp,
    abs_env: &AbsEnv,
    def_ops: &HashMap<ValId, Op>,
    frozen_mode: bool,
) -> GuardOutcome {
    let env = &abs_env.vals;
    match guard {
        GuardOp::Belongs {
            val, set, context, ..
        } => {
            let val_c = &env[val.0 as usize];
            let Some(target_set) = as_singleton(&env[set.0 as usize]) else {
                return GuardOutcome::Keep;
            };
            if is_empty_set(val_c) {
                return GuardOutcome::Eliminate;
            }
            // In Open mode, do not discharge/reject based on negative open-trait facts.
            if !frozen_mode && sets::constraint_depends_on_open_trait(eval, target_set) {
                return GuardOutcome::Keep;
            }
            if safe_try_subset(eval, val_c, target_set, frozen_mode) {
                return GuardOutcome::Eliminate;
            }
            // Check disjointness via intersection.
            let inter = intersect_sets(val_c, target_set);
            if is_empty_set(&inter) || sets_provably_disjoint(eval, val_c, target_set, frozen_mode)
            {
                return GuardOutcome::FoldTrap(format!(
                    "constraint violation in `{context}`: value in {val_c} can never belong to {target_set}"
                ));
            }
            GuardOutcome::Keep
        }

        GuardOp::RequireSet { val } => {
            let c = &env[val.0 as usize];
            if is_known_set_constraint(eval, c) {
                GuardOutcome::Eliminate
            } else if is_provably_non_set(c) {
                GuardOutcome::FoldTrap(format!("expected a set, got value in {c}"))
            } else {
                GuardOutcome::Keep
            }
        }

        GuardOp::RequireBool { val } => {
            let c = &env[val.0 as usize];
            if matches!(c, Value::Nature(Nature::Bool))
                || matches!(as_singleton(c), Some(Value::Bool(_)))
            {
                GuardOutcome::Eliminate
            } else if sets_provably_disjoint(eval, c, &Value::Nature(Nature::Bool), frozen_mode) {
                GuardOutcome::FoldTrap(format!("expected `bool`, got value in {c}"))
            } else {
                GuardOutcome::Keep
            }
        }

        GuardOp::Value { val } => {
            if !abs_env.may_be_no_value[val.0 as usize] {
                GuardOutcome::Eliminate
            } else if matches!(def_ops.get(val), Some(Op::NoValue)) {
                GuardOutcome::FoldTrap(
                    "expression in value context completed normally without yielding a value"
                        .to_string(),
                )
            } else {
                GuardOutcome::Keep
            }
        }

        GuardOp::HasField {
            obj,
            field,
            allow_trait,
            allow_enum,
        } => {
            let c = &env[obj.0 as usize];
            if extract_shape_field(c, field).is_some() {
                return GuardOutcome::Eliminate;
            }
            match c {
                Value::Nature(Nature::Struct(def)) => {
                    if let Some(sh) = def.try_shape() {
                        if sh.fields.contains_key(field) {
                            GuardOutcome::Eliminate
                        } else {
                            GuardOutcome::FoldTrap(format!("struct has no member `{field}`"))
                        }
                    } else {
                        GuardOutcome::Keep
                    }
                }
                _ => match as_singleton(c) {
                    Some(Value::Record(r)) => {
                        if r.0.contains_key(field) {
                            GuardOutcome::Eliminate
                        } else {
                            GuardOutcome::FoldTrap(format!("record has no field `{field}`"))
                        }
                    }
                    Some(Value::StructValue(sv)) => {
                        if sv.members.contains_key(field) {
                            GuardOutcome::Eliminate
                        } else {
                            GuardOutcome::FoldTrap(format!("struct has no member `{field}`"))
                        }
                    }
                    Some(Value::Nature(Nature::Enum(edef))) => {
                        if *allow_enum && edef.symbols.contains(field) {
                            GuardOutcome::Eliminate
                        } else if !*allow_enum {
                            GuardOutcome::FoldTrap(format!(
                                "value of nature _nature has no field `{field}`"
                            ))
                        } else {
                            GuardOutcome::FoldTrap(format!("enum has no symbol `{field}`"))
                        }
                    }
                    Some(Value::Trait(_)) => {
                        if *allow_trait {
                            GuardOutcome::Eliminate
                        } else {
                            GuardOutcome::FoldTrap(format!(
                                "value of nature _trait has no field `{field}`"
                            ))
                        }
                    }
                    _ if matches!(
                        c,
                        Value::Nature(Nature::Int | Nature::Bool | Nature::Char | Nature::String)
                    ) =>
                    {
                        GuardOutcome::FoldTrap(format!("value in {c} has no field `{field}`"))
                    }
                    _ => GuardOutcome::Keep,
                },
            }
        }

        GuardOp::CanDeref { val } => {
            if extract_deref_target(&env[val.0 as usize]).is_some() {
                GuardOutcome::Eliminate
            } else {
                GuardOutcome::Keep
            }
        }

        GuardOp::CanIndex { base, index } => {
            let bc = &env[base.0 as usize];
            let ic = &env[index.0 as usize];
            if let (Some(Value::Trait(tr)), Some(Value::Nature(nat))) =
                (as_singleton(bc), as_singleton(ic))
            {
                if eval.registry.implements(tr, nat) {
                    return GuardOutcome::Eliminate;
                }
                if frozen_mode || eval.registry.is_pair_absence_permanent(tr, nat) {
                    return GuardOutcome::FoldTrap(format!("nature {nat} does not implement trait"));
                }
            }
            let seq_len = match bc {
                Value::TupleShape(ts) => Some(ts.0.len()),
                _ => match as_singleton(bc) {
                    Some(Value::Seq(items)) => Some(items.len()),
                    _ => None,
                },
            };
            if let Some(len) = seq_len {
                if let IntInterval::Range {
                    lo: Some(l),
                    hi: Some(u),
                } = IntInterval::from_set(ic)
                {
                    let zero = ChirpInt::from_i64(0);
                    let len_i = ChirpInt::from_u64(len as u64);
                    if l >= zero && u < len_i {
                        return GuardOutcome::Eliminate;
                    }
                    if u < zero || l >= len_i {
                        return GuardOutcome::FoldTrap(format!(
                            "sequence index out of bounds (len {len})"
                        ));
                    }
                }
            }
            GuardOutcome::Keep
        }

        GuardOp::ArithDomain { op, left, right } => {
            let lc = &env[left.0 as usize];
            let rc = &env[right.0 as usize];
            let li = IntInterval::from_set(lc);
            let ri = IntInterval::from_set(rc);
            if !matches!(li, IntInterval::NotInt) && !matches!(ri, IntInterval::NotInt) {
                match op {
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                        return GuardOutcome::Eliminate;
                    }
                    BinaryOp::Div | BinaryOp::Mod => {
                        if ri.excludes_zero() || set_excludes_zero(rc) {
                            return GuardOutcome::Eliminate;
                        }
                        if let Some(Value::Int(b)) = as_singleton(rc) {
                            if b.is_zero() {
                                return GuardOutcome::FoldTrap(
                                    "provable integer division/remainder by zero".to_string(),
                                );
                            }
                        }
                        return GuardOutcome::Keep;
                    }
                    _ => {}
                }
            }
            GuardOutcome::Keep
        }

        GuardOp::Orderable { left, right } => {
            let lc = &env[left.0 as usize];
            let rc = &env[right.0 as usize];
            if let (Some(ln), Some(rn)) = (single_nature_of(lc), single_nature_of(rc)) {
                if !same_nature(&ln, &rn) {
                    return GuardOutcome::FoldTrap(format!(
                        "ordered comparison between disjoint natures {ln} and {rn}"
                    ));
                }
                if sets::is_orderable_nature(eval, &ln) {
                    return GuardOutcome::Eliminate;
                }
            }
            GuardOutcome::Keep
        }

        GuardOp::SeqIndex { base, index } => {
            let bc = &env[base.0 as usize];
            let ic = &env[index.0 as usize];
            let seq_len = match bc {
                Value::TupleShape(ts) => Some(ts.0.len()),
                _ => match as_singleton(bc) {
                    Some(Value::Seq(items)) => Some(items.len()),
                    _ => None,
                },
            };
            if let Some(len) = seq_len {
                if let IntInterval::Range {
                    lo: Some(l),
                    hi: Some(u),
                } = IntInterval::from_set(ic)
                {
                    let zero = ChirpInt::from_i64(0);
                    let len_i = ChirpInt::from_u64(len as u64);
                    if l >= zero && u < len_i {
                        return GuardOutcome::Eliminate;
                    }
                    if u < zero || l >= len_i {
                        return GuardOutcome::FoldTrap(format!(
                            "sequence index out of bounds (len {len})"
                        ));
                    }
                }
            }
            GuardOutcome::Keep
        }

        GuardOp::PromiseBelongs { val, set } => {
            let val_c = &env[val.0 as usize];
            let Some(target_set) = as_singleton(&env[set.0 as usize]) else {
                return GuardOutcome::Keep;
            };
            if is_empty_set(val_c) || safe_try_subset(eval, val_c, target_set, frozen_mode) {
                return GuardOutcome::Eliminate;
            }
            if frozen_mode {
                let inter = intersect_sets(val_c, target_set);
                if is_empty_set(&inter)
                    || sets_provably_disjoint(eval, val_c, target_set, frozen_mode)
                {
                    return GuardOutcome::FoldTrap(format!(
                        "provably false `_promise`: value in {val_c} can never belong to {target_set}"
                    ));
                }
            }
            GuardOutcome::Keep
        }

        GuardOp::EnumSetItem { .. } => GuardOutcome::Keep,

        GuardOp::Promise { cond } => match as_singleton(&env[cond.0 as usize]) {
            Some(Value::Bool(true)) => GuardOutcome::Eliminate,
            Some(Value::Bool(false)) if frozen_mode => {
                GuardOutcome::FoldTrap("provably false `_promise(false)`".to_string())
            }
            _ => GuardOutcome::Keep,
        },
    }
}

fn apply_guard_post_refinement(
    guard: &GuardOp,
    def_ops: &HashMap<ValId, Op>,
    abs_env: &mut AbsEnv,
    eval: &mut Evaluator,
    frozen_mode: bool,
) {
    let env = &mut abs_env.vals;
    match guard {
        GuardOp::Belongs { val, set, .. } => {
            if let Some(target_set) = as_singleton(&env[set.0 as usize]).cloned() {
                if frozen_mode || !sets::constraint_depends_on_open_trait(eval, &target_set) {
                    env[val.0 as usize] = intersect_sets(&env[val.0 as usize], &target_set);
                }
            }
        }
        GuardOp::RequireBool { val } => {
            env[val.0 as usize] =
                intersect_sets(&env[val.0 as usize], &Value::Nature(Nature::Bool));
        }
        GuardOp::Value { val } => {
            abs_env.may_be_no_value[val.0 as usize] = false;
        }
        GuardOp::EnumSetItem { source, item, .. } => {
            if let Some(src_set) = as_singleton(&env[source.0 as usize]).cloned() {
                if frozen_mode || !sets::constraint_depends_on_open_trait(eval, &src_set) {
                    env[item.0 as usize] = intersect_sets(&env[item.0 as usize], &src_set);
                }
            }
        }
        GuardOp::PromiseBelongs { val, set } => {
            if let Some(target_set) = as_singleton(&env[set.0 as usize]).cloned() {
                if frozen_mode || !sets::constraint_depends_on_open_trait(eval, &target_set) {
                    env[val.0 as usize] = intersect_sets(&env[val.0 as usize], &target_set);
                }
            }
        }
        GuardOp::Promise { cond } => {
            refine_condition_in_env(*cond, true, def_ops, env, eval, frozen_mode);
        }
        _ => {}
    }
}

fn abstract_eval_op(
    store: &mut IrStore,
    eval: &mut Evaluator,
    op: &Op,
    abs_env: &AbsEnv,
    registry_mode: RegistryMode,
    stats: &mut RefineStats,
) -> (Value, bool, Option<Op>) {
    let env = &abs_env.vals;
    let frozen_mode = registry_mode.is_frozen();
    match op {
        Op::Const(v) => (singleton(v.clone()), false, None),
        Op::NoValue => (Value::UniversalSet, true, None),

        Op::LoadGlobal(name) => {
            if let Some(b) = eval.env.get_module_or_global(name) {
                let fold = if b.is_final || (frozen_mode && !b.is_mut) {
                    Some(Op::Const(b.value.clone()))
                } else {
                    None
                };
                let c = if fold.is_some() {
                    singleton(b.value.clone())
                } else if frozen_mode {
                    b.constraint.clone()
                } else {
                    Value::UniversalSet
                };
                (c, false, fold)
            } else if frozen_mode {
                (
                    empty_set(),
                    false,
                    Some(Op::TrapError {
                        message: format!("undefined binding `{name}`"),
                    }),
                )
            } else {
                (Value::UniversalSet, false, None)
            }
        }

        Op::Copy(src) => (
            env[src.0 as usize].clone(),
            abs_env.may_be_no_value[src.0 as usize],
            None,
        ),

        Op::Binary { op, left, right } => {
            let lc = &env[left.0 as usize];
            let rc = &env[right.0 as usize];
            // Constant fold if both operands are singletons.
            if let (Some(lv), Some(rv)) = (as_singleton(lc), as_singleton(rc)) {
                if let Some(folded) = const_fold_binary(eval, *op, lv, rv, frozen_mode) {
                    return (singleton(folded.clone()), false, Some(Op::Const(folded)));
                }
            }
            let (c, rewrite) = match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                    let li = IntInterval::from_set(lc);
                    let ri = IntInterval::from_set(rc);
                    if !matches!(li, IntInterval::NotInt) && !matches!(ri, IntInterval::NotInt) {
                        (sets::int_binary_arith_range(*op, lc, rc), None)
                    } else if let Some(res_c) =
                        infer_custom_arith_result(eval, *op, lc, rc, frozen_mode)
                    {
                        (res_c, None)
                    } else {
                        (Value::UniversalSet, None)
                    }
                }
                BinaryOp::Eq | BinaryOp::Ne => {
                    if sets_provably_disjoint(eval, lc, rc, frozen_mode) {
                        let b = *op == BinaryOp::Ne;
                        (singleton(Value::Bool(b)), Some(Op::Const(Value::Bool(b))))
                    } else {
                        (Value::Nature(Nature::Bool), None)
                    }
                }
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                    let li = IntInterval::from_set(lc);
                    let ri = IntInterval::from_set(rc);
                    if let Some(b) = eval_int_interval_cmp(*op, &li, &ri) {
                        (singleton(Value::Bool(b)), Some(Op::Const(Value::Bool(b))))
                    } else {
                        (Value::Nature(Nature::Bool), None)
                    }
                }
                BinaryOp::In | BinaryOp::NotIn => {
                    let mut out = (Value::Nature(Nature::Bool), None);
                    if let Some(target_set) = as_singleton(rc) {
                        let skip_open = !frozen_mode
                            && sets::constraint_depends_on_open_trait(eval, target_set);
                        if !skip_open {
                            if safe_try_subset(eval, lc, target_set, frozen_mode) {
                                let b = *op == BinaryOp::In;
                                out = (
                                    singleton(Value::Bool(b)),
                                    Some(Op::Const(Value::Bool(b))),
                                );
                            } else if is_pure_builtin_set_for_fold(target_set, eval, frozen_mode)
                                && sets_provably_disjoint(eval, lc, target_set, frozen_mode)
                            {
                                let b = *op == BinaryOp::NotIn;
                                out = (
                                    singleton(Value::Bool(b)),
                                    Some(Op::Const(Value::Bool(b))),
                                );
                            }
                        }
                    }
                    out
                }
                BinaryOp::Union | BinaryOp::Diff | BinaryOp::Intersect => {
                    (set_trait_constraint(eval), None)
                }
                BinaryOp::RangeHalf | BinaryOp::RangeClosed => {
                    (Value::Nature(Nature::RangeSet), None)
                }
                BinaryOp::And | BinaryOp::Or => (Value::Nature(Nature::Bool), None),
            };
            (c, false, rewrite)
        }

        Op::Unary { op, operand } => {
            let oc = &env[operand.0 as usize];
            if let Some(ov) = as_singleton(oc) {
                if let Some(folded) = const_fold_unary(*op, ov) {
                    return (singleton(folded.clone()), false, Some(Op::Const(folded)));
                }
            }
            match op {
                UnaryOp::Not => (Value::Nature(Nature::Bool), false, None),
                UnaryOp::Neg => {
                    if let IntInterval::Range { lo, hi } = IntInterval::from_set(oc) {
                        let res = IntInterval::Range {
                            lo: hi.map(|u| u.neg()),
                            hi: lo.map(|l| l.neg()),
                        };
                        return (res.to_set(), false, None);
                    }
                    if let Some(res_c) = infer_custom_neg_result(eval, oc) {
                        return (res_c, false, None);
                    }
                    (Value::UniversalSet, false, None)
                }
                UnaryOp::Complement => (set_trait_constraint(eval), false, None),
                UnaryOp::DerefSet => (Value::Nature(Nature::DerefSet), false, None),
                UnaryOp::Deref => {
                    if let Some(target) = extract_deref_target(oc) {
                        return (target, false, None);
                    }
                    if let Some(res_c) = infer_custom_deref_result(eval, oc) {
                        return (res_c, false, None);
                    }
                    (Value::UniversalSet, false, None)
                }
                UnaryOp::CmpEq | UnaryOp::CmpNe | UnaryOp::CmpLt | UnaryOp::CmpLe
                | UnaryOp::CmpGt | UnaryOp::CmpGe => (set_trait_constraint(eval), false, None),
            }
        }

        Op::GetField { obj, field } => {
            let oc = &env[obj.0 as usize];
            if let Some(ov) = as_singleton(oc) {
                match ov {
                    Value::Record(r) => {
                        if let Some(v) = r.0.get(field) {
                            return (singleton(v.clone()), false, Some(Op::Const(v.clone())));
                        }
                    }
                    Value::StructValue(sv) => {
                        if let Some(v) = sv.members.get(field) {
                            return (singleton(v.clone()), false, Some(Op::Const(v.clone())));
                        }
                    }
                    Value::Trait(tr) => {
                        let disp = Value::TraitDispatcher(tr.clone(), Rc::from(field.as_str()));
                        return (singleton(disp.clone()), false, Some(Op::Const(disp)));
                    }
                    _ => {}
                }
            }
            if let Some(fc) = extract_shape_field(oc, field) {
                return (fc, false, None);
            }
            (Value::UniversalSet, false, None)
        }

        Op::Index { base, index } => {
            let bc = &env[base.0 as usize];
            let ic = &env[index.0 as usize];
            if let (Some(Value::Trait(tr)), Some(Value::Nature(nat))) =
                (as_singleton(bc), as_singleton(ic))
            {
                if let Some(impl_sv) = eval.registry.get_implementation(tr, nat) {
                    let v = Value::StructValue(impl_sv);
                    return (singleton(v.clone()), false, Some(Op::Const(v)));
                }
            }
            if let Value::SeqOfSet(s) = bc {
                return (s.0.clone(), false, None);
            }
            if let Value::TupleShape(ts) = bc {
                if let Some(Value::Int(i)) = as_singleton(ic) {
                    if let Some(idx) = i.to_usize_checked() {
                        if let Some(ec) = ts.0.get(idx) {
                            return (ec.clone(), false, None);
                        }
                    }
                }
            }
            if let Some(res_c) = infer_custom_index_result(eval, bc, ic) {
                return (res_c, false, None);
            }
            (Value::UniversalSet, false, None)
        }

        Op::MakeRecord(fields) => {
            let mut seen = HashSet::with_capacity(fields.len());
            let has_dup = fields.iter().any(|(k, _)| !seen.insert(k.as_str()));
            if has_dup {
                return (
                    empty_set(),
                    false,
                    Some(Op::TrapError {
                        message: "duplicate field in record literal".to_string(),
                    }),
                );
            }
            if fields
                .iter()
                .all(|(_, v)| as_singleton(&env[v.0 as usize]).is_some())
            {
                let mut m = BTreeMap::new();
                for (k, v) in fields {
                    m.insert(k.clone(), as_singleton(&env[v.0 as usize]).unwrap().clone());
                }
                let rec = Value::Record(Rc::new(Record(m)));
                return (singleton(rec.clone()), false, Some(Op::Const(rec)));
            }
            let mut shape_fields = BTreeMap::new();
            for (k, v) in fields {
                shape_fields.insert(k.clone(), env[v.0 as usize].clone());
            }
            (
                sets::intersect_constraints(
                    Value::Nature(Nature::Record),
                    Value::Shape(Rc::new(Shape {
                        fields: shape_fields,
                        predicate: None,
                    })),
                ),
                false,
                None,
            )
        }

        Op::UpdateRecord { base, overrides } => {
            let mut shape_fields = extract_shape_fields(&env[base.0 as usize]);
            for (k, v) in overrides {
                shape_fields.insert(k.clone(), env[v.0 as usize].clone());
            }
            if !shape_fields.is_empty() {
                (
                    sets::intersect_constraints(
                        Value::Nature(Nature::Record),
                        Value::Shape(Rc::new(Shape {
                            fields: shape_fields,
                            predicate: None,
                        })),
                    ),
                    false,
                    None,
                )
            } else {
                (Value::Nature(Nature::Record), false, None)
            }
        }

        Op::MakeSeq(items) => {
            let cs: Vec<Value> = items.iter().map(|v| env[v.0 as usize].clone()).collect();
            (Value::TupleShape(Rc::new(TupleShape(cs))), false, None)
        }

        Op::MakeEnumeratedSet(items) => {
            if items
                .iter()
                .all(|v| as_singleton(&env[v.0 as usize]).is_some())
            {
                let mut vals = Vec::with_capacity(items.len());
                for v in items {
                    let elem = as_singleton(&env[v.0 as usize]).unwrap().clone();
                    if !vals.iter().any(|e| same(e, &elem)) {
                        vals.push(elem);
                    }
                }
                let es = Value::EnumeratedSet(Rc::new(EnumeratedSet(vals)));
                return (singleton(es.clone()), false, Some(Op::Const(es)));
            }
            (Value::Nature(Nature::EnumeratedSet), false, None)
        }

        Op::MakeLabelSet(name) => {
            let ls = Value::LabelSet(Rc::new(LabelSet(name.clone())));
            (singleton(ls.clone()), false, Some(Op::Const(ls)))
        }

        Op::SetField { base, field, value } => {
            let base_c = &env[base.0 as usize];
            let nat = single_nature_of(base_c);
            if matches!(nat, Some(Nature::Record)) {
                let mut shape_fields = extract_shape_fields(base_c);
                shape_fields.insert(field.clone(), env[value.0 as usize].clone());
                (
                    sets::intersect_constraints(
                        Value::Nature(Nature::Record),
                        Value::Shape(Rc::new(Shape {
                            fields: shape_fields,
                            predicate: None,
                        })),
                    ),
                    false,
                    None,
                )
            } else {
                (
                    nat.map(Value::Nature).unwrap_or(Value::UniversalSet),
                    false,
                    None,
                )
            }
        }

        Op::SetIndex { .. } => (Value::Nature(Nature::Seq), false, None),

        Op::MakeEnum { origin, symbols } => {
            let mut set = std::collections::BTreeSet::new();
            if symbols.iter().all(|s| set.insert(s.clone())) {
                let ev = Value::Nature(Nature::Enum(Rc::new(crate::model::EnumDef {
                    origin: *origin,
                    symbols: set,
                })));
                return (singleton(ev.clone()), false, Some(Op::Const(ev)));
            }
            (
                empty_set(),
                false,
                Some(Op::TrapError {
                    message: "duplicate symbol in enum definition".to_string(),
                }),
            )
        }

        Op::MakeTupleShape(_) | Op::MakeShape { .. } => (Value::Nature(Nature::Shape), false, None),

        Op::MakePredicateSet { .. } => (Value::Nature(Nature::PredicateSet), false, None),

        Op::MakeStruct { .. } => (Value::Nature(Nature::Nature), false, None),

        Op::MakeTrait { .. } => (Value::Nature(Nature::Trait), false, None),

        Op::MakeParamSpace { .. } => (Value::Nature(Nature::ParamSpace), false, None),

        Op::MakeSignature { .. } => (Value::Nature(Nature::Signature), false, None),

        Op::MakeMutual { .. } => (Value::Nature(Nature::Record), false, None),

        Op::MakeClosure { .. } => (Value::Nature(Nature::Computation), false, None),

        Op::SpreadCall { callee, .. } => {
            let callee_c = &env[callee.0 as usize];
            if let Some(bound) = crate::ir::query::extract_constraint_result_bound(callee_c) {
                return (bound, false, None);
            }
            if let Some(callee_val) = as_singleton(callee_c).cloned() {
                if let Some((res_c, res_nv)) =
                    infer_fallback_call_result(eval, &callee_val, &[], &[], env)
                {
                    return (res_c, res_nv, None);
                }
            }
            (Value::UniversalSet, true, None)
        }

        Op::EnumStart { .. } | Op::EnumRead { .. } | Op::EnumNext { .. } => {
            (Value::UniversalSet, false, None)
        }

        Op::EnumLive { .. } => (Value::Nature(Nature::Bool), false, None),

        Op::ImplTrait { .. }
        | Op::DefineGlobal { .. }
        | Op::StoreGlobal { .. }
        | Op::CheckGlobalMut { .. }
        | Op::CheckDecl { .. }
        | Op::CheckLabel { .. }
        | Op::StabilityPush
        | Op::StabilityMergeTop
        | Op::StabilityMergeShortCircuit { .. } => (Value::UniversalSet, true, None),

        Op::DynamicCall {
            callee,
            unnamed,
            named,
            belongs_range_receiver,
            pure_eval: _,
        } => {
            let callee_c = &env[callee.0 as usize];
            if belongs_range_receiver.is_none() {
                // Try devirtualizing known callees (TraitDispatcher, UserLambda, NativeId).
                if let Some(callee_val) = as_singleton(callee_c).cloned() {
                    if let Some((res_c, res_nv, new_op)) = try_devirtualize_call(
                        store,
                        eval,
                        &callee_val,
                        unnamed,
                        named,
                        env,
                        registry_mode,
                        stats,
                    ) {
                        return (res_c, res_nv, Some(new_op));
                    }
                    if let Some((res_c, res_nv)) =
                        infer_fallback_call_result(eval, &callee_val, unnamed, named, env)
                    {
                        return (res_c, res_nv, None);
                    }
                }
            }
            if let Some(bound) = crate::ir::query::extract_constraint_result_bound(callee_c) {
                return (bound, false, None);
            }
            (Value::UniversalSet, true, None)
        }

        Op::DirectCall { instance, .. } => {
            let summary = store.instance(*instance).summary.clone();
            (summary.result_constraint, !summary.produces_value, None)
        }

        Op::NativeCall { id, .. } => {
            let res_c = native_result_constraint(*id);
            (res_c, native_may_be_no_value(*id), None)
        }

        Op::Guard(_) | Op::TrapError { .. } | Op::RegistryBarrier => {
            (Value::UniversalSet, true, None)
        }

        Op::Panic { .. } => (empty_set(), true, None),
    }
}

fn native_may_be_no_value(id: NativeId) -> bool {
    matches!(
        id,
        NativeId::ComputePromise
            | NativeId::ComputePanic
            | NativeId::IoPrint
            | NativeId::IoWrite
            | NativeId::SysExit
            | NativeId::TestingExpect
            | NativeId::TestingExpectStdout
            | NativeId::TestingExpectStderr
            | NativeId::TestingExpectExit
            | NativeId::TestingExpectWarning
            | NativeId::TestingInjectStdin
            | NativeId::TestingReplaceArgs
    )
}

/// Attempts to devirtualize a `DynamicCall` whose callee is a known singleton
/// (`TraitDispatcher`, `UserLambda`, or `Native`).
#[allow(clippy::too_many_arguments)]
fn try_devirtualize_call(
    store: &mut IrStore,
    eval: &mut Evaluator,
    callee_val: &Value,
    unnamed: &[ValId],
    named: &[(String, ValId)],
    env: &[Value],
    registry_mode: RegistryMode,
    stats: &mut RefineStats,
) -> Option<(Value, bool, Op)> {
    // 1. Value-dispatched trait call: `Trait.field(recv, ...)`
    if let Value::TraitDispatcher(tr, field) = callee_val {
        let recv_id = *unnamed.first()?;
        let recv_nat = single_nature_of(&env[recv_id.0 as usize])?;
        let impl_sv = eval.registry.get_implementation(tr, &recv_nat)?;
        let op_fn = impl_sv.members.get(field.as_ref())?.clone();
        return try_devirtualize_call(
            store,
            eval,
            &op_fn,
            unnamed,
            named,
            env,
            registry_mode,
            stats,
        );
    }

    // 2. UserLambda (or resolved RecursiveKnot)
    let Value::Computation(comp) = callee_val else {
        return None;
    };
    let recursive_declared_bound = if let Computation::RecursiveKnot { key, .. } = comp.as_ref() {
        if eval
            .active_recursive_ranges
            .iter()
            .any(|(k, _)| crate::model::same::same_recursive_key(k, key))
        {
            return None;
        }
        let bound = comp
            .declared_constraint()
            .and_then(|dc| crate::ir::query::extract_constraint_result_bound(&dc));
        if !registry_mode.is_frozen() && bound.is_some() {
            return None;
        }
        bound
    } else {
        None
    };
    let resolved = match comp.as_ref() {
        Computation::RecursiveKnot { .. } => comp.try_target()?,
        _ => comp.clone(),
    };

    match resolved.as_ref() {
        Computation::UserLambda {
            origin,
            param_space,
            param_order,
            param_names,
            captures,
            lexical_finals,
            result_constraint,
            ..
        } => {
            if !lexical_finals.is_empty()
                || matches!(result_constraint, Some(ResultConstraint::Dependent(_)))
            {
                return None;
            }
            // Map unnamed + named args to `param_names` order (only if all params are supplied
            // without requiring runtime defaults not yet in SSA; simple & exact).
            let mut arg_by_name: HashMap<String, ValId> = HashMap::new();
            for (k, v) in named {
                if !param_space.fields.contains_key(k) || arg_by_name.contains_key(k) {
                    return None;
                }
                arg_by_name.insert(k.clone(), *v);
            }
            let avail_pos: Vec<String> = param_order
                .iter()
                .filter(|p| !arg_by_name.contains_key(*p))
                .cloned()
                .collect();
            if unnamed.len() > avail_pos.len() {
                return None;
            }
            for (u, pname) in unnamed.iter().zip(avail_pos) {
                arg_by_name.insert(pname, *u);
            }
            // Require all parameters supplied (defaults could be materialized, skipped if missing).
            if param_names.iter().any(|p| !arg_by_name.contains_key(p)) {
                return None;
            }
            // Verify parameter constraints are satisfied statically before eliding dynamic check.
            let frozen_mode = registry_mode.is_frozen();
            for pname in param_names {
                let arg_id = arg_by_name[pname];
                if let Some(expected_c) = param_space.fields.get(pname) {
                    let actual_c = &env[arg_id.0 as usize];
                    if !safe_try_subset(eval, actual_c, expected_c, frozen_mode) {
                        return None;
                    }
                }
            }
            if param_space.predicate.is_some() {
                return None;
            }

            // Ensure template exists for this lambda (keyed by (origin, fixed_result)).
            let tid = crate::ir::lower::Lowerer::lower_user_lambda(
                store,
                format!("fn@{origin}"),
                &resolved,
            )
            .ok()?;

            let cap_constraints: Vec<Value> =
                captures.iter().map(|(_, v)| singleton(v.clone())).collect();
            let arg_vals: Vec<ValId> = param_names.iter().map(|p| arg_by_name[p]).collect();
            let arg_constraints: Vec<Value> = arg_vals
                .iter()
                .map(|v| env[v.0 as usize].clone())
                .collect();

            // Specialize / lookup via reconciliation layer!
            let target_inst = crate::ir::specialize::get_or_specialize(
                store,
                eval,
                tid,
                cap_constraints,
                arg_constraints,
                registry_mode,
            );
            let summary = &store.instance(target_inst).summary;
            let mut res_c = summary.result_constraint.clone();
            let mut res_nv = !summary.produces_value;
            if let Some(bound) = recursive_declared_bound {
                res_c = intersect_sets(&res_c, &bound);
                res_nv = false;
            }

            if captures.is_empty()
                || store
                    .instance(target_inst)
                    .key
                    .capture_constraints
                    .iter()
                    .all(|c| as_singleton(c).is_some())
            {
                stats.calls_devirtualized += 1;
                return Some((
                    res_c,
                    res_nv,
                    Op::DirectCall {
                        instance: target_inst,
                        captures: Vec::new(),
                        args: arg_vals,
                    },
                ));
            }
            None
        }

        Computation::Native {
            id,
            param_space,
            param_order,
            captures,
            ..
        } => {
            if param_space.predicate.is_some() || !captures.is_empty() {
                return None;
            }
            let mut arg_by_name: HashMap<String, ValId> = HashMap::new();
            for (k, v) in named {
                if !param_space.fields.contains_key(k) || arg_by_name.contains_key(k) {
                    return None;
                }
                arg_by_name.insert(k.clone(), *v);
            }
            let avail_pos: Vec<String> = param_order
                .iter()
                .filter(|p| !arg_by_name.contains_key(*p))
                .cloned()
                .collect();
            if unnamed.len() > avail_pos.len() {
                return None;
            }
            for (u, pname) in unnamed.iter().zip(avail_pos) {
                arg_by_name.insert(pname, *u);
            }
            if param_space
                .fields
                .keys()
                .any(|k| !arg_by_name.contains_key(k))
            {
                return None;
            }
            let frozen_mode = registry_mode.is_frozen();
            for (k, expected_c) in &param_space.fields {
                let arg_id = arg_by_name[k];
                let actual_c = &env[arg_id.0 as usize];
                if !safe_try_subset(eval, actual_c, expected_c, frozen_mode) {
                    return None;
                }
            }
            let mut pairs = Vec::with_capacity(arg_by_name.len());
            for k in param_space.fields.keys() {
                pairs.push((k.clone(), arg_by_name[k]));
            }
            if *id == crate::model::NativeId::ComputePromise {
                if let Some(&(_, cond_v)) = pairs.first() {
                    let cond_c = &env[cond_v.0 as usize];
                    if matches!(cond_c, Value::Nature(Nature::Bool))
                        || matches!(as_singleton(cond_c), Some(Value::Bool(_)))
                    {
                        stats.calls_devirtualized += 1;
                        return Some((
                            Value::UniversalSet,
                            true,
                            Op::Guard(GuardOp::Promise { cond: cond_v }),
                        ));
                    }
                }
            }
            if *id == crate::model::NativeId::ComputePanic {
                if let Some(&(_, msg_v)) = pairs.first() {
                    let msg_c = &env[msg_v.0 as usize];
                    let is_str = sets::try_subset(
                        eval,
                        msg_c,
                        &Value::Nature(Nature::String),
                        eval.config.proof_budget,
                        None,
                    )
                    .ok()
                        == Some(Some(true));
                    if is_str {
                        stats.calls_devirtualized += 1;
                        return Some((empty_set(), true, Op::Panic { message: msg_v }));
                    }
                }
            }
            stats.calls_devirtualized += 1;
            Some((
                native_result_constraint(*id),
                native_may_be_no_value(*id),
                Op::NativeCall {
                    id: *id,
                    args: pairs,
                },
            ))
        }

        _ => None,
    }
}

struct InlineCandidate {
    params: Vec<ValId>,
    insts: Vec<Inst>,
    ret_v: ValId,
    cap_consts: Vec<Value>,
}

/// Inlines trivial single-block non-recursive `DirectCall` callees directly into `caller_id`.
fn inline_trivial_direct_calls(store: &mut IrStore, caller_id: InstanceId) -> usize {
    let mut inlined = 0;

    // Collect candidate single-block callees (<= 8 instructions, non-recursive, ends in Return(Some(v))).
    let mut candidates: HashMap<InstanceId, InlineCandidate> = HashMap::new();
    {
        let caller = store.instance(caller_id);
        for bb in &caller.blocks {
            for inst in &bb.insts {
                if let Op::DirectCall {
                    instance: callee_id,
                    ..
                } = &inst.op
                {
                    if *callee_id == caller_id || candidates.contains_key(callee_id) {
                        continue;
                    }
                    let callee = store.instance(*callee_id);
                    if callee.refined
                        && callee.blocks.len() == 1
                        && callee.blocks[0].insts.len() <= 8
                        && callee.summary.remaining_error_guards == 0
                        && callee.summary.remaining_trap_errors == 0
                    {
                        if let Terminator::Return(Some(ret_v)) = callee.blocks[0].term {
                            // Ensure callee doesn't call itself or contain frame-sensitive ops
                            // whose lexical_finals isolation would change if inlined.
                            let disqualified = callee.blocks[0].insts.iter().any(|i| {
                                matches!(
                                    i.op,
                                    Op::DirectCall { instance, .. } if instance == *callee_id
                                ) || matches!(
                                    i.op,
                                    Op::CheckDecl { .. }
                                        | Op::MakeClosure { .. }
                                        | Op::MakeShape { .. }
                                        | Op::MakePredicateSet { .. }
                                        | Op::MakeStruct { .. }
                                        | Op::MakeTrait { .. }
                                        | Op::MakeParamSpace { .. }
                                        | Op::MakeSignature {
                                            result: Some(crate::ir::types::IrResultClause::Dependent { .. }),
                                            ..
                                        }
                                        | Op::MakeMutual { .. }
                                        | Op::Guard(GuardOp::PromiseBelongs { .. })
                                )
                            });
                            if !disqualified {
                                let params: Vec<ValId> =
                                    callee.blocks[0].params.iter().map(|p| p.val).collect();
                                let cap_consts: Vec<Value> = callee
                                    .key
                                    .capture_constraints
                                    .iter()
                                    .filter_map(|c| as_singleton(c).cloned())
                                    .collect();
                                if cap_consts.len() == callee.capture_names.len() {
                                    candidates.insert(
                                        *callee_id,
                                        InlineCandidate {
                                            params,
                                            insts: callee.blocks[0].insts.clone(),
                                            ret_v,
                                            cap_consts,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return 0;
    }

    let caller = store.instance_mut(caller_id);
    for bb_idx in 0..caller.blocks.len() {
        let old_insts = std::mem::take(&mut caller.blocks[bb_idx].insts);
        let mut new_insts = Vec::with_capacity(old_insts.len());
        for inst in old_insts {
            if let Op::DirectCall {
                instance: callee_id,
                captures,
                args,
            } = &inst.op
            {
                if let Some(InlineCandidate {
                    params: callee_params,
                    insts: callee_insts,
                    ret_v,
                    cap_consts,
                }) = candidates.get(callee_id)
                {
                    let mut val_map: HashMap<ValId, ValId> = HashMap::new();
                    let num_caps = cap_consts.len();
                    if captures.is_empty() {
                        for (p, cv) in callee_params.iter().take(num_caps).zip(cap_consts) {
                            let new_v = ValId(caller.next_val);
                            caller.next_val += 1;
                            caller.val_constraints.push(singleton(cv.clone()));
                            new_insts.push(Inst {
                                result: Some(new_v),
                                span: inst.span,
                                op: Op::Const(cv.clone()),
                            });
                            val_map.insert(*p, new_v);
                        }
                    } else {
                        for (p, c_arg) in callee_params.iter().take(num_caps).zip(captures) {
                            val_map.insert(*p, *c_arg);
                        }
                    }
                    for (p, arg) in callee_params.iter().skip(num_caps).zip(args) {
                        val_map.insert(*p, *arg);
                    }
                    for ci in callee_insts {
                        let mut cloned = ci.clone();
                        remap_op_vals(&mut cloned.op, &|v| *val_map.get(&v).unwrap_or(&v));
                        if let Some(old_res) = cloned.result {
                            let new_v = ValId(caller.next_val);
                            caller.next_val += 1;
                            caller.val_constraints.push(Value::UniversalSet);
                            val_map.insert(old_res, new_v);
                            cloned.result = Some(new_v);
                        }
                        new_insts.push(cloned);
                    }
                    if let Some(call_res) = inst.result {
                        let mapped_ret = *val_map.get(ret_v).unwrap_or(ret_v);
                        new_insts.push(Inst {
                            result: Some(call_res),
                            span: inst.span,
                            op: Op::Copy(mapped_ret),
                        });
                    }
                    inlined += 1;
                    continue;
                }
            }
            new_insts.push(inst);
        }
        caller.blocks[bb_idx].insts = new_insts;
    }

    inlined
}

fn refine_condition_in_env(
    cond: ValId,
    truth: bool,
    def_ops: &HashMap<ValId, Op>,
    env: &mut [Value],
    eval: &mut Evaluator,
    frozen_mode: bool,
) {
    env[cond.0 as usize] = singleton(Value::Bool(truth));
    let Some(op) = def_ops.get(&cond) else {
        return;
    };
    match op {
        Op::Copy(inner) => refine_condition_in_env(*inner, truth, def_ops, env, eval, frozen_mode),
        Op::Unary {
            op: UnaryOp::Not,
            operand,
        } => refine_condition_in_env(*operand, !truth, def_ops, env, eval, frozen_mode),
        Op::Binary { op, left, right } => match op {
            BinaryOp::In | BinaryOp::NotIn => {
                let effective_in = if *op == BinaryOp::In { truth } else { !truth };
                if let Some(target_set) = as_singleton(&env[right.0 as usize]).cloned() {
                    if !frozen_mode
                        && !effective_in
                        && sets::constraint_depends_on_open_trait(eval, &target_set)
                    {
                        return;
                    }
                    let prev = env[left.0 as usize].clone();
                    env[left.0 as usize] = if effective_in {
                        intersect_sets(&prev, &target_set)
                    } else {
                        subtract_sets(&prev, &target_set)
                    };
                }
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                let is_eq = if *op == BinaryOp::Eq { truth } else { !truth };
                if let Some(rv) = as_singleton(&env[right.0 as usize]).cloned() {
                    let s = singleton(rv);
                    let prev = env[left.0 as usize].clone();
                    env[left.0 as usize] = if is_eq {
                        intersect_sets(&prev, &s)
                    } else {
                        subtract_sets(&prev, &s)
                    };
                } else if let Some(lv) = as_singleton(&env[left.0 as usize]).cloned() {
                    let s = singleton(lv);
                    let prev = env[right.0 as usize].clone();
                    env[right.0 as usize] = if is_eq {
                        intersect_sets(&prev, &s)
                    } else {
                        subtract_sets(&prev, &s)
                    };
                }
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let eff_op = if truth {
                    *op
                } else {
                    match op {
                        BinaryOp::Lt => BinaryOp::Ge,
                        BinaryOp::Le => BinaryOp::Gt,
                        BinaryOp::Gt => BinaryOp::Le,
                        BinaryOp::Ge => BinaryOp::Lt,
                        _ => unreachable!(),
                    }
                };
                let li = IntInterval::from_set(&env[left.0 as usize]);
                let ri = IntInterval::from_set(&env[right.0 as usize]);
                if let (
                    IntInterval::Range { lo: l_lo, hi: l_hi },
                    IntInterval::Range { lo: r_lo, hi: r_hi },
                ) = (li, ri)
                {
                    let one = ChirpInt::from_i64(1);
                    let (new_l_bound, new_r_bound) = match eff_op {
                        BinaryOp::Lt => (
                            IntInterval::Range {
                                lo: None,
                                hi: r_hi.as_ref().map(|u| u.sub(&one)),
                            },
                            IntInterval::Range {
                                lo: l_lo.as_ref().map(|l| l.add(&one)),
                                hi: None,
                            },
                        ),
                        BinaryOp::Le => (
                            IntInterval::Range {
                                lo: None,
                                hi: r_hi.clone(),
                            },
                            IntInterval::Range {
                                lo: l_lo.clone(),
                                hi: None,
                            },
                        ),
                        BinaryOp::Gt => (
                            IntInterval::Range {
                                lo: r_lo.as_ref().map(|l| l.add(&one)),
                                hi: None,
                            },
                            IntInterval::Range {
                                lo: None,
                                hi: l_hi.as_ref().map(|u| u.sub(&one)),
                            },
                        ),
                        BinaryOp::Ge => (
                            IntInterval::Range {
                                lo: r_lo.clone(),
                                hi: None,
                            },
                            IntInterval::Range {
                                lo: None,
                                hi: l_hi.clone(),
                            },
                        ),
                        _ => unreachable!(),
                    };
                    let l_cur = IntInterval::Range { lo: l_lo, hi: l_hi };
                    let r_cur = IntInterval::Range { lo: r_lo, hi: r_hi };
                    env[left.0 as usize] = l_cur.intersect(&new_l_bound).to_set();
                    env[right.0 as usize] = r_cur.intersect(&new_r_bound).to_set();
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn env_has_contradiction(env: &[Value]) -> bool {
    env.iter().any(is_empty_set)
}

fn compute_summary(
    store: &IrStore,
    eval: &mut Evaluator,
    instance_id: InstanceId,
    registry_mode: RegistryMode,
    val_may_be_no_value: &[bool],
    return_constraints: &[(Value, bool)],
) -> InstanceSummary {
    let inst = store.instance(instance_id);
    let rpo = compute_rpo(&inst.blocks);
    let mut result_ranges: Vec<Value> = Vec::new();
    let mut produces_value = true;
    let mut is_pure = true;
    let mut has_loops = false;
    let mut relies_on_open_registry = false;
    let mut remaining_error_guards = 0;
    let mut remaining_trap_errors = 0;
    let mut remaining_promises = 0;
    let open_mode = !registry_mode.is_frozen();

    for &bb_id in &rpo {
        let bb = &inst.blocks[bb_id.0 as usize];
        if bb.is_loop_header {
            has_loops = true;
        }
        for i in &bb.insts {
            match &i.op {
                Op::Guard(g) => {
                    if g.can_raise_error() {
                        remaining_error_guards += 1;
                    } else {
                        remaining_promises += 1;
                    }
                    if open_mode {
                        if let GuardOp::Belongs { set, .. } = g {
                            if let Some(target_set) = as_singleton(inst.constraint_of(*set)) {
                                if sets::constraint_depends_on_open_trait(eval, target_set) {
                                    relies_on_open_registry = true;
                                }
                            }
                        }
                    }
                }
                Op::TrapError { .. } => {
                    remaining_trap_errors += 1;
                }
                Op::LoadGlobal(name) => {
                    if !eval.env.get(name).is_some_and(|b| !b.is_mut) {
                        is_pure = false;
                    }
                }
                Op::EnumStart { .. }
                | Op::EnumLive { .. }
                | Op::EnumRead { .. }
                | Op::EnumNext { .. }
                | Op::Unary {
                    op: UnaryOp::Deref, ..
                } => {
                    is_pure = false;
                }
                Op::Unary {
                    op: UnaryOp::Neg,
                    operand,
                } => {
                    if !matches!(single_nature_of(inst.constraint_of(*operand)), Some(Nature::Int)) {
                        is_pure = false;
                    }
                }
                Op::Index { base, .. } => {
                    if !matches!(
                        single_nature_of(inst.constraint_of(*base)),
                        Some(Nature::Seq | Nature::Trait)
                    ) {
                        is_pure = false;
                    }
                }
                Op::Binary { op, left, right } => {
                    match op {
                        BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod
                        | BinaryOp::Lt
                        | BinaryOp::Le
                        | BinaryOp::Gt
                        | BinaryOp::Ge
                        | BinaryOp::RangeHalf
                        | BinaryOp::RangeClosed => {
                            let ln = single_nature_of(inst.constraint_of(*left));
                            let rn = single_nature_of(inst.constraint_of(*right));
                            if !matches!((ln, rn), (Some(Nature::Int), Some(Nature::Int))) {
                                is_pure = false;
                            }
                        }
                        BinaryOp::In | BinaryOp::NotIn => {
                            if let Some(target_set) = as_singleton(inst.constraint_of(*right)) {
                                if open_mode
                                    && sets::constraint_depends_on_open_trait(eval, target_set)
                                {
                                    relies_on_open_registry = true;
                                }
                                if !is_pure_builtin_set_for_fold(
                                    target_set,
                                    eval,
                                    !open_mode,
                                ) {
                                    is_pure = false;
                                }
                            } else {
                                is_pure = false;
                            }
                        }
                        _ => {}
                    }
                }
                Op::DynamicCall { .. }
                | Op::SpreadCall { .. }
                | Op::DefineGlobal { .. }
                | Op::StoreGlobal { .. }
                | Op::CheckGlobalMut { .. } => {
                    is_pure = false;
                }
                Op::ImplTrait { .. } => {
                    is_pure = false;
                    if open_mode {
                        relies_on_open_registry = true;
                    }
                }
                Op::DirectCall {
                    instance: callee_id,
                    ..
                } => {
                    if *callee_id == instance_id {
                        has_loops = true; // recursive
                    } else {
                        let cs = &store.instance(*callee_id).summary;
                        if !cs.is_pure {
                            is_pure = false;
                        }
                        if !cs.is_terminating {
                            has_loops = true;
                        }
                        if open_mode && cs.relies_on_open_registry {
                            relies_on_open_registry = true;
                        }
                    }
                }
                Op::NativeCall { id, .. } => {
                    if !id.is_pure() {
                        is_pure = false;
                    }
                    if !id.is_terminating() {
                        has_loops = true;
                    }
                }
                Op::RegistryBarrier => {
                    is_pure = false;
                    if open_mode {
                        relies_on_open_registry = true;
                    }
                }
                _ => {}
            }
        }
        if let Terminator::Return(opt_v) = &bb.term {
            if return_constraints.is_empty() {
                match opt_v {
                    Some(v) => {
                        if val_may_be_no_value.get(v.0 as usize).copied().unwrap_or(false) {
                            produces_value = false;
                        }
                        result_ranges.push(inst.constraint_of(*v).clone());
                    }
                    None => produces_value = false,
                }
            }
        }
    }

    if !return_constraints.is_empty() {
        for (c, nv) in return_constraints {
            if *nv {
                produces_value = false;
            }
            if !is_empty_set(c) || !*nv {
                result_ranges.push(c.clone());
            }
        }
    }

    let result_constraint = if result_ranges.is_empty() {
        empty_set()
    } else {
        let mut acc = result_ranges[0].clone();
        for r in &result_ranges[1..] {
            acc = union_sets(acc, r.clone());
        }
        acc
    };

    let refined_at_revision = match registry_mode {
        RegistryMode::Open { revision } => Some(revision),
        RegistryMode::FrozenSnapshot { .. } => None,
    };

    InstanceSummary {
        result_constraint,
        produces_value,
        is_pure,
        is_terminating: !has_loops,
        remaining_error_guards,
        remaining_trap_errors,
        remaining_promises,
        relies_on_open_registry,
        refined_at_revision,
    }
}

pub(crate) fn compute_rpo(blocks: &[BasicBlock]) -> Vec<BlockId> {
    let mut visited = vec![false; blocks.len()];
    let mut postorder = Vec::new();
    fn dfs(bb: BlockId, blocks: &[BasicBlock], visited: &mut [bool], out: &mut Vec<BlockId>) {
        if visited[bb.0 as usize] {
            return;
        }
        visited[bb.0 as usize] = true;
        match &blocks[bb.0 as usize].term {
            Terminator::Jump { target, .. } => dfs(*target, blocks, visited, out),
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                dfs(*else_bb, blocks, visited, out);
                dfs(*then_bb, blocks, visited, out);
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
        out.push(bb);
    }
    if !blocks.is_empty() {
        dfs(BlockId(0), blocks, &mut visited, &mut postorder);
    }
    postorder.reverse();
    postorder
}

fn bind_edge_args(target_bb: &BasicBlock, args: &[ValId], env: &mut AbsEnv) {
    let vals: Vec<(Value, bool)> = args
        .iter()
        .map(|a| (env.vals[a.0 as usize].clone(), env.may_be_no_value[a.0 as usize]))
        .collect();
    for (p, (v, nv)) in target_bb.params.iter().zip(vals) {
        env.vals[p.val.0 as usize] = v;
        env.may_be_no_value[p.val.0 as usize] = nv;
    }
}

fn merge_envs(envs: &[AbsEnv]) -> AbsEnv {
    if envs.len() == 1 {
        return envs[0].clone();
    }
    let len = envs[0].vals.len();
    let mut out_vals = Vec::with_capacity(len);
    let mut out_nv = Vec::with_capacity(len);
    for i in 0..len {
        let mut acc = envs[0].vals[i].clone();
        let mut nv = envs[0].may_be_no_value[i];
        for other in &envs[1..] {
            acc = quick_union(acc, other.vals[i].clone());
            nv |= other.may_be_no_value[i];
        }
        out_vals.push(acc);
        out_nv.push(nv);
    }
    AbsEnv {
        vals: out_vals,
        may_be_no_value: out_nv,
    }
}

fn quick_union(a: Value, b: Value) -> Value {
    if same(&a, &b) {
        return a;
    }
    if is_empty_set(&a) {
        return b;
    }
    if is_empty_set(&b) {
        return a;
    }
    if matches!(a, Value::UniversalSet) || matches!(b, Value::UniversalSet) {
        return Value::UniversalSet;
    }
    if let (Value::EnumeratedSet(ea), Value::EnumeratedSet(eb)) = (&a, &b) {
        let mut items = ea.0.clone();
        for v in &eb.0 {
            if !items.iter().any(|x| same(x, v)) {
                items.push(v.clone());
            }
        }
        if items.len() == 2
            && items.iter().any(|v| matches!(v, Value::Bool(true)))
            && items.iter().any(|v| matches!(v, Value::Bool(false)))
        {
            return Value::Nature(Nature::Bool);
        }
        if items.len() <= 8 {
            return Value::EnumeratedSet(Rc::new(EnumeratedSet(items)));
        }
    }
    // Join integer intervals cleanly!
    let ia = IntInterval::from_set(&a);
    let ib = IntInterval::from_set(&b);
    if !matches!(ia, IntInterval::NotInt) && !matches!(ib, IntInterval::NotInt) {
        return ia.join(&ib).to_set();
    }
    Value::ComposedSet(Rc::new(ComposedSet::Union(a, b)))
}

fn union_sets(a: Value, b: Value) -> Value {
    let quick = quick_union(a.clone(), b.clone());
    if !matches!(quick, Value::ComposedSet(_)) {
        return quick;
    }
    sets::union_ranges(a, b)
}

fn intersect_sets(a: &Value, b: &Value) -> Value {
    if same(a, b) {
        return a.clone();
    }
    if is_empty_set(a) || is_empty_set(b) {
        return empty_set();
    }
    if matches!(a, Value::UniversalSet) {
        return b.clone();
    }
    if matches!(b, Value::UniversalSet) {
        return a.clone();
    }
    // Integer interval intersection
    let ia = IntInterval::from_set(a);
    let ib = IntInterval::from_set(b);
    if !matches!(ia, IntInterval::NotInt) && !matches!(ib, IntInterval::NotInt) {
        return ia.intersect(&ib).to_set();
    }
    // Label set on enum
    if let (Value::Nature(Nature::Enum(edef)), Value::LabelSet(ls)) = (a, b) {
        if edef.symbols.contains(&ls.0) {
            return singleton(Value::EnumValue(Rc::new(crate::model::EnumValue {
                def: edef.clone(),
                symbol: ls.0.clone(),
            })));
        }
        return empty_set();
    }
    sets::intersect_constraints(a.clone(), b.clone())
}

fn subtract_sets(a: &Value, b: &Value) -> Value {
    if same(a, b) || matches!(b, Value::UniversalSet) {
        return empty_set();
    }
    if is_empty_set(a) || is_empty_set(b) {
        return a.clone();
    }
    // Enumerated set subtraction
    if let Value::EnumeratedSet(ea) = a {
        let kept: Vec<Value> = ea
            .0
            .iter()
            .filter(|v| match b {
                Value::EnumeratedSet(eb) => !eb.contains(v),
                Value::Nature(n) => !same_nature(&v.nature(), n),
                Value::LabelSet(ls) => match v {
                    Value::EnumValue(ev) => ev.symbol != ls.0,
                    _ => true,
                },
                _ => true,
            })
            .cloned()
            .collect();
        return Value::EnumeratedSet(Rc::new(EnumeratedSet(kept)));
    }
    // Enum nature minus label set
    if let (Value::Nature(Nature::Enum(edef)), Value::LabelSet(ls)) = (a, b) {
        let kept: Vec<Value> = edef
            .symbols
            .iter()
            .filter(|s| s.as_str() != ls.0.as_str())
            .map(|s| {
                Value::EnumValue(Rc::new(crate::model::EnumValue {
                    def: edef.clone(),
                    symbol: s.clone(),
                }))
            })
            .collect();
        return Value::EnumeratedSet(Rc::new(EnumeratedSet(kept)));
    }
    // Bool minus {true} or {false}
    if matches!(a, Value::Nature(Nature::Bool)) {
        if let Some(Value::Bool(bv)) = as_singleton(b) {
            return singleton(Value::Bool(!bv));
        }
    }
    // Integer interval minus one-sided/two-sided range or singleton at boundary
    // (only when `b` is exact as an interval, avoiding unsound pruning like `(1..=3) \ {1, 3}`).
    if is_exact_int_interval(b) {
        if let (
            IntInterval::Range { lo: a_lo, hi: a_hi },
            IntInterval::Range { lo: b_lo, hi: b_hi },
        ) = (IntInterval::from_set(a), IntInterval::from_set(b))
        {
            let one = ChirpInt::from_i64(1);
            // If `b` covers `a` completely -> empty
            let covers_lo = match (&b_lo, &a_lo) {
                (None, _) => true,
                (Some(bl), Some(al)) => bl <= al,
                (Some(_), None) => false,
            };
            let covers_hi = match (&b_hi, &a_hi) {
                (None, _) => true,
                (Some(bu), Some(au)) => bu >= au,
                (Some(_), None) => false,
            };
            if covers_lo && covers_hi {
                return empty_set();
            }
            // If `b` cuts off the lower prefix of `a`: `a \ (..=bu)` -> `(bu+1)..=a_hi`
            if covers_lo {
                if let Some(bu) = b_hi {
                    let new_lo = bu.add(&one);
                    return IntInterval::Range {
                        lo: Some(match a_lo {
                            Some(al) => al.max(new_lo),
                            None => new_lo,
                        }),
                        hi: a_hi,
                    }
                    .to_set();
                }
            }
            // If `b` cuts off the upper suffix of `a`: `a \ (bl..)` -> `a_lo..=(bl-1)`
            if covers_hi {
                if let Some(bl) = b_lo {
                    let new_hi = bl.sub(&one);
                    return IntInterval::Range {
                        lo: a_lo,
                        hi: Some(match a_hi {
                            Some(au) => au.min(new_hi),
                            None => new_hi,
                        }),
                    }
                    .to_set();
                }
            }
        }
    }
    let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(b.clone())));
    sets::intersect_constraints(a.clone(), comp)
}

fn sets_provably_disjoint(
    eval: &mut Evaluator,
    a: &Value,
    b: &Value,
    frozen_mode: bool,
) -> bool {
    if is_empty_set(a) || is_empty_set(b) {
        return true;
    }
    if let (Some(na), Some(nb)) = (single_nature_of(a), single_nature_of(b)) {
        if !same_nature(&na, &nb) {
            return true;
        }
    }
    let ia = IntInterval::from_set(a);
    let ib = IntInterval::from_set(b);
    if !matches!(ia, IntInterval::NotInt)
        && !matches!(ib, IntInterval::NotInt)
        && matches!(ia.intersect(&ib), IntInterval::Empty)
    {
        return true;
    }
    if let (Some(va), Some(vb)) = (as_singleton(a), as_singleton(b)) {
        return !same(va, vb);
    }
    if let (Some(na), Value::Trait(tr)) = (single_nature_of(a), b) {
        if !eval.registry.implements(tr, &na)
            && (frozen_mode || eval.registry.is_pair_absence_permanent(tr, &na))
        {
            return true;
        }
    }
    if let (Value::Trait(tr), Some(nb)) = (a, single_nature_of(b)) {
        if !eval.registry.implements(tr, &nb)
            && (frozen_mode || eval.registry.is_pair_absence_permanent(tr, &nb))
        {
            return true;
        }
    }
    false
}

pub(crate) fn single_nature_of(set: &Value) -> Option<Nature> {
    match set {
        Value::Nature(n) => Some(n.clone()),
        Value::EnumeratedSet(es) if !es.0.is_empty() => {
            let first = es.0[0].nature();
            if es.0.iter().all(|v| same_nature(&v.nature(), &first)) {
                Some(first)
            } else {
                None
            }
        }
        Value::RangeSet(rs) => Some(rs.bound_nature()),
        Value::PredicateSet(ps) => single_nature_of(ps.domain()),
        Value::SeqOfSet(_) | Value::TupleShape(_) => Some(Nature::Seq),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => single_nature_of(a).or_else(|| single_nature_of(b)),
            ComposedSet::Union(a, b) => {
                let na = single_nature_of(a)?;
                let nb = single_nature_of(b)?;
                same_nature(&na, &nb).then_some(na)
            }
            _ => None,
        },
        _ => None,
    }
}

fn extract_shape_field(set: &Value, field: &str) -> Option<Value> {
    match set {
        Value::Shape(sh) => sh.fields.get(field).cloned(),
        Value::Nature(Nature::Struct(def)) => {
            def.try_shape().and_then(|sh| sh.fields.get(field).cloned())
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                extract_shape_field(a, field).or_else(|| extract_shape_field(b, field))
            }
            _ => None,
        },
        _ => match as_singleton(set) {
            Some(Value::Record(r)) => r.0.get(field).map(|v| singleton(v.clone())),
            Some(Value::StructValue(sv)) => sv.members.get(field).map(|v| singleton(v.clone())),
            _ => None,
        },
    }
}

fn extract_shape_fields(set: &Value) -> BTreeMap<String, Value> {
    match set {
        Value::Shape(sh) => sh.fields.clone(),
        Value::Nature(Nature::Struct(def)) => {
            def.try_shape().map(|s| s.fields.clone()).unwrap_or_default()
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                let mut fields = extract_shape_fields(a);
                for (k, v) in extract_shape_fields(b) {
                    fields.entry(k).or_insert(v);
                }
                fields
            }
            _ => BTreeMap::new(),
        },
        _ => match as_singleton(set) {
            Some(Value::Record(r)) => r
                .0
                .iter()
                .map(|(k, v)| (k.clone(), singleton(v.clone())))
                .collect(),
            Some(Value::StructValue(sv)) => sv
                .members
                .iter()
                .map(|(k, v)| (k.clone(), singleton(v.clone())))
                .collect(),
            _ => BTreeMap::new(),
        },
    }
}

fn extract_deref_target(set: &Value) -> Option<Value> {
    match set {
        Value::DerefSet(ds) => Some(ds.0.clone()),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                extract_deref_target(a).or_else(|| extract_deref_target(b))
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_known_set_constraint(eval: &Evaluator, c: &Value) -> bool {
    if let Some(v) = as_singleton(c) {
        return matches!(
            v,
            Value::UniversalSet
                | Value::Nature(_)
                | Value::EnumeratedSet(_)
                | Value::RangeSet(_)
                | Value::ComposedSet(_)
                | Value::Shape(_)
                | Value::TupleShape(_)
                | Value::SeqOfSet(_)
                | Value::LabelSet(_)
                | Value::DerefSet(_)
                | Value::Trait(_)
                | Value::Signature(_)
                | Value::PredicateSet(_)
        );
    }
    if let Some(set_tr) = &eval.registry.set_trait {
        if let Value::Trait(t) = c {
            if crate::model::same::same_trait(t, set_tr) {
                return true;
            }
        }
        if let Some(n) = single_nature_of(c) {
            return eval.registry.implements(set_tr, &n);
        }
    }
    false
}

fn is_provably_non_set(c: &Value) -> bool {
    matches!(
        single_nature_of(c),
        Some(Nature::Int | Nature::Bool | Nature::Char | Nature::String)
    )
}

fn set_trait_constraint(eval: &Evaluator) -> Value {
    eval.registry
        .set_trait
        .clone()
        .map(Value::Trait)
        .unwrap_or(Value::UniversalSet)
}

fn native_result_constraint(id: crate::model::NativeId) -> Value {
    use crate::model::NativeId;
    match id {
        NativeId::MathIntAdd
        | NativeId::MathIntSub
        | NativeId::MathIntMul
        | NativeId::MathIntDiv
        | NativeId::MathIntRem
        | NativeId::MathIntNeg
        | NativeId::SeqLen
        | NativeId::StrLen
        | NativeId::CharCodePoint => Value::Nature(Nature::Int),
        NativeId::ValuesSame
        | NativeId::MathIntLe
        | NativeId::MathCharLe
        | NativeId::MathStringLe
        | NativeId::ComputeIsPure
        | NativeId::ComputeIsTerminating
        | NativeId::TraitsImplements
        | NativeId::SetsEnumerable
        | NativeId::SetsFinite
        | NativeId::SetsIsSet => Value::Nature(Nature::Bool),
        NativeId::StrConcat | NativeId::StrSlice | NativeId::StrDisplay | NativeId::LabelsName => {
            Value::Nature(Nature::String)
        }
        NativeId::NaturesNatureOf => Value::Nature(Nature::Nature),
        _ => Value::UniversalSet,
    }
}

fn is_exact_int_interval(v: &Value) -> bool {
    match v {
        Value::Nature(Nature::Int) => true,
        Value::EnumeratedSet(es) => es.0.len() == 1 && matches!(es.0[0], Value::Int(_)),
        Value::RangeSet(rs) => matches!(rs.bound_nature(), Nature::Int),
        _ => false,
    }
}

fn widen_away_open_traits(eval: &Evaluator, c: &Value) -> Value {
    if !sets::constraint_depends_on_open_trait(eval, c) {
        return c.clone();
    }
    if let Value::ComposedSet(cs) = c {
        return match cs.as_ref() {
            ComposedSet::Intersection(a, b) => intersect_sets(
                &widen_away_open_traits(eval, a),
                &widen_away_open_traits(eval, b),
            ),
            ComposedSet::Union(a, b) => union_sets(
                widen_away_open_traits(eval, a),
                widen_away_open_traits(eval, b),
            ),
            ComposedSet::Complement(_) => Value::UniversalSet,
        };
    }
    if let Some(nat) = single_nature_of(c) {
        Value::Nature(nat)
    } else {
        Value::UniversalSet
    }
}

pub(crate) fn safe_try_subset(
    eval: &mut Evaluator,
    sub: &Value,
    sup: &Value,
    frozen_mode: bool,
) -> bool {
    if !frozen_mode && sets::constraint_depends_on_open_trait(eval, sup) {
        return false;
    }
    if !is_pure_builtin_set_for_fold(sup, eval, frozen_mode) {
        return false;
    }
    if same(sub, sup) {
        return true;
    }
    sets::try_subset(eval, sub, sup, eval.config.proof_budget, None).ok() == Some(Some(true))
}

fn is_pure_builtin_set_for_fold(v: &Value, eval: &Evaluator, frozen_mode: bool) -> bool {
    match v {
        Value::Nature(_)
        | Value::UniversalSet
        | Value::EnumeratedSet(_)
        | Value::LabelSet(_) => true,
        Value::RangeSet(rs) => matches!(
            rs.bound_nature(),
            Nature::Int | Nature::Char | Nature::String
        ),
        Value::TupleShape(ts) => ts
            .0
            .iter()
            .all(|c| is_pure_builtin_set_for_fold(c, eval, frozen_mode)),
        Value::SeqOfSet(s) => is_pure_builtin_set_for_fold(&s.0, eval, frozen_mode),
        Value::Shape(sh) => {
            sh.predicate.is_none()
                && sh
                    .fields
                    .values()
                    .all(|c| is_pure_builtin_set_for_fold(c, eval, frozen_mode))
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) | ComposedSet::Intersection(a, b) => {
                is_pure_builtin_set_for_fold(a, eval, frozen_mode)
                    && is_pure_builtin_set_for_fold(b, eval, frozen_mode)
            }
            ComposedSet::Complement(a) => is_pure_builtin_set_for_fold(a, eval, frozen_mode),
        },
        Value::Trait(tr) => frozen_mode || eval.registry.is_trait_sealed(tr),
        _ => false,
    }
}

fn const_fold_binary(
    eval: &mut Evaluator,
    op: BinaryOp,
    lv: &Value,
    rv: &Value,
    frozen_mode: bool,
) -> Option<Value> {
    if let (Value::Int(a), Value::Int(b)) = (lv, rv) {
        return match op {
            BinaryOp::Add => Some(Value::Int(a.add(b))),
            BinaryOp::Sub => Some(Value::Int(a.sub(b))),
            BinaryOp::Mul => Some(Value::Int(a.mul(b))),
            BinaryOp::Div => a.div(b).map(Value::Int),
            BinaryOp::Mod => a.rem(b).map(Value::Int),
            BinaryOp::Lt => Some(Value::Bool(a < b)),
            BinaryOp::Le => Some(Value::Bool(a <= b)),
            BinaryOp::Gt => Some(Value::Bool(a > b)),
            BinaryOp::Ge => Some(Value::Bool(a >= b)),
            BinaryOp::Eq => Some(Value::Bool(a == b)),
            BinaryOp::Ne => Some(Value::Bool(a != b)),
            BinaryOp::RangeHalf => Some(Value::RangeSet(Rc::new(RangeSet::two_bounded(
                lv.clone(),
                rv.clone(),
                RangeKind::HalfOpen,
            )))),
            BinaryOp::RangeClosed => Some(Value::RangeSet(Rc::new(RangeSet::two_bounded(
                lv.clone(),
                rv.clone(),
                RangeKind::Closed,
            )))),
            _ => None,
        };
    }
    match op {
        BinaryOp::Eq => Some(Value::Bool(same(lv, rv))),
        BinaryOp::Ne => Some(Value::Bool(!same(lv, rv))),
        BinaryOp::Union => Some(Value::ComposedSet(Rc::new(ComposedSet::Union(
            lv.clone(),
            rv.clone(),
        )))),
        BinaryOp::Intersect => Some(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
            lv.clone(),
            rv.clone(),
        )))),
        BinaryOp::Diff => {
            let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(rv.clone())));
            Some(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                lv.clone(),
                comp,
            ))))
        }
        BinaryOp::In | BinaryOp::NotIn => {
            if sets::require_set(eval, rv, None).is_ok()
                && is_pure_builtin_set_for_fold(rv, eval, frozen_mode)
                && !(!frozen_mode && sets::constraint_depends_on_open_trait(eval, rv))
            {
                if let Ok(b) = sets::belongs(eval, lv, rv, None) {
                    return Some(Value::Bool(if op == BinaryOp::In { b } else { !b }));
                }
            }
            None
        }
        _ => None,
    }
}

fn const_fold_unary(op: UnaryOp, v: &Value) -> Option<Value> {
    match op {
        UnaryOp::Not => match v {
            Value::Bool(b) => Some(Value::Bool(!b)),
            _ => None,
        },
        UnaryOp::Neg => match v {
            Value::Int(i) => Some(Value::Int(i.neg())),
            _ => None,
        },
        UnaryOp::Complement => Some(Value::ComposedSet(Rc::new(ComposedSet::Complement(
            v.clone(),
        )))),
        UnaryOp::DerefSet => Some(Value::DerefSet(Rc::new(DerefSet(v.clone())))),
        UnaryOp::CmpEq => Some(singleton(v.clone())),
        UnaryOp::CmpNe => Some(Value::ComposedSet(Rc::new(ComposedSet::Complement(
            singleton(v.clone()),
        )))),
        UnaryOp::CmpLt => Some(Value::RangeSet(Rc::new(RangeSet::below(v.clone(), false)))),
        UnaryOp::CmpLe => Some(Value::RangeSet(Rc::new(RangeSet::below(v.clone(), true)))),
        UnaryOp::CmpGt => Some(Value::RangeSet(Rc::new(RangeSet::above(v.clone(), false)))),
        UnaryOp::CmpGe => Some(Value::RangeSet(Rc::new(RangeSet::above(v.clone(), true)))),
        UnaryOp::Deref => None,
    }
}

fn eval_int_interval_cmp(op: BinaryOp, li: &IntInterval, ri: &IntInterval) -> Option<bool> {
    let (
        IntInterval::Range { lo: l1, hi: u1 },
        IntInterval::Range { lo: l2, hi: u2 },
    ) = (li, ri)
    else {
        return None;
    };
    match op {
        BinaryOp::Lt => {
            if let (Some(u), Some(l)) = (u1, l2) {
                if u < l {
                    return Some(true);
                }
            }
            if let (Some(l), Some(u)) = (l1, u2) {
                if l >= u {
                    return Some(false);
                }
            }
            None
        }
        BinaryOp::Le => {
            if let (Some(u), Some(l)) = (u1, l2) {
                if u <= l {
                    return Some(true);
                }
            }
            if let (Some(l), Some(u)) = (l1, u2) {
                if l > u {
                    return Some(false);
                }
            }
            None
        }
        BinaryOp::Gt => {
            if let (Some(l), Some(u)) = (l1, u2) {
                if l > u {
                    return Some(true);
                }
            }
            if let (Some(u), Some(l)) = (u1, l2) {
                if u <= l {
                    return Some(false);
                }
            }
            None
        }
        BinaryOp::Ge => {
            if let (Some(l), Some(u)) = (l1, u2) {
                if l >= u {
                    return Some(true);
                }
            }
            if let (Some(u), Some(l)) = (u1, l2) {
                if u < l {
                    return Some(false);
                }
            }
            None
        }
        _ => None,
    }
}

fn remap_op_vals(op: &mut Op, f: &dyn Fn(ValId) -> ValId) {
    match op {
        Op::Const(_)
        | Op::NoValue
        | Op::LoadGlobal(_)
        | Op::CheckGlobalMut { .. }
        | Op::MakeLabelSet(_)
        | Op::MakeEnum { .. }
        | Op::CheckDecl { .. }
        | Op::CheckLabel { .. }
        | Op::StabilityPush
        | Op::StabilityMergeTop
        | Op::TrapError { .. }
        | Op::RegistryBarrier => {}
        Op::DefineGlobal {
            value, constraint, ..
        } => {
            *value = f(*value);
            if let Some(c) = constraint {
                *c = f(*c);
            }
        }
        Op::StoreGlobal { value, .. } => *value = f(*value),
        Op::Copy(v)
        | Op::Unary { operand: v, .. }
        | Op::Panic { message: v }
        | Op::EnumStart { source: v, .. }
        | Op::EnumLive { cursor: v }
        | Op::EnumRead { cursor: v }
        | Op::EnumNext { cursor: v }
        | Op::StabilityMergeShortCircuit { rhs: v, .. } => *v = f(*v),
        Op::Binary { left, right, .. } => {
            *left = f(*left);
            *right = f(*right);
        }
        Op::GetField { obj, .. } => *obj = f(*obj),
        Op::Index { base, index } => {
            *base = f(*base);
            *index = f(*index);
        }
        Op::MakeRecord(fs) => {
            for (_, v) in fs {
                *v = f(*v);
            }
        }
        Op::UpdateRecord { base, overrides } => {
            *base = f(*base);
            for (_, v) in overrides {
                *v = f(*v);
            }
        }
        Op::SetField { base, value, .. } => {
            *base = f(*base);
            *value = f(*value);
        }
        Op::SetIndex { base, index, value } => {
            *base = f(*base);
            *index = f(*index);
            *value = f(*value);
        }
        Op::MakeSeq(vs) | Op::MakeEnumeratedSet(vs) | Op::MakeTupleShape(vs) => {
            for v in vs {
                *v = f(*v);
            }
        }
        Op::MakeShape { fields, predicate } => {
            for (_, v) in fields {
                *v = f(*v);
            }
            if let Some(p) = predicate {
                for (_, v) in &mut p.captures {
                    *v = f(*v);
                }
            }
        }
        Op::MakePredicateSet {
            domain, predicate, ..
        } => {
            if let Some(d) = domain {
                *d = f(*d);
            }
            for (_, v) in &mut predicate.captures {
                *v = f(*v);
            }
        }
        Op::MakeStruct {
            slots, predicate, ..
        } => {
            for s in slots {
                s.constraint = f(s.constraint);
                if let Some(d) = &mut s.default {
                    *d = f(*d);
                }
            }
            if let Some(p) = predicate {
                for (_, v) in &mut p.captures {
                    *v = f(*v);
                }
            }
        }
        Op::MakeTrait { captures, .. } | Op::MakeMutual { captures, .. } => {
            for (_, v) in captures {
                *v = f(*v);
            }
        }
        Op::MakeParamSpace { params, predicate } => {
            for p in params {
                if let Some(c) = &mut p.constraint {
                    *c = f(*c);
                }
                if let Some(d) = &mut p.default {
                    *d = f(*d);
                }
            }
            if let Some(p) = predicate {
                for (_, v) in &mut p.captures {
                    *v = f(*v);
                }
            }
        }
        Op::MakeSignature {
            param_space,
            result,
        } => {
            *param_space = f(*param_space);
            if let Some(rc) = result {
                match rc {
                    IrResultClause::Fixed(v) => *v = f(*v),
                    IrResultClause::Dependent { captures, .. } => {
                        for (_, v) in captures {
                            *v = f(*v);
                        }
                    }
                }
            }
        }
        Op::MakeClosure {
            captures,
            param_constraints,
            param_defaults,
            param_predicate,
            result_constraint,
            ..
        } => {
            for (_, v) in captures {
                *v = f(*v);
            }
            for (_, c) in param_constraints {
                if let Some(v) = c {
                    *v = f(*v);
                }
            }
            for (_, v) in param_defaults {
                *v = f(*v);
            }
            if let Some(p) = param_predicate {
                for (_, v) in &mut p.captures {
                    *v = f(*v);
                }
            }
            if let Some(rc) = result_constraint {
                match rc {
                    IrResultClause::Fixed(v) => *v = f(*v),
                    IrResultClause::Dependent { captures, .. } => {
                        for (_, v) in captures {
                            *v = f(*v);
                        }
                    }
                }
            }
        }
        Op::SpreadCall {
            callee,
            base,
            overrides,
            belongs_range_receiver,
        } => {
            *callee = f(*callee);
            *base = f(*base);
            for (_, v) in overrides {
                *v = f(*v);
            }
            if let Some(r) = belongs_range_receiver {
                *r = f(*r);
            }
        }
        Op::ImplTrait {
            trait_val,
            target_val,
            entries,
        } => {
            *trait_val = f(*trait_val);
            *target_val = f(*target_val);
            for (_, v) in entries {
                *v = f(*v);
            }
        }
        Op::DynamicCall {
            callee,
            unnamed,
            named,
            belongs_range_receiver,
            pure_eval: _,
        } => {
            *callee = f(*callee);
            for v in unnamed {
                *v = f(*v);
            }
            for (_, v) in named {
                *v = f(*v);
            }
            if let Some(r) = belongs_range_receiver {
                *r = f(*r);
            }
        }
        Op::DirectCall {
            captures, args, ..
        } => {
            for v in captures {
                *v = f(*v);
            }
            for v in args {
                *v = f(*v);
            }
        }
        Op::NativeCall { args, .. } => {
            for (_, v) in args {
                *v = f(*v);
            }
        }
        Op::Guard(g) => match g {
            GuardOp::PromiseBelongs { val, set } => {
                *val = f(*val);
                *set = f(*set);
            }
            GuardOp::Belongs { val, set, .. } => {
                *val = f(*val);
                *set = f(*set);
            }
            GuardOp::RequireSet { val }
            | GuardOp::RequireBool { val }
            | GuardOp::Value { val }
            | GuardOp::CanDeref { val }
            | GuardOp::Promise { cond: val } => *val = f(*val),
            GuardOp::HasField { obj, .. } => *obj = f(*obj),
            GuardOp::CanIndex { base, index } => {
                *base = f(*base);
                *index = f(*index);
            }
            GuardOp::ArithDomain { left, right, .. } | GuardOp::Orderable { left, right } => {
                *left = f(*left);
                *right = f(*right);
            }
            GuardOp::SeqIndex { base, index } => {
                *base = f(*base);
                *index = f(*index);
            }
            GuardOp::EnumSetItem {
                source,
                item,
                loop_id,
            } => {
                *source = f(*source);
                *item = f(*item);
                *loop_id = f(*loop_id);
            }
        },
    }
}

fn remap_term_vals(term: &mut Terminator, f: &dyn Fn(ValId) -> ValId) {
    match term {
        Terminator::Jump { args, .. } => {
            for a in args {
                *a = f(*a);
            }
        }
        Terminator::Branch {
            cond,
            then_args,
            else_args,
            ..
        } => {
            *cond = f(*cond);
            for a in then_args {
                *a = f(*a);
            }
            for a in else_args {
                *a = f(*a);
            }
        }
        Terminator::Return(Some(v)) => *v = f(*v),
        Terminator::Return(None) | Terminator::Unreachable => {}
    }
}

fn infer_custom_arith_result(
    eval: &mut Evaluator,
    op: BinaryOp,
    lc: &Value,
    rc: &Value,
    _frozen_mode: bool,
) -> Option<Value> {
    let (trait_opt, method_name) = match op {
        BinaryOp::Add => (eval.registry.add_trait.clone(), "add"),
        BinaryOp::Sub => (eval.registry.sub_trait.clone(), "sub"),
        BinaryOp::Mul => (eval.registry.mul_trait.clone(), "mul"),
        BinaryOp::Div => (eval.registry.div_trait.clone(), "div"),
        BinaryOp::Mod => (eval.registry.rem_trait.clone(), "rem"),
        _ => return None,
    };
    let tr = trait_opt?;
    let nats = possible_natures_of(eval, lc)?;
    let mut acc: Option<Value> = None;
    for nat in nats {
        let impl_sv = eval.registry.get_implementation(&tr, &nat)?;
        let op_fn = impl_sv.members.get(method_name)?.clone();
        let mut fields = BTreeMap::new();
        fields.insert("self".to_string(), sets::intersect_constraints(lc.clone(), Value::Nature(nat)));
        fields.insert("rhs".to_string(), rc.clone());
        let arg_shape = Value::Shape(Rc::new(Shape {
            fields,
            predicate: None,
        }));
        let res = crate::ir::query::callable_value_result_space(eval, &op_fn, &arg_shape, 8);
        acc = Some(match acc {
            None => res,
            Some(prev) => sets::union_ranges(prev, res),
        });
    }
    acc
}

fn infer_custom_neg_result(eval: &mut Evaluator, oc: &Value) -> Option<Value> {
    let tr = eval.registry.neg_trait.clone()?;
    let nats = possible_natures_of(eval, oc)?;
    let mut acc: Option<Value> = None;
    for nat in nats {
        let impl_sv = eval.registry.get_implementation(&tr, &nat)?;
        let neg_fn = impl_sv.members.get("neg")?.clone();
        let mut fields = BTreeMap::new();
        fields.insert("self".to_string(), sets::intersect_constraints(oc.clone(), Value::Nature(nat)));
        let arg_shape = Value::Shape(Rc::new(Shape {
            fields,
            predicate: None,
        }));
        let res = crate::ir::query::callable_value_result_space(eval, &neg_fn, &arg_shape, 8);
        acc = Some(match acc {
            None => res,
            Some(prev) => sets::union_ranges(prev, res),
        });
    }
    acc
}

fn infer_custom_deref_result(eval: &mut Evaluator, oc: &Value) -> Option<Value> {
    let tr = eval.registry.dereferenceable_trait.clone()?;
    let nats = possible_natures_of(eval, oc)?;
    let mut acc: Option<Value> = None;
    for nat in nats {
        let impl_sv = eval.registry.get_implementation(&tr, &nat)?;
        let deref_fn = impl_sv.members.get("deref")?.clone();
        let mut fields = BTreeMap::new();
        fields.insert("self".to_string(), sets::intersect_constraints(oc.clone(), Value::Nature(nat)));
        let arg_shape = Value::Shape(Rc::new(Shape {
            fields,
            predicate: None,
        }));
        let res = crate::ir::query::callable_value_result_space(eval, &deref_fn, &arg_shape, 8);
        acc = Some(match acc {
            None => res,
            Some(prev) => sets::union_ranges(prev, res),
        });
    }
    acc
}

fn infer_custom_index_result(eval: &mut Evaluator, bc: &Value, ic: &Value) -> Option<Value> {
    let tr = eval.registry.indexable_trait.clone()?;
    let nats = possible_natures_of(eval, bc)?;
    let mut acc: Option<Value> = None;
    for nat in nats {
        let impl_sv = eval.registry.get_implementation(&tr, &nat)?;
        let idx_fn = impl_sv.members.get("index")?.clone();
        let mut fields = BTreeMap::new();
        fields.insert("self".to_string(), sets::intersect_constraints(bc.clone(), Value::Nature(nat)));
        fields.insert("index".to_string(), ic.clone());
        let arg_shape = Value::Shape(Rc::new(Shape {
            fields,
            predicate: None,
        }));
        let res = crate::ir::query::callable_value_result_space(eval, &idx_fn, &arg_shape, 8);
        acc = Some(match acc {
            None => res,
            Some(prev) => sets::union_ranges(prev, res),
        });
    }
    acc
}

fn possible_natures_of(eval: &mut Evaluator, set: &Value) -> Option<Vec<Nature>> {
    if let Some(n) = single_nature_of(set) {
        return Some(vec![n]);
    }
    if let Ok(Value::EnumeratedSet(nats)) =
        sets::natures_in_set(eval, set, eval.config.proof_budget, None)
    {
        if !nats.0.is_empty() {
            let mut out = Vec::with_capacity(nats.0.len());
            for v in &nats.0 {
                let Value::Nature(n) = v else {
                    return None;
                };
                out.push(n.clone());
            }
            return Some(out);
        }
    }
    None
}

fn build_call_arg_shape(
    param_space: &Shape,
    param_order: &[String],
    param_defaults: &Record,
    unnamed: &[ValId],
    named: &[(String, ValId)],
    env: &[Value],
) -> Option<Value> {
    let mut fields: BTreeMap<String, Value> = BTreeMap::new();
    for (k, v) in named {
        if !param_space.fields.contains_key(k) || fields.contains_key(k) {
            return None;
        }
        fields.insert(k.clone(), env[v.0 as usize].clone());
    }
    let avail_pos: Vec<String> = param_order
        .iter()
        .filter(|p| !fields.contains_key(*p))
        .cloned()
        .collect();
    if unnamed.len() > avail_pos.len() {
        return None;
    }
    for (u, pname) in unnamed.iter().zip(avail_pos) {
        fields.insert(pname, env[u.0 as usize].clone());
    }
    for (pname, expected) in &param_space.fields {
        if !fields.contains_key(pname) {
            if let Some(def_v) = param_defaults.0.get(pname) {
                fields.insert(pname.clone(), singleton(def_v.clone()));
            } else {
                fields.insert(pname.clone(), expected.clone());
            }
        }
    }
    Some(Value::Shape(Rc::new(Shape {
        fields,
        predicate: None,
    })))
}

fn infer_fallback_call_result(
    eval: &mut Evaluator,
    callee_val: &Value,
    unnamed: &[ValId],
    named: &[(String, ValId)],
    env: &[Value],
) -> Option<(Value, bool)> {
    match callee_val {
        Value::Nature(n) => Some((Value::Nature(n.clone()), false)),
        Value::TraitDispatcher(tr, field) => {
            let recv_id = *unnamed.first()?;
            let recv_c = &env[recv_id.0 as usize];
            let nats = possible_natures_of(eval, recv_c)?;
            let mut acc: Option<Value> = None;
            let mut any_nv = false;
            for nat in nats {
                let impl_sv = eval.registry.get_implementation(tr, &nat)?;
                let op_fn = impl_sv.members.get(field.as_ref())?.clone();
                let (r, nv) =
                    infer_fallback_call_result(eval, &op_fn, unnamed, named, env)?;
                any_nv |= nv;
                acc = Some(match acc {
                    None => r,
                    Some(prev) => sets::union_ranges(prev, r),
                });
            }
            Some((acc?, any_nv))
        }
        Value::Computation(comp) => match comp.as_ref() {
            Computation::Native {
                id,
                param_space,
                param_order,
                param_defaults,
                ..
            } => {
                let arg_shape = build_call_arg_shape(
                    param_space,
                    param_order,
                    param_defaults,
                    unnamed,
                    named,
                    env,
                )
                .unwrap_or(Value::UniversalSet);
                let res = crate::ir::query::lambda_result_space(eval, comp, &arg_shape, None)
                    .unwrap_or_else(|_| sets::native_result_space(eval, *id));
                Some((res, !id.is_value_producer()))
            }
            Computation::Ffi(ffi) => {
                let res = ffi.result_constraint.clone().unwrap_or_else(empty_set);
                Some((res, ffi.result_constraint.is_none()))
            }
            Computation::PredicateLambda { .. } => {
                Some((Value::Nature(Nature::Bool), false))
            }
            Computation::RecursiveKnot { key, .. } => {
                if let Some((_, assumed)) = eval
                    .active_recursive_ranges
                    .iter()
                    .rev()
                    .find(|(k, _)| crate::model::same::same_recursive_key(k, key))
                {
                    return Some((assumed.clone(), false));
                }
                if let Some(dc) = comp.declared_constraint() {
                    if let Some(bound) = crate::ir::query::extract_constraint_result_bound(&dc) {
                        return Some((bound, false));
                    }
                }
                None
            }
            Computation::UserLambda {
                param_space,
                param_order,
                param_defaults,
                result_constraint,
                ..
            } => {
                let arg_shape = build_call_arg_shape(
                    param_space,
                    param_order,
                    param_defaults,
                    unnamed,
                    named,
                    env,
                )
                .unwrap_or(Value::UniversalSet);
                if let Ok(res) = crate::ir::query::lambda_result_space(eval, comp, &arg_shape, None)
                {
                    let nv = result_constraint.is_none()
                        && !crate::ir::query::is_value_producer(
                            eval,
                            &Value::Computation(comp.clone()),
                        );
                    return Some((res, nv));
                }
                if let Some(ResultConstraint::Fixed(rc)) = result_constraint {
                    return Some((rc.clone(), false));
                }
                None
            }
        },
        other => {
            if let Some(callable_trait) = eval.registry.callable_trait.clone() {
                if eval
                    .registry
                    .implements(&callable_trait, &other.nature())
                {
                    let res = crate::ir::query::callable_value_result_space(
                        eval,
                        other,
                        &Value::UniversalSet,
                        8,
                    );
                    let nv = !crate::ir::query::is_value_producer(eval, other);
                    return Some((res, nv));
                }
            }
            None
        }
    }
}
