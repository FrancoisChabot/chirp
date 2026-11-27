use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::{analysis, call, sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, ChirpInt, ChirpString, Computation, NativeId, Nature, PredicateSet, RangeKind, RangeSet,
    Record, Shape, StructValue, Value,
};
use crate::syntax::{lex, parse, OriginId};

fn shape_fields(fields: &[(&str, Value)]) -> Rc<Shape> {
    let mut map = BTreeMap::new();
    for (k, v) in fields {
        map.insert((*k).to_string(), v.clone());
    }
    Rc::new(Shape {
        fields: map,
        predicate: None,
    })
}

fn native_fn(
    id: NativeId,
    origin_num: u32,
    fields: &[(&str, Value)],
    defaults: &[(&str, Value)],
) -> Value {
    let mut def_map = BTreeMap::new();
    for (k, v) in defaults {
        def_map.insert((*k).to_string(), v.clone());
    }
    Value::Computation(Rc::new(Computation::Native {
        id,
        origin: OriginId::Builtin(origin_num),
        param_space: shape_fields(fields),
        param_defaults: Rc::new(Record(def_map)),
        captures: Vec::new(),
    }))
}

/// Builds the `_import(key: string, format: string = "chirp")` computation seeded into boot scope.
pub fn make_import_value() -> Value {
    native_fn(
        NativeId::Import,
        1,
        &[
            ("key", Value::Nature(Nature::String)),
            ("format", Value::Nature(Nature::String)),
        ],
        &[("format", Value::String(ChirpString::from_str("chirp")))],
    )
}

