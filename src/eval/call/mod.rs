mod native;

use native::invoke_native;

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diag::{Span, StackFrame};
use crate::eval::stability::StabilityMode;
use crate::eval::{analysis, sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, same_nature, Computation, EnumValue, NativeId, Nature, RangeBound, Record,
    ResultConstraint, Shape, StructValue, Value,
};

#[derive(Debug, Clone)]
pub enum ResolvedCallArgs {
    Empty,
    Named(BTreeMap<String, Value>),
    Positional {
        unnamed: Vec<Value>,
        named: BTreeMap<String, Value>,
    },
}

pub fn param_order_to_seq_value(order: &[String]) -> Value {
    let items: Vec<Value> = order
        .iter()
        .map(|name| Value::LabelSet(Rc::new(crate::model::LabelSet(name.clone()))))
        .collect();
    Value::Seq(Rc::from(items))
}

pub fn parse_and_validate_param_order(
    eval: &Evaluator,
    val: &Value,
    shape: &Shape,
    context: &str,
    span: Option<Span>,
) -> Result<Vec<String>, Signal> {
    let Value::Seq(items) = val else {
        return Err(eval.trap_error(
            format!(
                "{context} must be a `_seq` of `_label` values, got {}",
                val.nature()
            ),
            span,
        ));
    };
    let mut seen = std::collections::HashSet::new();
    let mut order = Vec::with_capacity(items.len());
    for item in items.iter() {
        let Value::LabelSet(ls) = item else {
            return Err(eval.trap_error(
                format!(
                    "{context} elements must be `_label` values, got {}",
                    item.nature()
                ),
                span,
            ));
        };
        if !seen.insert(ls.0.clone()) {
            return Err(eval.trap_error(format!("duplicate label `.{}` in {context}", ls.0), span));
        }
        if !shape.fields.contains_key(&ls.0) {
            return Err(eval.trap_error(
                format!(
                    "label `.{}` in {context} is not a declared field of the parameter space",
                    ls.0
                ),
                span,
            ));
        }
        order.push(ls.0.clone());
    }
    Ok(order)
}

/// Completes `supplied` against `shape` and `defaults` under strict registry stability (`02_exec_model.md`).
pub fn record_completion(
    eval: &mut Evaluator,
    shape: &Shape,
    defaults: &Record,
    supplied: &BTreeMap<String, Value>,
    span: Option<Span>,
) -> Result<Record, Signal> {
    // 1. Each supplied key MUST name a declared field of `shape`.
    for key in supplied.keys() {
        if !shape.fields.contains_key(key) {
            return Err(
                eval.trap_error(format!("unknown field `{key}` in record completion"), span)
            );
        }
    }

    // 2. Fill omitted fields from `defaults`.
    let mut completed = BTreeMap::new();
    for key in shape.fields.keys() {
        if let Some(val) = supplied.get(key) {
            completed.insert(key.clone(), val.clone());
        } else if let Some(def_val) = defaults.0.get(key) {
            completed.insert(key.clone(), def_val.clone());
        } else {
            return Err(eval.trap_error(format!("missing required argument/field `{key}`"), span));
        }
    }

    // 3. Validate completed record belongs to `shape` under strict registry stability.
    let rec_val = Value::Record(Rc::new(Record(completed.clone())));
    eval.stability.push(StabilityMode::Strict);
    let ok = sets::validate_shape(eval, &rec_val, shape, span);
    let stab = eval.stability.finish_strict(span);
    let passed = ok?;
    stab?;

    if !passed {
        return Err(eval.trap_error(
            format!("record {rec_val} does not belong to target parameter/struct shape"),
            span,
        ));
    }

    Ok(Record(completed))
}

