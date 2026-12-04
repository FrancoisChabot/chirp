use crate::eval::Evaluator;
use crate::ir::refine::{as_singleton, refine_instance, safe_try_subset, single_nature_of};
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
    let active_for_template: Vec<InstanceId> = store
        .active_specializations
        .iter()
        .rev()
        .filter(|(tid, _)| *tid == template_id)
        .map(|(_, iid)| *iid)
        .collect();
    if !active_for_template.is_empty() {
        for &active_id in &active_for_template {
            let active_key = store.instance(active_id).key.clone();
            if key_subsumes(eval, &active_key, &key) {
                return active_id;
            }
        }
        // Only widen singleton captures when recursive calls actually vary captures;
        // preserving identical singleton captures allows DirectCall devirtualization.
        let captures_differ = active_for_template.iter().any(|&active_id| {
            let ak = &store.instance(active_id).key;
            ak.capture_constraints.len() != key.capture_constraints.len()
                || ak
                    .capture_constraints
                    .iter()
                    .zip(&key.capture_constraints)
                    .any(|(a, b)| !crate::model::same(a, b))
        });
        let widened = widen_key(store, eval, &key, captures_differ);
        if let Some(existing) = find_exact_match(store, &widened) {
            return existing;
        }
        if let Some((_, active_id)) = store
            .active_specializations
            .iter()
            .rev()
            .filter(|(tid, _)| *tid == template_id)
            .find(|(_, iid)| key_subsumes(eval, &store.instance(*iid).key.clone(), &widened))
            .copied()
        {
            return active_id;
        }
        if let Some(subsumer) = find_subsuming_instance(store, eval, &widened) {
            return subsumer;
        }
        let declared_result = store
            .template(template_id)
            .declared_result_constraint
            .clone();
        let iid = store.materialize(widened);
        if let Some(rc) = declared_result {
            let summary = &mut store.instance_mut(iid).summary;
            summary.result_constraint = rc;
            summary.produces_value = true;
        }
        store.active_specializations.push((template_id, iid));
        refine_instance(store, eval, iid);
        store.active_specializations.pop();
        return iid;
    }

    // 3. Budget check -> widen if too many instances already exist for this template.
    let existing_count = store.instances_of(template_id).len();
    let effective_key = if existing_count >= store.max_instances_per_template {
        let widened = widen_key(store, eval, &key, false);
        if let Some(existing) = find_exact_match(store, &widened) {
            return existing;
        }
        if let Some(subsumer) = find_subsuming_instance(store, eval, &widened) {
            return subsumer;
        }
        widened
    } else {
        // Also reuse an existing non-singleton proven-safe instance if it subsumes a non-singleton key.
        let has_singleton_arg = key
            .arg_constraints
            .iter()
            .any(|c| as_singleton(c).is_some());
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
        let summary = &mut store.instance_mut(iid).summary;
        summary.result_constraint = rc;
        summary.produces_value = true;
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

fn instance_transitively_clean(store: &IrStore, root: InstanceId) -> bool {
    let report = crate::ir::check::verify_reachable_instances(store, root);
    report.is_error_free()
        && report
            .reachable_instances
            .iter()
            .all(|&iid| store.instance(iid).refined)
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
        // Only subsume-reuse if the wider instance and its transitive callees are error-free
        // and have no unresolved calls.
        if !instance_transitively_clean(store, iid) {
            continue;
        }
        if key_subsumes(eval, &inst.key.clone(), key) {
            return Some(iid);
        }
    }
    None
}

fn key_subsumes(
    eval: &mut Evaluator,
    wider: &SpecializationKey,
    narrower: &SpecializationKey,
) -> bool {
    if wider.registry_mode != narrower.registry_mode
        || wider.capture_constraints.len() != narrower.capture_constraints.len()
        || wider.arg_constraints.len() != narrower.arg_constraints.len()
    {
        return false;
    }
    let frozen_mode = wider.registry_mode.is_frozen();
    let caps_ok = narrower
        .capture_constraints
        .iter()
        .zip(&wider.capture_constraints)
        .all(|(req, ex)| {
            crate::model::same(req, ex) || safe_try_subset(eval, req, ex, frozen_mode)
        });
    if !caps_ok {
        return false;
    }
    narrower
        .arg_constraints
        .iter()
        .zip(&wider.arg_constraints)
        .all(|(req, ex)| crate::model::same(req, ex) || safe_try_subset(eval, req, ex, frozen_mode))
}

/// Widens a `SpecializationKey` by collapsing narrow/singleton argument constraints to the
/// template's declared parameter constraint (when it soundly subsumes the argument) or
/// intrinsic nature. When `widen_singleton_captures` is true (recursive cycle breaking),
/// singleton captures are also widened to their intrinsic nature to guarantee termination.
fn widen_key(
    store: &IrStore,
    eval: &mut Evaluator,
    key: &SpecializationKey,
    widen_singleton_captures: bool,
) -> SpecializationKey {
    let tpl = store.template(key.template);
    let frozen_mode = key.registry_mode.is_frozen();
    let widened_caps = key
        .capture_constraints
        .iter()
        .map(|c| {
            if !widen_singleton_captures && as_singleton(c).is_some() {
                return c.clone();
            }
            if let Some(nat) = single_nature_of(c) {
                Value::Nature(nat)
            } else {
                Value::UniversalSet
            }
        })
        .collect();
    let widened_args = key
        .arg_constraints
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            if let Some(pname) = tpl.param_names.get(idx) {
                if let Some(declared) = tpl.declared_param_constraints.get(pname) {
                    if safe_try_subset(eval, c, declared, frozen_mode) {
                        return declared.clone();
                    }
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
        capture_constraints: widened_caps,
        arg_constraints: widened_args,
        registry_mode: key.registry_mode,
    }
}
