use super::*;

pub(super) fn dependent_result_bound(
    eval: &Evaluator,
    result: &crate::model::DependentResult,
    params: &Value,
) -> Option<Value> {
    if let Some(param) = result.direct_parameter() {
        let possible = extract_field_constraint_from_set(params, param)?;
        let Value::EnumeratedSet(values) = possible else {
            return None;
        };
        let mut bound = singleton_empty();
        for value in &values.0 {
            let Value::Nature(_) = value else {
                return None;
            };
            bound = union_ranges(bound, value.clone());
        }
        return Some(bound);
    }
    let Value::EnumeratedSet(records) = params else {
        return None;
    };
    let [Value::Record(record)] = records.0.as_slice() else {
        return None;
    };
    let set = result_constant(eval, result, record)?;
    (sets::is_set(eval, &set) && !constraint_depends_on_open_trait(eval, &set)).then_some(set)
}

fn singleton_set(value: Value) -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![value])))
}

fn singleton_empty() -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
}

fn result_constant(
    eval: &Evaluator,
    result: &crate::model::DependentResult,
    record: &Record,
) -> Option<Value> {
    let value = computation_constant(eval, &result.computation, record)?;
    match result.computation.result_constraint() {
        None => Some(value),
        Some(ResultConstraint::Fixed(set)) => {
            (known_belonging(eval, &value, &set) == Some(true)).then_some(value)
        }
        Some(ResultConstraint::Dependent(_)) => None,
    }
}

/// Recognizes structurally known normal results without running a computation.
fn computation_constant(eval: &Evaluator, comp: &Computation, record: &Record) -> Option<Value> {
    let Computation::UserLambda { captures, body, .. } = comp else {
        return None;
    };
    let StmtKind::Expr(expr) = &body.kind else {
        return None;
    };
    let expr = match &expr.kind {
        ExprKind::Return { value: Some(value) } => value,
        _ => expr,
    };
    let mut bindings: HashMap<_, _> = captures
        .iter()
        .map(|(name, value)| (name.clone(), singleton_set(value.clone())))
        .collect();
    let Computation::UserLambda { param_space, .. } = comp else {
        unreachable!();
    };
    for name in param_space.fields.keys() {
        bindings.insert(
            name.clone(),
            record
                .0
                .get(name)
                .cloned()
                .map(singleton_set)
                .unwrap_or(Value::UniversalSet),
        );
    }
    eval_static_const(eval, expr, &bindings)
}

