use super::*;

/// Conservative value-range analysis for a computation over argument set `params`.
pub fn lambda_result_space(
    eval: &mut Evaluator,
    comp: &Computation,
    params: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if params.is_empty_enumerated_set() {
        return Ok(params.clone());
    }
    if let Some(ResultConstraint::Dependent(dependent)) = comp.result_constraint() {
        return Ok(dependent_result_bound(eval, &dependent, params).unwrap_or(Value::UniversalSet));
    }
    match comp {
        Computation::Native { id, .. } => match id {
            NativeId::MathIntAdd => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Add, &self_c, &rhs_c))
            }

            NativeId::MathIntSub => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Sub, &self_c, &rhs_c))
            }

            NativeId::MathIntMul => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Mul, &self_c, &rhs_c))
            }

            NativeId::MathIntDiv => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Div, &self_c, &rhs_c))
            }

            NativeId::MathIntRem => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Mod, &self_c, &rhs_c))
            }

            NativeId::MathIntNeg => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_neg_range(&self_c))
            }

            _ => Ok(native_result_space(eval, *id)),
        },
        Computation::Ffi(ffi) => Ok(ffi
            .result_constraint
            .clone()
            .unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))),
        Computation::PredicateLambda { .. } => {
            Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                Value::Bool(true),
                Value::Bool(false),
            ]))))
        }

        Computation::RecursiveKnot { key, .. } => {
            let resolved = comp.try_target().ok_or_else(|| {
                eval.trap_error(
                    "cannot query `result_space` of unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            if let Some((_, assumed)) = eval
                .active_recursive_ranges
                .iter()
                .rev()
                .find(|(k, _)| crate::model::same::same_recursive_key(k, key))
            {
                return Ok(assumed.clone());
            }
            if let Some(dc) = comp.declared_constraint() {
                if let Some(bound) = extract_constraint_result_bound(&dc) {
                    return Ok(bound);
                }
            }

            // Single-step nature widening for unannotated recursive computations.
            let empty = Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
            eval.active_recursive_ranges.push((key.clone(), empty));
            let base_range = lambda_result_space(eval, &resolved, params, span)?;
            eval.active_recursive_ranges.pop();

            if let Ok(Value::EnumeratedSet(nats)) =
                sets::natures_in_set(eval, &base_range, eval.config.proof_budget, span)
            {
                if !nats.0.is_empty() {
                    let mut iter = nats.0.iter().cloned();
                    let mut candidate = iter.next().unwrap();
                    for next_nat in iter {
                        candidate =
                            Value::ComposedSet(Rc::new(ComposedSet::Union(candidate, next_nat)));
                    }
                    eval.active_recursive_ranges
                        .push((key.clone(), candidate.clone()));
                    let inductive_range = lambda_result_space(eval, &resolved, params, span)?;
                    eval.active_recursive_ranges.pop();
                    if matches!(
                        sets::try_subset(
                            eval,
                            &inductive_range,
                            &candidate,
                            eval.config.proof_budget,
                            span
                        )?,
                        Some(true)
                    ) {
                        return Ok(candidate);
                    }
                }
            }
            Ok(Value::UniversalSet)
        }

        Computation::UserLambda {
            param_space,
            captures,
            result_constraint,
            body,
            ..
        } => {
            let mut env_constraints: HashMap<String, Value> = HashMap::new();
            for (k, v) in captures {
                env_constraints.insert(
                    k.clone(),
                    Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v.clone()]))),
                );
            }
            for (pname, pconstraint) in &param_space.fields {
                let narrowed = extract_field_constraint_from_set(params, pname)
                    .unwrap_or_else(|| pconstraint.clone());
                env_constraints.insert(pname.clone(), narrowed);
            }
            let mut body_range = if stmt_always_diverges(body) {
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
            } else {
                stmt_range(eval, body, &mut env_constraints.clone(), 16)
            };
            let mut ret_ranges = Vec::new();
            collect_lambda_return_ranges(eval, body, &mut env_constraints, 16, &mut ret_ranges);
            for r in ret_ranges {
                body_range = union_ranges(body_range, r);
            }
            if let Some(ResultConstraint::Fixed(rc)) = result_constraint {
                if matches!(body_range, Value::UniversalSet) {
                    return Ok(rc.clone());
                }
                if matches!(
                    sets::try_subset(eval, &body_range, rc, eval.config.proof_budget, span),
                    Ok(Some(true))
                ) {
                    return Ok(body_range);
                }
                if matches!(
                    sets::try_subset(eval, rc, &body_range, eval.config.proof_budget, span),
                    Ok(Some(true))
                ) {
                    return Ok(rc.clone());
                }
                return Ok(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    body_range,
                    rc.clone(),
                ))));
            }
            Ok(body_range)
        }
    }
}

