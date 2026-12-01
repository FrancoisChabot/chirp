use super::*;

/// Verifies the `belongs_range` obligation against `belongs_fn` on small finite `EnumeratedSet`s.
pub fn verify_belongs_range_obligation(
    eval: &mut Evaluator,
    set_val: &Value,
    candidates: &Value,
    br: BelongsRange,
    belongs_fn: &Value,
    span: Option<Span>,
) -> Result<(), Signal> {
    if br == BelongsRange::Unknown {
        return Ok(());
    }
    if let Value::EnumeratedSet(cands) = candidates {
        if analysis::is_terminating(eval, belongs_fn) && cands.0.len() <= 8 {
            let expected = br == BelongsRange::AlwaysTrue;
            for cand in &cands.0 {
                let actual = belongs(eval, cand, set_val, span)?;
                if actual != expected {
                    return Err(eval.trap_error(
                        format!(
                            "obligation violation: `belongs_range` yielded `{{{expected}}}`, but `belongs` on {cand} yielded `{actual}`"
                        ),
                        span,
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Conservative `belongs_range` query bounded by `budget`.
pub fn belongs_range(
    eval: &mut Evaluator,
    set: &Value,
    candidates: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<BelongsRange, Signal> {
    require_set(eval, set, span)?;
    require_set(eval, candidates, span)?;

    if budget == 0 {
        return Ok(BelongsRange::Unknown);
    }
    if let Value::RecursiveSet(rs_cand) = candidates {
        if rs_cand.try_target().is_none() {
            return Err(eval.trap_error(
                "cannot evaluate `belongs_range` on unresolved recursive set during Phase 1",
                span,
            ));
        }
    }
    if let Value::RecursiveSet(rs) = set {
        let target = rs.try_target().ok_or_else(|| {
            eval.trap_error(
                "cannot evaluate `belongs_range` on unresolved recursive set during Phase 1",
                span,
            )
        })?;
        if eval
            .active_belongs_range
            .iter()
            .any(|(s, c)| same(s, set) && same(c, candidates))
        {
            return Ok(BelongsRange::Unknown);
        }
        eval.active_belongs_range
            .push((set.clone(), candidates.clone()));
        let res = belongs_range(eval, &target, candidates, budget - 1, span);
        eval.active_belongs_range.pop();
        return res;
    }

    if candidates.is_empty_enumerated_set() {
        return Ok(BelongsRange::AlwaysFalse);
    }

    // Dispatch to custom `_Set` implementation (skipping built-in set natures, `_nature`, and `_trait` to avoid recursion)
    if let Some(set_trait) = eval.registry.set_trait.clone() {
        let nat = set.nature();
        if !nat.is_builtin_set_nature() && !matches!(nat, Nature::Nature | Nature::Trait) {
            if let Some(impl_sv) = eval.registry.get_implementation(&set_trait, &nat) {
                if let Some(br_fn) = impl_sv.members.get("belongs_range") {
                    let mut args = BTreeMap::new();
                    args.insert("self".to_string(), set.clone());
                    args.insert("candidates".to_string(), candidates.clone());
                    let rec = Value::Record(Rc::new(Record(args)));
                    let res = call::invoke_value_direct(eval, br_fn, rec, span)?;
                    return match res {
                        Completion::Value(v) => {
                            let br = BelongsRange::from_value(eval, &v, span)?;
                            if let Some(b_fn) = impl_sv.members.get("belongs") {
                                verify_belongs_range_obligation(
                                    eval, set, candidates, br, b_fn, span,
                                )?;
                            }
                            Ok(br)
                        }

                        Completion::NoValue => Err(eval.trap_error(
                            "`_Set.belongs_range` completed without yielding a result",
                            span,
                        )),
                    };
                }
            }
        }
    }

    match set {
        Value::UniversalSet => Ok(BelongsRange::AlwaysTrue),
        Value::Nature(target_nat) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            match ns {
                Value::EnumeratedSet(es) => {
                    let has_target = es.contains(&Value::Nature(target_nat.clone()));
                    if !has_target {
                        Ok(BelongsRange::AlwaysFalse)
                    } else if es.0.len() == 1 {
                        Ok(BelongsRange::AlwaysTrue)
                    } else {
                        Ok(BelongsRange::Unknown)
                    }
                }

                _ => Ok(BelongsRange::Unknown),
            }
        }

        Value::Trait(tr) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            match ns {
                Value::EnumeratedSet(es) => {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for n_val in &es.0 {
                        if let Value::Nature(n) = n_val {
                            if eval.registry.implements(tr, n) {
                                saw_t = true;
                            } else if eval.registry.is_trait_sealed(tr) {
                                saw_f = true;
                            } else {
                                // Open trait absence could become true later; current state saw false
                                saw_f = true;
                            }
                        } else {
                            return Ok(BelongsRange::Unknown);
                        }
                    }
                    match (saw_t, saw_f) {
                        (true, false) => Ok(BelongsRange::AlwaysTrue),
                        (false, true) => Ok(BelongsRange::AlwaysFalse),
                        _ => Ok(BelongsRange::Unknown),
                    }
                }

                _ => Ok(BelongsRange::Unknown),
            }
        }

        Value::EnumeratedSet(es) if es.0.is_empty() => Ok(BelongsRange::AlwaysFalse),
        Value::EnumeratedSet(es) => {
            if let Value::EnumeratedSet(cands) = candidates {
                if cands.0.len() <= budget {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for c in &cands.0 {
                        if es.contains(c) {
                            saw_t = true;
                        } else {
                            saw_f = true;
                        }
                    }
                    return Ok(match (saw_t, saw_f) {
                        (true, false) => BelongsRange::AlwaysTrue,
                        (false, true) => BelongsRange::AlwaysFalse,
                        _ => BelongsRange::Unknown,
                    });
                }
            }
            Ok(BelongsRange::Unknown)
        }

        Value::RangeSet(rs) => {
            let bound_nat = rs.bound_nature();
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = &ns {
                if !es.contains(&Value::Nature(bound_nat.clone())) {
                    return Ok(BelongsRange::AlwaysFalse);
                }
            }
            if let Value::EnumeratedSet(cands) = candidates {
                if cands.0.len() <= budget && is_set_belongs_terminating(eval, set) {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for c in &cands.0 {
                        if belongs_range_set(eval, c, rs, span)? {
                            saw_t = true;
                        } else {
                            saw_f = true;
                        }
                    }
                    return Ok(match (saw_t, saw_f) {
                        (true, false) => BelongsRange::AlwaysTrue,
                        (false, true) => BelongsRange::AlwaysFalse,
                        _ => BelongsRange::Unknown,
                    });
                }
            }
            if let Value::RangeSet(cand_rs) = candidates {
                if same_nature(&bound_nat, &cand_rs.bound_nature()) {
                    if range_subset_range(eval, cand_rs, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysTrue);
                    }
                    if ranges_disjoint(eval, cand_rs, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysFalse);
                    }
                }
            }
            if let Value::Nature(cand_nat) = candidates {
                if same_nature(cand_nat, &bound_nat) {
                    if try_is_empty_range(eval, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysFalse);
                    }
                    if matches!(cand_nat, Nature::Char) && is_full_char_range(rs) {
                        return Ok(BelongsRange::AlwaysTrue);
                    }
                }
            }
            if let Some(collapsed) = try_collapse_to_range(eval, candidates, span)? {
                if same_nature(&bound_nat, &collapsed.bound_nature()) {
                    if range_subset_range(eval, &collapsed, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysTrue);
                    }
                    if ranges_disjoint(eval, &collapsed, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysFalse);
                    }
                }
            }
            Ok(BelongsRange::Unknown)
        }

        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Complement(inner) => {
                match belongs_range(eval, inner, candidates, budget - 1, span)? {
                    BelongsRange::AlwaysTrue => Ok(BelongsRange::AlwaysFalse),
                    BelongsRange::AlwaysFalse => Ok(BelongsRange::AlwaysTrue),
                    BelongsRange::Unknown => Ok(BelongsRange::Unknown),
                }
            }

            ComposedSet::Union(a, b) => {
                let ra = belongs_range(eval, a, candidates, budget - 1, span)?;
                let rb = belongs_range(eval, b, candidates, budget - 1, span)?;
                match (ra, rb) {
                    (BelongsRange::AlwaysTrue, _) | (_, BelongsRange::AlwaysTrue) => {
                        Ok(BelongsRange::AlwaysTrue)
                    }
                    (BelongsRange::AlwaysFalse, BelongsRange::AlwaysFalse) => {
                        Ok(BelongsRange::AlwaysFalse)
                    }
                    _ => Ok(BelongsRange::Unknown),
                }
            }

            ComposedSet::Intersection(a, b) => {
                let ra = belongs_range(eval, a, candidates, budget - 1, span)?;
                let rb = belongs_range(eval, b, candidates, budget - 1, span)?;
                match (ra, rb) {
                    (BelongsRange::AlwaysFalse, _) | (_, BelongsRange::AlwaysFalse) => {
                        Ok(BelongsRange::AlwaysFalse)
                    }
                    (BelongsRange::AlwaysTrue, BelongsRange::AlwaysTrue) => {
                        Ok(BelongsRange::AlwaysTrue)
                    }
                    _ => Ok(BelongsRange::Unknown),
                }
            }
        },
        Value::PredicateSet(ps) => {
            // If candidates are disjoint from domain, answer is AlwaysFalse; otherwise Unknown.
            let dom_r = belongs_range(eval, ps.domain(), candidates, budget - 1, span)?;
            if dom_r == BelongsRange::AlwaysFalse {
                Ok(BelongsRange::AlwaysFalse)
            } else {
                Ok(BelongsRange::Unknown)
            }
        }

        Value::LabelSet(ls) => {
            if let Value::EnumeratedSet(cands) = candidates {
                if cands.0.len() <= budget {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for c in &cands.0 {
                        if matches!(c, Value::EnumValue(ev) if ev.symbol == ls.0) {
                            saw_t = true;
                        } else {
                            saw_f = true;
                        }
                    }
                    return Ok(match (saw_t, saw_f) {
                        (true, false) => BelongsRange::AlwaysTrue,
                        (false, true) => BelongsRange::AlwaysFalse,
                        _ => BelongsRange::Unknown,
                    });
                }
            }
            if let Value::Nature(cand_nat) = candidates {
                return Ok(match cand_nat {
                    Nature::Enum(ed) => {
                        if !ed.symbols.contains(&ls.0) {
                            BelongsRange::AlwaysFalse
                        } else if ed.symbols.len() == 1 {
                            BelongsRange::AlwaysTrue
                        } else {
                            BelongsRange::Unknown
                        }
                    }

                    _ => BelongsRange::AlwaysFalse,
                });
            }
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = ns {
                let mut saw_possible_match = false;
                let mut all_exact_single = !es.0.is_empty();
                for n_val in &es.0 {
                    match n_val {
                        Value::Nature(Nature::Enum(ed)) if ed.symbols.contains(&ls.0) => {
                            saw_possible_match = true;
                            if ed.symbols.len() != 1 {
                                all_exact_single = false;
                            }
                        }

                        Value::Nature(_) => {
                            all_exact_single = false;
                        }
                        _ => {
                            saw_possible_match = true;
                            all_exact_single = false;
                        }
                    }
                }
                if !saw_possible_match {
                    return Ok(BelongsRange::AlwaysFalse);
                }
                if all_exact_single {
                    return Ok(BelongsRange::AlwaysTrue);
                }
            }
            Ok(BelongsRange::Unknown)
        }

        Value::DerefSet(ds) => belongs_range_deref_set(eval, set, &ds.0, candidates, budget, span),
        Value::SeqOfSet(sos) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = &ns {
                if !es.contains(&Value::Nature(Nature::Seq)) {
                    return Ok(BelongsRange::AlwaysFalse);
                }
            }
            match candidates {
                Value::TupleShape(ts) => {
                    let mut all_true = true;
                    for c in &ts.0 {
                        match belongs_range(eval, &sos.0, c, budget - 1, span)? {
                            BelongsRange::AlwaysFalse => return Ok(BelongsRange::AlwaysFalse),
                            BelongsRange::AlwaysTrue => {}
                            BelongsRange::Unknown => all_true = false,
                        }
                    }
                    Ok(if all_true {
                        BelongsRange::AlwaysTrue
                    } else {
                        BelongsRange::Unknown
                    })
                }

                Value::SeqOfSet(other) => {
                    if try_subset(eval, &other.0, &sos.0, budget - 1, span)? == Some(true) {
                        Ok(BelongsRange::AlwaysTrue)
                    } else {
                        Ok(BelongsRange::Unknown)
                    }
                }

                Value::Nature(Nature::Seq) => {
                    if try_subset(eval, &Value::UniversalSet, &sos.0, budget - 1, span)?
                        == Some(true)
                    {
                        Ok(BelongsRange::AlwaysTrue)
                    } else {
                        Ok(BelongsRange::Unknown)
                    }
                }

                _ => Ok(BelongsRange::Unknown),
            }
        }

        Value::TupleShape(_) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = &ns {
                if !es.contains(&Value::Nature(Nature::Seq)) {
                    return Ok(BelongsRange::AlwaysFalse);
                }
            }
            Ok(BelongsRange::Unknown)
        }

        _ => Ok(BelongsRange::Unknown),
    }
}