/// A shared computation receives the same exact record. Direct projections
/// can also agree when the candidate fills unrelated fields with defaults.
fn same_projected_result(
    expected: &DependentResult,
    actual: &DependentResult,
    input: &Shape,
) -> bool {
    if let (Some(a), Some(b)) = (expected.direct_parameter(), actual.direct_parameter()) {
        if a == b && input.fields.contains_key(a) {
            return true;
        }
    }
    crate::model::same::same_computation(&expected.computation, &actual.computation)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_dependent_signature(
    eval: &mut Evaluator,
    candidate: &Value,
    signature: &Signature,
    defaults: &Record,
    expected: &ResultConstraint,
    actual: Option<&ResultConstraint>,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if let (ResultConstraint::Dependent(expected), Some(ResultConstraint::Dependent(actual))) =
        (expected, actual)
    {
        if same_projected_result(expected, actual, &signature.input) {
            return Ok(true);
        }
    }
    if let (Value::Computation(computation), ResultConstraint::Dependent(result)) =
        (candidate, expected)
    {
        if prove_dependent_body(eval, computation, result, &signature.input, defaults) {
            return Ok(true);
        }
    }

    let complete_shape = |mut fields: BTreeMap<String, Value>| {
        for (name, value) in &defaults.0 {
            fields
                .entry(name.clone())
                .or_insert_with(|| singleton_set(value.clone()));
        }
        Value::Shape(Rc::new(Shape {
            fields,
            predicate: signature.input.predicate.clone(),
        }))
    };
    let pure = is_pure(eval, candidate);

    // Split only on finite alternatives. Keeping the other fields symbolic
    // lets a single pointwise proof cover an unbounded operand domain.
    let mut partitions = vec![(signature.input.fields.clone(), BTreeMap::new())];
    for (name, constraint) in &signature.input.fields {
        let Value::EnumeratedSet(values) = constraint else {
            continue;
        };
        if values.0.is_empty() {
            return Ok(true);
        }
        if partitions.len().saturating_mul(values.0.len()) > eval.config.proof_budget {
            continue;
        }
        partitions = partitions
            .into_iter()
            .flat_map(|(fields, exact)| {
                values.0.iter().map(move |value| {
                    let mut fields = fields.clone();
                    fields.insert(name.clone(), singleton_set(value.clone()));
                    let mut exact = exact.clone();
                    exact.insert(name.clone(), value.clone());
                    (fields, exact)
                })
            })
            .collect();
    }

    let mut inconclusive = false;
    for (fields, exact) in partitions {
        let record = Record(exact);
        let target = match expected {
            ResultConstraint::Fixed(set) => Some(set.clone()),
            ResultConstraint::Dependent(result) => result_constant(eval, result, &record),
        };
        let target_is_set = target.as_ref().is_some_and(|set| sets::is_set(eval, set));
        let bound = match candidate {
            Value::Computation(comp) => {
                lambda_result_space(eval, comp, &complete_shape(fields.clone()), span)?
            }
            Value::Nature(nature) => Value::Nature(nature.clone()),
            _ => callable_value_result_space(eval, candidate, &complete_shape(fields.clone()), 8),
        };
        if bound.is_empty_enumerated_set() {
            continue;
        }
        if let Some(target) = &target {
            if target_is_set
                && (pure
                    || (!constraint_depends_on_open_trait(eval, target)
                        && !constraint_depends_on_open_trait(eval, &bound)))
                && matches!(
                    sets::try_subset(eval, &bound, target, eval.config.proof_budget, span),
                    Ok(Some(true))
                )
            {
                continue;
            }
        }

        // An approximation alone cannot establish a counterexample. Use a
        // concrete admitted record and a structurally known normal return.
        if let Value::Computation(comp) = candidate {
            let example = fields
                .iter()
                .map(|(name, constraint)| {
                    sample_argument(constraint).map(|value| (name.clone(), value))
                })
                .collect::<Option<BTreeMap<_, _>>>();
            if let Some(example) = example {
                let args = Record(example);
                let admitted = signature.input.predicate.is_none()
                    || simple_predicate_holds(eval, &signature.input, &args);
                let mut completed = defaults.0.clone();
                completed.extend(args.0.clone());
                let completed = Record(completed);
                if admitted {
                    if let Some(value) = computation_constant(eval, comp, &completed) {
                        let satisfied = match actual {
                            None => true,
                            Some(ResultConstraint::Fixed(set)) => {
                                known_belonging(eval, &value, set) == Some(true)
                            }
                            Some(ResultConstraint::Dependent(result)) => {
                                result_constant(eval, result, &completed).is_some_and(|set| {
                                    known_belonging(eval, &value, &set) == Some(true)
                                })
                            }
                        };
                        if satisfied {
                            let required = match expected {
                                ResultConstraint::Fixed(set) => Some(set.clone()),
                                ResultConstraint::Dependent(result) => {
                                    result_constant(eval, result, &args)
                                }
                            };
                            if let Some(set) = required {
                                if known_belonging(eval, &value, &set) == Some(false) {
                                    return Ok(false);
                                }
                                if let Some(set_trait) = eval.registry.set_trait.clone() {
                                    if !sets::check_trait_belongs(eval, &set_trait, &set.nature()) {
                                        return Ok(false);
                                    }
                                }
                            } else if let ResultConstraint::Dependent(result) = expected {
                                if result_cannot_yield_set(eval, result, &args) {
                                    return Ok(false);
                                }
                            }
                        }
                    }
                }
            }
        }
        inconclusive = true;
    }
    if inconclusive {
        Err(eval.trap_error(
            "cannot establish pointwise callable result constraint",
            span,
        ))
    } else {
        Ok(true)
    }
}

fn result_cannot_yield_set(eval: &Evaluator, result: &DependentResult, args: &Record) -> bool {
    if classify_value_producer(eval, &Value::Computation(result.computation.clone())) == Some(false)
    {
        return true;
    }
    if let Some(ResultConstraint::Fixed(set)) = result.computation.result_constraint() {
        if computation_constant(eval, &result.computation, args)
            .is_some_and(|value| known_belonging(eval, &value, &set) == Some(false))
        {
            return true;
        }
    }
    known_no_normal_return(eval, &result.computation, Some(args))
}

pub(super) fn known_no_normal_return(
    eval: &Evaluator,
    computation: &Computation,
    args: Option<&Record>,
) -> bool {
    let Computation::UserLambda {
        body,
        captures,
        param_space,
        ..
    } = computation
    else {
        return matches!(
            computation,
            Computation::Native {
                id: NativeId::ComputePanic | NativeId::SysExit,
                ..
            }
        );
    };

    fn terminal_stmt(eval: &Evaluator, statement: &Stmt, scope: &HashMap<String, Value>) -> bool {
        match &statement.kind {
            StmtKind::Expr(expr) => terminal_expr(eval, expr, scope),
            StmtKind::Block { entries, .. } => entries
                .first()
                .is_some_and(|entry| terminal_stmt(eval, entry, scope)),
            StmtKind::While { cond, body, .. } => {
                matches!(
                    eval_static_const(eval, cond, scope),
                    Some(Value::Bool(true))
                ) && matches!(&body.kind, StmtKind::Block { entries, .. } if entries.is_empty())
            }

            _ => false,
        }
    }

    fn terminal_expr(eval: &Evaluator, expr: &Expr, scope: &HashMap<String, Value>) -> bool {
        match &expr.kind {
            ExprKind::Call { callee, args } => {
                let constant = |expr| eval_static_const(eval, expr, scope).is_some();
                let args_are_constant = match args {
                    CallArgs::Empty => true,
                    CallArgs::Named(fields) => fields.iter().all(|f| constant(&f.value)),
                    CallArgs::Positional { unnamed, named } => {
                        unnamed.iter().all(constant) && named.iter().all(|f| constant(&f.value))
                    }
                    CallArgs::Spread { .. } => false,
                };
                args_are_constant
                    && matches!(
                        eval_static_const(eval, callee, scope),
                        Some(Value::Computation(comp)) if matches!(comp.as_ref(),
                            Computation::Native { id: NativeId::ComputePanic | NativeId::SysExit, .. })
                    )
            }

            ExprKind::DoBlock { entries, tail, .. } => match entries.first() {
                Some(statement) => terminal_stmt(eval, statement, scope),
                None => tail
                    .as_ref()
                    .is_some_and(|tail| terminal_expr(eval, tail, scope)),
            },
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => match eval_static_const(eval, cond, scope) {
                Some(Value::Bool(true)) => terminal_expr(eval, then_expr, scope),
                Some(Value::Bool(false)) => terminal_expr(eval, else_expr, scope),
                _ => false,
            },
            _ => false,
        }
    }

    let mut scope: HashMap<_, _> = captures
        .iter()
        .map(|(name, value)| (name.clone(), singleton_set(value.clone())))
        .collect();
    for name in param_space.fields.keys() {
        let value = args.and_then(|args| args.0.get(name));
        scope.insert(
            name.clone(),
            value
                .cloned()
                .map(singleton_set)
                .unwrap_or(Value::UniversalSet),
        );
    }
    terminal_stmt(eval, body, &scope)
}

fn sample_argument(constraint: &Value) -> Option<Value> {
    match constraint {
        Value::EnumeratedSet(values) => values.0.first().cloned(),
        Value::Nature(Nature::Int) | Value::UniversalSet => Some(Value::Int(ChirpInt::from_i64(0))),
        Value::Nature(Nature::Bool) => Some(Value::Bool(false)),
        Value::Nature(Nature::String) => {
            Some(Value::String(crate::model::ChirpString::from_str("")))
        }
        _ => None,
    }
}

fn known_belonging(eval: &Evaluator, value: &Value, set: &Value) -> Option<bool> {
    match set {
        Value::Nature(nature) => Some(same_nature(&value.nature(), nature)),
        Value::EnumeratedSet(values) => Some(values.0.iter().any(|entry| same(value, entry))),
        Value::UniversalSet => Some(true),
        Value::Trait(trait_) => {
            let nature = value.nature();
            if eval.registry.implements(trait_, &nature) {
                Some(true)
            } else if eval.registry.is_trait_sealed(trait_)
                || eval.registry.is_excluded(trait_, &nature)
            {
                Some(false)
            } else {
                None
            }
        }

        _ => None,
    }
}

fn simple_predicate_holds(eval: &Evaluator, shape: &Shape, args: &Record) -> bool {
    let Some(predicate) = &shape.predicate else {
        return true;
    };
    let Some((value, set)) = parameter_belonging(predicate) else {
        return false;
    };
    match (args.0.get(value), args.0.get(set)) {
        (Some(value), Some(set)) => known_belonging(eval, value, set) == Some(true),
        _ => false,
    }
}

pub(super) fn prove_parameter_predicate(
    eval: &mut Evaluator,
    input: &Shape,
    defaults: &Record,
    predicate: &Computation,
) -> bool {
    let Some((value, set)) = parameter_belonging(predicate) else {
        return false;
    };
    let constraint = |name| {
        input
            .fields
            .get(name)
            .cloned()
            .or_else(|| defaults.0.get(name).cloned().map(singleton_set))
    };
    let (Some(value_range), Some(Value::EnumeratedSet(sets))) =
        (constraint(value), constraint(set))
    else {
        return false;
    };
    sets.0
        .iter()
        .all(|set| prove_subset(eval, &value_range, set))
}

pub(super) fn parameter_belonging(predicate: &Computation) -> Option<(&str, &str)> {
    let Computation::PredicateLambda {
        expr, param_space, ..
    } = predicate
    else {
        return None;
    };
    let ExprKind::Binary {
        op: BinaryOp::In,
        left,
        right,
    } = &expr.kind
    else {
        return None;
    };
    let (ExprKind::Ident(value), ExprKind::Ident(set)) = (&left.kind, &right.kind) else {
        return None;
    };
    if param_space.fields.contains_key(value) && param_space.fields.contains_key(set) {
        Some((value, set))
    } else {
        None
    }
}

/// Check normal returns against a dependent declaration before assuming it for
/// recursive calls. Defaulted calls are checked by completing their supplied
/// fields in the callee's declared space.
pub(in crate::eval) fn validate_recursive_dependent_result(
    eval: &mut Evaluator,
    computation: &Computation,
    result: &DependentResult,
    span: Option<Span>,
) -> Result<(), Signal> {
    let input = computation
        .try_param_space()
        .ok_or_else(|| eval.trap_error("cannot establish recursive dependent result", span))?;
    if prove_dependent_body(eval, computation, result, &input, &Record::empty()) {
        Ok(())
    } else {
        Err(eval.trap_error(
            "cannot establish recursive dependent result or recursive argument admission",
            span,
        ))
    }
}

fn prove_dependent_body(
    eval: &mut Evaluator,
    computation: &Computation,
    result: &DependentResult,
    input: &Shape,
    defaults: &Record,
) -> bool {
    if known_no_normal_return(eval, computation, None) {
        return true;
    }
    let Computation::UserLambda {
        body,
        captures,
        param_space,
        ..
    } = computation
    else {
        return false;
    };
    let mut env: HashMap<_, _> = captures
        .iter()
        .map(|(name, value)| (name.clone(), singleton_set(value.clone())))
        .collect();
    for name in param_space.fields.keys() {
        let range = input
            .fields
            .get(name)
            .cloned()
            .or_else(|| defaults.0.get(name).cloned().map(singleton_set))
            .unwrap_or(Value::UniversalSet);
        env.insert(name.clone(), range);
    }
    let aliases = param_space
        .fields
        .keys()
        .map(|name| (name.clone(), name.clone()))
        .collect();
    let mut facts = ResultFacts {
        env,
        aliases,
        belonging: Vec::new(),
    };
    for predicate in [param_space.predicate.as_ref(), input.predicate.as_ref()]
        .into_iter()
        .flatten()
    {
        if let Some((value, set)) = parameter_belonging(predicate) {
            facts.establish_relation(eval, value, set);
        }
    }
    let target = if let Some(name) = result.direct_parameter() {
        ResultTarget::Parameter(name)
    } else if let Some(name) = singleton_result_parameter(result) {
        ResultTarget::Singleton(name)
    } else {
        let record = Record(
            input
                .fields
                .keys()
                .filter_map(|name| facts.exact(name).map(|value| (name.clone(), value)))
                .collect(),
        );
        let Some(set) = result_constant(eval, result, &record)
            .filter(|set| sets::is_set(eval, set) && !constraint_depends_on_open_trait(eval, set))
        else {
            return false;
        };
        ResultTarget::Fixed(set)
    };
    prove_result_stmt(eval, body, &target, &mut facts, true) == Some(false)
}

enum ResultTarget<'a> {
    Parameter(&'a str),
    Singleton(&'a str),
    Fixed(Value),
}

#[derive(Clone)]
struct ResultFacts {
    env: HashMap<String, Value>,
    aliases: HashMap<String, String>,
    belonging: Vec<(String, String)>,
}

impl ResultFacts {
    fn exact(&self, name: &str) -> Option<Value> {
        let Value::EnumeratedSet(values) = self.env.get(name)? else {
            return None;
        };
        let [value] = values.0.as_slice() else {
            return None;
        };
        Some(value.clone())
    }

    fn establish_relation(&mut self, eval: &Evaluator, value: &str, set: &str) {
        let (Some(value), Some(set_origin)) = (self.aliases.get(value), self.aliases.get(set))
        else {
            return;
        };
        let stable = match self.env.get(set) {
            Some(Value::Nature(Nature::Nature)) => true,
            Some(Value::EnumeratedSet(values)) => values
                .0
                .iter()
                .all(|set| sets::is_set(eval, set) && !constraint_depends_on_open_trait(eval, set)),
            _ => false,
        };
        if stable {
            self.belonging.push((value.clone(), set_origin.clone()));
        }
    }

    fn refine(&mut self, eval: &mut Evaluator, condition: &Expr, truth: bool) {
        if truth {
            if let ExprKind::Binary {
                op: BinaryOp::In,
                left,
                right,
            } = &condition.kind
            {
                if let (ExprKind::Ident(value), ExprKind::Ident(set)) = (&left.kind, &right.kind) {
                    self.establish_relation(eval, value, set);
                }
            }
        }
        if let ExprKind::Binary { op, left, right } = &condition.kind {
            if (*op == BinaryOp::Eq && truth) || (*op == BinaryOp::Ne && !truth) {
                for (side, value) in [(left, right), (right, left)] {
                    if let ExprKind::Ident(name) = &side.kind {
                        if self.aliases.contains_key(name) {
                            if let Some(exact) = eval_static_const(eval, value, &self.env) {
                                self.env.insert(name.clone(), singleton_set(exact));
                            }
                        }
                    }
                }
            }
        }
        refine_condition(eval, condition, truth, &mut self.env);
    }

    fn original_set(&self, name: &str) -> Option<Value> {
        self.aliases
            .iter()
            .find_map(|(local, original)| (original == name).then(|| self.exact(local)).flatten())
    }
}

fn singleton_result_parameter(result: &DependentResult) -> Option<&str> {
    let Computation::UserLambda {
        body,
        param_space,
        result_constraint: None,
        ..
    } = result.computation.as_ref()
    else {
        return None;
    };
    let StmtKind::Expr(expr) = &body.kind else {
        return None;
    };
    let ExprKind::EnumeratedSet(items) = &expr.kind else {
        return None;
    };
    let [item] = items.as_slice() else {
        return None;
    };
    let ExprKind::Ident(name) = &item.kind else {
        return None;
    };
    param_space.fields.contains_key(name).then_some(name)
}

/// Some(true) means the statement can reach the next statement. None means a
/// relevant return, call, or control transfer was not established.
fn prove_result_stmt(
    eval: &mut Evaluator,
    stmt: &Stmt,
    target: &ResultTarget,
    facts: &mut ResultFacts,
    tail: bool,
) -> Option<bool> {
    match &stmt.kind {
        StmtKind::Expr(expr) => prove_result_expr(eval, expr, target, facts, tail),
        StmtKind::Block {
            label: None,
            entries,
        } => {
            let mut scoped = facts.clone();
            for entry in entries {
                if !prove_result_stmt(eval, entry, target, &mut scoped, false)? {
                    return Some(false);
                }
            }
            Some(true)
        }

        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let _ = proof_operand_range(eval, cond, facts)?;
            let mut yes = facts.clone();
            yes.refine(eval, cond, true);
            let yes_continues = prove_result_stmt(eval, then_branch, target, &mut yes, false)?;
            let mut no = facts.clone();
            no.refine(eval, cond, false);
            let no_continues = match else_branch {
                Some(branch) => prove_result_stmt(eval, branch, target, &mut no, false)?,
                None => true,
            };
            match (yes_continues, no_continues) {
                (true, false) => *facts = yes,
                (false, true) => *facts = no,
                _ => {}
            }
            Some(yes_continues || no_continues)
        }

        StmtKind::Let {
            modifiers,
            name,
            constraint,
            init,
        } if !modifiers.is_mut => {
            if let Some(constraint) = constraint {
                proof_operand_range(eval, constraint, facts)?;
            }
            let range = proof_operand_range(eval, init, facts)?;
            let alias = match &init.kind {
                ExprKind::Ident(local) => facts.aliases.get(local).cloned(),
                _ => None,
            };
            facts.aliases.remove(name);
            if let Some(original) = alias {
                facts.aliases.insert(name.clone(), original);
            }
            facts.env.insert(name.clone(), range);
            Some(true)
        }

        _ => None,
    }
}

fn prove_result_expr(
    eval: &mut Evaluator,
    expr: &Expr,
    target: &ResultTarget,
    facts: &mut ResultFacts,
    tail: bool,
) -> Option<bool> {
    match &expr.kind {
        ExprKind::Return { value: Some(value) } => {
            (!prove_result_expr(eval, value, target, facts, true)?).then_some(false)
        }
        ExprKind::DoBlock {
            label: None,
            constraint: None,
            entries,
            tail: body_tail,
        } => {
            let mut inner = facts.clone();
            for entry in entries {
                if !prove_result_stmt(eval, entry, target, &mut inner, false)? {
                    return Some(false);
                }
            }
            match body_tail {
                Some(value) => prove_result_expr(eval, value, target, &mut inner, tail),
                None => Some(true),
            }
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            proof_operand_range(eval, cond, facts)?;
            let mut yes = facts.clone();
            yes.refine(eval, cond, true);
            let mut no = facts.clone();
            no.refine(eval, cond, false);
            let yes_continues = prove_result_expr(eval, then_expr, target, &mut yes, tail)?;
            let no_continues = prove_result_expr(eval, else_expr, target, &mut no, tail)?;
            Some(yes_continues || no_continues)
        }

        ExprKind::Call { callee, args } => {
            let Value::Computation(comp) = eval_static_const(eval, callee, &facts.env)? else {
                return None;
            };
            if let Computation::Native { id, .. } = comp.as_ref() {
                if matches!(id, NativeId::ComputePanic | NativeId::SysExit)
                    || (*id == NativeId::ComputePromise && !tail)
                {
                    let (_space, fields) = proof_call_fields(eval, &comp, args, facts)?;
                    if matches!(id, NativeId::ComputePanic | NativeId::SysExit) {
                        return Some(false);
                    }
                    for (_, expression) in fields.values() {
                        if let Some(expression) = expression {
                            facts.refine(eval, expression, true);
                        }
                    }
                    return Some(true);
                }
            }
            let (space, fields) = proof_call_fields(eval, &comp, args, facts)?;
            if !prove_call_invariant(eval, &space, &fields, facts) {
                return None;
            }
            if !tail {
                return Some(true);
            }
            if let Some(declaration) = comp.result_constraint() {
                if proves_call_result(eval, &declaration, &fields, target, facts) {
                    return Some(false);
                }
            }

            // A recursive knot's explicit contract is an induction hypothesis.
            // Its guarantee applies only to records admitted by that signature.
            if let Some(contract) = comp.declared_constraint() {
                let defaults = comp.try_param_defaults()?;
                if proves_recursive_call(eval, &contract, &fields, &defaults, target, facts) {
                    return Some(false);
                }
            }
            None
        }

        _ => {
            let range = proof_operand_range(eval, expr, facts)?;
            if !tail {
                return Some(true);
            }
            let alias = expression_alias(Some(expr), facts);
            let directly_established = match target {
                ResultTarget::Parameter(set) => alias.is_some_and(|value| {
                    facts.belonging.iter().any(|(v, s)| v == value && s == set)
                }),
                ResultTarget::Singleton(value) => alias == Some(*value),
                ResultTarget::Fixed(_) => false,
            };
            if directly_established {
                return Some(false);
            }
            let expected = resolved_target(target, facts)?;
            prove_subset(eval, &range, &expected).then_some(false)
        }
    }
}

type ProofFields<'a> = BTreeMap<String, (Value, Option<&'a Expr>)>;