/// Resolves `(param_space, param_defaults)` for any callable value.
pub fn resolve_callable_params(
    eval: &mut Evaluator,
    callee: &Value,
    span: Option<Span>,
) -> Result<(Rc<Shape>, Rc<Record>), Signal> {
    // Post-bootstrap protocol dispatch when `_Callable` is registered:
    if let Some(callable_trait) = eval.registry.callable_trait.clone() {
        let nat = callee.nature();
        let Some(impl_sv) = eval.registry.get_implementation(&callable_trait, &nat) else {
            return Err(eval.trap_error(
                format!("value of nature {nat} does not implement `_Callable`"),
                span,
            ));
        };

        // Fast path for core `_lambda` / `_nature` avoids infinite recursion when calling `_Callable`'s own wrappers
        // unless overridden by a user-defined struct nature.
        if !matches!(callee, Value::Computation(_) | Value::Nature(_)) {
            let mut args = BTreeMap::new();
            args.insert("self".to_string(), callee.clone());
            let arg_rec = Value::Record(Rc::new(Record(args)));

            let ps_fn = impl_sv.members.get("param_space").ok_or_else(|| {
                eval.trap_error("`_Callable` implementation missing `param_space`", span)
            })?;
            let pd_fn = impl_sv.members.get("param_defaults").ok_or_else(|| {
                eval.trap_error("`_Callable` implementation missing `param_defaults`", span)
            })?;

            let ps_val = match invoke_value_direct(eval, ps_fn, arg_rec.clone(), span)? {
                Completion::Value(Value::Shape(s)) => s,
                Completion::Value(other) => {
                    return Err(eval.trap_error(
                        format!(
                            "`_Callable.param_space` must yield a shape, got {}",
                            other.nature()
                        ),
                        span,
                    ));
                }

                Completion::NoValue => {
                    return Err(eval.trap_error(
                        "`_Callable.param_space` completed without yielding a shape",
                        span,
                    ));
                }
            };

            let pd_val = match invoke_value_direct(eval, pd_fn, arg_rec, span)? {
                Completion::Value(Value::Record(r)) => r,
                Completion::Value(other) => {
                    return Err(eval.trap_error(
                        format!(
                            "`_Callable.param_defaults` must yield a record, got {}",
                            other.nature()
                        ),
                        span,
                    ));
                }

                Completion::NoValue => {
                    return Err(eval.trap_error(
                        "`_Callable.param_defaults` completed without yielding a record",
                        span,
                    ));
                }
            };

            // Obligation check: every default key must be a field of `ps_val` and belong to its constraint.
            for (k, dv) in &pd_val.0 {
                let Some(fc) = ps_val.fields.get(k) else {
                    return Err(eval.trap_error(
                        format!("`_Callable.param_defaults` contains undeclared field `{k}`"),
                        span,
                    ));
                };
                if !sets::belongs(eval, dv, fc, span)? {
                    return Err(eval.trap_error(
                        format!("`_Callable.param_defaults` value for `{k}` does not belong to its field constraint"),
                        span,
                    ));
                }
            }
            return Ok((ps_val, pd_val));
        }
    }

    match callee {
        Value::Computation(c) => {
            let ps = c.try_param_space().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            let defaults = c.try_param_defaults().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok((ps, defaults))
        }

        Value::Nature(nat) => Ok((
            Rc::new(construction_args_shape(eval, nat, span)?),
            Rc::new(construction_defaults_record(eval, nat, span)?),
        )),
        other => Err(eval.trap_error(
            format!("value of nature {} is not callable", other.nature()),
            span,
        )),
    }
}

pub fn construction_args_shape(
    eval: &Evaluator,
    nat: &Nature,
    span: Option<Span>,
) -> Result<Shape, Signal> {
    match nat {
        Nature::Struct(def) => {
            let shape = def.try_shape().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive struct-definition during Phase 1",
                    span,
                )
            })?;
            if def.is_validating() {
                return Err(
                    eval.trap_error("cyclic validation of recursive struct-definition", span)
                );
            }
            Ok((*shape).clone())
        }

        Nature::Nature => {
            let mut fields = BTreeMap::new();
            fields.insert("of".to_string(), Value::UniversalSet);
            Ok(Shape {
                fields,
                predicate: None,
            })
        }

        _ => Err(eval.trap_error(
            format!("nature {nat} is not callable and has no parameter space"),
            span,
        )),
    }
}

pub fn construction_defaults_record(
    eval: &Evaluator,
    nat: &Nature,
    span: Option<Span>,
) -> Result<Record, Signal> {
    match nat {
        Nature::Struct(def) => {
            let defaults = def.try_defaults().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive struct-definition during Phase 1",
                    span,
                )
            })?;
            if def.is_validating() {
                return Err(
                    eval.trap_error("cyclic validation of recursive struct-definition", span)
                );
            }
            Ok((*defaults).clone())
        }

        Nature::Nature => Ok(Record::empty()),

        _ => Err(eval.trap_error(
            format!("nature {nat} is not callable and has no parameter defaults"),
            span,
        )),
    }
}