pub(super) fn native_result_space(eval: &Evaluator, id: NativeId) -> Value {
    match id {
        NativeId::ValuesSame
        | NativeId::TraitsImplements
        | NativeId::ComputeIsPure
        | NativeId::ComputeIsTerminating
        | NativeId::SetsEnumerable
        | NativeId::SetsFinite
        | NativeId::EnumerationCan
        | NativeId::EnumerationFinite
        | NativeId::CursorCanAdvance
        | NativeId::BuiltinCursorCanDeref
        | NativeId::SetsIsSet
        | NativeId::MathIntLe
        | NativeId::MathCharLe
        | NativeId::MathStringLe
        | NativeId::StrCanIndex
        | NativeId::SeqCanIndex
        | NativeId::TraitCanIndex
        | NativeId::ComputeIsPredicate
        | NativeId::ComputeIsRangeProducer
        | NativeId::RecordsHas
        | NativeId::BuiltinSetBelongs
        | NativeId::IntrinsicCallableInvokePred
        | NativeId::UnicodeIsXidStart
        | NativeId::UnicodeIsXidContinue
        | NativeId::UnicodeIsWhitespace
        | NativeId::UnicodeIsAlphabetic
        | NativeId::UnicodeIsNumeric
        | NativeId::UnicodeIsLowercase
        | NativeId::UnicodeIsUppercase
        | NativeId::UnicodeIsControl => Value::Nature(Nature::Bool),
        NativeId::MathIntAdd
        | NativeId::MathIntSub
        | NativeId::MathIntMul
        | NativeId::MathIntDiv
        | NativeId::MathIntRem
        | NativeId::MathIntNeg => Value::Nature(Nature::Int),
        NativeId::StrLen | NativeId::SeqLen => Value::RangeSet(Rc::new(RangeSet::two_bounded(
            Value::Int(ChirpInt::from_i64(0)),
            Value::Int(
                ChirpInt::from_decimal_str("18446744073709551615")
                    .expect("u64 max is valid decimal"),
            ),
            RangeKind::Closed,
        ))),
        NativeId::SeqOf => Value::Nature(Nature::SeqOfSet),
        NativeId::SeqPush | NativeId::SeqConcat | NativeId::SeqSlice => Value::Nature(Nature::Seq),
        NativeId::ComputeLambdaParamOrder
        | NativeId::NaturesConstructionOrder
        | NativeId::CallableDefaultParamOrder
        | NativeId::RecordsLabels => Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(
            Value::Nature(Nature::LabelSet),
        ))),
        NativeId::EnumerationStart | NativeId::BuiltinCursorNext => {
            Value::Nature(Nature::EnumerationCursor)
        }
        NativeId::StrIndex | NativeId::CharFromCodePoint => Value::Nature(Nature::Char),
        NativeId::CharCodePoint => Value::ComposedSet(Rc::new(ComposedSet::Union(
            Value::RangeSet(Rc::new(RangeSet::two_bounded(
                Value::Int(ChirpInt::from_i64(0)),
                Value::Int(ChirpInt::from_i64(55295)),
                RangeKind::Closed,
            ))),
            Value::RangeSet(Rc::new(RangeSet::two_bounded(
                Value::Int(ChirpInt::from_i64(57344)),
                Value::Int(ChirpInt::from_i64(1_114_111)),
                RangeKind::Closed,
            ))),
        ))),
        NativeId::StrSlice
        | NativeId::StrConcat
        | NativeId::StrFromChars
        | NativeId::StrDisplay
        | NativeId::SysProgramFile
        | NativeId::LabelsName => Value::Nature(Nature::String),
        NativeId::NaturesNatureKind => Value::Nature(Nature::Enum(Nature::kind_enum())),
        NativeId::SetsDescribeRange | NativeId::RecordsWith | NativeId::ShapesFields => {
            Value::Nature(Nature::Record)
        }
        NativeId::BuiltinSetBelongsRange => Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(true)]))),
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(false)]))),
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                Value::Bool(true),
                Value::Bool(false),
            ]))),
        ]))),
        NativeId::OriginsMint => Value::Nature(Nature::Origin),
        NativeId::ShapesMake => Value::Nature(Nature::Shape),
        NativeId::ParamsStripDefaults => Value::Nature(Nature::ParamSpace),
        NativeId::TraitsMake => Value::Nature(Nature::Trait),
        NativeId::NaturesNatureOf
        | NativeId::NaturesMakeStruct
        | NativeId::NaturesMakeEnum
        | NativeId::NaturesResultSpace
        | NativeId::IntrinsicSetInterfaceFactory
        | NativeId::IntrinsicCallableInterfaceFactory => Value::Nature(Nature::Nature),
        NativeId::ComputeMakeSignature
        | NativeId::ComputeMakeProcedureSignature
        | NativeId::ComputeMakeDependentSignature => Value::Nature(Nature::Signature),
        NativeId::NaturesConstructionArgs | NativeId::ComputeLambdaParamSpace => {
            Value::Nature(Nature::Shape)
        }
        NativeId::NaturesConstructionDefaults | NativeId::ComputeLambdaParamDefaults => {
            Value::Nature(Nature::Record)
        }
        NativeId::ComputeLambdaResultSpace => {
            if let Some(st) = &eval.registry.set_trait {
                Value::Trait(st.clone())
            } else {
                Value::UniversalSet
            }
        }

        NativeId::SetsNaturesInSet => Value::UniversalSet,
        NativeId::TraitsInterface => Value::Nature(Nature::Computation),
        NativeId::TraitsInterfaceCurried => Value::Nature(Nature::Nature),
        NativeId::IoInput | NativeId::IoReadStdin => Value::Nature(Nature::String),
        NativeId::SysArgs => Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
            Nature::String,
        )))),
        NativeId::SystemRegister
        | NativeId::TraitsImplement
        | NativeId::TraitsSeal
        | NativeId::TraitsExclude
        | NativeId::ComputePromise
        | NativeId::ComputePanic
        | NativeId::SysExit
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
        | NativeId::TestingReplaceArgs => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        _ => Value::UniversalSet,
    }
}

