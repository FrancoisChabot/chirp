use super::*;

/// Executes `_import(key=..., format=...)`.
pub fn exec_import(
    eval: &mut Evaluator,
    key: &str,
    format: &str,
    span: Option<Span>,
) -> EvalResult {
    match format {
        "__chirp_boot" => {
            if !eval.modules.is_boot_site(span) {
                return Err(eval.trap_error(
                    "`_import` with format `\"__chirp_boot\"` is restricted to bootstrap files",
                    span,
                ));
            }
            resolve_boot_intrinsic(eval, key, span).map(Completion::Value)
        }

        "chirp" => eval.import_chirp_module(key, span).map(Completion::Value),
        other => Err(eval.trap_error(format!("unsupported `_import` format `{other}`"), span)),
    }
}

/// Handles `system.register(key=..., value=...)`.
pub fn exec_system_register(
    eval: &mut Evaluator,
    key: &str,
    value: Value,
    span: Option<Span>,
) -> EvalResult {
    if !eval.modules.is_boot_site(span) {
        return Err(eval.trap_error("system registration requires a bootstrap site", span));
    }
    match key {
        "traits.cursor" | "traits.enumerable" => {
            let Value::Trait(protocol) = value else {
                return Err(eval.trap_error(format!("`{key}` must be a trait"), span));
            };
            if key == "traits.cursor" {
                eval.registry.cursor_trait = Some(protocol);
            } else {
                eval.registry.enumerable_trait = Some(protocol);
                install_builtin_enumeration(eval, span)?;
            }
            Ok(Completion::NoValue)
        }

        "traits.orderable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.orderable` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.orderable_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.add" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.add` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.add_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.sub" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.sub` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.sub_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.mul" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.mul` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.mul_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.div" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.div` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.div_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.rem" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.rem` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.rem_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.neg" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.neg` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.neg_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.dereferenceable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!(
                        "`traits.dereferenceable` must be a trait, got {}",
                        value.nature()
                    ),
                    span,
                ));
            };
            eval.registry.dereferenceable_trait = Some(tr);
            Ok(Completion::NoValue)
        }

        "traits.indexable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.indexable` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.indexable_trait = Some(tr.clone());
            let iface = eval.resolve_interface(&tr, &Nature::Trait, span)?;
            let can_fn = native_fn_pos(
                NativeId::TraitCanIndex,
                79,
                &[
                    ("self", Value::Nature(Nature::Trait)),
                    ("index", Value::UniversalSet),
                ],
                &["self", "index"],
                &[],
            );
            let index_fn = native_fn_pos(
                NativeId::TraitIndex,
                80,
                &[
                    ("self", Value::Nature(Nature::Trait)),
                    ("index", Value::UniversalSet),
                ],
                &["self", "index"],
                &[],
            );
            let mut members = BTreeMap::new();
            members.insert("can_index".to_string(), can_fn);
            members.insert("index".to_string(), index_fn);
            eval.registry.insert_implementation(
                &tr,
                &Nature::Trait,
                Rc::new(StructValue {
                    def: iface,
                    members,
                }),
            );
            Ok(Completion::NoValue)
        }

        other => Err(eval.trap_error(format!("unknown `system.register` key `{other}`"), span)),
    }
}

/// The bootstrap fixes these implementations before exposing the protocols.
fn install_builtin_enumeration(eval: &mut Evaluator, span: Option<Span>) -> Result<(), Signal> {
    let enumerable = eval.registry.enumerable_trait.clone().unwrap();
    let cursor = eval.registry.cursor_trait.clone().ok_or_else(|| {
        eval.trap_error("`_Cursor` must be registered before `_Enumerable`", span)
    })?;
    let deref = eval.registry.dereferenceable_trait.clone().ok_or_else(|| {
        eval.trap_error(
            "`_Dereferenceable` must be registered before `_Enumerable`",
            span,
        )
    })?;

    let mut register =
        |protocol: &Rc<Trait>, receiver: Nature, operations: &[(&str, NativeId, u32)]| {
            let def = eval.resolve_interface(protocol, &receiver, span)?;
            let members = operations
                .iter()
                .map(|(name, id, origin)| {
                    let callable = native_fn_pos(
                        *id,
                        *origin,
                        &[("self", Value::Nature(receiver.clone()))],
                        &["self"],
                        &[],
                    );
                    (name.to_string(), callable)
                })
                .collect();
            eval.registry.insert_implementation(
                protocol,
                &receiver,
                Rc::new(StructValue { def, members }),
            );
            Ok::<(), Signal>(())
        };
    register(
        &cursor,
        Nature::EnumerationCursor,
        &[("next", NativeId::BuiltinCursorNext, 102)],
    )?;
    register(
        &deref,
        Nature::EnumerationCursor,
        &[
            ("can_deref", NativeId::BuiltinCursorCanDeref, 103),
            ("deref", NativeId::BuiltinCursorDeref, 104),
        ],
    )?;
    for source in [
        Nature::Seq,
        Nature::String,
        Nature::EnumeratedSet,
        Nature::Nature,
        Nature::RangeSet,
        Nature::PredicateSet,
        Nature::ComposedSet,
        Nature::TupleShape,
        Nature::SeqOfSet,
    ] {
        register(
            &enumerable,
            source,
            &[
                ("can_enumerate", NativeId::EnumerationCan, 105),
                ("is_finite", NativeId::EnumerationFinite, 106),
                ("start", NativeId::EnumerationStart, 107),
            ],
        )?;
    }
    Ok(())
}

