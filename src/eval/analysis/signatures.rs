use super::*;

/// Evaluates `candidate ∈ Signature` soundly (`02_exec_model.md#establishing-facts`).
pub fn check_signature_belongs(
    eval: &mut Evaluator,
    candidate: &Value,
    cs: &Signature,
    span: Option<Span>,
) -> Result<bool, Signal> {
    // 1. Candidate must implement `_Callable` (or be Computation/Nature pre-bootstrap).
    let is_callable = if let Some(callable_trait) = &eval.registry.callable_trait {
        eval.registry
            .implements(callable_trait, &candidate.nature())
    } else {
        matches!(candidate, Value::Computation(_) | Value::Nature(_))
    };
    if !is_callable {
        return Ok(false);
    }

    // 2. Check parameter space and defaults compatibility.
    if let Value::Nature(n) = candidate {
        if !n.is_struct() && !matches!(n, Nature::Nature) {
            return Ok(false);
        }
    }
    let (cand_ps, cand_pd) = call::resolve_callable_params(eval, candidate, span)?;

    // Every field in `cs.input` must exist in `cand_ps`.
    for k in cs.input.fields.keys() {
        if !cand_ps.fields.contains_key(k) {
            return Ok(false);
        }
    }

    // Every extra field in `cand_ps` must have a default in `cand_pd`.
    for k in cand_ps.fields.keys() {
        if !cs.input.fields.contains_key(k) && !cand_pd.0.contains_key(k) {
            return Ok(false);
        }
    }

    // Positional order compatibility: skip when the signature has an empty positional order.
    if !cs.param_order.is_empty() {
        let cand_order = call::resolve_callable_param_order(eval, candidate, &cand_ps, span)?;

        // Remove fields present in `cs.input` that are absent from `cs.param_order`
        // (callers using this signature must supply those fields by name).
        let filtered: Vec<&String> = cand_order
            .iter()
            .filter(|label| {
                !cs.input.fields.contains_key(*label) || cs.param_order.contains(*label)
            })
            .collect();
        if filtered.len() < cs.param_order.len()
            || !cs
                .param_order
                .iter()
                .zip(filtered.iter())
                .all(|(s, c)| s == *c)
        {
            return Ok(false);
        }
    }

    // Every completed record from `cs.input` + `cand_pd` must belong to `cand_ps`.
    for (k, cs_field_c) in &cs.input.fields {
        let cand_field_c = &cand_ps.fields[k];
        match sets::try_subset(
            eval,
            cs_field_c,
            cand_field_c,
            eval.config.proof_budget,
            span,
        )? {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => {
                return Err(eval.trap_error(
                    format!("cannot establish parameter constraint inclusion for `{k}` in signature check"),
                    span,
                ));
            }
        }
    }

    // If `cand_ps` has a whole-record predicate, check implication from `cs.input.predicate`.
    if let Some(cand_pred) = &cand_ps.predicate {
        let implied = cs
            .input
            .predicate
            .as_ref()
            .is_some_and(|cs_pred| predicate_implies(eval, &cs.input, cs_pred, cand_pred))
            || prove_parameter_predicate(eval, &cs.input, &cand_pd, cand_pred);
        if !implied {
            return Err(eval.trap_error(
                "cannot establish candidate callable's whole-record parameter predicate over signature input",
                span,
            ));
        }
    }

    // 3. If no result constraint is present, we're done!
    let Some(res_constraint) = &cs.result else {
        return Ok(true);
    };

    if matches!(res_constraint, ResultConstraint::Dependent(_)) {
        if let Value::Computation(computation) = candidate {
            if results::known_no_normal_return(eval, computation, None) {
                return Ok(true);
            }
        }
    }

    // 4. Check value production and result range.
    match classify_value_producer(eval, candidate) {
        Some(false) => return Ok(false),
        Some(true) => {}
        None => {
            return Err(eval.trap_error(
                "cannot establish whether candidate callable is a value producer",
                span,
            ));
        }
    }

    let declared = match candidate {
        Value::Computation(comp) => comp.result_constraint(),
        _ => None,
    };
    if matches!(res_constraint, ResultConstraint::Dependent(_))
        || matches!(declared, Some(ResultConstraint::Dependent(_)))
    {
        return check_dependent_signature(
            eval,
            candidate,
            cs,
            &cand_pd,
            res_constraint,
            declared.as_ref(),
            span,
        );
    }
    let ResultConstraint::Fixed(res_constraint) = res_constraint else {
        unreachable!();
    };

    // An enforced annotation bounds every normally returned value. Identity
    // holds even across registry extensions, including for an open trait.
    if let Value::Computation(comp) = candidate {
        if let Some(ResultConstraint::Fixed(declared)) = comp.result_constraint() {
            let invariant = |v: &Value| match v {
                Value::Nature(_) | Value::EnumeratedSet(_) => true,
                Value::RangeSet(range) => {
                    matches!(range.bound_nature(), Nature::Int | Nature::Char)
                }
                _ => false,
            };
            if same(&declared, res_constraint)
                || ((is_pure(eval, candidate)
                    || (invariant(&declared) && invariant(res_constraint)))
                    && matches!(
                        sets::try_subset(
                            eval,
                            &declared,
                            res_constraint,
                            eval.config.proof_budget,
                            span
                        ),
                        Ok(Some(true))
                    ))
            {
                return Ok(true);
            }
        }
    }

    // Build completed input shape for `result_space`
    let mut completed_fields = cs.input.fields.clone();
    for (k, dv) in &cand_pd.0 {
        if !completed_fields.contains_key(k) {
            completed_fields.insert(
                k.clone(),
                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![dv.clone()]))),
            );
        }
    }
    let completed_shape = Value::Shape(Rc::new(Shape {
        fields: completed_fields,
        predicate: cs.input.predicate.clone(),
    }));

    let reported = match candidate {
        Value::Computation(c) => lambda_result_space(eval, c, &completed_shape, span)?,
        Value::Nature(n) => Value::Nature(n.clone()),
        other => {
            let callable_trait = eval.registry.callable_trait.clone().unwrap();
            let impl_sv = eval
                .registry
                .get_implementation(&callable_trait, &other.nature())
                .unwrap();
            let rs_fn = impl_sv.members.get("result_space").unwrap();
            let mut args = BTreeMap::new();
            args.insert("self".to_string(), other.clone());
            args.insert("params".to_string(), completed_shape);
            match call::invoke_value_direct(
                eval,
                rs_fn,
                Value::Record(Rc::new(Record(args))),
                span,
            )? {
                crate::eval::Completion::Value(v) => v,
                crate::eval::Completion::NoValue => {
                    return Err(eval.trap_error(
                        "`_Callable.result_space` completed without yielding a set",
                        span,
                    ));
                }
            }
        }
    };

    // For effectful callables, first check guaranteed post-registration return states.
    if !is_pure(eval, candidate) {
        if let Value::Computation(comp) = candidate {
            let extra = collect_guaranteed_registrations(eval, comp);
            if !extra.is_empty()
                && check_subset_with_registrations(eval, &reported, res_constraint, &extra)
            {
                return Ok(true);
            }
        }
    }

    // Check `reported ⊆ res_constraint` in entry state.
    match sets::try_subset(
        eval,
        &reported,
        res_constraint,
        eval.config.proof_budget,
        span,
    )? {
        Some(true) => {
            if is_pure(eval, candidate)
                || matches!(candidate, Value::Nature(_))
                || !constraint_depends_on_open_trait(eval, res_constraint)
            {
                return Ok(true);
            }
            Err(eval.trap_error(
                "cannot establish result constraint in all reachable return registry states for effectful callable",
                span,
            ))
        }

        Some(false) => {
            if !is_pure(eval, candidate) && constraint_depends_on_open_trait(eval, res_constraint) {
                return Err(eval.trap_error(
                    "cannot establish whether effectful callable registers open trait before returning",
                    span,
                ));
            }
            Ok(false)
        }

        None => {
            // If `reported` and `res_constraint` are demonstrably disjoint (e.g., `{42}` vs `string`), return false!
            if let Ok(crate::eval::sets::BelongsRange::AlwaysFalse) = sets::belongs_range(
                eval,
                res_constraint,
                &reported,
                eval.config.proof_budget,
                span,
            ) {
                if !reported.is_empty_enumerated_set() {
                    return Ok(false);
                }
            }
            let _ = same_nature;
            Err(eval.trap_error(
                format!("cannot establish whether callable result range `{reported}` is a subset of `{res_constraint}`"),
                span,
            ))
        }
    }
}