pub(super) fn extract_field_constraint_from_set(params: &Value, field: &str) -> Option<Value> {
    match params {
        Value::Shape(sh) => sh.fields.get(field).cloned(),
        Value::EnumeratedSet(es) => {
            let mut vals = Vec::new();
            for item in &es.0 {
                match item {
                    Value::Record(r) => vals.push(r.0.get(field)?.clone()),
                    Value::StructValue(sv) => vals.push(sv.members.get(field)?.clone()),
                    _ => return None,
                }
            }
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                vals,
            ))))
        }

        _ => None,
    }
}

fn stmt_range(
    eval: &mut Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match &stmt.kind {
        StmtKind::Expr(e) => expr_range(eval, e, env, depth - 1),
        StmtKind::Let {
            name,
            constraint,
            init,
            ..
        } => {
            let c = if let Some(c_expr) = constraint {
                eval_static_const(eval, c_expr, env).unwrap_or(Value::UniversalSet)
            } else {
                expr_range(eval, init, env, depth - 1)
            };
            env.insert(name.clone(), c);
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::LetDestructure { items, .. } => {
            for item in items {
                let c = if let Some(c_expr) = &item.constraint {
                    eval_static_const(eval, c_expr, env).unwrap_or(Value::UniversalSet)
                } else {
                    Value::UniversalSet
                };
                env.insert(item.local.clone(), c);
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::Assign {
            target,
            path,
            op,
            value,
        } => {
            let v_range = if path.is_empty() && op.is_none() {
                expr_range(eval, value, env, depth - 1)
            } else {
                Value::UniversalSet
            };
            env.insert(target.clone(), v_range);
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::Block { entries, .. } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_stmts(entries, &mut assigned);
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_stmt(then_branch, &mut assigned);
            if let Some(el) = else_branch {
                collect_assigned_vars_stmt(el, &mut assigned);
            }
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_stmt(body, &mut assigned);
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::Match { arms, .. } => {
            let mut assigned = Vec::new();
            for a in arms {
                collect_assigned_vars_stmt(&a.body, &mut assigned);
            }
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }

        StmtKind::Impl { .. } => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
    }
}

fn collect_assigned_vars_stmts(stmts: &[Stmt], out: &mut Vec<String>) {
    for s in stmts {
        collect_assigned_vars_stmt(s, out);
    }
}

fn collect_assigned_vars_stmt(stmt: &Stmt, out: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Assign { target, .. } => out.push(target.clone()),
        StmtKind::Block { entries, .. } => collect_assigned_vars_stmts(entries, out),
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
            collect_assigned_vars_stmt(body, out)
        }
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_assigned_vars_stmt(then_branch, out);
            if let Some(el) = else_branch {
                collect_assigned_vars_stmt(el, out);
            }
        }

        StmtKind::Match { arms, .. } => {
            for a in arms {
                collect_assigned_vars_stmt(&a.body, out);
            }
        }

        StmtKind::Impl { .. } => {}
        _ => {}
    }
}

pub(super) fn eval_static_const(
    eval: &Evaluator,
    expr: &Expr,
    env: &HashMap<String, Value>,
) -> Option<Value> {
    match &expr.kind {
        ExprKind::Ident(n) => match env.get(n) {
            Some(Value::EnumeratedSet(es)) if es.0.len() == 1 => Some(es.0[0].clone()),
            Some(_) => None,
            None => eval.env.globals.get(n).map(|b| b.value.clone()),
        },
        ExprKind::IntLit(digits) => ChirpInt::from_decimal_str(digits).ok().map(Value::Int),
        ExprKind::LabelSet(name) => Some(Value::LabelSet(Rc::new(LabelSet(name.clone())))),
        ExprKind::CharLit(c) => Some(Value::Char(crate::model::CodePoint::from_char(*c))),
        ExprKind::StringLit(s) => Some(Value::String(crate::model::ChirpString::from_str(s))),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => match eval_static_const(eval, inner, env)? {
            Value::Int(i) => Some(Value::Int(i.neg())),
            _ => None,
        },
        ExprKind::Unary {
            op: UnaryOp::Complement,
            expr: inner,
        } => {
            let s = eval_static_const(eval, inner, env)?;
            sets::is_set(eval, &s).then(|| Value::ComposedSet(Rc::new(ComposedSet::Complement(s))))
        }
        ExprKind::Unary {
            op: UnaryOp::DerefSet,
            expr: inner,
        } => {
            let s = eval_static_const(eval, inner, env)?;
            sets::is_set(eval, &s).then(|| Value::DerefSet(Rc::new(DerefSet(s))))
        }
        ExprKind::Unary {
            op: UnaryOp::CmpEq,
            expr: inner,
        } => {
            let v = eval_static_const(eval, inner, env)?;
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v]))))
        }
        ExprKind::Unary {
            op: UnaryOp::CmpNe,
            expr: inner,
        } => {
            let v = eval_static_const(eval, inner, env)?;
            let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])));
            Some(Value::ComposedSet(Rc::new(ComposedSet::Complement(single))))
        }

        ExprKind::Unary {
            op: op @ (UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe),
            expr: inner,
        } => {
            let v = eval_static_const(eval, inner, env)?;
            if !sets::is_orderable_nature(eval, &v.nature()) {
                return None;
            }
            let rs = match op {
                UnaryOp::CmpLt => RangeSet::below(v, false),
                UnaryOp::CmpLe => RangeSet::below(v, true),
                UnaryOp::CmpGt => RangeSet::above(v, false),
                UnaryOp::CmpGe => RangeSet::above(v, true),
                _ => unreachable!(),
            };
            Some(Value::RangeSet(Rc::new(rs)))
        }

        ExprKind::Binary {
            op: op @ (BinaryOp::Eq | BinaryOp::Ne),
            left,
            right,
        } => {
            let left = eval_static_const(eval, left, env)?;
            let right = eval_static_const(eval, right, env)?;
            Some(Value::Bool(same(&left, &right) == (*op == BinaryOp::Eq)))
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let Value::Bool(condition) = eval_static_const(eval, cond, env)? else {
                return None;
            };
            eval_static_const(eval, if condition { then_expr } else { else_expr }, env)
        }

        ExprKind::DoBlock {
            label: None,
            constraint: None,
            entries,
            tail: Some(tail),
        } if entries.is_empty() => eval_static_const(eval, tail, env),
        ExprKind::Binary {
            op: BinaryOp::RangeHalf | BinaryOp::RangeClosed,
            left,
            right,
        } => {
            let l = eval_static_const(eval, left, env)?;
            let r = eval_static_const(eval, right, env)?;
            if same_nature(&l.nature(), &r.nature()) && sets::is_orderable_nature(eval, &l.nature())
            {
                let kind = if matches!(
                    expr.kind,
                    ExprKind::Binary {
                        op: BinaryOp::RangeClosed,
                        ..
                    }
                ) {
                    RangeKind::Closed
                } else {
                    RangeKind::HalfOpen
                };
                Some(Value::RangeSet(Rc::new(RangeSet::two_bounded(l, r, kind))))
            } else {
                None
            }
        }

        ExprKind::Binary {
            op: op @ (BinaryOp::Union | BinaryOp::Intersect | BinaryOp::Diff),
            left,
            right,
        } => {
            let l = eval_static_const(eval, left, env)?;
            let r = eval_static_const(eval, right, env)?;
            if !sets::is_set(eval, &l) || !sets::is_set(eval, &r) {
                return None;
            }
            Some(match op {
                BinaryOp::Union => Value::ComposedSet(Rc::new(ComposedSet::Union(l, r))),
                BinaryOp::Intersect => Value::ComposedSet(Rc::new(ComposedSet::Intersection(l, r))),
                BinaryOp::Diff => {
                    let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(r)));
                    Value::ComposedSet(Rc::new(ComposedSet::Intersection(l, comp)))
                }
                _ => unreachable!(),
            })
        }

        ExprKind::EnumeratedSet(items) => {
            let mut vals = Vec::with_capacity(items.len());
            for item in items {
                vals.push(eval_static_const(eval, item, env)?);
            }
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                vals,
            ))))
        }

        _ => None,
    }
}