pub fn exec_mint_finite(eval: &mut Evaluator, count_val: &Value, span: Option<Span>) -> EvalResult {
    let Value::Int(ci) = count_val else {
        return Err(eval.trap_error(
            format!(
                "`_mint_finite` expects an `int`, got {}",
                count_val.nature()
            ),
            span,
        ));
    };
    let Some(count) = ci.to_usize_checked() else {
        return Err(eval.trap_error(
            format!("`_mint_finite` count {ci} must be a non-negative machine-sized integer"),
            span,
        ));
    };
    let (nat, vals) = eval.mint_finite(count, span);
    let def = eval.get_mint_finite_result_def();
    let mut members = BTreeMap::new();
    members.insert("nature".to_string(), Value::Nature(Nature::Finite(nat)));
    members.insert("values".to_string(), Value::Seq(Rc::from(vals)));
    Ok(Completion::Value(Value::StructValue(Rc::new(
        StructValue { def, members },
    ))))
}

pub fn exec_builtin_set_belongs(
    eval: &mut Evaluator,
    rec: &Record,
    span: Option<Span>,
) -> EvalResult {
    let self_val = rec.0.get("self").unwrap();
    let cand_val = rec.0.get("v").unwrap();
    let b = sets::belongs(eval, cand_val, self_val, span)?;
    Ok(Completion::Value(Value::Bool(b)))
}

pub fn exec_builtin_set_belongs_range(
    eval: &mut Evaluator,
    rec: &Record,
    span: Option<Span>,
) -> EvalResult {
    let self_val = rec.0.get("self").unwrap();
    let cands = rec.0.get("candidates").unwrap();
    let br = sets::belongs_range(eval, self_val, cands, eval.config.proof_budget, span)?;
    Ok(Completion::Value(br.to_value()))
}

pub fn exec_is_predicate(eval: &mut Evaluator, rec: &Record) -> EvalResult {
    let v = rec.0.values().next().unwrap();
    Ok(Completion::Value(Value::Bool(analysis::is_predicate(
        eval, v,
    ))))
}

pub fn exec_is_range_producer(eval: &mut Evaluator, rec: &Record) -> EvalResult {
    let v = rec.0.values().next().unwrap();
    Ok(Completion::Value(Value::Bool(analysis::is_range_producer(
        eval, v,
    ))))
}

pub fn exec_param_space(eval: &mut Evaluator, rec: &Record, span: Option<Span>) -> EvalResult {
    let self_val = rec.0.values().next().unwrap();
    if let Some(callable_trait) = eval.registry.callable_trait.clone() {
        let nat = self_val.nature();
        let Some(impl_sv) = eval.registry.get_implementation(&callable_trait, &nat) else {
            return Err(eval.trap_error(
                format!("value of nature {nat} does not implement `_Callable`"),
                span,
            ));
        };
        let ps_fn = impl_sv.members.get("param_space").ok_or_else(|| {
            eval.trap_error("`_Callable` implementation missing `param_space`", span)
        })?;
        let mut args = BTreeMap::new();
        args.insert("self".to_string(), self_val.clone());
        return call::invoke_value_direct(eval, ps_fn, Value::Record(Rc::new(Record(args))), span);
    }

    match self_val {
        Value::Computation(c) => {
            let ps = c.try_param_space().ok_or_else(|| {
                eval.trap_error(
                    "cannot query `param_space` of unresolved recursive computation",
                    span,
                )
            })?;
            Ok(Completion::Value(Value::Shape(ps)))
        }

        Value::Nature(n) => Ok(Completion::Value(Value::Shape(Rc::new(
            call::construction_args_shape(eval, n, span)?,
        )))),
        other => Err(eval.trap_error(
            format!(
                "value of nature {} has no callable parameter space",
                other.nature()
            ),
            span,
        )),
    }
}

pub fn exec_io_input(eval: &mut Evaluator, span: Option<Span>) -> EvalResult {
    let line = eval
        .io
        .borrow_mut()
        .input()
        .map_err(|e| eval.trap_error(e, span))?;
    Ok(Completion::Value(Value::String(ChirpString::from_str(
        &line,
    ))))
}

pub fn exec_io_read_stdin(eval: &mut Evaluator, span: Option<Span>) -> EvalResult {
    let text = eval
        .io
        .borrow_mut()
        .read_all()
        .map_err(|e| eval.trap_error(e, span))?;
    Ok(Completion::Value(Value::String(ChirpString::from_str(
        &text,
    ))))
}

pub fn exec_io_read_file(eval: &mut Evaluator, rec: &Record, span: Option<Span>) -> EvalResult {
    let Some(Value::String(path)) = rec.0.get("path") else {
        return Err(eval.trap_error("`_io_read_file` expects a `string` path", span));
    };
    let path_str = path.to_string();
    match std::fs::read_to_string(&path_str) {
        Ok(content) => Ok(Completion::Value(Value::String(ChirpString::from_str(
            &content,
        )))),
        Err(e) => {
            let mut fields = BTreeMap::new();
            fields.insert(
                "error".to_string(),
                Value::String(ChirpString::from_str(&format!("{path_str}: {e}"))),
            );
            Ok(Completion::Value(Value::Record(Rc::new(Record(fields)))))
        }
    }
}