fn predicate_implies(
    eval: &Evaluator,
    input: &Shape,
    cs_pred: &Computation,
    cand_pred: &Computation,
) -> bool {
    if crate::model::same::same_computation(cs_pred, cand_pred) {
        return true;
    }
    if let Some(relation) = parameter_belonging(cs_pred) {
        if parameter_belonging(cand_pred) == Some(relation) {
            return true;
        }
    }
    let (
        Computation::PredicateLambda {
            expr: cs_expr,
            captures: cs_caps,
            ..
        },
        Computation::PredicateLambda {
            expr: cand_expr,
            captures: cand_caps,
            ..
        },
    ) = (cs_pred, cand_pred)
    else {
        return false;
    };

    // Pattern: `param ∈ f(receiver)` vs `param ∈ g(receiver)`
    if let (
        ExprKind::Binary {
            op: BinaryOp::In,
            left: l1,
            right: r1,
        },
        ExprKind::Binary {
            op: BinaryOp::In,
            left: l2,
            right: r2,
        },
    ) = (&cs_expr.kind, &cand_expr.kind)
    {
        if let (ExprKind::Ident(p1), ExprKind::Ident(p2)) = (&l1.kind, &l2.kind) {
            if p1 == p2 {
                if let (
                    ExprKind::Call {
                        callee: c1,
                        args:
                            CallArgs::Positional {
                                unnamed: u1,
                                named: n1,
                            },
                    },
                    ExprKind::Call {
                        callee: c2,
                        args:
                            CallArgs::Positional {
                                unnamed: u2,
                                named: n2,
                            },
                    },
                ) = (&r1.kind, &r2.kind)
                {
                    if u1.len() == 1 && n1.is_empty() && u2.len() == 1 && n2.is_empty() {
                        let (a1, a2) = (&u1[0], &u2[0]);
                        if let (
                            ExprKind::Ident(fn1),
                            ExprKind::Ident(arg1),
                            ExprKind::Ident(fn2),
                            ExprKind::Ident(arg2),
                        ) = (&c1.kind, &a1.kind, &c2.kind, &a2.kind)
                        {
                            if arg1 == arg2 {
                                let v1 = lookup_cap_or_global(eval, cs_caps, fn1);
                                let v2 = lookup_cap_or_global(eval, cand_caps, fn2);
                                if let (
                                    Some(Value::Computation(n1)),
                                    Some(Value::Computation(n2)),
                                ) = (v1, v2)
                                {
                                    if let (
                                        Computation::Native {
                                            id: NativeId::ComputeParamSpace,
                                            ..
                                        },
                                        Computation::Native { id: id2, .. },
                                    ) = (n1.as_ref(), n2.as_ref())
                                    {
                                        let self_c = input.fields.get(arg1);
                                        if *id2 == NativeId::ComputeLambdaParamSpace
                                            && matches!(
                                                self_c,
                                                Some(Value::Nature(Nature::Computation))
                                            )
                                        {
                                            return true;
                                        }
                                        if *id2 == NativeId::NaturesConstructionArgs
                                            && matches!(self_c, Some(Value::Nature(Nature::Nature)))
                                        {
                                            return true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

fn lookup_cap_or_global<'a>(
    eval: &'a Evaluator,
    caps: &'a [(String, Value)],
    name: &str,
) -> Option<&'a Value> {
    caps.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
        .or_else(|| eval.env.globals.get(name).map(|b| &b.value))
}

fn collect_guaranteed_registrations(
    eval: &Evaluator,
    comp: &Computation,
) -> Vec<(Rc<crate::model::Trait>, Nature)> {
    let Computation::UserLambda { body, captures, .. } = comp else {
        return Vec::new();
    };
    let cap_map: HashMap<&str, Value> = captures
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    let mut env = cap_map;
    let mut out = Vec::new();
    collect_stmt_registrations(eval, body, &mut env, &mut out);
    out
}

fn collect_stmt_registrations(
    eval: &Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<&str, Value>,
    out: &mut Vec<(Rc<crate::model::Trait>, Nature)>,
) {
    match &stmt.kind {
        StmtKind::Expr(e) => collect_expr_registrations(eval, e, env, out),
        StmtKind::Block { entries, .. } => {
            for s in entries {
                collect_stmt_registrations(eval, s, env, out);
            }
        }

        _ => {}
    }
}

fn collect_expr_registrations(
    eval: &Evaluator,
    expr: &Expr,
    env: &mut HashMap<&str, Value>,
    out: &mut Vec<(Rc<crate::model::Trait>, Nature)>,
) {
    match &expr.kind {
        ExprKind::DoBlock { entries, tail, .. } => {
            for s in entries {
                collect_stmt_registrations(eval, s, env, out);
            }
            if let Some(t) = tail {
                collect_expr_registrations(eval, t, env, out);
            }
        }

        ExprKind::Call { callee, args } => {
            let is_impl = if let ExprKind::Ident(name) = &callee.kind {
                env.get(name.as_str())
                    .or_else(|| eval.env.globals.get(name).map(|b| &b.value))
                    .is_some_and(|v| {
                        matches!(
                            v,
                            Value::Computation(c)
                                if matches!(
                                    c.as_ref(),
                                    Computation::Native {
                                        id: NativeId::TraitsImplement,
                                        ..
                                    }
                                )
                        )
                    })
            } else {
                false
            };
            if is_impl {
                if let CallArgs::Named(fields) = args {
                    let mut tr = None;
                    let mut nat = None;
                    for f in fields {
                        let resolved = resolve_static_val(eval, &f.value, env);
                        if f.name == "trait" {
                            if let Some(Value::Trait(t)) = resolved {
                                tr = Some(t);
                            }
                        } else if f.name == "on" {
                            if let Some(Value::Nature(n)) = resolved {
                                nat = Some(n);
                            }
                        }
                    }
                    if let (Some(t), Some(n)) = (tr, nat) {
                        out.push((t, n));
                    }
                }
            }
        }

        _ => {}
    }
}

fn resolve_static_val(eval: &Evaluator, expr: &Expr, env: &HashMap<&str, Value>) -> Option<Value> {
    match &expr.kind {
        ExprKind::Ident(n) => env
            .get(n.as_str())
            .cloned()
            .or_else(|| eval.env.globals.get(n).map(|b| b.value.clone())),
        _ => None,
    }
}

fn check_subset_with_registrations(
    eval: &Evaluator,
    reported: &Value,
    target: &Value,
    extra: &[(Rc<crate::model::Trait>, Nature)],
) -> bool {
    let Value::Trait(tr) = target else {
        return false;
    };
    let check_nat = |nat: &Nature| {
        eval.registry.implements(tr, nat)
            || extra.iter().any(|(et, en)| {
                crate::model::same_nature(en, nat)
                    && crate::model::same::same_computation(&et.factory, &tr.factory)
            })
    };
    match reported {
        Value::Nature(n) => check_nat(n),
        Value::EnumeratedSet(es) => es.0.iter().all(|v| check_nat(&v.nature())),
        _ => false,
    }
}