pub(super) fn expr_range(
    eval: &mut Evaluator,
    expr: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match &expr.kind {
        ExprKind::IntLit(digits) => ChirpInt::from_decimal_str(digits)
            .map(|n| Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Int(n)]))))
            .unwrap_or(Value::Nature(Nature::Int)),
        ExprKind::LabelSet(name) => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::LabelSet(Rc::new(
                LabelSet(name.clone()),
            ))])))
        }

        ExprKind::CharLit(c) => Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Char(
            crate::model::CodePoint::from_char(*c),
        )]))),
        ExprKind::StringLit(s) => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::String(
                crate::model::ChirpString::from_str(s),
            )])))
        }

        ExprKind::Ident(name) => {
            env.get(name)
                .cloned()
                .or_else(|| {
                    eval.env.globals.get(name).map(|b| {
                        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![b.value.clone()])))
                    })
                })
                .unwrap_or(Value::UniversalSet)
        }

        ExprKind::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => unary_neg_expr_range(eval, inner, env, depth - 1),
            UnaryOp::Not => Value::Nature(Nature::Bool),
            UnaryOp::Complement => Value::Nature(Nature::ComposedSet),
            UnaryOp::DerefSet => {
                if let Some(ds_val) = eval_static_const(eval, expr, env) {
                    return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![ds_val])));
                }
                Value::Nature(Nature::DerefSet)
            }

            UnaryOp::Deref => deref_expr_range(eval, inner, env, depth - 1),
            UnaryOp::CmpEq => {
                if let Value::EnumeratedSet(es) = expr_range(eval, inner, env, depth - 1) {
                    if es.0.len() == 1 {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![es.0[0].clone()]))),
                        ])));
                    }
                }
                Value::Nature(Nature::EnumeratedSet)
            }

            UnaryOp::CmpNe => {
                if let Value::EnumeratedSet(es) = expr_range(eval, inner, env, depth - 1) {
                    if es.0.len() == 1 {
                        let single =
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![es.0[0].clone()])));
                        let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(single)));
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![comp])));
                    }
                }
                Value::Nature(Nature::ComposedSet)
            }

            UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe => {
                if let Some(rs_val) = eval_static_const(eval, expr, env) {
                    return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![rs_val])));
                }
                Value::Nature(Nature::RangeSet)
            }
        },
        ExprKind::Binary { op, left, right } => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                binary_arith_expr_range(eval, *op, left, right, env, depth - 1)
            }
            BinaryOp::In | BinaryOp::NotIn => {
                belonging_expr_range(eval, *op == BinaryOp::In, left, right, env, depth - 1)
            }
            BinaryOp::Or
            | BinaryOp::And
            | BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => Value::Nature(Nature::Bool),
            BinaryOp::Union | BinaryOp::Diff | BinaryOp::Intersect => {
                Value::Nature(Nature::ComposedSet)
            }
            BinaryOp::RangeHalf | BinaryOp::RangeClosed => Value::Nature(Nature::RangeSet),
        },
        ExprKind::EnumeratedSet(items) => {
            if items.is_empty() {
                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::EnumeratedSet(
                    Rc::new(EnumeratedSet::empty()),
                )])));
            }
            let mut singletons = Vec::new();
            for item in items {
                if let Value::EnumeratedSet(es) = expr_range(eval, item, env, depth - 1) {
                    if es.0.len() == 1 {
                        singletons.push(es.0[0].clone());
                        continue;
                    }
                }
                return Value::Nature(Nature::EnumeratedSet);
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::EnumeratedSet(Rc::new(
                EnumeratedSet::from_values(singletons),
            ))])))
        }

        ExprKind::RecordLit(_) | ExprKind::RecordUpdate { .. } => Value::Nature(Nature::Record),
        ExprKind::TupleLit(items) => {
            let mut ranges = Vec::with_capacity(items.len());
            for item in items {
                let r = expr_range(eval, item, env, depth - 1);
                if r.is_empty_enumerated_set() {
                    return r;
                }
                ranges.push(r);
            }
            Value::TupleShape(Rc::new(TupleShape(ranges)))
        }

        ExprKind::PredicateSet { .. } => Value::Nature(Nature::PredicateSet),
        ExprKind::ShapeExpr { .. } => Value::Nature(Nature::Shape),
        ExprKind::TupleShapeExpr(_) => Value::Nature(Nature::TupleShape),
        ExprKind::StructDef { .. } | ExprKind::EnumDef { .. } => Value::Nature(Nature::Nature),
        ExprKind::TraitDef(_) => Value::Nature(Nature::Trait),
        ExprKind::Mutual(_) => Value::Nature(Nature::Record),
        ExprKind::Lambda { .. } => Value::Nature(Nature::Computation),
        ExprKind::ParamSpace { .. } => Value::Nature(Nature::ParamSpace),
        ExprKind::SignatureArrow { .. } | ExprKind::ProcedureSignature { .. } => {
            Value::Nature(Nature::Signature)
        }
        ExprKind::DoBlock {
            label,
            constraint,
            entries,
            tail,
        } => {
            let mut inner_env = env.clone();
            let mut unreachable = false;
            for s in entries {
                if unreachable {
                    break;
                }
                let _ = stmt_range(eval, s, &mut inner_env, depth - 1);
                if stmt_always_diverges(s) {
                    unreachable = true;
                    break;
                }
                refine_after_conditional_jump(eval, s, &mut inner_env);
            }
            let mut exits = if !unreachable {
                tail.as_ref()
                    .map(|t| expr_range(eval, t, &mut inner_env, depth - 1))
            } else {
                None
            };
            if let Some(lbl) = label {
                let mut break_ranges = Vec::new();
                collect_do_break_ranges(
                    eval,
                    entries,
                    tail.as_deref(),
                    lbl,
                    &mut env.clone(),
                    depth - 1,
                    &mut break_ranges,
                );
                for br in break_ranges {
                    exits = Some(match exits {
                        None => br,
                        Some(prev) => union_ranges(prev, br),
                    });
                }
            }
            let exits_union =
                exits.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())));
            if let Some(rc_expr) = constraint {
                if let Some(rc) = eval_static_const(eval, rc_expr, env) {
                    if matches!(exits_union, Value::UniversalSet) {
                        return rc;
                    }
                    if matches!(
                        sets::try_subset(eval, &exits_union, &rc, eval.config.proof_budget, None),
                        Ok(Some(true))
                    ) {
                        return exits_union;
                    }
                    if matches!(
                        sets::try_subset(eval, &rc, &exits_union, eval.config.proof_budget, None),
                        Ok(Some(true))
                    ) {
                        return rc;
                    }
                    return Value::ComposedSet(Rc::new(ComposedSet::Intersection(exits_union, rc)));
                }
            }
            exits_union
        }

        ExprKind::Return { .. } | ExprKind::Break { .. } | ExprKind::Continue { .. } => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut then_env = env.clone();
            let mut else_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            refine_condition(eval, cond, false, &mut else_env);
            let a = expr_range(eval, then_expr, &mut then_env, depth - 1);
            let b = expr_range(eval, else_expr, &mut else_env, depth - 1);
            union_ranges(a, b)
        }

        ExprKind::MatchExpr { subject, arms } => {
            let subject_var = if let ExprKind::Ident(v) = &subject.kind {
                Some(v.clone())
            } else {
                None
            };
            let mut acc: Option<Value> = None;
            let mut rem_env = env.clone();
            for a in arms {
                let mut arm_env = rem_env.clone();
                if let Some(var) = &subject_var {
                    if let Some(sel_val) = eval_static_const(eval, &a.selector, &rem_env) {
                        if sets::is_set(eval, &sel_val)
                            && !constraint_depends_on_open_trait(eval, &sel_val)
                        {
                            refine_var(&mut arm_env, var, sel_val.clone());
                            let comp =
                                Value::ComposedSet(Rc::new(ComposedSet::Complement(sel_val)));
                            refine_var(&mut rem_env, var, comp);
                        }
                    }
                }
                let r = expr_range(eval, &a.body, &mut arm_env, depth - 1);
                acc = Some(match acc {
                    None => r,
                    Some(prev) => union_ranges(prev, r),
                });
            }
            acc.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))
        }

        ExprKind::Call { callee, .. } | ExprKind::Pipe { callee, .. } => {
            if let ExprKind::Ident(_) = &callee.kind {
                if let Some(callee_val) = eval_static_const(eval, callee, env) {
                    match &callee_val {
                        Value::Computation(c) => {
                            if let Ok(r) = lambda_result_space(eval, c, &Value::UniversalSet, None)
                            {
                                return r;
                            }
                        }

                        Value::Nature(n) => return Value::Nature(n.clone()),
                        _ => {}
                    }
                }
            }
            Value::UniversalSet
        }

        ExprKind::Member { object, field } => {
            let obj_r = expr_range(eval, object, env, depth - 1);
            if let Value::EnumeratedSet(es) = &obj_r {
                if es.0.len() == 1 {
                    match &es.0[0] {
                        Value::Record(r) => {
                            if let Some(fv) = r.0.get(field) {
                                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                    fv.clone()
                                ])));
                            }
                        }

                        Value::StructValue(sv) => {
                            if let Some(fv) = sv.members.get(field) {
                                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                    fv.clone()
                                ])));
                            }
                        }

                        Value::Trait(tr) => {
                            return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                Value::TraitDispatcher(tr.clone(), Rc::from(field.as_str())),
                            ])));
                        }

                        Value::Nature(Nature::Struct(sd)) => {
                            if let Some(sh) = sd.try_shape() {
                                if let Some(fc) = sh.fields.get(field) {
                                    return fc.clone();
                                }
                            }
                        }

                        _ => {}
                    }
                }
            }
            if let Value::Nature(Nature::Struct(sd)) = &obj_r {
                if let Some(sh) = sd.try_shape() {
                    if let Some(fc) = sh.fields.get(field) {
                        return fc.clone();
                    }
                }
            }
            if matches!(obj_r, Value::Nature(Nature::Trait)) {
                return Value::Nature(Nature::TraitDispatcher);
            }
            if let Value::Shape(sh) = &obj_r {
                if let Some(fc) = sh.fields.get(field) {
                    return fc.clone();
                }
            }
            Value::UniversalSet
        }

        ExprKind::Index { object, index } => index_expr_range(eval, object, index, env, depth - 1),
    }
}