pub fn construction_order(
    eval: &Evaluator,
    nat: &Nature,
    span: Option<Span>,
) -> Result<Vec<String>, Signal> {
    match nat {
        Nature::Struct(def) => {
            let order = def.try_param_order().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive struct-definition during Phase 1",
                    span,
                )
            })?;
            if def.is_validating() {
                return Err(
                    eval.trap_error("cyclic validation of recursive struct-definition", span)
                );
            }
            Ok(order)
        }

        Nature::Nature => Ok(Vec::new()),

        _ => Err(eval.trap_error(
            format!("nature {nat} is not callable and has no parameter order"),
            span,
        )),
    }
}

/// Resolves the validated positional parameter order of `callee` under strict registry stability.
pub fn resolve_callable_param_order(
    eval: &mut Evaluator,
    callee: &Value,
    param_space: &Shape,
    span: Option<Span>,
) -> Result<Vec<String>, Signal> {
    match callee {
        Value::Computation(comp) => comp.try_param_order().ok_or_else(|| {
            eval.trap_error(
                "cannot inspect unresolved recursive computation during Phase 1",
                span,
            )
        }),
        Value::Nature(nat) => construction_order(eval, nat, span),
        _ => {
            let Some(callable_trait) = eval.registry.callable_trait.clone() else {
                return Err(eval.trap_error(
                    format!("value of nature {} is not callable", callee.nature()),
                    span,
                ));
            };
            let nat = callee.nature();
            let Some(impl_sv) = eval.registry.get_implementation(&callable_trait, &nat) else {
                return Err(eval.trap_error(
                    format!("value of nature {nat} does not implement `_Callable`"),
                    span,
                ));
            };
            let po_fn = impl_sv.members.get("param_order").ok_or_else(|| {
                eval.trap_error("`_Callable` implementation missing `param_order`", span)
            })?;
            let mut args = BTreeMap::new();
            args.insert("self".to_string(), callee.clone());
            let arg_rec = Value::Record(Rc::new(Record(args)));

            eval.stability.push(StabilityMode::Strict);
            let res = invoke_value_direct(eval, po_fn, arg_rec, span);
            let stab = eval.stability.finish_strict(span);
            let po_val = match res? {
                Completion::Value(v) => v,
                Completion::NoValue => {
                    return Err(eval.trap_error(
                        "`_Callable.param_order` completed without yielding a sequence",
                        span,
                    ));
                }
            };
            stab?;
            parse_and_validate_param_order(
                eval,
                &po_val,
                param_space,
                "`_Callable.param_order`",
                span,
            )
        }
    }
}

/// Calls `callee` with `args` (empty, named, or positional + named arguments).
pub(crate) fn call_from_syntax(
    eval: &mut Evaluator,
    callee: &Value,
    args: ResolvedCallArgs,
    span: Option<Span>,
) -> EvalResult {
    let Value::TraitDispatcher(tr, field) = callee else {
        return call_callable(eval, callee, args, span);
    };
    let ResolvedCallArgs::Positional { unnamed, .. } = &args else {
        return Err(eval.trap_error("trait dispatch requires a positional receiver", span));
    };
    let Some(receiver) = unnamed.first() else {
        return Err(eval.trap_error("trait dispatch requires a positional receiver", span));
    };
    let nature = receiver.nature();
    let implementation = eval
        .get_trait_implementation(tr, &nature, span)?
        .ok_or_else(|| {
            eval.trap_error(
                format!(
                    "no implementation of trait@{} for receiver nature {nature}",
                    tr.origin
                ),
                span,
            )
        })?;
    let operation = implementation.members.get(field.as_ref()).ok_or_else(|| {
        eval.trap_error(
            format!("trait implementation for {nature} has no field `{field}`"),
            span,
        )
    })?;
    call_with_placement(eval, operation, args, true, span)
}

pub fn call_callable(
    eval: &mut Evaluator,
    callee: &Value,
    args: ResolvedCallArgs,
    span: Option<Span>,
) -> EvalResult {
    call_with_placement(eval, callee, args, false, span)
}