fn collect_deref_constraints(set: &Value, out_targets: &mut Vec<Value>, not_any: &mut bool) {
    match set {
        Value::DerefSet(ds) => out_targets.push(ds.0.clone()),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                collect_deref_constraints(a, out_targets, not_any);
                collect_deref_constraints(b, out_targets, not_any);
            }
            ComposedSet::Complement(inner) => {
                if let Value::DerefSet(ds) = inner {
                    if is_universal_value_static(&ds.0) {
                        *not_any = true;
                    }
                }
            }

            ComposedSet::Union(_, _) => {}
        },
        _ => {}
    }
}

fn is_universal_value_static(v: &Value) -> bool {
    matches!(v, Value::UniversalSet)
}

fn deref_element_terminating(eval: &Evaluator, cand: &Value, target_set: &Value) -> bool {
    if !is_set_belongs_terminating(eval, target_set) {
        return false;
    }
    let Some(deref_trait) = &eval.registry.dereferenceable_trait else {
        return false;
    };
    let nat = cand.nature();
    let Some(impl_sv) = eval.registry.get_implementation(deref_trait, &nat) else {
        return true;
    };
    impl_sv
        .members
        .get("can_deref")
        .is_some_and(|f| analysis::is_terminating(eval, f))
        && impl_sv
            .members
            .get("deref")
            .is_some_and(|f| analysis::is_terminating(eval, f))
}