fn prove_call_invariant(
    eval: &mut Evaluator,
    space: &Shape,
    fields: &ProofFields,
    facts: &ResultFacts,
) -> bool {
    let Some(predicate) = &space.predicate else {
        return true;
    };
    let Some((value, set)) = parameter_belonging(predicate) else {
        return false;
    };
    let (Some((value_range, value_expr)), Some((set_range, set_expr))) =
        (fields.get(value), fields.get(set))
    else {
        return false;
    };
    if let (Some(value), Some(set)) = (
        expression_alias(*value_expr, facts),
        expression_alias(*set_expr, facts),
    ) {
        if facts.belonging.iter().any(|(v, s)| v == value && s == set) {
            return true;
        }
    }
    sole_value(set_range).is_some_and(|set| prove_subset(eval, value_range, set))
}

fn proves_call_result(
    eval: &mut Evaluator,
    declaration: &ResultConstraint,
    fields: &ProofFields,
    target: &ResultTarget,
    facts: &ResultFacts,
) -> bool {
    let actual = match declaration {
        ResultConstraint::Fixed(set) => Some(set.clone()),
        ResultConstraint::Dependent(result) => {
            let correlation = match target {
                ResultTarget::Parameter(expected) => {
                    result.direct_parameter().map(|p| (p, *expected))
                }
                ResultTarget::Singleton(expected) => {
                    singleton_result_parameter(result).map(|p| (p, *expected))
                }
                ResultTarget::Fixed(_) => None,
            };
            if let Some((field, expected)) = correlation {
                if let Some((range, expression)) = fields.get(field) {
                    if expression_alias(*expression, facts) == Some(expected)
                        || sole_value(range)
                            .zip(facts.original_set(expected))
                            .is_some_and(|(a, b)| same(a, &b))
                    {
                        return true;
                    }
                }
            }
            let exact = Record(
                fields
                    .iter()
                    .filter_map(|(name, (range, _))| {
                        sole_value(range)
                            .cloned()
                            .map(|value| (name.clone(), value))
                    })
                    .collect(),
            );
            result_constant(eval, result, &exact)
        }
    };
    actual
        .zip(resolved_target(target, facts))
        .is_some_and(|(actual, expected)| prove_subset(eval, &actual, &expected))
}