fn call_with_placement(
    eval: &mut Evaluator,
    callee: &Value,
    args: ResolvedCallArgs,
    require_first_parameter: bool,
    span: Option<Span>,
) -> EvalResult {
    let (param_space, param_defaults) = resolve_callable_params(eval, callee, span)?;

    let supplied = match args {
        ResolvedCallArgs::Empty => BTreeMap::new(),
        ResolvedCallArgs::Named(map) => map,
        ResolvedCallArgs::Positional { unnamed, mut named } => {
            for key in named.keys() {
                if !param_space.fields.contains_key(key) {
                    return Err(eval.trap_error(format!("unknown field `{key}` in call"), span));
                }
            }
            if !unnamed.is_empty() {
                let order = resolve_callable_param_order(eval, callee, &param_space, span)?;
                if require_first_parameter {
                    let Some(receiver) = order.first() else {
                        return Err(eval.trap_error(
                            "trait operation has no positional receiver parameter",
                            span,
                        ));
                    };
                    if named.contains_key(receiver) {
                        return Err(eval.trap_error(
                            format!("trait receiver parameter `{receiver}` was supplied by name"),
                            span,
                        ));
                    }
                }
                let remaining: Vec<String> = order
                    .into_iter()
                    .filter(|label| !named.contains_key(label))
                    .collect();
                if unnamed.len() > remaining.len() {
                    return Err(eval.trap_error(
                        format!(
                            "too many positional arguments: supplied {}, but only {} positional parameter(s) remain",
                            unnamed.len(),
                            remaining.len()
                        ),
                        span,
                    ));
                }
                for (label, val) in remaining.into_iter().zip(unnamed) {
                    named.insert(label, val);
                }
            }
            named
        }
    };

    let completed = record_completion(eval, &param_space, &param_defaults, &supplied, span)?;
    let arg_record = Value::Record(Rc::new(completed));

    invoke_value_with_admission(eval, callee, arg_record, false, span)
}

/// Invokes a callable directly with an already-constructed argument record (checking `param_space` admission).
pub fn invoke_value_direct(
    eval: &mut Evaluator,
    callee: &Value,
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    invoke_value_with_admission(eval, callee, arg_record, true, span)
}

/// The protocol signature already admits the receiver. Supply extra defaults
/// without reevaluating its guard or the operation's equivalent predicate.
pub(super) fn invoke_admitted_receiver(
    eval: &mut Evaluator,
    operation: &Value,
    receiver: &Value,
    span: Option<Span>,
) -> EvalResult {
    let (space, defaults) = resolve_callable_params(eval, operation, span)?;
    if !space.fields.contains_key("self") {
        return Err(eval.trap_error("protocol operation is missing its receiver", span));
    }
    let mut fields = defaults.0.clone();
    fields.insert("self".to_owned(), receiver.clone());
    if space.fields.keys().any(|field| !fields.contains_key(field)) {
        return Err(eval.trap_error("protocol operation has a required extra argument", span));
    }
    invoke_value_with_admission(
        eval,
        operation,
        Value::Record(Rc::new(Record(fields))),
        false,
        span,
    )
}