/// Resolves a `__chirp_boot` intrinsic key.
pub fn resolve_boot_intrinsic(
    eval: &mut Evaluator,
    key: &str,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let u = Value::UniversalSet;
    let nat = Value::Nature(Nature::Nature);
    let tr = Value::Nature(Nature::Trait);
    let lam = Value::Nature(Nature::Computation);
    let b = Value::Nature(Nature::Bool);
    let i = Value::Nature(Nature::Int);
    let ch = Value::Nature(Nature::Char);
    let set_c = eval
        .registry
        .set_trait
        .as_ref()
        .map(|t| Value::Trait(t.clone()))
        .unwrap_or_else(|| u.clone());

    let val = match key {
        "system.register" => native_fn(
            NativeId::SystemRegister,
            10,
            &[("key", Value::Nature(Nature::String)), ("value", u.clone())],
            &[],
        ),
        "values.same" => native_fn(
            NativeId::ValuesSame,
            11,
            &[("left", u.clone()), ("right", u.clone())],
            &[],
        ),
        "natures.nature_of" => native_fn(NativeId::NaturesNatureOf, 12, &[("v", u.clone())], &[]),
        "natures.mint_finite" => {
            native_fn(NativeId::NaturesMintFinite, 13, &[("count", i.clone())], &[])
        }
        "natures.is_struct_nature" => {
            native_fn(NativeId::NaturesIsStructNature, 14, &[("v", nat.clone())], &[])
        }
        "natures.construction_args" => native_fn(
            NativeId::NaturesConstructionArgs,
            15,
            &[("nature", nat.clone())],
            &[],
        ),
        "natures.construction_defaults" => native_fn(
            NativeId::NaturesConstructionDefaults,
            16,
            &[("nature", nat.clone())],
            &[],
        ),
        "natures.construct" => native_fn(
            NativeId::NaturesConstruct,
            17,
            &[("nature", nat.clone()), ("params", u.clone())],
            &[],
        ),
        "traits.make" => native_fn(NativeId::TraitsMake, 18, &[("factory", u.clone())], &[]),
        "traits.interface" => {
            native_fn(NativeId::TraitsInterface, 19, &[("trait", tr.clone())], &[])
        }
        "traits.implement" => native_fn(
            NativeId::TraitsImplement,
            20,
            &[("trait", tr.clone()), ("on", nat.clone()), ("impl", u.clone())],
            &[],
        ),
        "traits.seal" => native_fn(NativeId::TraitsSeal, 21, &[("trait", tr.clone())], &[]),
        "traits.implements" => native_fn(
            NativeId::TraitsImplements,
            22,
            &[("trait", tr.clone()), ("nature", nat.clone())],
            &[],
        ),
        "traits.implementation" => native_fn(
            NativeId::TraitsImplementation,
            23,
            &[("trait", tr.clone()), ("nature", nat.clone())],
            &[],
        ),
        "compute.invoke" => native_fn(
            NativeId::ComputeInvoke,
            24,
            &[("self", lam.clone()), ("params", u.clone())],
            &[],
        ),
        "compute.param_space" => {
            native_fn(NativeId::ComputeParamSpace, 25, &[("self", u.clone())], &[])
        }
        "compute.promise" => native_fn(NativeId::ComputePromise, 26, &[("cond", b.clone())], &[]),
        "compute.is_pure" => native_fn(NativeId::ComputeIsPure, 27, &[("v", u.clone())], &[]),
        "compute.is_terminating" => {
            native_fn(NativeId::ComputeIsTerminating, 28, &[("v", u.clone())], &[])
        }
        "compute.predicates" => {
            let pred_fn = native_fn(NativeId::ComputeIsPredicate, 29, &[("v", u.clone())], &[]);
            let Value::Computation(comp) = pred_fn else {
                unreachable!()
            };
            let _ = comp;
            // Construct `{ v | is_predicate(v) }` as a PredicateSet backed by ComputeIsPredicate.
            let shape = Rc::new(Shape {
                fields: shape_fields(&[("v", u.clone())]).fields.clone(),
                predicate: Some(Rc::new(Computation::Native {
                    id: NativeId::ComputeIsPredicate,
                    origin: OriginId::Builtin(29),
                    param_space: shape_fields(&[("v", u.clone())]),
                    param_defaults: Rc::new(Record::empty()),
                    captures: Vec::new(),
                })),
            });
            Value::PredicateSet(Rc::new(PredicateSet { shape }))
        }
        "compute.range_producers" => {
            let shape = Rc::new(Shape {
                fields: shape_fields(&[("v", u.clone())]).fields.clone(),
                predicate: Some(Rc::new(Computation::Native {
                    id: NativeId::ComputeIsRangeProducer,
                    origin: OriginId::Builtin(30),
                    param_space: shape_fields(&[("v", u.clone())]),
                    param_defaults: Rc::new(Record::empty()),
                    captures: Vec::new(),
                })),
            });
            Value::PredicateSet(Rc::new(PredicateSet { shape }))
        }
        "compute.lambda_param_space" => native_fn(
            NativeId::ComputeLambdaParamSpace,
            31,
            &[("self", lam.clone())],
            &[],
        ),
        "compute.lambda_param_defaults" => native_fn(
            NativeId::ComputeLambdaParamDefaults,
            32,
            &[("self", lam.clone())],
            &[],
        ),
        "compute.lambda_result_space" => native_fn(
            NativeId::ComputeLambdaResultSpace,
            33,
            &[("self", lam.clone()), ("params", set_c)],
            &[],
        ),
        "sets.natures_in_set" => {
            native_fn(NativeId::SetsNaturesInSet, 34, &[("s", u.clone())], &[])
        }
        "sets.enumerable" => native_fn(NativeId::SetsEnumerable, 35, &[("s", u.clone())], &[]),
        "sets.finite" => native_fn(NativeId::SetsFinite, 36, &[("s", u.clone())], &[]),
        "sets.coextensive" => native_fn(
            NativeId::SetsCoextensive,
            37,
            &[("left", u.clone()), ("right", u.clone())],
            &[],
        ),
        "sets.is_set" => native_fn(NativeId::SetsIsSet, 38, &[("v", u.clone())], &[]),
        "math.int_le" => native_fn(
            NativeId::MathIntLe,
            42,
            &[("left", i.clone()), ("right", i.clone())],
            &[],
        ),
        "math.char_le" => native_fn(
            NativeId::MathCharLe,
            43,
            &[("left", ch.clone()), ("right", ch)],
            &[],
        ),
        "math.int_add" => native_fn(
            NativeId::MathIntAdd,
            44,
            &[("self", i.clone()), ("rhs", i.clone())],
            &[],
        ),
        "math.int_sub" => native_fn(
            NativeId::MathIntSub,
            45,
            &[("self", i.clone()), ("rhs", i)],
            &[],
        ),
        "io.print" => native_fn(NativeId::IoPrint, 39, &[("v", u.clone())], &[]),
        "io.write" => native_fn(NativeId::IoWrite, 40, &[("v", u.clone())], &[]),
        "io.input" => native_fn(NativeId::IoInput, 41, &[], &[]),
        "testing.expect" => native_fn(NativeId::TestingExpect, 60, &[("cond", b)], &[]),
        "testing.expect_stdout" => native_fn(
            NativeId::TestingExpectStdout,
            61,
            &[("text", Value::Nature(Nature::String))],
            &[],
        ),
        "testing.expect_stderr" => native_fn(
            NativeId::TestingExpectStderr,
            62,
            &[("text", Value::Nature(Nature::String))],
            &[],
        ),
        "testing.expect_exit" => {
            let u8_set = eval
                .env
                .get("u8")
                .map(|binding| binding.value.clone())
                .unwrap_or_else(|| {
                    Value::RangeSet(Rc::new(RangeSet::two_bounded(
                        Value::Int(ChirpInt::from_i64(0)),
                        Value::Int(ChirpInt::from_i64(255)),
                        RangeKind::Closed,
                    )))
                });
            native_fn(NativeId::TestingExpectExit, 63, &[("code", u8_set)], &[])
        }
        "testing.expect_test_failure" => {
            native_fn(NativeId::TestingExpectTestFailure, 64, &[], &[])
        }
        "testing.inject_stdin" => native_fn(
            NativeId::TestingInjectStdin,
            65,
            &[("text", Value::Nature(Nature::String))],
            &[],
        ),
        other => {
            return Err(eval.trap_error(
                format!("unknown `__chirp_boot` intrinsic `{other}`"),
                span,
            ));
        }
    };
    Ok(val)
}