pub(crate) fn union_ranges(a: Value, b: Value) -> Value {
    if a.is_empty_enumerated_set() {
        return b;
    }
    if b.is_empty_enumerated_set() {
        return a;
    }
    if same(&a, &b) {
        return a;
    }
    if let (Value::EnumeratedSet(sa), Value::EnumeratedSet(sb)) = (&a, &b) {
        let mut combined = sa.0.clone();
        combined.extend(sb.0.iter().cloned());
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(combined)));
    }
    Value::ComposedSet(Rc::new(crate::model::ComposedSet::Union(a, b)))
}

pub(crate) fn stmt_always_diverges(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Expr(e) => expr_always_diverges(e),
        StmtKind::Block { entries, .. } => entries.iter().any(stmt_always_diverges),
        StmtKind::If {
            then_branch,
            else_branch: Some(el),
            ..
        } => stmt_always_diverges(then_branch) && stmt_always_diverges(el),
        StmtKind::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| stmt_always_diverges(&a.body))
        }
        _ => false,
    }
}

fn expr_always_diverges(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Return { .. } | ExprKind::Break { .. } | ExprKind::Continue { .. } => true,
        ExprKind::DoBlock { entries, tail, .. } => {
            entries.iter().any(stmt_always_diverges)
                || tail.as_ref().is_some_and(|t| expr_always_diverges(t))
        }
        ExprKind::IfExpr {
            then_expr,
            else_expr,
            ..
        } => expr_always_diverges(then_expr) && expr_always_diverges(else_expr),
        ExprKind::MatchExpr { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| expr_always_diverges(&a.body))
        }
        _ => false,
    }
}