fn invoke_value_with_admission(
    eval: &mut Evaluator,
    callee: &Value,
    arg_record: Value,
    check_admission: bool,
    span: Option<Span>,
) -> EvalResult {
    if eval.call_stack.len() >= eval.config.max_call_depth {
        return Err(eval.trap_error(
            format!(
                "maximum call depth ({}) exceeded",
                eval.config.max_call_depth
            ),
            span,
        ));
    }

    match callee {
        Value::Computation(comp) => {
            if check_admission {
                let ps = comp.try_param_space().ok_or_else(|| {
                    eval.trap_error(
                        "cannot invoke unresolved recursive computation during Phase 1",
                        span,
                    )
                })?;

                // Check argument belongs to parameter space under Strict stability.
                eval.stability.push(StabilityMode::Strict);
                let ok = sets::validate_shape(eval, &arg_record, &ps, span);
                let stab = eval.stability.finish_strict(span);
                if !ok? {
                    return Err(eval.trap_error(
                        format!(
                            "argument {arg_record} does not belong to callable's parameter space"
                        ),
                        span,
                    ));
                }
                stab?;
            }
            invoke_computation_raw(eval, comp, arg_record, span)
        }

        Value::Nature(nat) => {
            if check_admission {
                let space = construction_args_shape(eval, nat, span)?;
                eval.stability.push(StabilityMode::Strict);
                let ok = sets::validate_shape(eval, &arg_record, &space, span);
                let stab = eval.stability.finish_strict(span);
                if !ok? {
                    return Err(eval.trap_error(
                        format!("argument {arg_record} is invalid for constructing nature {nat}"),
                        span,
                    ));
                }
                stab?;
            }
            construct_nature(eval, nat, &arg_record, span).map(Completion::Value)
        }

        other => {
            // Post-bootstrap user-defined `_Callable` nature dispatch.
            let Some(callable_trait) = eval.registry.callable_trait.clone() else {
                return Err(eval.trap_error(
                    format!("value of nature {} is not callable", other.nature()),
                    span,
                ));
            };
            let nat = other.nature();
            let Some(impl_sv) = eval.registry.get_implementation(&callable_trait, &nat) else {
                return Err(eval.trap_error(
                    format!("value of nature {nat} does not implement `_Callable`"),
                    span,
                ));
            };
            if check_admission {
                let (ps, _) = resolve_callable_params(eval, other, span)?;
                eval.stability.push(StabilityMode::Strict);
                let ok = sets::validate_shape(eval, &arg_record, &ps, span);
                let stab = eval.stability.finish_strict(span);
                if !ok? {
                    return Err(eval.trap_error(
                        format!(
                            "argument {arg_record} does not belong to callable's parameter space"
                        ),
                        span,
                    ));
                }
                stab?;
            }

            // Query `result_space` at entry for dynamic obligation verification when invoke returns a value.
            let rs_fn = impl_sv.members.get("result_space").cloned();
            let invoke_fn = impl_sv.members.get("invoke").ok_or_else(|| {
                eval.trap_error("`_Callable` implementation missing `invoke`", span)
            })?;

            let mut wrapper_args = BTreeMap::new();
            wrapper_args.insert("self".to_string(), other.clone());
            wrapper_args.insert("params".to_string(), arg_record.clone());
            let wrapper_rec = Value::Record(Rc::new(Record(wrapper_args)));

            let res = invoke_value_direct(eval, invoke_fn, wrapper_rec, span)?;
            if let (Completion::Value(yielded), Some(rs_callable)) = (&res, rs_fn) {
                let mut rs_args = BTreeMap::new();
                rs_args.insert("self".to_string(), other.clone());
                rs_args.insert(
                    "params".to_string(),
                    Value::EnumeratedSet(Rc::new(crate::model::EnumeratedSet(vec![arg_record]))),
                );
                let rs_rec = Value::Record(Rc::new(Record(rs_args)));
                if let Completion::Value(reported_range) =
                    invoke_value_direct(eval, &rs_callable, rs_rec, span)?
                {
                    if !sets::belongs(eval, yielded, &reported_range, span)? {
                        return Err(eval.trap_error(
                            format!(
                                "obligation violation: `_Callable.invoke` yielded {yielded}, which does not belong to reported `result_space` {reported_range}"
                            ),
                            span,
                        ));
                    }
                }
            }
            Ok(res)
        }
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn invoke_user_lambda(
    eval: &mut Evaluator,
    origin: crate::syntax::OriginId,
    param_names: &[String],
    captures: &[(String, Value)],
    lexical_finals: &Rc<std::collections::BTreeSet<String>>,
    result_constraint: Option<&ResultConstraint>,
    body: &crate::syntax::ast::Stmt,
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    let Value::Record(rec) = &arg_record else {
        return Err(eval.trap_error("expected record argument for lambda", span));
    };

    let mut cap_names = Vec::with_capacity(captures.len());
    let mut cap_vals = Vec::with_capacity(captures.len());
    for (cname, cval) in captures {
        let upgraded = crate::model::upgrade_value_knots(cval);
        cap_names.push(cname.clone());
        cap_vals.push(upgraded);
    }
    let mut arg_vals = Vec::with_capacity(param_names.len());
    for pname in param_names {
        let pval = rec
            .0
            .get(pname)
            .ok_or_else(|| eval.trap_error(format!("missing parameter `{pname}`"), span))?
            .clone();
        arg_vals.push(pval);
    }

    eval.call_stack.push(StackFrame {
        name: format!("lambda@{origin}"),
        span,
    });
    eval.env.push_lexical_frame(lexical_finals.clone());

    let inst_res = {
        let mut store = eval.ir_store.borrow_mut();
        crate::ir::Lowerer::lower_user_lambda_runtime(
            &mut store,
            origin,
            &cap_names,
            param_names,
            &[],
            result_constraint.is_some(),
            body,
        )
    };
    let res = match inst_res {
        Ok(iid) => {
            let mut vm = crate::ir::IrVm::for_evaluator(eval);
            vm.exec_instance(iid, &cap_vals, &arg_vals)
        }
        Err(err) => Err(eval.trap_error(err.message, err.span.or(span))),
    };
    eval.env.pop_frame();
    let normalized = match res {
        Ok(c) => Ok(c),
        Err(Signal::Return(r)) => Ok(match r.value {
            Some(v) => Completion::Value(v),
            None => Completion::NoValue,
        }),
        Err(sig @ (Signal::Break(_) | Signal::Continue(_))) => {
            let trap = eval.finish_trap(sig);
            eval.call_stack.pop();
            return Err(Signal::Trap(trap));
        }

        Err(e @ (Signal::Trap(_) | Signal::Exit(_))) => Err(e),
    };
    let checked = (|| {
        let completion = normalized?;
        let Some(declaration) = result_constraint else {
            return Ok(completion);
        };
        let Completion::Value(value) = completion else {
            return Err(eval.trap_error(
                format!("result-constrained lambda@{origin} completed normally without yielding a value"),
                span,
            ));
        };
        let constraint = match declaration {
            ResultConstraint::Fixed(set) => set.clone(),
            ResultConstraint::Dependent(dependent) => {
                evaluate_dependent_result(eval, dependent, arg_record, span)?
            }
        };
        if !sets::belongs(eval, &value, &constraint, span)? {
            return Err(eval.trap_error(
                format!("value {value} returned by lambda@{origin} does not belong to inline result constraint {constraint}"),
                span,
            ));
        }
        Ok(Completion::Value(value))
    })();
    eval.call_stack.pop();
    checked
}

fn evaluate_dependent_result(
    eval: &mut Evaluator,
    result: &crate::model::DependentResult,
    args: Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    eval.pure_eval_depth += 1;
    let completion = invoke_computation_raw(eval, &result.computation, args, span);
    eval.pure_eval_depth -= 1;
    let Completion::Value(set) = completion? else {
        return Err(eval.trap_error("dependent result computation completed without a set", span));
    };
    sets::require_set(eval, &set, span)?;
    Ok(set)
}

/// Executes a `Computation` directly given a validated `arg_record` (does NOT re-check `param_space`).
pub fn invoke_computation_raw(
    eval: &mut Evaluator,
    comp: &Rc<Computation>,
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    if eval.call_stack.len() >= eval.config.max_call_depth {
        return Err(eval.trap_error(
            format!(
                "maximum call depth ({}) exceeded",
                eval.config.max_call_depth
            ),
            span,
        ));
    }

    match comp.as_ref() {
        Computation::UserLambda {
            origin,
            param_names,
            captures,
            lexical_finals,
            result_constraint,
            body,
            ..
        } => invoke_user_lambda(
            eval,
            *origin,
            param_names,
            captures,
            lexical_finals,
            result_constraint.as_ref(),
            body,
            arg_record,
            span,
        ),
        Computation::PredicateLambda {
            origin,
            param_space,
            captures,
            lexical_finals,
            expr,
        } => invoke_predicate_lambda(
            eval,
            *origin,
            param_space,
            captures,
            lexical_finals,
            expr,
            arg_record,
            span,
        ),
        Computation::Native { id, captures, .. } => {
            eval.call_stack.push(StackFrame {
                name: id.name().to_string(),
                span,
            });
            let res = invoke_native(eval, *id, captures, arg_record, span);
            eval.call_stack.pop();
            res
        }

        Computation::Ffi(ffi) => invoke_ffi(eval, ffi, arg_record, span),

        Computation::RecursiveKnot { .. } => invoke_recursive_knot(eval, comp, arg_record, span),
    }
}

fn invoke_ffi(
    eval: &mut Evaluator,
    ffi: &crate::ffi::FfiCallable,
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    use crate::ffi::abi::{CallArena, ChirpStatus, CHIRP_VAL_INVALID};
    use crate::ffi::FfiSymbolTarget;

    if eval.pure_eval_depth > 0 && !ffi.is_pure {
        return Err(eval.trap_error(
            format!(
                "side-effecting FFI symbol `{}` is not permitted during pure evaluation",
                ffi.name
            ),
            span,
        ));
    }

    let func = match &ffi.target {
        FfiSymbolTarget::StaticOnlyStub => {
            return Err(eval.trap_error(
                format!(
                    "cannot invoke static_only FFI symbol `{}` (`{}`) during dynamic execution",
                    ffi.name, ffi.symbol
                ),
                span,
            ));
        }
        FfiSymbolTarget::Dynamic { func, .. } | FfiSymbolTarget::StaticBuiltin(func) => *func,
    };

    let Value::Record(rec) = &arg_record else {
        return Err(eval.trap_error("expected record argument for FFI call", span));
    };

    let mut arena = CallArena::new();
    let mut argv = Vec::with_capacity(ffi.param_order.len());
    for param_name in &ffi.param_order {
        let Some(val) = rec.0.get(param_name) else {
            return Err(eval.trap_error(
                format!(
                    "missing parameter `{param_name}` for FFI symbol `{}`",
                    ffi.name
                ),
                span,
            ));
        };
        argv.push(arena.push_value(val.clone()));
    }

    eval.call_stack.push(StackFrame {
        name: format!("ffi::{}", ffi.name),
        span,
    });

    let mut ctx = arena.make_ctx();
    let mut out = CHIRP_VAL_INVALID;
    let status = unsafe { func(&mut ctx, argv.len(), argv.as_ptr(), &mut out) };
    eval.call_stack.pop();

    match status {
        ChirpStatus::Ok => {
            let Some(expected) = &ffi.result_constraint else {
                return Err(eval.trap_error(
                    format!(
                        "FFI procedure `{}` declared `void` but returned CHIRP_OK",
                        ffi.name
                    ),
                    span,
                ));
            };
            if out == CHIRP_VAL_INVALID {
                return Err(eval.trap_error(
                    format!(
                        "FFI symbol `{}` returned CHIRP_OK without setting a valid output value",
                        ffi.name
                    ),
                    span,
                ));
            }
            let Some(result_val) = arena.get_value(out).cloned() else {
                return Err(eval.trap_error(
                    format!(
                        "FFI symbol `{}` returned invalid value handle {out}",
                        ffi.name
                    ),
                    span,
                ));
            };
            if !sets::belongs(eval, &result_val, expected, span)? {
                return Err(eval.trap_error(
                    format!(
                        "FFI symbol `{}` yielded {result_val}, which does not belong to declared result constraint {expected}",
                        ffi.name
                    ),
                    span,
                ));
            }
            Ok(Completion::Value(result_val))
        }
        ChirpStatus::NoValue => {
            if ffi.result_constraint.is_some() {
                return Err(eval.trap_error(
                    format!(
                        "FFI symbol `{}` returned CHIRP_NO_VALUE despite declaring a non-void result",
                        ffi.name
                    ),
                    span,
                ));
            }
            Ok(Completion::NoValue)
        }
        ChirpStatus::Error => {
            let msg = arena
                .error_message
                .unwrap_or_else(|| format!("FFI symbol `{}` failed with CHIRP_ERROR", ffi.name));
            Err(eval.trap_error(msg, span))
        }
        ChirpStatus::Panic => {
            let msg = arena
                .error_message
                .unwrap_or_else(|| format!("FFI symbol `{}` panicked with CHIRP_PANIC", ffi.name));
            Err(eval.trap_panic(msg, span))
        }
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn invoke_predicate_lambda(
    eval: &mut Evaluator,
    origin: crate::syntax::OriginId,
    param_space: &Shape,
    captures: &[(String, Value)],
    lexical_finals: &Rc<std::collections::BTreeSet<String>>,
    expr: &crate::syntax::ast::Expr,
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    let Value::Record(rec) = &arg_record else {
        return Err(eval.trap_error("expected record argument for predicate", span));
    };
    let mut cap_names = Vec::with_capacity(captures.len());
    let mut cap_vals = Vec::with_capacity(captures.len());
    for (cname, cval) in captures {
        let upgraded = crate::model::upgrade_value_knots(cval);
        cap_names.push(cname.clone());
        cap_vals.push(upgraded);
    }
    let mut param_names = Vec::with_capacity(param_space.fields.len());
    let mut arg_vals = Vec::with_capacity(param_space.fields.len());
    for pname in param_space.fields.keys() {
        let pval = rec
            .0
            .get(pname)
            .ok_or_else(|| eval.trap_error(format!("missing field `{pname}`"), span))?
            .clone();
        param_names.push(pname.clone());
        arg_vals.push(pval);
    }

    eval.call_stack.push(StackFrame {
        name: format!("predicate@{origin}"),
        span,
    });
    eval.env.push_lexical_frame(lexical_finals.clone());

    let inst_res = {
        let mut store = eval.ir_store.borrow_mut();
        crate::ir::Lowerer::lower_predicate_lambda(
            &mut store,
            origin,
            &cap_names,
            &param_names,
            expr,
        )
    };
    let res = match inst_res {
        Ok(iid) => {
            let mut vm = crate::ir::IrVm::for_evaluator(eval);
            vm.exec_instance(iid, &cap_vals, &arg_vals)
        }
        Err(err) => Err(eval.trap_error(err.message, err.span.or(span))),
    };
    eval.env.pop_frame();
    eval.call_stack.pop();
    match res {
        Err(sig @ (Signal::Return(_) | Signal::Break(_) | Signal::Continue(_))) => {
            Err(Signal::Trap(eval.finish_trap(sig)))
        }
        other => other,
    }
}

#[inline(never)]
fn invoke_recursive_knot(
    eval: &mut Evaluator,
    comp: &Computation,
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    let resolved = comp.try_target().ok_or_else(|| {
        eval.trap_error(
            "cannot invoke unresolved recursive computation during Phase 1",
            span,
        )
    })?;
    invoke_computation_raw(eval, &resolved, arg_record, span)
}

pub(crate) fn construct_struct_from_fields(
    eval: &mut Evaluator,
    def: &Rc<crate::model::StructDef>,
    fields: &BTreeMap<String, Value>,
    span: Option<Span>,
) -> Result<Rc<StructValue>, Signal> {
    let shape = def.try_shape().ok_or_else(|| {
        eval.trap_error(
            "cannot construct unresolved recursive struct-definition during Phase 1",
            span,
        )
    })?;
    let defaults = def.try_defaults().ok_or_else(|| {
        eval.trap_error(
            "cannot construct unresolved recursive struct-definition during Phase 1",
            span,
        )
    })?;
    if def.is_validating() {
        return Err(eval.trap_error("cyclic validation of recursive struct-definition", span));
    }
    let completed = record_completion(eval, &shape, &defaults, fields, span)?;
    Ok(Rc::new(StructValue {
        def: def.clone(),
        members: completed.0,
    }))
}

pub fn construct_nature(
    eval: &mut Evaluator,
    nat: &Nature,
    arg_record: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if matches!(nat, Nature::Nature) {
        let v = match arg_record {
            Value::Record(rec) => rec.0.get("of").ok_or_else(|| {
                eval.trap_error("missing argument `of` in call to `_nature`", span)
            })?,
            Value::StructValue(sv) => sv.members.get("of").ok_or_else(|| {
                eval.trap_error("missing argument `of` in call to `_nature`", span)
            })?,
            _ => {
                return Err(eval.trap_error(
                    "expected record or struct-value argument for `_nature`",
                    span,
                ));
            }
        };
        return Ok(Value::Nature(v.nature()));
    }
    let Nature::Struct(def) = nat else {
        return Err(eval.trap_error(format!("nature {nat} cannot be constructed directly"), span));
    };
    let shape = def.try_shape().ok_or_else(|| {
        eval.trap_error(
            "cannot construct unresolved recursive struct-definition during Phase 1",
            span,
        )
    })?;
    if def.is_validating() {
        return Err(eval.trap_error("cyclic validation of recursive struct-definition", span));
    }
    let mut members = BTreeMap::new();
    match arg_record {
        Value::Record(rec) => {
            for k in shape.fields.keys() {
                let v = rec.0.get(k).ok_or_else(|| {
                    eval.trap_error(format!("missing slot `{k}` in struct construction"), span)
                })?;
                members.insert(k.clone(), v.clone());
            }
        }

        Value::StructValue(sv) => {
            for k in shape.fields.keys() {
                let v = sv.members.get(k).ok_or_else(|| {
                    eval.trap_error(format!("missing slot `{k}` in struct construction"), span)
                })?;
                members.insert(k.clone(), v.clone());
            }
        }

        _ => {
            return Err(eval.trap_error(
                "expected record or struct-value argument for struct construction",
                span,
            ));
        }
    }
    Ok(Value::StructValue(Rc::new(StructValue {
        def: def.clone(),
        members,
    })))
}