fn proves_recursive_call(
    eval: &mut Evaluator,
    contract: &Value,
    fields: &ProofFields,
    defaults: &Record,
    target: &ResultTarget,
    facts: &ResultFacts,
) -> bool {
    match contract {
        Value::Signature(signature) => {
            let Some(result) = &signature.result else {
                return false;
            };
            if !fields.iter().all(|(name, (range, _))| {
                if let Some(constraint) = signature.input.fields.get(name) {
                    prove_subset(eval, range, constraint)
                } else {
                    sole_value(range)
                        .zip(defaults.0.get(name))
                        .is_some_and(|(a, b)| same(a, b))
                }
            }) || !signature
                .input
                .fields
                .keys()
                .all(|name| fields.contains_key(name))
                || !prove_call_invariant(eval, &signature.input, fields, facts)
            {
                return false;
            }
            let projected = fields
                .iter()
                .filter(|(name, _)| signature.input.fields.contains_key(*name))
                .map(|(name, field)| (name.clone(), field.clone()))
                .collect();
            proves_call_result(eval, result, &projected, target, facts)
        }

        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Intersection(a, b) => {
                proves_recursive_call(eval, a, fields, defaults, target, facts)
                    || proves_recursive_call(eval, b, fields, defaults, target, facts)
            }
            _ => false,
        },
        _ => false,
    }
}