/// Executes `_import(key=..., format=...)`.
pub fn exec_import(
    eval: &mut Evaluator,
    key: &str,
    format: &str,
    span: Option<Span>,
) -> EvalResult {
    match format {
        "__chirp_boot" => {
            if !eval.in_boot_mode {
                return Err(eval.trap_error(
                    "`_import` with format `\"__chirp_boot\"` is restricted to bootstrap files",
                    span,
                ));
            }
            resolve_boot_intrinsic(eval, key, span).map(Completion::Value)
        }
        "chirp" => import_chirp_module(eval, key, span).map(Completion::Value),
        other => Err(eval.trap_error(format!("unsupported `_import` format `{other}`"), span)),
    }
}

fn resolve_module_path(eval: &Evaluator, key: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let mut push_dir = |dir: &PathBuf| {
        candidates.push(dir.join(key));
        if !key.ends_with(".chirp") {
            candidates.push(dir.join(format!("{key}.chirp")));
        }
    };

    if let Some(cur) = eval.current_dir.last() {
        push_dir(cur);
    }
    for sp in &eval.config.search_paths {
        push_dir(sp);
    }
    if let Ok(cwd) = std::env::current_dir() {
        push_dir(&cwd);
    }

    for cand in candidates {
        if cand.is_file() {
            if let Ok(canon) = fs::canonicalize(&cand) {
                return Some(canon);
            }
            return Some(cand);
        }
    }
    None
}

fn import_chirp_module(
    eval: &mut Evaluator,
    key: &str,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let Some(path) = resolve_module_path(eval, key) else {
        return Err(eval.trap_error(format!("could not locate Chirp module `{key}`"), span));
    };

    if let Some(cached) = eval.loaded_modules.get(&path) {
        return Ok(cached.clone());
    }
    if eval.loading_modules.contains(&path) {
        return Err(eval.trap_error(
            format!("cyclic module import detected for `{}`", path.display()),
            span,
        ));
    }

    let src = fs::read_to_string(&path).map_err(|e| {
        eval.trap_error(format!("failed to read module `{}`: {e}", path.display()), span)
    })?;

    let fid = eval
        .sources
        .add_file(path.display().to_string(), Some(path.clone()), &src);
    let tokens = lex(fid, &src)?;
    let mod_id = eval.alloc_module_id();
    let module = parse(mod_id, &tokens)?;

    eval.loading_modules.insert(path.clone());
    if let Some(parent) = path.parent() {
        eval.current_dir.push(parent.to_path_buf());
    }
    eval.env.push_frame();

    let eval_res = eval.eval_module(&module);
    let pubs = eval.env.current_module_pub_bindings();

    eval.env.pop_frame();
    if path.parent().is_some() {
        eval.current_dir.pop();
    }
    eval.loading_modules.remove(&path);

    let _ = eval_res?;

    let mut rec_map = BTreeMap::new();
    for (k, b) in pubs {
        rec_map.insert(k, b.value);
    }
    let mod_record = Value::Record(Rc::new(Record(rec_map)));
    eval.loaded_modules.insert(path, mod_record.clone());
    Ok(mod_record)
}

