use crate::eval::{sets, Evaluator};
use crate::ir::refine::{as_singleton, refine_instance, single_nature_of};
use crate::ir::types::{InstanceId, RegistryMode, SpecializationKey, TemplateId};
use crate::ir::IrStore;
use crate::model::Value;

/// Looks up or materializes a specialized [`InstanceId`] for `template_id` under the given
/// capture constraints, argument constraints, and [`RegistryMode`].
///
/// Implements the reconciliation layer from `refinable_ir.md`:
/// 1. Exact key reuse (respecting `Open` registry revision validity).
/// 2. Active recursion cycle breaking (reuses active or widened instance, applying declared
///    inductive result constraint).
/// 3. Subsumption reuse when an existing proven-safe instance covers the call constraints.
/// 4. Heuristic budget widening (`max_instances_per_template`) to prevent unbounded specialization.
pub fn get_or_specialize(
    store: &mut IrStore,
    eval: &mut Evaluator,
    template_id: TemplateId,
    capture_constraints: Vec<Value>,
    arg_constraints: Vec<Value>,
    registry_mode: RegistryMode,
) -> InstanceId {
    let key = SpecializationKey {
        template: template_id,
        capture_constraints,
        arg_constraints,
        registry_mode,
    };

    // 1. Exact match reuse.
    if let Some(existing) = find_exact_match(store, &key) {
        return existing;
    }

    // 2. Active specialization stack check (recursive functions / mutual groups).
    if let Some((_, active_id)) = store
        .active_specializations
        .iter()
        .rev()
        .find(|(tid, _)| *tid == template_id)
        .copied()
    {
        return active_id;
    }

    // 3. Budget check -> widen if too many instances already exist for this template.
    let existing_count = store.instances_of(template_id).len();
    let effective_key = if existing_count >= store.max_instances_per_template {
        let widened = widen_key(store, &key);
        if let Some(existing) = find_exact_match(store, &widened) {
            return existing;
        }
        if let Some(subsumer) = find_subsuming_instance(store, eval, &widened) {
            return subsumer;
        }
        widened
    } else {
        // Also reuse an existing non-singleton proven-safe instance if it subsumes a non-singleton key.
        let has_singleton_arg = key.arg_constraints.iter().any(|c| as_singleton(c).is_some());
        if !has_singleton_arg {
            if let Some(subsumer) = find_subsuming_instance(store, eval, &key) {
                return subsumer;
            }
        }
        key
    };

    // 4. Materialize and refine the new instance.
    let declared_result = store
        .template(template_id)
        .declared_result_constraint
        .clone();
    let iid = store.materialize(effective_key);
    if let Some(rc) = declared_result {
        // Seed inductive assumption for recursive self-calls.
        store.instance_mut(iid).summary.result_constraint = rc;
    }

    store.active_specializations.push((template_id, iid));
    refine_instance(store, eval, iid);
    store.active_specializations.pop();

    iid
}

fn find_exact_match(store: &IrStore, key: &SpecializationKey) -> Option<InstanceId> {
    for &iid in store.instances_of(key.template) {
        let inst = store.instance(iid);
        if inst.key.same_as(key) && inst.refined {
            return Some(iid);
        }
    }
    None
}

fn find_subsuming_instance(
    store: &IrStore,
    eval: &mut Evaluator,
    key: &SpecializationKey,
) -> Option<InstanceId> {
    let candidates: Vec<InstanceId> = store.instances_of(key.template).to_vec();
    for iid in candidates {
        let inst = store.instance(iid);
        if !inst.refined || inst.key.registry_mode != key.registry_mode {
            continue;
        }
        // Only subsume-reuse if the wider instance is already error-free.
        if inst.summary.remaining_error_guards > 0 || inst.summary.remaining_trap_errors > 0 {
            continue;
        }
        if inst.key.capture_constraints.len() != key.capture_constraints.len()
            || inst.key.arg_constraints.len() != key.arg_constraints.len()
        {
            continue;
        }
        let existing_caps = inst.key.capture_constraints.clone();
        let existing_args = inst.key.arg_constraints.clone();
        let caps_ok = key
            .capture_constraints
            .iter()
            .zip(&existing_caps)
            .all(|(req, ex)| {
                sets::try_subset(eval, req, ex, eval.config.proof_budget, None).ok()
                    == Some(Some(true))
            });
        if !caps_ok {
            continue;
        }
        let args_ok = key
            .arg_constraints
            .iter()
            .zip(&existing_args)
            .all(|(req, ex)| {
                sets::try_subset(eval, req, ex, eval.config.proof_budget, None).ok()
                    == Some(Some(true))
            });
        if args_ok {
            return Some(iid);
        }
    }
    None
}

/// Widens a `SpecializationKey` by collapsing narrow/singleton argument constraints to the
/// template's declared parameter constraint (or intrinsic nature).
fn widen_key(store: &IrStore, key: &SpecializationKey) -> SpecializationKey {
    let tpl = store.template(key.template);
    let widened_args = key
        .arg_constraints
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            if let Some(pname) = tpl.param_names.get(idx) {
                if let Some(declared) = tpl.declared_param_constraints.get(pname) {
                    return declared.clone();
                }
            }
            if let Some(nat) = single_nature_of(c) {
                Value::Nature(nat)
            } else {
                Value::UniversalSet
            }
        })
        .collect();
    SpecializationKey {
        template: key.template,
        capture_constraints: key.capture_constraints.clone(),
        arg_constraints: widened_args,
        registry_mode: key.registry_mode,
    }
}