fn expression_alias<'a>(expression: Option<&Expr>, facts: &'a ResultFacts) -> Option<&'a str> {
    let ExprKind::Ident(name) = &expression?.kind else {
        return None;
    };
    facts.aliases.get(name).map(String::as_str)
}

fn resolved_target(target: &ResultTarget, facts: &ResultFacts) -> Option<Value> {
    match target {
        ResultTarget::Parameter(name) => facts.original_set(name),
        ResultTarget::Singleton(name) => facts.original_set(name).map(singleton_set),
        ResultTarget::Fixed(set) => Some(set.clone()),
    }
}

fn sole_value(constraint: &Value) -> Option<&Value> {
    let Value::EnumeratedSet(values) = constraint else {
        return None;
    };
    let [value] = values.0.as_slice() else {
        return None;
    };
    Some(value)
}

fn prove_subset(eval: &mut Evaluator, from: &Value, to: &Value) -> bool {
    sets::is_set(eval, to)
        && !constraint_depends_on_open_trait(eval, to)
        && matches!(
            sets::try_subset(eval, from, to, eval.config.proof_budget, None),
            Ok(Some(true))
        )
}

fn proof_operand_range(eval: &mut Evaluator, expr: &Expr, facts: &ResultFacts) -> Option<Value> {
    match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::IntLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::LabelSet(_) => {}
        ExprKind::Unary { expr, .. } => {
            proof_operand_range(eval, expr, facts)?;
        }
        ExprKind::Binary { left, right, .. } => {
            proof_operand_range(eval, left, facts)?;
            proof_operand_range(eval, right, facts)?;
        }
        ExprKind::EnumeratedSet(items) => {
            for item in items {
                proof_operand_range(eval, item, facts)?;
            }
        }

        _ => return None,
    }
    Some(expr_range(eval, expr, &mut facts.env.clone(), 16))
}