fn refine_after_conditional_jump(
    eval: &mut Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<String, Value>,
) {
    if let StmtKind::If {
        cond,
        then_branch,
        else_branch,
    } = &stmt.kind
    {
        let then_div = stmt_always_diverges(then_branch);
        let else_div = else_branch
            .as_ref()
            .is_some_and(|e| stmt_always_diverges(e));
        if then_div && !else_div {
            refine_condition(eval, cond, false, env);
        } else if !then_div && else_div {
            refine_condition(eval, cond, true, env);
        }
    }
}

fn collect_lambda_return_ranges(
    eval: &mut Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &stmt.kind {
        StmtKind::Let { .. } | StmtKind::LetDestructure { .. } | StmtKind::Assign { .. } => {
            let _ = stmt_range(eval, stmt, env, depth);
        }
        StmtKind::Expr(e) => collect_expr_return_ranges(eval, e, env, depth, out),
        StmtKind::Block { entries, .. } => {
            let mut inner_env = env.clone();
            for s in entries {
                collect_lambda_return_ranges(eval, s, &mut inner_env, depth - 1, out);
                if stmt_always_diverges(s) {
                    break;
                }
                refine_after_conditional_jump(eval, s, &mut inner_env);
            }
        }

        StmtKind::While { cond, body, .. } => {
            let mut body_env = env.clone();
            refine_condition(eval, cond, true, &mut body_env);
            collect_lambda_return_ranges(eval, body, &mut body_env, depth - 1, out);
        }

        StmtKind::For { body, .. } => {
            let mut body_env = env.clone();
            collect_lambda_return_ranges(eval, body, &mut body_env, depth - 1, out);
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_lambda_return_ranges(eval, then_branch, &mut then_env, depth - 1, out);
            if let Some(el) = else_branch {
                let mut else_env = env.clone();
                refine_condition(eval, cond, false, &mut else_env);
                collect_lambda_return_ranges(eval, el, &mut else_env, depth - 1, out);
            }
        }

        StmtKind::Match { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_lambda_return_ranges(eval, &arm.body, &mut arm_env, depth - 1, out);
            }
        }

        StmtKind::Impl { .. } => {}
    }
}

