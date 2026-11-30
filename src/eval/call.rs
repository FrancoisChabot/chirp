use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diag::{Span, StackFrame};
use crate::eval::env::Binding;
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
        _ => Err(eval.trap_error(
            format!(
                "nature {nat} is not a struct-definition and has no constructor parameter space"
            ),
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
        _ => Err(eval.trap_error(
            format!("nature {nat} is not a struct-definition and has no constructor defaults"),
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
        _ => Err(eval.trap_error(
            format!(
                "nature {nat} is not a struct-definition and has no constructor parameter order"
            ),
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
pub(super) fn call_from_syntax(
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
    param_space: &Shape,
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
    eval.call_stack.push(StackFrame {
        name: format!("lambda@{origin}"),
        span,
    });
    eval.env.push_lexical_frame(lexical_finals.clone());
    for (cname, cval) in captures {
        let upgraded = crate::model::upgrade_value_knots(cval);
        let constraint = eval
            .env
            .globals
            .get(cname)
            .map(|b| b.constraint.clone())
            .unwrap_or_else(|| Value::Nature(upgraded.nature()));
        eval.env.declare_internal(
            cname.clone(),
            Binding {
                value: upgraded,
                constraint,
                is_mut: false,
                is_final: false,
                is_pub: false,
            },
        );
    }
    for (pname, pconstraint) in &param_space.fields {
        let pval = rec
            .0
            .get(pname)
            .ok_or_else(|| eval.trap_error(format!("missing parameter `{pname}`"), span))?
            .clone();
        eval.env.declare_internal(
            pname.clone(),
            Binding {
                value: pval,
                constraint: pconstraint.clone(),
                is_mut: false,
                is_final: false,
                is_pub: false,
            },
        );
    }

    let res = eval.eval_lambda_body_stmt(body);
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
        Err(e @ Signal::Trap(_)) => Err(e),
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
            param_space,
            captures,
            lexical_finals,
            result_constraint,
            body,
            ..
        } => invoke_user_lambda(
            eval,
            *origin,
            param_space,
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
        Computation::RecursiveKnot { .. } => invoke_recursive_knot(eval, comp, arg_record, span),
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
    eval.call_stack.push(StackFrame {
        name: format!("predicate@{origin}"),
        span,
    });
    eval.env.push_lexical_frame(lexical_finals.clone());
    for (cname, cval) in captures {
        let upgraded = crate::model::upgrade_value_knots(cval);
        eval.env.declare_internal(
            cname.clone(),
            Binding {
                constraint: Value::Nature(upgraded.nature()),
                value: upgraded,
                is_mut: false,
                is_final: false,
                is_pub: false,
            },
        );
    }
    for (pname, pconstraint) in &param_space.fields {
        let pval = rec
            .0
            .get(pname)
            .ok_or_else(|| eval.trap_error(format!("missing field `{pname}`"), span))?
            .clone();
        eval.env.declare_internal(
            pname.clone(),
            Binding {
                value: pval,
                constraint: pconstraint.clone(),
                is_mut: false,
                is_final: false,
                is_pub: false,
            },
        );
    }

    let res = eval.eval_value(expr).map(Completion::Value);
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

/// Core native dispatch (populated with full `__chirp_boot` intrinsics in Phase 5).
fn invoke_native(
    eval: &mut Evaluator,
    id: NativeId,
    _captures: &[Value],
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    let Value::Record(rec) = &arg_record else {
        return Err(eval.trap_error("expected record argument for native call", span));
    };
    if eval.pure_eval_depth > 0
        && !id.is_pure()
        && !matches!(
            id,
            NativeId::ComputeInvoke
                | NativeId::NaturesMakeStruct
                | NativeId::NaturesMakeEnum
                | NativeId::TraitsMake
        )
    {
        return Err(eval.trap_error(
            format!(
                "side-effecting operation `{}` is not permitted during pure evaluation",
                id.name()
            ),
            span,
        ));
    }
    match id {
        NativeId::ValuesSame => {
            let l = rec.0.get("left").unwrap();
            let r = rec.0.get("right").unwrap();
            Ok(Completion::Value(Value::Bool(same(l, r))))
        }
        NativeId::NaturesNatureOf => {
            let v = rec.0.get("v").or_else(|| rec.0.values().next()).unwrap();
            Ok(Completion::Value(Value::Nature(v.nature())))
        }
        NativeId::NaturesNatureKind => {
            let Some(Value::Nature(nature)) = rec.0.get("n") else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let symbol = match nature {
                Nature::Struct(_) => "structure",
                Nature::Enum(_) => "enumeration",
                Nature::Finite(_) => "minted",
                _ => "builtin",
            };
            Ok(Completion::Value(Value::EnumValue(Rc::new(EnumValue {
                def: Nature::kind_enum(),
                symbol: symbol.to_owned(),
            }))))
        }
        NativeId::NaturesConstructionArgs => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            Ok(Completion::Value(Value::Shape(Rc::new(
                construction_args_shape(eval, n, span)?,
            ))))
        }
        NativeId::NaturesConstructionDefaults => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            Ok(Completion::Value(Value::Record(Rc::new(
                construction_defaults_record(eval, n, span)?,
            ))))
        }
        NativeId::NaturesConstructionOrder => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let order = construction_order(eval, n, span)?;
            Ok(Completion::Value(param_order_to_seq_value(&order)))
        }
        NativeId::CallableDefaultParamOrder => {
            Ok(Completion::Value(Value::Seq(Rc::from(Vec::new()))))
        }
        NativeId::NaturesResultSpace => {
            let nat = rec.0.get("self").or_else(|| rec.0.get("nature")).unwrap();
            let Value::Nature(n) = nat else {
                return Err(eval.trap_error("expected a nature", span));
            };
            if !n.is_struct() {
                return Err(eval.trap_error(
                    format!(
                        "nature {n} is not a struct-definition and has no constructor result space"
                    ),
                    span,
                ));
            }
            if let Some(Value::EnumeratedSet(es)) = rec.0.get("params") {
                if es.0.is_empty() {
                    return Ok(Completion::Value(Value::EnumeratedSet(Rc::new(
                        crate::model::EnumeratedSet::empty(),
                    ))));
                }
            }
            Ok(Completion::Value(Value::Nature(n.clone())))
        }
        NativeId::NaturesConstruct => {
            let nat = rec.0.get("self").or_else(|| rec.0.get("nature")).unwrap();
            let params = rec.0.get("params").unwrap();
            let Value::Nature(n) = nat else {
                return Err(eval.trap_error("expected a nature", span));
            };
            construct_nature(eval, n, params, span).map(Completion::Value)
        }
        NativeId::SetsNaturesInSet => {
            let s = rec.0.values().next().unwrap();
            sets::natures_in_set(eval, s, eval.config.proof_budget, span).map(Completion::Value)
        }
        NativeId::SetsEnumerable => {
            let value = rec.0.values().next().unwrap();
            super::enumeration::is_enumerable(eval, value, span)
                .map(|b| Completion::Value(Value::Bool(b)))
        }
        NativeId::SetsFinite => {
            let value = rec.0.values().next().unwrap();
            super::enumeration::is_finite(eval, value, span)
                .map(|b| Completion::Value(Value::Bool(b)))
        }
        NativeId::EnumerationCan
        | NativeId::EnumerationFinite
        | NativeId::EnumerationStart
        | NativeId::CursorCanAdvance
        | NativeId::BuiltinCursorCanDeref
        | NativeId::BuiltinCursorDeref
        | NativeId::BuiltinCursorNext => {
            super::enumeration::invoke_builtin(eval, id, &rec.0["self"], span)
                .map(Completion::Value)
        }
        NativeId::SetsIsSet => {
            let v = rec.0.values().next().unwrap();
            Ok(Completion::Value(Value::Bool(sets::is_set(eval, v))))
        }
        NativeId::MathIntLe => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_le`", span));
            };
            Ok(Completion::Value(Value::Bool(l <= r)))
        }
        NativeId::MathCharLe => {
            let (Some(Value::Char(l)), Some(Value::Char(r))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(eval.trap_error("expected `char` arguments for `math.char_le`", span));
            };
            Ok(Completion::Value(Value::Bool(l <= r)))
        }
        NativeId::MathStringLe => {
            let (Some(Value::String(l)), Some(Value::String(r))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(
                    eval.trap_error("expected `string` arguments for `math.string_le`", span)
                );
            };
            Ok(Completion::Value(Value::Bool(l <= r)))
        }
        NativeId::MathIntAdd => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_add`", span));
            };
            Ok(Completion::Value(Value::Int(l.add(r))))
        }
        NativeId::MathIntSub => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_sub`", span));
            };
            Ok(Completion::Value(Value::Int(l.sub(r))))
        }
        NativeId::MathIntMul => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_mul`", span));
            };
            Ok(Completion::Value(Value::Int(l.mul(r))))
        }
        NativeId::MathIntDiv => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_div`", span));
            };
            let q = l
                .div(r)
                .ok_or_else(|| eval.trap_error("integer division by zero", span))?;
            Ok(Completion::Value(Value::Int(q)))
        }
        NativeId::MathIntRem => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_rem`", span));
            };
            let rem = l
                .rem(r)
                .ok_or_else(|| eval.trap_error("integer remainder by zero", span))?;
            Ok(Completion::Value(Value::Int(rem)))
        }
        NativeId::MathIntNeg => {
            let Some(Value::Int(v)) = rec.0.get("self") else {
                return Err(eval.trap_error("expected `int` argument for `math.int_neg`", span));
            };
            Ok(Completion::Value(Value::Int(v.neg())))
        }
        NativeId::StrLen => {
            let Some(Value::String(s)) = rec.0.get("src") else {
                return Err(eval.trap_error("expected `string` argument for `str.len`", span));
            };
            let len = crate::model::bigint::ChirpInt::from_bigint(
                crate::model::bigint::BigInt::from_u64(s.len() as u64),
            );
            Ok(Completion::Value(Value::Int(len)))
        }
        NativeId::StrCanIndex => {
            let (Some(Value::String(s)), Some(idx)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.can_index`", span));
            };
            let ok = matches!(
                idx,
                Value::Int(i) if i.to_usize_checked().is_some_and(|n| n < s.len())
            );
            Ok(Completion::Value(Value::Bool(ok)))
        }
        NativeId::StrIndex => {
            let (Some(Value::String(s)), Some(idx_val)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.index`", span));
            };
            let Value::Int(idx_int) = idx_val else {
                return Err(eval.trap_error(
                    format!("string index must be an `int`, got {}", idx_val.nature()),
                    span,
                ));
            };
            let Some(idx) = idx_int.to_usize_checked() else {
                return Err(eval.trap_error(format!("index {idx_int} out of bounds"), span));
            };
            let Some(cp) = s.get(idx) else {
                return Err(eval.trap_error(
                    format!("index {idx} out of bounds for string of length {}", s.len()),
                    span,
                ));
            };
            Ok(Completion::Value(Value::Char(cp)))
        }
        NativeId::StrSlice => {
            let (Some(Value::String(s)), Some(Value::Int(start_int)), Some(Value::Int(end_int))) =
                (rec.0.get("src"), rec.0.get("start"), rec.0.get("end"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.slice`", span));
            };
            let (Some(start), Some(end)) =
                (start_int.to_usize_checked(), end_int.to_usize_checked())
            else {
                return Err(eval.trap_error("`str.slice` bounds out of range", span));
            };
            if start > end || end > s.len() {
                return Err(eval.trap_error(
                    format!(
                        "`str.slice` bounds {start}..{end} out of bounds for string of length {}",
                        s.len()
                    ),
                    span,
                ));
            }
            let sliced =
                crate::model::ChirpString::from_codepoints(s.as_slice()[start..end].to_vec());
            Ok(Completion::Value(Value::String(sliced)))
        }
        NativeId::SeqCanIndex => {
            let (Some(Value::Seq(items)), Some(idx)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.can_index`", span));
            };
            let ok = matches!(
                idx,
                Value::Int(i) if i.to_usize_checked().is_some_and(|n| n < items.len())
            );
            Ok(Completion::Value(Value::Bool(ok)))
        }
        NativeId::SeqIndex => {
            let (Some(Value::Seq(items)), Some(idx_val)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.index`", span));
            };
            let Value::Int(idx_int) = idx_val else {
                return Err(eval.trap_error(
                    format!("sequence index must be an `int`, got {}", idx_val.nature()),
                    span,
                ));
            };
            let Some(idx) = idx_int.to_usize_checked() else {
                return Err(eval.trap_error(format!("index {idx_int} out of bounds"), span));
            };
            let Some(item) = items.get(idx) else {
                return Err(eval.trap_error(
                    format!(
                        "index {idx} out of bounds for sequence of length {}",
                        items.len()
                    ),
                    span,
                ));
            };
            Ok(Completion::Value(item.clone()))
        }
        NativeId::SeqLen => {
            let Some(Value::Seq(items)) = rec.0.get("s") else {
                return Err(eval.trap_error("invalid argument for `_seq_len`", span));
            };
            Ok(Completion::Value(Value::Int(
                crate::model::ChirpInt::from_i64(items.len() as i64),
            )))
        }
        NativeId::SeqOf => {
            let Some(elem) = rec.0.get("elem") else {
                return Err(eval.trap_error("invalid argument for `_seq_of`", span));
            };
            sets::require_set(eval, elem, span)?;
            Ok(Completion::Value(Value::SeqOfSet(Rc::new(
                crate::model::SeqOfSet(elem.clone()),
            ))))
        }
        NativeId::TraitCanIndex => {
            let (Some(Value::Trait(tr)), Some(idx)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `trait.can_index`", span));
            };
            let ok = if let Value::Nature(nat) = idx {
                let has_impl = eval.get_trait_implementation(tr, nat, span)?.is_some();
                if !has_impl && !eval.registry.is_pair_absence_permanent(tr, nat) {
                    eval.stability.record_open_absence(tr);
                }
                has_impl
            } else {
                false
            };
            Ok(Completion::Value(Value::Bool(ok)))
        }
        NativeId::TraitIndex => {
            let (Some(Value::Trait(tr)), Some(idx_val)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `trait.index`", span));
            };
            let Value::Nature(nat) = idx_val else {
                return Err(eval.trap_error(
                    format!("trait index must be a `_nature`, got {}", idx_val.nature()),
                    span,
                ));
            };
            let Some(sv) = eval.get_trait_implementation(tr, nat, span)? else {
                return Err(eval.trap_error(
                    format!(
                        "nature {nat} does not implement trait@{}",
                        tr.factory.origin()
                    ),
                    span,
                ));
            };
            Ok(Completion::Value(Value::StructValue(sv)))
        }
        NativeId::SetsDescribeRange => {
            let Some(Value::RangeSet(range)) = rec.0.get("r") else {
                return Err(eval.trap_error("expected a range", span));
            };
            let describe_endpoint = |bound: Option<&RangeBound>| {
                let record = match bound {
                    Some(bound) => Record(BTreeMap::from([
                        ("value".to_owned(), bound.value.clone()),
                        ("inclusive".to_owned(), Value::Bool(bound.inclusive)),
                    ])),
                    None => Record::empty(),
                };
                Value::Record(Rc::new(record))
            };
            let descriptor = Record(BTreeMap::from([
                ("lower".to_owned(), describe_endpoint(range.lower.as_ref())),
                ("upper".to_owned(), describe_endpoint(range.upper.as_ref())),
            ]));
            Ok(Completion::Value(Value::Record(Rc::new(descriptor))))
        }
        NativeId::ComputePromise => {
            let cond = rec.0.values().next().unwrap();
            match cond {
                Value::Bool(true) => Ok(Completion::NoValue),
                Value::Bool(false) => Err(eval.trap_panic("promise failed", span)),
                other => Err(eval.trap_error(
                    format!("`_promise` requires a bool, got {}", other.nature()),
                    span,
                )),
            }
        }
        NativeId::ComputePanic => {
            let msg = rec.0.get("message").unwrap();
            match msg {
                Value::String(s) => Err(eval.trap_panic(s.to_string(), span)),
                other => Err(eval.trap_error(
                    format!("`_panic` requires a string, got {}", other.nature()),
                    span,
                )),
            }
        }
        NativeId::IoPrint => {
            let v = rec.0.values().next().unwrap();
            eval.io.borrow_mut().print(&v.to_string());
            Ok(Completion::NoValue)
        }
        NativeId::IoWrite => {
            let v = rec.0.values().next().unwrap();
            eval.io.borrow_mut().write(&v.to_string());
            Ok(Completion::NoValue)
        }
        NativeId::OriginsMint => Ok(Completion::Value(Value::Origin(eval.mint_origin(span)))),
        NativeId::ShapesMake => {
            let fields = rec.0.get("fields").unwrap().clone();
            let inv_raw = rec.0.get("invariant").unwrap().clone();
            let inv = if same(
                &inv_raw,
                &crate::boot::intrinsics::absent_invariant_sentinel(),
            ) {
                None
            } else {
                Some(inv_raw)
            };
            let sh = eval.make_shape(fields, inv, span)?;
            Ok(Completion::Value(Value::Shape(sh)))
        }
        NativeId::NaturesMakeStruct => {
            let shape = rec.0.get("shape").unwrap().clone();
            let defaults = rec.0.get("defaults").unwrap().clone();
            let order_val = rec.0.get("order").cloned();
            let origin_val = rec.0.get("origin").unwrap();
            let origin = eval.resolve_origin_arg(origin_val, "_make_struct", span)?;
            let def = eval.make_struct(shape, defaults, order_val, Some(origin), span)?;
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }
        NativeId::NaturesMakeEnum => {
            let symbols = rec.0.get("symbols").unwrap().clone();
            let origin_val = rec.0.get("origin").unwrap();
            let origin = eval.resolve_origin_arg(origin_val, "_make_enum", span)?;
            let def = eval.make_enum(symbols, Some(origin), span)?;
            Ok(Completion::Value(Value::Nature(Nature::Enum(def))))
        }
        NativeId::TraitsMake => {
            let factory = rec.0.get("factory").unwrap().clone();
            let origin_val = rec.0.get("origin").unwrap();
            let origin = eval.resolve_origin_arg(origin_val, "_make_trait", span)?;
            let tr = eval.make_trait(factory, Some(origin), span)?;
            Ok(Completion::Value(Value::Trait(tr)))
        }
        NativeId::TraitsInterface => {
            let tr_val = rec.0.values().next().unwrap().clone();
            let Value::Trait(_) = &tr_val else {
                return Err(eval.trap_error(
                    format!("`_interface_of` expects a trait, got {}", tr_val.nature()),
                    span,
                ));
            };
            let mut fields = BTreeMap::new();
            fields.insert("nature".to_string(), Value::Nature(Nature::Nature));
            let curried = Computation::Native {
                id: NativeId::TraitsInterfaceCurried,
                origin: crate::syntax::OriginId::Builtin(200),
                param_space: Rc::new(Shape {
                    fields,
                    predicate: None,
                }),
                param_defaults: Rc::new(Record::empty()),
                param_order: vec!["nature".to_string()],
                captures: vec![tr_val],
            };
            Ok(Completion::Value(Value::Computation(Rc::new(curried))))
        }
        NativeId::TraitsInterfaceCurried => {
            let nat_val = rec.0.values().next().unwrap();
            let Value::Nature(nat) = nat_val else {
                return Err(
                    eval.trap_error(format!("expected a nature, got {}", nat_val.nature()), span)
                );
            };
            let Value::Trait(tr) = &_captures[0] else {
                unreachable!()
            };
            let def = eval.resolve_interface(tr, nat, span)?;
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }
        NativeId::TraitsImplement => {
            let tr_val = rec.0.get("trait").unwrap();
            let on_val = rec.0.get("on").unwrap();
            let impl_val = rec.0.get("impl").unwrap().clone();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implement` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = on_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implement` `on` must be a nature, got {}",
                        on_val.nature()
                    ),
                    span,
                ));
            };
            eval.implement_trait(tr, nat, impl_val, span)?;
            Ok(Completion::NoValue)
        }
        NativeId::TraitsSeal => {
            let tr_val = rec.0.values().next().unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!("`_seal_trait` expects a trait, got {}", tr_val.nature()),
                    span,
                ));
            };
            eval.seal_trait(tr, span)?;
            Ok(Completion::NoValue)
        }
        NativeId::TraitsExclude => {
            let tr_val = rec.0.get("trait").unwrap();
            let on_val = rec.0.get("on").unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_exclude` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = on_val else {
                return Err(eval.trap_error(
                    format!("`_exclude` `on` must be a nature, got {}", on_val.nature()),
                    span,
                ));
            };
            eval.exclude_trait(tr, nat, span)?;
            Ok(Completion::NoValue)
        }
        NativeId::TraitsImplements => {
            let tr_val = rec.0.get("trait").unwrap();
            let nat_val = rec.0.get("nature").unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implements` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = nat_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implements` `nature` must be a nature, got {}",
                        nat_val.nature()
                    ),
                    span,
                ));
            };
            let implemented = eval.registry.implements(tr, nat);
            if !implemented && !eval.registry.is_pair_absence_permanent(tr, nat) {
                eval.stability.record_open_absence(tr);
            }
            Ok(Completion::Value(Value::Bool(implemented)))
        }
        NativeId::TraitsImplementation => {
            let tr_val = rec.0.get("trait").unwrap();
            let nat_val = rec.0.get("nature").unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implementation` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = nat_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implementation` `nature` must be a nature, got {}",
                        nat_val.nature()
                    ),
                    span,
                ));
            };
            let Some(sv) = eval.get_trait_implementation(tr, nat, span)? else {
                return Err(eval.trap_error(
                    format!(
                        "nature {nat} does not implement trait@{}",
                        tr.factory.origin()
                    ),
                    span,
                ));
            };
            Ok(Completion::Value(Value::StructValue(sv)))
        }
        NativeId::ComputeInvoke => {
            let target = rec.0.get("self").unwrap().clone();
            let params = rec.0.get("params").unwrap().clone();
            invoke_value_direct(eval, &target, params, span)
        }
        NativeId::ComputeLambdaParamSpace => {
            let target = rec.0.values().next().unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            let ps = comp.try_param_space().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok(Completion::Value(Value::Shape(ps)))
        }
        NativeId::ComputeLambdaParamDefaults => {
            let target = rec.0.values().next().unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            let defs = comp.try_param_defaults().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok(Completion::Value(Value::Record(defs)))
        }
        NativeId::ComputeLambdaParamOrder => {
            let target = rec.0.values().next().unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            let order = comp.try_param_order().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok(Completion::Value(param_order_to_seq_value(&order)))
        }
        NativeId::ComputeLambdaResultSpace => {
            let target = rec.0.get("self").unwrap();
            let params = rec.0.get("params").unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            analysis::lambda_result_space(eval, comp, params, span).map(Completion::Value)
        }
        NativeId::ComputeMakeSignature
        | NativeId::ComputeMakeDependentSignature
        | NativeId::ComputeMakeProcedureSignature => {
            let name = id.name();
            let Some(Value::Shape(input)) = rec.0.get("input") else {
                return Err(eval.trap_error(format!("`{name}` `input` must be a shape"), span));
            };
            let param_order =
                parse_and_validate_param_order(eval, &rec.0["order"], input, name, span)?;
            let result = match id {
                NativeId::ComputeMakeSignature => {
                    let set = rec.0["result"].clone();
                    sets::require_set(eval, &set, span)?;
                    Some(ResultConstraint::Fixed(set))
                }
                NativeId::ComputeMakeDependentSignature => {
                    let Value::Computation(result_fn) = &rec.0["result_fn"] else {
                        return Err(eval.trap_error("`result_fn` must be a lambda", span));
                    };
                    if !result_fn
                        .try_param_space()
                        .is_some_and(|space| crate::model::same::same_shape(&space, input))
                        || !result_fn
                            .try_param_defaults()
                            .is_some_and(|defaults| defaults.0.is_empty())
                        || !analysis::is_comp_pure(eval, result_fn)
                    {
                        return Err(eval.trap_error(
                            "`result_fn` must be a pure lambda with the declared input shape and no defaults",
                            span,
                        ));
                    }
                    Some(ResultConstraint::Dependent(
                        crate::model::DependentResult::new(result_fn.clone()),
                    ))
                }
                _ => None,
            };
            Ok(Completion::Value(Value::Signature(Rc::new(
                crate::model::Signature {
                    input: input.clone(),
                    param_order,
                    result,
                },
            ))))
        }
        NativeId::IntrinsicSetInterfaceFactory => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let set_trait = eval
                .registry
                .set_trait
                .clone()
                .expect("intrinsic `_Set` trait must be initialized");
            let def = crate::boot::intrinsics::make_set_interface(n, &set_trait);
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }
        NativeId::IntrinsicCallableInterfaceFactory => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let set_trait = eval
                .registry
                .set_trait
                .clone()
                .expect("intrinsic `_Set` trait must be initialized");
            let def = crate::boot::intrinsics::make_callable_interface(n, &set_trait);
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }
        NativeId::IntrinsicCallableInvokePred => {
            let self_val = rec.0.get("self").unwrap();
            let params_val = rec.0.get("params").unwrap();
            let (ps, _) = resolve_callable_params(eval, self_val, span)?;
            let ok = sets::belongs(eval, params_val, &Value::Shape(ps), span)?;
            Ok(Completion::Value(Value::Bool(ok)))
        }
        NativeId::ComputeIsPure => {
            let v = rec.0.values().next().unwrap();
            Ok(Completion::Value(Value::Bool(analysis::is_pure(eval, v))))
        }
        NativeId::ComputeIsTerminating => {
            let v = rec.0.values().next().unwrap();
            Ok(Completion::Value(Value::Bool(analysis::is_terminating(
                eval, v,
            ))))
        }
        NativeId::Import => {
            let key_val = rec.0.get("key").unwrap();
            let fmt_val = rec.0.get("format").unwrap();
            let (Value::String(ks), Value::String(fs)) = (key_val, fmt_val) else {
                return Err(eval.trap_error("`_import` arguments must be strings", span));
            };
            let key = ks.to_string();
            let fmt = fs.to_string();
            crate::boot::intrinsics::exec_import(eval, &key, &fmt, span)
        }
        NativeId::SystemRegister => {
            let key_val = rec.0.get("key").unwrap();
            let val = rec.0.get("value").unwrap().clone();
            let Value::String(ks) = key_val else {
                return Err(eval.trap_error("`system.register` key must be a string", span));
            };
            crate::boot::intrinsics::exec_system_register(eval, &ks.to_string(), val, span)
        }
        NativeId::NaturesMintFinite => {
            let count_val = rec.0.values().next().unwrap();
            crate::boot::intrinsics::exec_mint_finite(eval, count_val, span)
        }
        NativeId::ComputeParamSpace => crate::boot::intrinsics::exec_param_space(eval, rec, span),
        NativeId::ComputeIsPredicate => Ok(crate::boot::intrinsics::exec_is_predicate(eval, rec)?),
        NativeId::ComputeIsRangeProducer => {
            Ok(crate::boot::intrinsics::exec_is_range_producer(eval, rec)?)
        }
        NativeId::IoInput => crate::boot::intrinsics::exec_io_input(eval, span),
        NativeId::TestingExpect => {
            let Some(Value::Bool(cond)) = rec.0.get("cond") else {
                return Err(eval.trap_error("`_expect` requires a bool", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expectation_checks += 1;
                if !*cond {
                    return Err(eval.trap_expectation_failure("condition evaluated to false", span));
                }
            }
            Ok(Completion::NoValue)
        }
        NativeId::TestingExpectStdout => {
            let Some(Value::String(s)) = rec.0.get("text") else {
                return Err(eval.trap_error("`_expect_stdout` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations
                    .expected_stdout
                    .get_or_insert_with(String::new)
                    .push_str(&s.to_string());
            }
            Ok(Completion::NoValue)
        }
        NativeId::TestingExpectStderr => {
            let Some(Value::String(s)) = rec.0.get("text") else {
                return Err(eval.trap_error("`_expect_stderr` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations
                    .expected_stderr
                    .get_or_insert_with(String::new)
                    .push_str(&s.to_string());
            }
            Ok(Completion::NoValue)
        }
        NativeId::TestingExpectExit => {
            let Some(Value::Int(ci)) = rec.0.get("code") else {
                return Err(eval.trap_error("`_expect_exit` requires an integer in `u8`", span));
            };
            let Some(code) = ci.to_usize_checked().and_then(|n| u8::try_from(n).ok()) else {
                return Err(eval.trap_error("`_expect_exit` code must belong to `u8`", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expected_exit = Some(code);
            }
            Ok(Completion::NoValue)
        }
        NativeId::TestingExpectTestFailure => {
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expect_test_failure = true;
            }
            Ok(Completion::NoValue)
        }
        NativeId::TestingExpectWarning => {
            let Some(Value::String(s)) = rec.0.get("code") else {
                return Err(eval.trap_error("`_expect_warning` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expected_warnings.push(s.to_string());
            }
            Ok(Completion::NoValue)
        }
        NativeId::TestingInjectStdin => {
            let Some(Value::String(s)) = rec.0.get("text") else {
                return Err(eval.trap_error("`_inject_stdin` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.io.borrow_mut().inject_stdin(&s.to_string());
            }
            Ok(Completion::NoValue)
        }
        NativeId::BuiltinSetBelongs => {
            crate::boot::intrinsics::exec_builtin_set_belongs(eval, rec, span)
        }
        NativeId::BuiltinSetBelongsRange => {
            crate::boot::intrinsics::exec_builtin_set_belongs_range(eval, rec, span)
        }
        NativeId::ComputePredicates | NativeId::ComputeRangeProducers => {
            let _ = same_nature;
            Err(eval.trap_error(
                format!(
                    "native intrinsic `{}` is a set value, not a callable",
                    id.name()
                ),
                span,
            ))
        }
    }
}