fn belongs_range_deref_set(
    eval: &mut Evaluator,
    full_set: &Value,
    target_set: &Value,
    candidates: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<BelongsRange, Signal> {
    if let Value::EnumeratedSet(cands) = candidates {
        if cands.0.len() <= budget
            && cands
                .0
                .iter()
                .all(|c| deref_element_terminating(eval, c, target_set))
        {
            let mut saw_t = false;
            let mut saw_f = false;
            for c in &cands.0 {
                if belongs(eval, c, full_set, span)? {
                    saw_t = true;
                } else {
                    saw_f = true;
                }
            }
            return Ok(match (saw_t, saw_f) {
                (true, false) => BelongsRange::AlwaysTrue,
                (false, true) => BelongsRange::AlwaysFalse,
                _ => BelongsRange::Unknown,
            });
        }
    }

    let mut deref_targets = Vec::new();
    let mut not_any = false;
    collect_deref_constraints(candidates, &mut deref_targets, &mut not_any);
    if not_any {
        return Ok(BelongsRange::AlwaysFalse);
    }
    if !deref_targets.is_empty() {
        let mut combined_target = deref_targets[0].clone();
        for t in &deref_targets[1..] {
            combined_target = Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                combined_target,
                t.clone(),
            )));
        }
        let br = belongs_range(eval, target_set, &combined_target, budget - 1, span)?;
        if br != BelongsRange::Unknown {
            return Ok(br);
        }
    }

    let Some(deref_trait) = eval.registry.dereferenceable_trait.clone() else {
        return Ok(BelongsRange::Unknown);
    };
    let ns = natures_in_set(eval, candidates, budget - 1, span)?;
    let Value::EnumeratedSet(nat_es) = ns else {
        return Ok(BelongsRange::Unknown);
    };
    if nat_es.0.is_empty() {
        return Ok(BelongsRange::AlwaysFalse);
    }

    let mut saw_true = false;
    let mut saw_false = false;
    for n_val in &nat_es.0 {
        let Value::Nature(nat) = n_val else {
            return Ok(BelongsRange::Unknown);
        };
        let Some(impl_sv) = eval.registry.get_implementation(&deref_trait, nat) else {
            saw_false = true;
            continue;
        };
        let cand_n = if nat_es.0.len() == 1 {
            candidates.clone()
        } else {
            Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                candidates.clone(),
                Value::Nature(nat.clone()),
            )))
        };
        let mut fields = BTreeMap::new();
        fields.insert("self".to_string(), cand_n);
        let arg_shape = Value::Shape(Rc::new(Shape {
            fields,
            predicate: None,
        }));

        let (can_true, can_false) = if let Some(can_fn) = impl_sv.members.get("can_deref").cloned()
        {
            let can_range = analysis::callable_value_result_space(eval, &can_fn, &arg_shape, 8);
            match &can_range {
                Value::EnumeratedSet(es) => (
                    es.contains(&Value::Bool(true)),
                    es.contains(&Value::Bool(false)),
                ),
                _ => (true, true),
            }
        } else {
            (true, true)
        };

        if can_false {
            saw_false = true;
        }
        if can_true {
            let mut t_set = if let Some(deref_fn) = impl_sv.members.get("deref").cloned() {
                analysis::callable_value_result_space(eval, &deref_fn, &arg_shape, 8)
            } else {
                Value::UniversalSet
            };
            for dt in &deref_targets {
                t_set = if is_universal_value(eval, &t_set) {
                    dt.clone()
                } else {
                    Value::ComposedSet(Rc::new(ComposedSet::Intersection(t_set, dt.clone())))
                };
            }
            match belongs_range(eval, target_set, &t_set, budget - 1, span)? {
                BelongsRange::AlwaysTrue => saw_true = true,
                BelongsRange::AlwaysFalse => saw_false = true,
                BelongsRange::Unknown => {
                    saw_true = true;
                    saw_false = true;
                }
            }
        }
        if saw_true && saw_false {
            return Ok(BelongsRange::Unknown);
        }
    }

    Ok(match (saw_true, saw_false) {
        (true, false) => BelongsRange::AlwaysTrue,
        (false, true) => BelongsRange::AlwaysFalse,
        (false, false) => BelongsRange::AlwaysFalse,
        (true, true) => BelongsRange::Unknown,
    })
}