fn collect_expr_return_ranges(
    eval: &mut Evaluator,
    expr: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &expr.kind {
        ExprKind::Return { value: Some(v) } => {
            collect_expr_return_ranges(eval, v, env, depth - 1, out);
            out.push(expr_range(eval, v, env, depth - 1));
        }
        ExprKind::Return { value: None } => {}
        ExprKind::Break { value: Some(v), .. } => {
            collect_expr_return_ranges(eval, v, env, depth - 1, out);
        }
        ExprKind::DoBlock { entries, tail, .. } => {
            let mut inner_env = env.clone();
            for s in entries {
                collect_lambda_return_ranges(eval, s, &mut inner_env, depth - 1, out);
                if stmt_always_diverges(s) {
                    return;
                }
                refine_after_conditional_jump(eval, s, &mut inner_env);
            }
            if let Some(t) = tail {
                collect_expr_return_ranges(eval, t, &mut inner_env, depth - 1, out);
            }
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_expr_return_ranges(eval, then_expr, &mut then_env, depth - 1, out);
            let mut else_env = env.clone();
            refine_condition(eval, cond, false, &mut else_env);
            collect_expr_return_ranges(eval, else_expr, &mut else_env, depth - 1, out);
        }

        ExprKind::MatchExpr { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_expr_return_ranges(eval, &arm.body, &mut arm_env, depth - 1, out);
            }
        }

        _ => {}
    }
}

fn collect_do_break_ranges(
    eval: &mut Evaluator,
    entries: &[Stmt],
    tail: Option<&Expr>,
    label: &str,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    for s in entries {
        collect_stmt_break_ranges(eval, s, label, env, depth, out);
        if stmt_always_diverges(s) {
            return;
        }
        refine_after_conditional_jump(eval, s, env);
    }
    if let Some(t) = tail {
        collect_expr_break_ranges(eval, t, label, env, depth, out);
    }
}

fn collect_stmt_break_ranges(
    eval: &mut Evaluator,
    stmt: &Stmt,
    label: &str,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &stmt.kind {
        StmtKind::Let { .. } | StmtKind::LetDestructure { .. } | StmtKind::Assign { .. } => {
            let _ = stmt_range(eval, stmt, env, depth);
        }
        StmtKind::Expr(e) => collect_expr_break_ranges(eval, e, label, env, depth - 1, out),
        StmtKind::Block {
            label: inner_lbl,
            entries,
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut inner_env = env.clone();
            collect_do_break_ranges(eval, entries, None, label, &mut inner_env, depth - 1, out);
        }

        StmtKind::While {
            label: inner_lbl,
            cond,
            body,
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut body_env = env.clone();
            refine_condition(eval, cond, true, &mut body_env);
            collect_stmt_break_ranges(eval, body, label, &mut body_env, depth - 1, out);
        }

        StmtKind::For {
            label: inner_lbl,
            body,
            ..
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut body_env = env.clone();
            collect_stmt_break_ranges(eval, body, label, &mut body_env, depth - 1, out);
        }

        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_stmt_break_ranges(eval, then_branch, label, &mut then_env, depth - 1, out);
            if let Some(el) = else_branch {
                let mut else_env = env.clone();
                refine_condition(eval, cond, false, &mut else_env);
                collect_stmt_break_ranges(eval, el, label, &mut else_env, depth - 1, out);
            }
        }

        StmtKind::Match { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_stmt_break_ranges(eval, &arm.body, label, &mut arm_env, depth - 1, out);
            }
        }

        StmtKind::Impl { .. } => {}
    }
}

fn collect_expr_break_ranges(
    eval: &mut Evaluator,
    expr: &Expr,
    label: &str,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &expr.kind {
        ExprKind::Break {
            label: Some(l),
            value: Some(v),
        } if l == label => {
            out.push(expr_range(eval, v, env, depth - 1));
        }
        ExprKind::DoBlock {
            label: inner_lbl,
            entries,
            tail,
            ..
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut inner_env = env.clone();
            collect_do_break_ranges(
                eval,
                entries,
                tail.as_deref(),
                label,
                &mut inner_env,
                depth - 1,
                out,
            );
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_expr_break_ranges(eval, then_expr, label, &mut then_env, depth - 1, out);
            let mut else_env = env.clone();
            refine_condition(eval, cond, false, &mut else_env);
            collect_expr_break_ranges(eval, else_expr, label, &mut else_env, depth - 1, out);
        }

        ExprKind::MatchExpr { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_expr_break_ranges(eval, &arm.body, label, &mut arm_env, depth - 1, out);
            }
        }

        _ => {}
    }
}

pub(crate) fn callable_value_result_space(
    eval: &mut Evaluator,
    callee: &Value,
    arg_shape: &Value,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match callee {
        Value::Computation(c) => {
            lambda_result_space(eval, c, arg_shape, None).unwrap_or(Value::UniversalSet)
        }
        Value::Nature(n) => Value::Nature(n.clone()),
        other => {
            if let Some(callable_trait) = eval.registry.callable_trait.clone() {
                if let Some(impl_sv) = eval
                    .registry
                    .get_implementation(&callable_trait, &other.nature())
                {
                    if let Some(rs_fn) = impl_sv.members.get("result_space").cloned() {
                        let mut args = BTreeMap::new();
                        args.insert("self".to_string(), other.clone());
                        args.insert("params".to_string(), arg_shape.clone());
                        if let Ok(crate::eval::Completion::Value(v)) = call::invoke_value_direct(
                            eval,
                            &rs_fn,
                            Value::Record(Rc::new(Record(args))),
                            None,
                        ) {
                            return v;
                        }
                    }
                }
            }
            Value::UniversalSet
        }
    }
}