/// Handles `system.register(key=..., value=...)`.
pub fn exec_system_register(
    eval: &mut Evaluator,
    key: &str,
    value: Value,
    span: Option<Span>,
) -> EvalResult {
    match key {
        "traits.set" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.set` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            // Register `_Set` implementations for all built-in set natures BEFORE flipping
            // `registry.set_trait`, so interface evaluation still sees pre-bootstrap set natures.
            for nat in Nature::all_builtin_set_natures() {
                let iface = eval.resolve_interface(&tr, &nat, span)?;
                let belongs_fn = Value::Computation(Rc::new(Computation::Native {
                    id: NativeId::BuiltinSetBelongs,
                    origin: OriginId::Builtin(50),
                    param_space: shape_fields(&[
                        ("self", Value::Nature(nat.clone())),
                        ("v", Value::UniversalSet),
                    ]),
                    param_defaults: Rc::new(Record::empty()),
                    captures: Vec::new(),
                }));
                let belongs_range_fn = Value::Computation(Rc::new(Computation::Native {
                    id: NativeId::BuiltinSetBelongsRange,
                    origin: OriginId::Builtin(51),
                    param_space: shape_fields(&[
                        ("self", Value::Nature(nat.clone())),
                        ("candidates", Value::UniversalSet),
                    ]),
                    param_defaults: Rc::new(Record::empty()),
                    captures: Vec::new(),
                }));
                let mut members = BTreeMap::new();
                members.insert("belongs".to_string(), belongs_fn);
                members.insert("belongs_range".to_string(), belongs_range_fn);
                let sv = Value::StructValue(Rc::new(StructValue {
                    def: iface,
                    members,
                }));
                eval.implement_trait(&tr, &nat, sv, span)?;
            }
            eval.registry.set_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.callable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.callable` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.callable_trait = Some(tr);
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
        other => Err(eval.trap_error(
            format!("unknown `system.register` key `{other}`"),
            span,
        )),
    }
}

pub fn exec_mint_finite(eval: &mut Evaluator, count_val: &Value, span: Option<Span>) -> EvalResult {
    let Value::Int(ci) = count_val else {
        return Err(eval.trap_error(
            format!("`_mint_finite` expects an `int`, got {}", count_val.nature()),
            span,
        ));
    };
    let Some(count) = ci.to_usize_checked() else {
        return Err(eval.trap_error(
            format!("`_mint_finite` count {ci} must be a non-negative machine-sized integer"),
            span,
        ));
    };
    let (nat, vals) = eval.mint_finite(count);
    let def = eval.get_mint_finite_result_def();
    let mut members = BTreeMap::new();
    members.insert("nature".to_string(), Value::Nature(Nature::Finite(nat)));
    members.insert("values".to_string(), Value::List(Rc::from(vals)));
    Ok(Completion::Value(Value::StructValue(Rc::new(StructValue {
        def,
        members,
    }))))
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

pub fn exec_param_space(
    eval: &mut Evaluator,
    rec: &Record,
    span: Option<Span>,
) -> EvalResult {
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
        Value::Computation(c) => Ok(Completion::Value(Value::Shape(c.param_space().clone()))),
        Value::Nature(n) => Ok(Completion::Value(Value::Shape(Rc::new(
            call::construction_args_shape(n),
        )))),
        other => Err(eval.trap_error(
            format!("value of nature {} has no callable parameter space", other.nature()),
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
    Ok(Completion::Value(Value::String(ChirpString::from_str(&line))))
}

#[allow(dead_code)]
fn _unused_same_check(a: &Value, b: &Value) -> bool {
    same(a, b)
}