fn proof_call_fields<'a>(
    eval: &mut Evaluator,
    comp: &Computation,
    args: &'a CallArgs,
    facts: &ResultFacts,
) -> Option<(Rc<Shape>, ProofFields<'a>)> {
    let space = comp.try_param_space()?;
    let defaults = comp.try_param_defaults()?;
    let order = comp.try_param_order()?;
    let (unnamed, named) = match args {
        CallArgs::Empty => (&[][..], &[][..]),
        CallArgs::Named(named) => (&[][..], named.as_slice()),
        CallArgs::Positional { unnamed, named } => (unnamed.as_slice(), named.as_slice()),
        CallArgs::Spread { .. } => return None,
    };
    let mut supplied = BTreeMap::new();
    for field in named {
        if !space.fields.contains_key(&field.name)
            || supplied.insert(field.name.clone(), &field.value).is_some()
        {
            return None;
        }
    }
    let remaining: Vec<_> = order
        .into_iter()
        .filter(|name| !supplied.contains_key(name))
        .collect();
    if unnamed.len() > remaining.len() {
        return None;
    }
    supplied.extend(remaining.into_iter().zip(unnamed));
    let mut completed = BTreeMap::new();
    for (name, constraint) in &space.fields {
        let expression = supplied.get(name).copied();
        let range = match expression {
            Some(expr) => proof_operand_range(eval, expr, facts)?,
            None => singleton_set(defaults.0.get(name)?.clone()),
        };
        if !prove_subset(eval, &range, constraint) {
            return None;
        }
        completed.insert(name.clone(), (range, expression));
    }
    Some((space, completed))
}