pub(crate) fn constraint_depends_on_open_trait(eval: &Evaluator, v: &Value) -> bool {
    let mut visited_recursive = Vec::new();
    let mut visited_knots = Vec::new();
    constraint_depends_on_open_trait_inner(eval, v, &mut visited_recursive, &mut visited_knots)
}

fn computation_captures_open_trait(
    eval: &Evaluator,
    comp: &crate::model::Computation,
    visited_recursive: &mut Vec<*const crate::model::RecursiveSet>,
    visited_knots: &mut Vec<(*const crate::model::MutualGroup, usize)>,
) -> bool {
    match comp {
        crate::model::Computation::UserLambda { captures, .. }
        | crate::model::Computation::PredicateLambda { captures, .. } => captures.iter().any(|(_, v)| {
            constraint_depends_on_open_trait_inner(eval, v, visited_recursive, visited_knots)
        }),
        crate::model::Computation::Native { captures, .. } => captures.iter().any(|v| {
            constraint_depends_on_open_trait_inner(eval, v, visited_recursive, visited_knots)
        }),
        crate::model::Computation::RecursiveKnot { group, index, .. } => {
            let Some(g) = group.upgrade() else {
                return false;
            };
            let knot_id = (Rc::as_ptr(&g), *index);
            if visited_knots.contains(&knot_id) {
                return false;
            }
            visited_knots.push(knot_id);
            let res = comp.try_target().is_some_and(|t| {
                computation_captures_open_trait(eval, &t, visited_recursive, visited_knots)
            });
            visited_knots.pop();
            res
        }
        crate::model::Computation::Ffi(_) => false,
    }
}

fn constraint_depends_on_open_trait_inner(
    eval: &Evaluator,
    v: &Value,
    visited_recursive: &mut Vec<*const crate::model::RecursiveSet>,
    visited_knots: &mut Vec<(*const crate::model::MutualGroup, usize)>,
) -> bool {
    match v {
        Value::Trait(t) => !eval.registry.is_trait_sealed(t),
        Value::DerefSet(ds) => {
            constraint_depends_on_open_trait_inner(eval, &ds.0, visited_recursive, visited_knots)
        }
        Value::SeqOfSet(ss) => {
            constraint_depends_on_open_trait_inner(eval, &ss.0, visited_recursive, visited_knots)
        }
        Value::TupleShape(ts) => ts.0.iter().any(|c| {
            constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
        }),
        Value::Shape(sh) => {
            sh.fields.values().any(|c| {
                constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
            }) || sh.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            })
        }
        Value::ParamSpace(ps) => {
            ps.shape.fields.values().any(|c| {
                constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
            }) || ps.shape.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            })
        }
        Value::PredicateSet(ps) => {
            constraint_depends_on_open_trait_inner(
                eval,
                ps.domain(),
                visited_recursive,
                visited_knots,
            ) || ps.shape.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            })
        }
        Value::Signature(sig) => {
            sig.input.fields.values().any(|c| {
                constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
            }) || sig.input.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            }) || match &sig.result {
                Some(crate::model::ResultConstraint::Fixed(r)) => {
                    constraint_depends_on_open_trait_inner(
                        eval,
                        r,
                        visited_recursive,
                        visited_knots,
                    )
                }
                Some(crate::model::ResultConstraint::Dependent(dep)) => {
                    computation_captures_open_trait(
                        eval,
                        &dep.computation,
                        visited_recursive,
                        visited_knots,
                    )
                }
                None => false,
            }
        }
        Value::Computation(c) => {
            computation_captures_open_trait(eval, c, visited_recursive, visited_knots)
        }
        Value::Record(r) => r.0.values().any(|val| {
            constraint_depends_on_open_trait_inner(eval, val, visited_recursive, visited_knots)
        }),
        Value::Seq(s) => s.iter().any(|val| {
            constraint_depends_on_open_trait_inner(eval, val, visited_recursive, visited_knots)
        }),
        Value::StructValue(sv) => sv.members.values().any(|val| {
            constraint_depends_on_open_trait_inner(eval, val, visited_recursive, visited_knots)
        }),
        Value::RecursiveSet(rs) => {
            let ptr = Rc::as_ptr(rs);
            if visited_recursive.contains(&ptr) {
                return false;
            }
            visited_recursive.push(ptr);
            let res = rs.try_target().is_some_and(|inner| {
                constraint_depends_on_open_trait_inner(
                    eval,
                    &inner,
                    visited_recursive,
                    visited_knots,
                )
            });
            visited_recursive.pop();
            res
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            crate::model::ComposedSet::Union(a, b)
            | crate::model::ComposedSet::Intersection(a, b) => {
                constraint_depends_on_open_trait_inner(eval, a, visited_recursive, visited_knots)
                    || constraint_depends_on_open_trait_inner(
                        eval,
                        b,
                        visited_recursive,
                        visited_knots,
                    )
            }
            crate::model::ComposedSet::Complement(s) => {
                constraint_depends_on_open_trait_inner(eval, s, visited_recursive, visited_knots)
            }
        },
        _ => false,
    }
}
