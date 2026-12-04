use std::cell::RefCell;
use std::rc::Rc;

use chirp::eval::Completion;
use chirp::ir::{IrStore, IrVm, Lowerer, RegistryMode, SpecializationKey};
use chirp::model::{same, Value};
use chirp::syntax::{lex, parse};
use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};

fn make_engine() -> Engine {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    Engine::new(EngineConfig::default(), io).expect("boot engine")
}

fn run_ir_module(engine: &mut Engine, src: &str) -> Result<Completion, chirp::Trap> {
    run_ir_module_with(engine, src, false)
}

fn run_ir_module_with(
    engine: &mut Engine,
    src: &str,
    refine: bool,
) -> Result<Completion, chirp::Trap> {
    let file = engine.evaluator.sources.add_file("<ir-test>", None, src);
    let tokens = lex(file, src).expect("lex");
    let mod_id = engine.evaluator.alloc_module_id();
    let module = parse(mod_id, &tokens).expect("parse");

    let mut store = IrStore::new();
    let tid = Lowerer::lower_module(&mut store, "test_mod", &module).expect("lower module");
    let key = SpecializationKey {
        template: tid,
        capture_constraints: Vec::new(),
        arg_constraints: Vec::new(),
        registry_mode: RegistryMode::Open {
            revision: engine.evaluator.registry.revision(),
        },
    };
    let iid = store.materialize(key);
    if refine {
        chirp::ir::refine_instance(&mut store, &mut engine.evaluator, iid);
    }
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    vm.exec_instance(iid, &[], &[])
        .map_err(|sig| engine.evaluator.finish_trap(sig))
}

fn assert_ir_value(body: &str, expected: &str) {
    let wrapped = format!("let entry() => do {{ {body} }};");

    let mut unrefined_engine = make_engine();
    unrefined_engine
        .eval_source("<unrefined-stage>", &wrapped)
        .unwrap_or_else(|t| panic!("stage failed on:\n{wrapped}\ntrap: {t}"));
    let entry_val = unrefined_engine
        .evaluator
        .env
        .get("entry")
        .unwrap()
        .value
        .clone();
    let Value::Computation(comp) = &entry_val else {
        panic!("expected computation");
    };
    let cap_vals: Vec<Value> = match comp.as_ref() {
        chirp::model::Computation::UserLambda { captures, .. } => {
            captures.iter().map(|(_, v)| v.clone()).collect()
        }
        _ => Vec::new(),
    };
    let cap_constraints: Vec<Value> = cap_vals
        .iter()
        .map(|v| Value::EnumeratedSet(Rc::new(chirp::model::EnumeratedSet(vec![v.clone()]))))
        .collect();

    let mut unrefined_store = IrStore::new();
    let tid = Lowerer::lower_user_lambda(&mut unrefined_store, "entry", comp).expect("lower entry");
    let iid = unrefined_store.materialize(SpecializationKey {
        template: tid,
        capture_constraints: cap_constraints,
        arg_constraints: Vec::new(),
        registry_mode: RegistryMode::Open {
            revision: unrefined_engine.evaluator.registry.revision(),
        },
    });
    let mut vm_unrefined = IrVm::new(&unrefined_store, &mut unrefined_engine.evaluator);
    let unrefined_val = vm_unrefined
        .exec_instance(iid, &cap_vals, &[])
        .unwrap_or_else(|sig| {
            panic!(
                "unrefined IR VM failed: {}",
                unrefined_engine.evaluator.finish_trap(sig)
            )
        });

    let mut refined_engine = make_engine();
    refined_engine
        .eval_source("<refined-stage>", &wrapped)
        .expect("refined stage");
    let refined_entry = refined_engine
        .evaluator
        .env
        .get("entry")
        .unwrap()
        .value
        .clone();
    let mut refined_store = IrStore::new();
    let refined_iid = chirp::ir::refine_open(
        &mut refined_store,
        &mut refined_engine.evaluator,
        "entry",
        &refined_entry,
        None,
    )
    .expect("refine_open entry");
    let mut vm_refined = IrVm::new(&refined_store, &mut refined_engine.evaluator);
    let refined_val = vm_refined
        .exec_instance(refined_iid, &[], &[])
        .unwrap_or_else(|sig| {
            panic!(
                "refined IR VM failed: {}",
                refined_engine.evaluator.finish_trap(sig)
            )
        });

    let to_opt_str = |c: Completion| match c {
        Completion::Value(v) => Some(v.to_string()),
        Completion::NoValue => None,
    };
    let unr_s = to_opt_str(unrefined_val);
    let ref_s = to_opt_str(refined_val);
    assert_eq!(unr_s.as_deref(), Some(expected), "expected {expected}");
    assert_eq!(
        unr_s, ref_s,
        "unrefined vs refined IR mismatch for:\n{body}"
    );
}

fn assert_ir_trap(src: &str, expected_kind: TrapKind) {
    let mut unrefined_engine = make_engine();
    let unr_err = run_ir_module_with(&mut unrefined_engine, src, false)
        .expect_err("expected unrefined IR module trap");
    assert_eq!(unr_err.kind, expected_kind);

    let mut refined_engine = make_engine();
    let ref_err = run_ir_module_with(&mut refined_engine, src, true)
        .expect_err("expected refined IR module trap");
    assert_eq!(ref_err.kind, expected_kind);
}

#[test]
fn ir_arithmetic_and_bindings() {
    assert_ir_value(
        r#"
        let a: int = 10;
        let mut b: u8 = 5;
        b += 20;
        b *= 2;
        a + b - 3
        "#,
        "57",
    );
}

#[test]
fn ir_while_loop_and_control_flow() {
    assert_ir_value(
        r#"
        let mut i: u8 = 0;
        let mut sum: int = 0;
        while (i < 10) {
            i += 1;
            if (i % 2 == 0) {
                continue;
            }
            sum += i;
        }
        sum
        "#,
        "25",
    );
}

#[test]
fn ir_labeled_do_and_nested_loops() {
    assert_ir_value(
        r#"
        let found = do #search : int {
            let mut i: int = 1;
            while #outer (i <= 5) {
                let mut j: int = 1;
                while (j <= 5) {
                    if (i * j == 12) {
                        break #search (i * 10 + j);
                    }
                    j += 1;
                }
                i += 1;
            }
            0
        };
        found
        "#,
        "34",
    );
}

#[test]
fn ir_match_and_short_circuit() {
    assert_ir_value(
        r#"
        let x: int = 7;
        let label = match (x) {
            {0} => "zero",
            1..=5 => "small",
            >5 => if (x < 10 && x != 6) { "mid" } else { "big" },
            _any => "other",
        };
        label
        "#,
        "mid",
    );
}

#[test]
fn ir_records_destructuring_and_pipes() {
    assert_ir_value(
        r#"
        let rec = { x = 3, y = 4 };
        let rec2 = { ...rec, x = 10 };
        let { x, y = mut b: int } = rec2;
        b += x;
        let double = fn(pos n: int): int => n * 2;
        b |> double
        "#,
        "28",
    );
}

#[test]
fn staged_function_call() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage>",
            r#"
            let sum_to(pos n: u8): int {
                let mut i: int = 0;
                let mut acc: int = 0;
                while (i < n) {
                    i += 1;
                    acc += i;
                }
                acc
            }
            "#,
        )
        .expect("stage");

    let sum_to_val = engine.evaluator.env.get("sum_to").unwrap().value.clone();
    let Value::Computation(comp) = sum_to_val else {
        panic!("expected computation");
    };
    let cap_vals: Vec<Value> = match comp.as_ref() {
        chirp::model::Computation::UserLambda { captures, .. } => {
            captures.iter().map(|(_, v)| v.clone()).collect()
        }
        _ => Vec::new(),
    };
    let cap_constraints: Vec<Value> = cap_vals
        .iter()
        .map(|v| Value::EnumeratedSet(Rc::new(chirp::model::EnumeratedSet(vec![v.clone()]))))
        .collect();

    let mut store = IrStore::new();
    let tid = Lowerer::lower_user_lambda(&mut store, "sum_to", &comp).expect("lower");
    let key = SpecializationKey {
        template: tid,
        capture_constraints: cap_constraints,
        arg_constraints: vec![engine.evaluator.env.get("u8").unwrap().value.clone()],
        registry_mode: RegistryMode::Open {
            revision: engine.evaluator.registry.revision(),
        },
    };
    let iid = store.materialize(key);

    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let res = vm
        .exec_instance(
            iid,
            &cap_vals,
            &[Value::Int(chirp::model::ChirpInt::from_i64(10))],
        )
        .expect("exec");
    let Completion::Value(v) = res else {
        panic!("expected value");
    };
    assert!(same(&v, &Value::Int(chirp::model::ChirpInt::from_i64(55))));
}

#[test]
fn ir_traps_error_and_panic() {
    // Constraint violation -> Error
    assert_ir_trap(
        r#"
        let mut x: u8 = 250;
        x += 10;
        x;
        "#,
        TrapKind::Error,
    );

    // Division by zero -> Error
    assert_ir_trap("10 / 0;", TrapKind::Error);

    // Non-exhaustive match -> Error
    assert_ir_trap(
        r#"
        match (5) {
            {0} => 1,
            {1} => 2,
        };
        "#,
        TrapKind::Error,
    );

    // Failed _promise -> Panic
    assert_ir_trap(
        r#"
        _promise(1 == 2);
        0;
        "#,
        TrapKind::Panic,
    );
}

#[test]
fn refine_loop_header_widening_proof_floor() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage>",
            r#"
            let safe_count(): u8 {
                let mut n: u8 = 0;
                while (n < 255) {
                    n += 1;
                }
                return n;
            }
            let unsafe_count(pos flag: bool): u8 {
                let mut n: u8 = 0;
                while (flag) {
                    n += 1;
                }
                return n;
            }
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();
    let safe_fn = engine
        .evaluator
        .env
        .get("safe_count")
        .unwrap()
        .value
        .clone();
    let safe_report = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "safe_count",
        &safe_fn,
        None,
    )
    .expect("compile safe_count");
    assert!(
        safe_report.is_error_free(),
        "safe_count should be proved error-free, got violations: {:?}\n{}",
        safe_report.violations,
        chirp::ir::dump_instance(store.instance(safe_report.entry))
    );

    // Execute refined `safe_count` on IR VM and verify zero guards executed!
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let res = vm.exec_instance(safe_report.entry, &[], &[]).expect("exec");
    let Completion::Value(v) = res else {
        panic!("expected value");
    };
    assert!(same(&v, &Value::Int(chirp::model::ChirpInt::from_i64(255))));
    assert_eq!(
        vm.stats.guards_executed, 0,
        "all guards in safe_count should have been eliminated"
    );

    let unsafe_fn = engine
        .evaluator
        .env
        .get("unsafe_count")
        .unwrap()
        .value
        .clone();
    let unsafe_report = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "unsafe_count",
        &unsafe_fn,
        None,
    )
    .expect("compile unsafe_count");
    assert!(
        !unsafe_report.is_error_free(),
        "unsafe_count MUST be rejected by Static Chirp"
    );
    assert!(
        unsafe_report.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UndischargedGuard("GuardBelongs")
        )),
        "expected UndischargedGuard(GuardBelongs), got {:?}",
        unsafe_report.violations
    );
}

#[test]
fn refine_match_exhaustiveness_and_enum_labels() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage>",
            r#"
            let Color = enum { red, green, blue };
            let color_code(pos c: Color): int => match (c) {
                .red => 1,
                .green => 2,
                .blue => 3,
            };
            let color_incomplete(pos c: Color): int => match (c) {
                .red => 1,
                .green => 2,
            };
            let sign_int(pos n: int): string => match (n) {
                <0 => "neg",
                {0} => "zero",
                >0 => "pos",
            };
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();

    let color_code = engine
        .evaluator
        .env
        .get("color_code")
        .unwrap()
        .value
        .clone();
    let r1 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "color_code",
        &color_code,
        None,
    )
    .expect("compile color_code");
    assert!(
        r1.is_error_free(),
        "exhaustive enum match should be error-free: {:?}\n{}",
        r1.violations,
        chirp::ir::dump_instance(store.instance(r1.entry))
    );

    let color_inc = engine
        .evaluator
        .env
        .get("color_incomplete")
        .unwrap()
        .value
        .clone();
    let r2 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "color_incomplete",
        &color_inc,
        None,
    )
    .expect("compile color_incomplete");
    assert!(
        !r2.is_error_free(),
        "incomplete enum match MUST be rejected"
    );
    assert!(r2
        .violations
        .iter()
        .any(|v| matches!(v.kind, chirp::ir::StaticViolationKind::ProvableTrapError(_))));

    let sign_int = engine.evaluator.env.get("sign_int").unwrap().value.clone();
    let r3 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "sign_int",
        &sign_int,
        None,
    )
    .expect("compile sign_int");
    assert!(
        r3.is_error_free(),
        "exhaustive int match should be error-free: {:?}\n{}",
        r3.violations,
        chirp::ir::dump_instance(store.instance(r3.entry))
    );
}

#[test]
fn refine_division_guard_and_promises() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage>",
            r#"
            let safe_div(pos a: int, pos b: int): int {
                if (b != 0) {
                    return a / b;
                }
                return 0;
            }
            let promised_div(pos a: int, pos b: int): int {
                _promise(b > 0);
                return a / b;
            }
            let bad_div(pos a: int): int => a / 0;
            let bad_promise(pos a: int): int {
                _promise(false);
                return a;
            }
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();

    let safe_div = engine.evaluator.env.get("safe_div").unwrap().value.clone();
    let r_safe = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "safe_div",
        &safe_div,
        None,
    )
    .expect("compile safe_div");
    assert!(
        r_safe.is_error_free(),
        "safe_div should be error-free: {:?}\n{}",
        r_safe.violations,
        chirp::ir::dump_instance(store.instance(r_safe.entry))
    );

    let promised_div = engine
        .evaluator
        .env
        .get("promised_div")
        .unwrap()
        .value
        .clone();
    let r_prom = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "promised_div",
        &promised_div,
        None,
    )
    .expect("compile promised_div");
    assert!(
        r_prom.is_error_free(),
        "promised_div should be error-free (retained runtime _promise is allowed): {:?}\n{}",
        r_prom.violations,
        chirp::ir::dump_instance(store.instance(r_prom.entry))
    );
    assert_eq!(store.instance(r_prom.entry).summary.remaining_promises, 1);

    let bad_div = engine.evaluator.env.get("bad_div").unwrap().value.clone();
    let r_bad =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "bad_div", &bad_div, None)
            .expect("compile bad_div");
    assert!(!r_bad.is_error_free(), "div by zero must fail Static Chirp");

    let bad_prom = engine
        .evaluator
        .env
        .get("bad_promise")
        .unwrap()
        .value
        .clone();
    let r_bp = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "bad_promise",
        &bad_prom,
        None,
    )
    .expect("compile bad_promise");
    assert!(
        !r_bp.is_error_free(),
        "provably false _promise(false) must fail Static Chirp"
    );
}

#[test]
fn specialize_polymorphic_multi_materialization_and_widening() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage>",
            r#"
            let id(pos x) => x;
            let use_poly(pos n: int, pos s: string): int {
                let a: int = id(n);
                let b: string = id(s);
                return a + 1;
            }
            let bump(pos n: int): int => n + 1;
            let call_many(): int {
                let a = bump(0);
                let b = bump(1);
                let c = bump(2);
                let d = bump(3);
                let e = bump(4);
                let f = bump(5);
                return a + b + c + d + e + f;
            }
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();
    let use_poly = engine.evaluator.env.get("use_poly").unwrap().value.clone();
    let report = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "use_poly",
        &use_poly,
        None,
    )
    .expect("compile use_poly");
    assert!(
        report.is_error_free(),
        "polymorphic use_poly should be proved error-free via multi-materialization: {:?}\n{}",
        report.violations,
        chirp::ir::dump_instance(store.instance(report.entry))
    );

    // Check that `id` was materialized into 2 distinct Instances (int and string) from 1 Template!
    let id_val = engine.evaluator.env.get("id").unwrap().value.clone();
    let Value::Computation(id_comp) = id_val else {
        panic!();
    };
    let id_tid = store
        .staged_template_by_origin(id_comp.origin())
        .expect("id template");
    assert_eq!(
        store.instances_of(id_tid).len(),
        2,
        "expected 2 specialized instances of polymorphic `id` (int and string)"
    );

    // Verify budget widening prevents unbounded specialization on `bump(0)..bump(5)`.
    let call_many = engine.evaluator.env.get("call_many").unwrap().value.clone();
    let r_many = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "call_many",
        &call_many,
        None,
    )
    .expect("compile call_many");
    assert!(r_many.is_error_free());
    let bump_val = engine.evaluator.env.get("bump").unwrap().value.clone();
    let Value::Computation(bump_comp) = bump_val else {
        panic!();
    };
    let bump_tid = store
        .staged_template_by_origin(bump_comp.origin())
        .expect("bump template");
    assert!(
        store.instances_of(bump_tid).len() <= store.max_instances_per_template + 1,
        "widening should cap instances of `bump`, got {}",
        store.instances_of(bump_tid).len()
    );
}

#[test]
fn specialize_recursion_and_snapshot_staging_independence() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage-1>",
            r#"
            let rec = mutual {
                sum: (pos n: u8) -> int = fn(pos n: u8): int {
                    if (n == 0) {
                        return 0;
                    }
                    return n + sum(n - 1);
                },
            };
            let Tag = trait(Self) {
                tag: (pos self: Self) -> string,
            };
            impl Tag for int {
                tag(pos self: int): string => "int",
            }
            let tag_int(pos x: int): string => x |> Tag.tag;
            let tag_str(pos s: string): string => s |> Tag.tag;
            "#,
        )
        .expect("stage 1");

    let mut store = IrStore::new();

    // 1. Recursive function compiles cleanly and executes on IR VM!
    let rec_mod = engine.evaluator.env.get("rec").unwrap().value.clone();
    let Value::Record(rec_map) = rec_mod else {
        panic!("expected record");
    };
    let sum_fn = rec_map.0.get("sum").unwrap().clone();
    let r_sum =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "rec.sum", &sum_fn, None)
            .expect("compile rec.sum");
    assert!(
        r_sum.is_error_free(),
        "recursive sum should be proved error-free: {:?}\n{}",
        r_sum.violations,
        chirp::ir::dump_instance(store.instance(r_sum.entry))
    );
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm
        .exec_instance(
            r_sum.entry,
            &[],
            &[Value::Int(chirp::model::ChirpInt::from_i64(10))],
        )
        .expect("exec rec.sum");
    let Completion::Value(v) = out else {
        panic!("expected value");
    };
    assert!(same(&v, &Value::Int(chirp::model::ChirpInt::from_i64(55))));
    assert!(
        vm.stats.direct_calls >= 10,
        "recursive calls should be DirectCall"
    );

    // 2. Snapshot 1: `Tag` implemented for `int` only -> `tag_int` succeeds, `tag_str` fails.
    let tag_int = engine.evaluator.env.get("tag_int").unwrap().value.clone();
    let r_ti =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "tag_int", &tag_int, None)
            .expect("compile tag_int");
    assert!(
        r_ti.is_error_free(),
        "tag_int should be devirtualized & error-free: {:?}",
        r_ti.violations
    );

    let tag_str = engine.evaluator.env.get("tag_str").unwrap().value.clone();
    let r_ts_before = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "tag_str_before",
        &tag_str,
        None,
    )
    .expect("compile tag_str before impl");
    assert!(
        !r_ts_before.is_error_free(),
        "tag_str must fail before `impl Tag for string`"
    );

    // 3. Live staging environment MUST still be open after snapshot compilations!
    assert!(
        !engine.evaluator.registry.is_frozen(),
        "live staging registry must remain open after compile_snapshot"
    );

    // Stage additional `impl Tag for string` in the SAME live engine!
    engine
        .eval_source(
            "<stage-2>",
            r#"
            impl Tag for string {
                tag(pos self: string): string => "str",
            }
            "#,
        )
        .expect("stage 2");

    // Snapshot 2 (using a fresh store for snapshot 2): now `tag_str` succeeds!
    let mut store2 = IrStore::new();
    let r_ts_after = chirp::ir::compile_snapshot(
        &mut store2,
        &mut engine.evaluator,
        "tag_str_after",
        &tag_str,
        None,
    )
    .expect("compile tag_str after impl");
    assert!(
        r_ts_after.is_error_free(),
        "tag_str should succeed after staging `impl Tag for string`: {:?}",
        r_ts_after.violations
    );
}

#[test]
fn refined_ir_eliminates_guards_and_inlines_helper() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<bench>",
            r#"
            let step(pos x: int): int => (x * 3 + 1) % 97;
            let bench_loop(pos n: int): int {
                let mut i: int = 0;
                let mut acc: int = 1;
                while (i < n) {
                    acc = step(acc);
                    i += 1;
                }
                return acc;
            }
            "#,
        )
        .expect("stage bench");

    let n_val = Value::Int(chirp::model::ChirpInt::from_i64(5_000));
    let bench_fn = engine
        .evaluator
        .env
        .get("bench_loop")
        .unwrap()
        .value
        .clone();

    // 1. Unrefined IR VM
    let mut unrefined_store = IrStore::new();
    let Value::Computation(comp) = &bench_fn else {
        panic!();
    };
    let tid = Lowerer::lower_user_lambda(&mut unrefined_store, "bench_loop", comp).expect("lower");
    let cap_vals: Vec<Value> = match comp.as_ref() {
        chirp::model::Computation::UserLambda { captures, .. } => {
            captures.iter().map(|(_, v)| v.clone()).collect()
        }
        _ => Vec::new(),
    };
    let cap_cs: Vec<Value> = cap_vals
        .iter()
        .map(|v| Value::EnumeratedSet(Rc::new(chirp::model::EnumeratedSet(vec![v.clone()]))))
        .collect();
    let unrefined_iid = unrefined_store.materialize(SpecializationKey {
        template: tid,
        capture_constraints: cap_cs,
        arg_constraints: vec![Value::Nature(chirp::model::Nature::Int)],
        registry_mode: RegistryMode::Open {
            revision: engine.evaluator.registry.revision(),
        },
    });

    let mut vm_unrefined = IrVm::new(&unrefined_store, &mut engine.evaluator);
    let ir_unrefined_res = vm_unrefined
        .exec_instance(unrefined_iid, &cap_vals, std::slice::from_ref(&n_val))
        .expect("unrefined IR bench");
    let unrefined_stats = vm_unrefined.stats.clone();

    // 2. Refined IR VM (with guard elimination + devirtualization + inlining!)
    let mut refined_store = IrStore::new();
    let report = chirp::ir::compile_snapshot(
        &mut refined_store,
        &mut engine.evaluator,
        "bench_loop",
        &bench_fn,
        None,
    )
    .expect("compile bench_loop");
    assert!(report.is_error_free(), "bench_loop should be error-free");

    let mut vm_refined = IrVm::new(&refined_store, &mut engine.evaluator);
    let ir_refined_res = vm_refined
        .exec_instance(report.entry, &[], &[n_val])
        .expect("refined IR bench");
    let refined_stats = vm_refined.stats.clone();

    // Verify both produce the exact same result!
    let extract = |c: Completion| match c {
        Completion::Value(v) => v,
        Completion::NoValue => panic!("expected value"),
    };
    let v_unr = extract(ir_unrefined_res);
    let v_ref = extract(ir_refined_res);
    assert!(same(&v_unr, &v_ref));

    // Verify refinement eliminated all guards and inlined `step`!
    assert_eq!(refined_stats.guards_executed, 0);
    assert_eq!(refined_stats.dynamic_calls, 0);
    assert!(unrefined_stats.guards_executed > 20_000);
}

#[test]
fn ir_for_loops_break_continue_and_shadowing() {
    assert_ir_value(
        r#"
        let mut total: int = 0;
        for (i ∈ 1..=10) {
            if (i % 2 == 0) { continue; }
            total += i;
        }
        let mut prod: int = 1;
        for #outer (x in [2, 3, 5, 7]) {
            for (y ∈ 1..=3) {
                if (x == 5) { break #outer; }
                if (y == 2) { continue #outer; }
                prod *= x;
            }
        }
        // Loop variable shadowing an outer mut variable of the same name.
        let mut i: int = 100;
        for (i ∈ 1..=3) {
            total += i;
        }
        total * 1000 + prod * 10 + (i - 100)
        "#,
        "31060",
    );
    assert_ir_trap(
        r#"
        for (x ∈ [1, 2, 3]) {
            let y = x;
        }
        "#,
        TrapKind::Error,
    );
}

#[test]
fn ir_indexed_and_struct_path_assignment() {
    assert_ir_value(
        r#"
        let Span = struct {
            pos lo: int = 0,
            pos hi: int,
            | lo <= hi
        };
        let mut arr: _seq_of(int) = [10, 20, 30];
        arr[1] += 5;
        let mut nested: has { items: _seq_of(has { s: Span }) } = {
            items = [{ s = Span(1, 5) }, { s = Span(2, 8) }]
        };
        nested.items[0].s.hi += 10;
        arr[1] + nested.items[0].s.hi + nested.items[1].s.lo
        "#,
        "42",
    );
    // Out-of-bounds indexed path assignment must trap with Error.
    assert_ir_trap(
        r#"
        let mut arr: _seq_of(int) = [1, 2];
        arr[5] = 99;
        "#,
        TrapKind::Error,
    );
    // Struct path assignment violating invariant must trap with Error.
    assert_ir_trap(
        r#"
        let Span = struct { pos lo: int, pos hi: int | lo <= hi };
        let mut s: Span = Span(1, 5);
        s.lo = 10;
        "#,
        TrapKind::Error,
    );
}

#[test]
fn ir_spread_calls() {
    assert_ir_value(
        r#"
        let Span = struct { pos lo: int = 0, pos hi: int | lo <= hi };
        let add(a: int, b: int, c: int = 0): int => a + b + c;
        let base = { a = 10, b = 20 };
        let r1 = add(...base, c = 5);
        let s1 = Span(1, 4);
        let s2 = Span(...s1, hi = 9);
        r1 + s2.lo + s2.hi
        "#,
        "45",
    );
    assert_ir_trap(
        r#"
        let f(a: int) => a;
        f(...42);
        "#,
        TrapKind::Error,
    );
}

#[test]
fn ir_defs_enum_struct_trait_impl_shapes_predicates() {
    assert_ir_value(
        r#"
        let Color = enum { red, green, blue };
        let warm = Color \ .blue;
        let is_warm = Color.red ∈ warm && Color.blue ∉ warm;

        let Pair = has [int, string];
        let pair_ok = [1, "ok"] ∈ Pair;

        let PosRec = has { x: int, y: int | x + y > 0 };
        let rec_ok = { x = 3, y = -1 } ∈ PosRec;

        let factor = 3;
        let mults = { n: int | n % factor == 0 };
        let pred_ok = 9 ∈ mults && 10 ∉ mults;

        let Box = struct { pos v: int = 1 | v >= 0 };
        let b = Box(41);

        let Score = trait(Self) {
            score: (pos self: Self) -> int,
        };
        impl Score for Box {
            score(pos self: Box): int => self.v + 1,
        }
        let sc = b |> Score.score;

        if (is_warm && pair_ok && rec_ok && pred_ok) { sc } else { 0 }
        "#,
        "42",
    );
}

#[test]
fn ir_param_space_signatures_and_predicated_dependent_lambdas() {
    assert_ir_value(
        r#"
        let Ordered = (pos a: int, pos b: int | a <= b);
        let BinaryInt = (pos a: int, pos b: int);
        let Sig = BinaryInt -> int;
        let ProcSig = fn((pos x: int));
        let add = fn(pos a: int, pos b: int): int => a + b;
        let diff = fn(pos a: int, pos b: int | a <= b): int => b - a;
        let keep = fn(T: _nature, x | x ∈ T): T => x;
        let noop = fn(pos x: int) { let y = x; };

        let ok0 = Ordered ∈ _param_space;
        let ok1 = add ∈ Sig;
        let ok2 = noop ∈ ProcSig;
        let v1 = diff(3, 10);
        let v2 = keep(T = int, x = 35);
        if (ok0 && ok1 && ok2) { v1 + v2 } else { 0 }
        "#,
        "42",
    );
    // Lambda parameter predicate violation must trap with Error.
    assert_ir_trap(
        r#"
        let diff = fn(pos a: int, pos b: int | a <= b): int => b - a;
        diff(10, 3);
        "#,
        TrapKind::Error,
    );
    // Dependent result constraint violation must trap with Error.
    assert_ir_trap(
        r#"
        let bad = fn(T: _nature, x: int): T => x;
        bad(T = string, x = 5);
        "#,
        TrapKind::Error,
    );
}

#[test]
fn ir_mutual_recursion_and_dead_code_traps() {
    assert_ir_value(
        r#"
        let offset = 2;
        let calc = mutual {
            Add = struct { left: Expr, right: Expr },
            Expr = int ∪ Add,
            eval: (pos e: Expr) -> int = fn(pos e: Expr) => match (e) {
                int => e,
                Add => eval(e.left) + eval(e.right) + offset,
            },
        };
        // Dead-code invalid assignment should lower cleanly and never trap.
        if (false) {
            let immut = 1;
            immut = 2;
        }
        let tree = calc.Add(left = 10, right = calc.Add(left = 13, right = 15));
        calc.eval(tree)
        "#,
        "42",
    );
}

#[test]
fn refine_newly_lowered_ops_equivalence() {
    let src = r#"
        let run(pos limit: u8): int {
            let Color = enum { red, green, blue };
            let mut arr: _seq_of(int) = [0, 1, 2];
            let mut acc: int = 0;
            for (i ∈ 1..=limit) {
                arr[0] += i;
                acc += i;
            }
            if (Color.red ∈ Color) { acc + arr[0] } else { 0 }
        }
    "#;
    let mut engine = make_engine();
    engine.eval_source("<refine-new-ops>", src).expect("stage");
    let run_fn = engine.evaluator.env.get("run").unwrap().value.clone();
    let arg = Value::Int(chirp::model::ChirpInt::from_i64(5));

    let unrefined_res = chirp::eval::call::call_callable(
        &mut engine.evaluator,
        &run_fn,
        chirp::eval::call::ResolvedCallArgs::Positional {
            unnamed: vec![arg.clone()],
            named: std::collections::BTreeMap::new(),
        },
        None,
    )
    .expect("unrefined run");

    let mut store = IrStore::new();
    let iid = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "run", &run_fn, None)
        .expect("refine_open");
    let _dumped = chirp::ir::dump_instance(store.instance(iid));
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let ir_res = vm.exec_instance(iid, &[], &[arg]).expect("ir run");

    match (unrefined_res, ir_res) {
        (Completion::Value(a), Completion::Value(b)) => {
            assert!(same(&a, &b), "Unrefined IR ({a}) != Refined IR ({b})");
            assert_eq!(a.to_string(), "30");
        }
        other => panic!("unexpected completion pair: {other:?}"),
    }
}

#[test]
fn lower_all_repo_chirp_files() {
    fn collect_chirp_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_chirp_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("chirp") {
                out.push(path);
            }
        }
    }

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for subdir in ["lib", "examples", "scripts", "tests"] {
        collect_chirp_files(&root.join(subdir), &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "expected to find .chirp files in repo");

    let mut lowered_count = 0usize;
    let mut parse_skipped = 0usize;
    let mut failures = Vec::new();

    for path in &files {
        let src = std::fs::read_to_string(path).expect("read .chirp file");
        let mut sources = chirp::diag::SourceMap::new();
        let file_id = sources.add_file(path.display().to_string(), Some(path.clone()), &src);
        let Ok(tokens) = lex(file_id, &src) else {
            parse_skipped += 1;
            continue;
        };
        let Ok(module) = parse(chirp::syntax::ModuleId(0), &tokens) else {
            parse_skipped += 1;
            continue;
        };
        let mut store = IrStore::new();
        match Lowerer::lower_module(&mut store, path.display().to_string(), &module) {
            Ok(_tid) => {
                // Also verify pretty-printing works on every lowered template.
                for t in &store.templates {
                    let _ = chirp::ir::dump_template(t);
                }
                lowered_count += 1;
            }
            Err(err) => {
                failures.push(format!("{}: {}", path.display(), err));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "IR lowering failed on {} repo file(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        lowered_count > 100,
        "expected >100 lowered repo .chirp files, got {lowered_count} (parse_skipped={parse_skipped})"
    );
}

fn eval_source_ok(src: &str) {
    let mut engine = make_engine();
    let _ = engine
        .eval_source("<sec1-test>", src)
        .unwrap_or_else(|t| panic!("expected success on:\n{src}\ngot trap: {t}"));
}

fn eval_source_err(src: &str) -> chirp::Trap {
    let mut engine = make_engine();
    engine
        .eval_source("<sec1-test>", src)
        .expect_err(&format!("expected trap on:\n{src}"))
}

#[test]
fn sec1_do_block_tail_none_yields_novalue_and_constrained_traps() {
    let mut engine = make_engine();
    let res = run_ir_module(&mut engine, "do { 1 + 2; }").expect("unconstrained do");
    assert!(matches!(res, Completion::NoValue), "got {res:?}");

    let err = eval_source_err("let x = do : int { 1; };");
    assert_eq!(err.kind, TrapKind::Error);
}

#[test]
fn sec1_do_block_bare_break_in_constrained_and_valued_do() {
    let err = eval_source_err("let x = do #lbl : int { if (true) { break #lbl; } 42 };");
    assert_eq!(err.kind, TrapKind::Error);

    // Unconstrained do with a valued break and a bare break: bare break yields NoValue, not `false`.
    let err2 = eval_source_err("let x = do #lbl { if (true) { break #lbl; } break #lbl 42; };");
    assert_eq!(err2.kind, TrapKind::Error);
    assert!(
        err2.message.contains("without yielding a value"),
        "unexpected error: {}",
        err2.message
    );

    // Statement-context unconstrained do with bare break and valued break succeeds.
    eval_source_ok("do #lbl { if (true) { break #lbl; } break #lbl 42; };");
}

#[test]
fn sec1_break_continue_from_shadowing_scope_preserves_outer_mut() {
    let mut engine = make_engine();
    let res = run_ir_module(
        &mut engine,
        r#"
        let mut x: int = 10;
        do #out {
            let mut x: string = "inner";
            x = "updated";
            break #out;
        };
        x;
        "#,
    )
    .expect("do break from shadowing scope");
    assert!(
        matches!(res, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(10))
    );

    let mut engine2 = make_engine();
    let res2 = run_ir_module(
        &mut engine2,
        r#"
        let mut x: int = 10;
        let mut i: int = 0;
        while (i < 2) {
            i += 1;
            let mut x: string = "inner";
            x = "updated";
            continue;
        }
        x;
        "#,
    )
    .expect("while continue from shadowing scope");
    assert!(
        matches!(res2, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(10))
    );
}

#[test]
fn sec1_short_circuit_mut_updates_and_non_local_exit_stability() {
    let mut engine = make_engine();
    let res = run_ir_module(
        &mut engine,
        r#"
        let mut x: int = 0;
        let a = false && (do { x = 10; true });
        let b = true || (do { x = 20; true });
        let c = true && (do { x = 30; true });
        let d = false || (do { x = 40; true });
        x;
        "#,
    )
    .expect("short circuit mut updates");
    assert!(
        matches!(res, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(40))
    );

    // Non-local return/break inside && / || must not leak stability frames.
    eval_source_ok(
        r#"
        let T = trait(Self) { m: (pos self: Self) -> bool };
        let f(pos flag: bool): bool {
            if (flag && (return true)) { return false; }
            false
        }
        let g(pos flag: bool): bool {
            do #b : bool {
                let dummy = flag || (break #b true);
                false
            }
        }
        let r1 = f(true);
        let r2 = g(false);
        // If stability frames leaked, a strict check after f/g would misbehave.
        let r = 1 ∈ T;
        _promise(r == false);
        "#,
    );
}

#[test]
fn sec1_local_final_enforced_in_nested_lambdas_traits_predicates_and_dependent_results() {
    // Nested lambda parameter
    let err =
        eval_source_err("let outer() { let final x = 1; let inner(pos x: int) => x; } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Nested lambda local let
    let err = eval_source_err(
        "let outer() { let final x = 1; let inner() { let x = 2; x }; inner(); } outer();",
    );
    assert_eq!(err.kind, TrapKind::Error);

    // Nested trait self_param
    let err = eval_source_err("let outer() { let final Self = 1; let T = trait(Self) { m: (pos self: Self) -> int }; } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Nested predicate set var
    let err =
        eval_source_err("let outer() { let final x = 1; let S = { x: int | x > 0 }; } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Dependent result constraint
    let err = eval_source_err(
        "let outer() { let final x = 1; let f(pos a: int): { x: int | x > 0 } => a; } outer();",
    );
    assert_eq!(err.kind, TrapKind::Error);
}

#[test]
fn sec1_while_carries_mut_modified_only_in_cond() {
    let mut engine = make_engine();
    let res = run_ir_module(
        &mut engine,
        r#"
        let mut n: int = 0;
        while (do { n += 1; n < 4 }) { }
        n;
        "#,
    )
    .expect("while cond mut");
    assert!(
        matches!(res, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(4))
    );
}

#[test]
fn sec1_diverging_subexpressions_in_if_match_while() {
    eval_source_ok(
        r#"
        let f(): int {
            let v1 = if (return 42) { 1 } else { 2 };
            99
        }
        let g(): int {
            let v2 = match (return 7) {
                int => 1,
            };
            99
        }
        let h(): int {
            while (return 9) { }
            99
        }
        _promise(f() == 42);
        _promise(g() == 7);
        _promise(h() == 9);
        "#,
    );
}

#[test]
fn sec1_inline_lambda_bare_return_traps_and_staged_origin_cache_respects_result_constraint() {
    let err = eval_source_err("let f = fn(): int { return; }; f();");
    assert_eq!(err.kind, TrapKind::Error);

    // Staged origin cache must not conflate different fixed result constraints on same OriginId.
    let mut store = IrStore::new();
    let mut engine = make_engine();
    let src = "let make(pos C: _Set) => fn(): C => 1;";
    engine.eval_source("<staged-origin>", src).expect("stage");
    let make_val = engine.evaluator.env.get("make").unwrap().value.clone();

    let c1 = chirp::eval::call::call_callable(
        &mut engine.evaluator,
        &make_val,
        chirp::eval::call::ResolvedCallArgs::Positional {
            unnamed: vec![Value::Nature(chirp::model::Nature::Int)],
            named: Default::default(),
        },
        None,
    )
    .expect("make(int)");
    let Completion::Value(Value::Computation(comp1)) = c1 else {
        panic!("expected computation");
    };
    let c2 = chirp::eval::call::call_callable(
        &mut engine.evaluator,
        &make_val,
        chirp::eval::call::ResolvedCallArgs::Positional {
            unnamed: vec![Value::Nature(chirp::model::Nature::String)],
            named: Default::default(),
        },
        None,
    )
    .expect("make(string)");
    let Completion::Value(Value::Computation(comp2)) = c2 else {
        panic!("expected computation");
    };

    let tid1 = Lowerer::lower_user_lambda(&mut store, "f_int", &comp1).expect("lower int");
    let tid2 = Lowerer::lower_user_lambda(&mut store, "f_str", &comp2).expect("lower str");
    assert_ne!(
        tid1, tid2,
        "templates with distinct result constraints must not alias"
    );
}

#[test]
fn sec1_reserved_underscore_labels_rejected_outside_bootstrap() {
    for src in [
        "do #_bad { 1 };",
        "while #_bad (false) { }",
        "for #_bad (x in [1]) { }",
        "#_bad: { 1; }",
    ] {
        let err = eval_source_err(src);
        assert_eq!(err.kind, TrapKind::Error, "for {src}");
    }
}

#[test]
fn sec1_let_destructure_rejects_trait() {
    let err = eval_source_err(
        r#"
        let T = trait(Self) { foo: (pos self: Self) -> int };
        let { foo } = T;
        "#,
    );
    assert_eq!(err.kind, TrapKind::Error);
}

#[test]
fn sec1_belongs_range_obligation_verified() {
    let err = eval_source_err(
        r#"
        let S = struct { pos x: int };
        impl _Set for S {
            belongs(pos self: S, v) => true,
            belongs_range(pos self: S, candidates: _Set) => {false},
        }
        let s = S(1);
        let impl_sv = _Set[S];
        impl_sv.belongs_range(s, candidates={1});
        "#,
    );
    assert_eq!(err.kind, TrapKind::Error);
    assert!(
        err.message.contains("obligation violation"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sec1_excess_positional_args_in_fast_path_traps() {
    let err = eval_source_err("let f(pos a: int) => a; f(1, 2);");
    assert_eq!(err.kind, TrapKind::Error);
    assert!(
        err.message.contains("too many positional arguments"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sec1_mutual_in_loop_does_not_grow_ir_store() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<mutual-loop>",
            r#"
            let mut i: int = 0;
            while (i < 10) {
                let m = mutual {
                    A = struct { x: int },
                    B = A,
                };
                i += 1;
            }
            "#,
        )
        .expect("mutual in loop");
    let count_after_10 = engine.evaluator.ir_store.borrow().templates.len();
    engine
        .eval_source(
            "<mutual-loop-2>",
            r#"
            let mut j: int = 0;
            while (j < 20) {
                let m = mutual {
                    C = struct { x: int },
                    D = C,
                };
                j += 1;
            }
            "#,
        )
        .expect("mutual in loop 2");
    let count_after_30 = engine.evaluator.ir_store.borrow().templates.len();
    // Only the two top-level statement templates should be added, not 10 or 20*2 templates from eval_expr_ir.
    assert!(
        count_after_30 - count_after_10 <= 4,
        "ir_store grew unexpectedly: {count_after_10} -> {count_after_30}"
    );
}

#[test]
fn sec2_loop_header_widens_unconstrained_param() {
    use chirp::ir::{
        BasicBlock, BlockId, BlockParam, Inst, Op, Template, TemplateId, Terminator, ValId,
    };
    let mut engine = make_engine();
    let mut store = IrStore::new();
    // Construct a minimal loop where block 1 is a loop header with `declared_constraint: None`
    // entered with `Const(1)` from block 0 and back-edge `Const("str")` from block 1, then returned.
    let v0 = ValId(0);
    let v1 = ValId(1);
    let v2 = ValId(2);
    let v3 = ValId(3);
    let tpl = Template {
        id: TemplateId(0),
        name: "unconstrained_loop_param".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: vec!["cond".to_string()],
        param_order: vec!["cond".to_string()],
        lexical_finals: Default::default(),
        declared_param_constraints: Default::default(),
        declared_result_constraint: None,
        blocks: vec![
            BasicBlock {
                id: BlockId(0),
                params: vec![BlockParam {
                    val: v0,
                    name: Some("cond".to_string()),
                    declared_constraint: None,
                }],
                insts: vec![Inst {
                    result: Some(v1),
                    span: None,
                    op: Op::Const(Value::Int(chirp::model::ChirpInt::Small(1))),
                }],
                term: Terminator::Jump {
                    target: BlockId(1),
                    args: vec![v1],
                },
                is_loop_header: false,
            },
            BasicBlock {
                id: BlockId(1),
                params: vec![BlockParam {
                    val: v2,
                    name: Some("p".to_string()),
                    declared_constraint: None,
                }],
                insts: vec![Inst {
                    result: Some(v3),
                    span: None,
                    op: Op::Const(Value::String(chirp::model::ChirpString::from_str("str"))),
                }],
                term: Terminator::Branch {
                    cond: v0,
                    then_bb: BlockId(1),
                    then_args: vec![v3],
                    else_bb: BlockId(2),
                    else_args: Vec::new(),
                },
                is_loop_header: true,
            },
            BasicBlock {
                id: BlockId(2),
                params: Vec::new(),
                insts: Vec::new(),
                term: Terminator::Return(Some(v2)),
                is_loop_header: false,
            },
        ],
        next_val: 4,
    };
    let tid = store.add_template(tpl);
    let iid = store.materialize(SpecializationKey {
        template: tid,
        capture_constraints: Vec::new(),
        arg_constraints: vec![Value::Nature(chirp::model::Nature::Bool)],
        registry_mode: RegistryMode::Open {
            revision: engine.evaluator.registry.revision(),
        },
    });
    chirp::ir::refine_instance(&mut store, &mut engine.evaluator, iid);
    assert!(
        matches!(
            store.instance(iid).summary.result_constraint,
            Value::UniversalSet
        ),
        "expected UniversalSet for unconstrained loop param, got {}",
        store.instance(iid).summary.result_constraint
    );
}

#[test]
fn sec2_novalue_not_modeled_as_empty_set_across_joins() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<sec2-novalue>",
            r#"
            let f(pos b: bool): int {
                let x = if (b) { 10 } else { do { 1; } };
                x + 1
            }
            "#,
        )
        .expect("stage");
    let f_val = engine.evaluator.env.get("f").unwrap().value.clone();
    let mut store = IrStore::new();
    let report = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "f", &f_val, None)
        .expect("compile");
    assert!(
        !report.is_error_free(),
        "GuardValue must NOT be eliminated when one arm yields NoValue"
    );
    assert!(
        report.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UndischargedGuard("GuardValue")
        )),
        "expected GuardValue violation, got {:?}",
        report.violations
    );
}

#[test]
fn sec2_subtract_sets_and_complement_intersection_soundness() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<sec2-sets>",
            r#"
            // (1..=3) \ {1, 3} must NOT fold to empty and falsely prune `x == 2`!
            let check_sub(pos x: 1..=3): bool {
                if (x ∈ {1, 3}) { false } else { x == 2 }
            }
            // ~(<=5) ∩ string must NOT resolve to >=6!
            let check_comp(pos x: (~(<=5)) ∩ string): bool => x == "hi";
            "#,
        )
        .expect("stage");

    let sub_val = engine.evaluator.env.get("check_sub").unwrap().value.clone();
    let mut store = IrStore::new();
    let r1 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "check_sub",
        &sub_val,
        None,
    )
    .expect("compile check_sub");
    assert!(r1.is_error_free());
    // Must not fold `else { x == 2 }` to unreachable or constant false.
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm
        .exec_instance(
            r1.entry,
            &[],
            &[Value::Int(chirp::model::ChirpInt::Small(2))],
        )
        .expect("exec check_sub(2)");
    assert!(matches!(out, Completion::Value(Value::Bool(true))));

    let comp_val = engine
        .evaluator
        .env
        .get("check_comp")
        .unwrap()
        .value
        .clone();
    let r2 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "check_comp",
        &comp_val,
        None,
    )
    .expect("compile check_comp");
    assert!(r2.is_error_free());
    let mut vm2 = IrVm::new(&store, &mut engine.evaluator);
    let out2 = vm2
        .exec_instance(
            r2.entry,
            &[],
            &[Value::String(chirp::model::ChirpString::from_str("hi"))],
        )
        .expect("exec check_comp(\"hi\")");
    assert!(matches!(out2, Completion::Value(Value::Bool(true))));
}

#[test]
fn sec2_try_devirtualize_call_soundness_gaps() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<sec2-devirt>",
            r#"
            let id(pos x: int): int => x;
            let call_bad_named(): int => id(1, bogus=2);
            let bad_panic(): int => _panic(123);
            let bad_seq_len(): int => _seq_len(123);
            let promise_res(): bool {
                let p = _promise(true);
                p
            }
            let dep_fn(pos x: int): { y: int | y == x } => x + 1;
            let call_dep(): int => dep_fn(5);
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();
    for name in ["call_bad_named", "bad_panic", "bad_seq_len", "promise_res"] {
        let v = engine.evaluator.env.get(name).unwrap().value.clone();
        let rep = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, name, &v, None)
            .expect("compile");
        assert!(!rep.is_error_free(), "{name} must NOT be proved error-free");
    }

    // Dependent result constraint must not be bypassed by devirtualization.
    let call_dep = engine.evaluator.env.get("call_dep").unwrap().value.clone();
    let rep_dep = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "call_dep",
        &call_dep,
        None,
    )
    .expect("compile call_dep");
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let res = vm.exec_instance(rep_dep.entry, &[], &[]);
    assert!(
        res.is_err(),
        "dep_fn(5) returning 6 must still fail dependent result check"
    );
}

fn singleton_of(v: &Value) -> Option<&Value> {
    match v {
        Value::EnumeratedSet(es) if es.0.len() == 1 => Some(&es.0[0]),
        _ => None,
    }
}

#[test]
fn sec2_promise_false_open_vs_frozen_and_const_fold_binary_open_trait() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<sec2-open-frozen>",
            r#"
            let OpenT = trait(Self) { m: (pos self: Self) -> int };
            let p_false() { _promise(false); }
            let open_in(): bool => 1 ∈ OpenT;
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();
    // In Open mode, `_promise(false)` must remain a panic, not fold to TrapError.
    let pf_val = engine.evaluator.env.get("p_false").unwrap().value.clone();
    let open_pf =
        chirp::ir::refine_open(&mut store, &mut engine.evaluator, "p_false", &pf_val, None)
            .expect("refine_open");
    assert_eq!(store.instance(open_pf).summary.remaining_trap_errors, 0);
    assert_eq!(store.instance(open_pf).summary.remaining_promises, 1);

    // In FrozenSnapshot mode, `_promise(false)` folds to TrapError.
    let frozen_pf =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "p_false", &pf_val, None)
            .expect("compile_snapshot");
    assert!(!frozen_pf.is_error_free());
    assert!(frozen_pf
        .violations
        .iter()
        .any(|v| matches!(v.kind, chirp::ir::StaticViolationKind::ProvableTrapError(_))));

    // In Open mode, `1 ∈ OpenT` must NOT constant-fold to `false`.
    let open_in_val = engine.evaluator.env.get("open_in").unwrap().value.clone();
    let open_in_inst = chirp::ir::refine_open(
        &mut store,
        &mut engine.evaluator,
        "open_in",
        &open_in_val,
        None,
    )
    .expect("refine_open open_in");
    assert!(
        !matches!(
            singleton_of(&store.instance(open_in_inst).summary.result_constraint),
            Some(Value::Bool(false))
        ),
        "open-trait membership must not fold to false in Open mode"
    );
}

#[test]
fn sec2_frozen_snapshot_revision_invalidation_and_store_default_and_entry_checks() {
    // 1. IrStore::default() aligns with IrStore::new()
    assert_eq!(
        IrStore::default().max_instances_per_template,
        IrStore::new().max_instances_per_template
    );
    assert!(IrStore::default().max_instances_per_template > 0);

    // 2. prepare_entry validates arg_constraints.len() == param_names.len()
    let mut engine = make_engine();
    engine
        .eval_source(
            "<sec2-rev>",
            r#"
            let T = trait(Self) { m: (pos self: Self) -> int };
            let use_t(pos x: int): bool => x ∈ T;
            "#,
        )
        .expect("stage");
    let use_t = engine.evaluator.env.get("use_t").unwrap().value.clone();
    let mut store = IrStore::new();
    let bad_len = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "use_t",
        &use_t,
        Some(vec![]),
    );
    assert!(
        bad_len.is_err(),
        "expected arg_constraints length mismatch error"
    );

    // 3. FrozenSnapshot revision invalidation after registering new `impl`
    let r1 = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "use_t", &use_t, None)
        .expect("compile_snapshot 1");
    assert!(matches!(
        singleton_of(&store.instance(r1.entry).summary.result_constraint),
        Some(Value::Bool(false))
    ));

    engine
        .eval_source(
            "<sec2-impl>",
            "impl T for int { m(pos self: int): int => self }",
        )
        .expect("impl T for int");
    let r2 = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "use_t", &use_t, None)
        .expect("compile_snapshot 2");
    assert_ne!(
        r1.entry, r2.entry,
        "snapshot after new impl must not reuse stale cache"
    );
    assert!(matches!(
        singleton_of(&store.instance(r2.entry).summary.result_constraint),
        Some(Value::Bool(true))
    ));
}

#[test]
fn edge_unresolved_dynamic_call_and_trait_dispatch() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<edge-dyn>",
            r#"
            let invoke_opaque(pos f: _Callable): _any => f();
            "#,
        )
        .expect("stage");
    let fn_val = engine
        .evaluator
        .env
        .get("invoke_opaque")
        .unwrap()
        .value
        .clone();
    let mut store = IrStore::new();
    let rep = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "invoke_opaque",
        &fn_val,
        None,
    )
    .expect("compile");
    assert!(
        rep.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UnresolvedDynamicCall
        )),
        "expected UnresolvedDynamicCall, got {:?}",
        rep.violations
    );
}

#[test]
fn edge_open_mode_registry_barriers_and_revision() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<edge-open>",
            r#"
            let T = trait(Self) { m: (pos self: Self) -> int };
            let test_open(pos x: int): bool => x ∈ T;
            "#,
        )
        .expect("stage");
    let f_val = engine.evaluator.env.get("test_open").unwrap().value.clone();
    let mut store = IrStore::new();
    let iid1 = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "test_open", &f_val, None)
        .expect("refine_open 1");
    assert!(
        store.instance(iid1).summary.relies_on_open_registry,
        "open-trait test in Open mode should mark relies_on_open_registry"
    );
    let rev1 = store.instance(iid1).summary.refined_at_revision;

    engine
        .eval_source(
            "<edge-open-impl>",
            "impl T for int { m(pos self: int): int => self }",
        )
        .expect("impl");
    let iid2 = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "test_open", &f_val, None)
        .expect("refine_open 2");
    assert_ne!(
        iid1, iid2,
        "new impl must advance revision and materialize new instance"
    );
    assert_ne!(rev1, store.instance(iid2).summary.refined_at_revision);
}

#[test]
fn edge_guards_has_field_can_index_can_deref() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<edge-guards>",
            r#"
            let get_a(pos r: has { a: int }): int => r.a;
            let idx_bad(pos xs: _seq_of(int)): int => xs[0];
            let deref_bad(pos x: _any): _any => *x;
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();
    let get_a = engine.evaluator.env.get("get_a").unwrap().value.clone();
    let r_a = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "get_a", &get_a, None)
        .expect("compile get_a");
    assert!(
        r_a.is_error_free(),
        "GuardHasField on `has {{ a: int }}` should be discharged: {:?}",
        r_a.violations
    );

    let idx_bad = engine.evaluator.env.get("idx_bad").unwrap().value.clone();
    let r_idx =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "idx_bad", &idx_bad, None)
            .expect("compile idx_bad");
    assert!(r_idx.violations.iter().any(|v| matches!(
        v.kind,
        chirp::ir::StaticViolationKind::UndischargedGuard("GuardCanIndex")
    )));

    let deref_bad = engine.evaluator.env.get("deref_bad").unwrap().value.clone();
    let r_deref = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "deref_bad",
        &deref_bad,
        None,
    )
    .expect("compile deref_bad");
    assert!(r_deref.violations.iter().any(|v| matches!(
        v.kind,
        chirp::ir::StaticViolationKind::UndischargedGuard("GuardCanDeref")
    )));
}

#[test]
fn edge_mutual_recursion_is_even_is_odd_compile_snapshot() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<edge-mutual>",
            r#"
            let parity = mutual {
                is_even: (pos n: u8) -> bool = fn(pos n: u8): bool {
                    if (n == 0) { true } else { is_odd(n - 1) }
                },
                is_odd: (pos n: u8) -> bool = fn(pos n: u8): bool {
                    if (n == 0) { false } else { is_even(n - 1) }
                },
            };
            let check_even(pos n: u8): bool => parity.is_even(n);
            "#,
        )
        .expect("stage");
    let check_even = engine
        .evaluator
        .env
        .get("check_even")
        .unwrap()
        .value
        .clone();
    let mut store = IrStore::new();
    let rep = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "check_even",
        &check_even,
        None,
    )
    .expect("compile check_even");
    assert!(
        rep.is_error_free(),
        "check_even should verify cleanly, violations: {:?}",
        rep.violations
    );
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out6 = vm
        .exec_instance(
            rep.entry,
            &[],
            &[Value::Int(chirp::model::ChirpInt::Small(6))],
        )
        .expect("exec 6");
    assert!(matches!(out6, Completion::Value(Value::Bool(true))));
    let out7 = vm
        .exec_instance(
            rep.entry,
            &[],
            &[Value::Int(chirp::model::ChirpInt::Small(7))],
        )
        .expect("exec 7");
    assert!(matches!(out7, Completion::Value(Value::Bool(false))));
}

#[test]
fn edge_inline_closure_with_captures_and_prepare_entry_errors() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<edge-inline-cap>",
            r#"
            let make_adder(pos k: int) => fn(pos x: int): int => x + k;
            let add5 = make_adder(5);
            let run(pos x: int): int => add5(x);
            "#,
        )
        .expect("stage");
    let run_val = engine.evaluator.env.get("run").unwrap().value.clone();
    let mut store = IrStore::new();
    let rep = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "run", &run_val, None)
        .expect("compile run");
    assert!(rep.is_error_free(), "violations: {:?}", rep.violations);
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm
        .exec_instance(
            rep.entry,
            &[],
            &[Value::Int(chirp::model::ChirpInt::Small(10))],
        )
        .expect("exec run(10)");
    assert!(matches!(
        out,
        Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(15)
    ));

    // prepare_entry error paths: non-computation, native computation, wrong arg_constraints len.
    let err_non_comp = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "non_comp",
        &Value::Int(chirp::model::ChirpInt::Small(1)),
        None,
    );
    assert!(err_non_comp.is_err());

    let native_val = engine.evaluator.env.get("_seq_len").unwrap().value.clone();
    let err_native = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "native",
        &native_val,
        None,
    );
    assert!(err_native.is_err());
}

#[test]
fn audit_match_selector_mut_and_promise_cond_and_for_loop_facts() {
    // 1. Match arm selector mut updates must be preserved in both matched arm and subsequent arms.
    assert_ir_value(
        r#"
        let mut x: int = 0;
        let r = match (2) {
            do { x += 1; {1} } => x * 10,
            do { x += 10; {2} } => x,
            _any => 0,
        };
        r
        "#,
        "11",
    );
    assert_ir_value(
        r#"
        let mut x: int = 0;
        let mut out: int = 0;
        match (2) {
            do { x += 1; {1} } => do { out = x * 10; },
            do { x += 10; {2} } => do { out = x; },
            _any => do { out = 0; },
        }
        out
        "#,
        "11",
    );

    // 2. `_promise(condition = true)` must trap because the parameter is named `cond`.
    assert_ir_trap("_promise(condition = true);", TrapKind::Error);
    assert_ir_value("_promise(cond = true); 42", "42");

    // 3. Zero-arg `_panic()` traps with Panic.
    assert_ir_trap("_panic();", TrapKind::Panic);

    // 4. `for (x ∈ 0..N)` does not leak O(N) BelongingFacts into Evaluator::env.
    let mut engine = make_engine();
    engine
        .eval_source(
            "<loop-facts>",
            r#"
            let mut sum: int = 0;
            for (x ∈ 0..200) {
                sum += x;
            }
            "#,
        )
        .expect("for loop");
    let fact_count = engine.evaluator.env.facts().count();
    assert!(
        fact_count <= 2,
        "for (x ∈ 0..200) leaked {fact_count} BelongingFacts into env"
    );
}

#[test]
fn audit_soundness_recursive_novalue_promise_belongs_and_check_ops() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<soundness>",
            r#"
            // Recursive function without declared result constraint whose base case returns NoValue.
            let g_nv = mutual {
                rec_nv: fn((pos n: int)) = fn(pos n: int) {
                    if (n <= 0) {
                        return;
                    }
                    rec_nv(n - 1) + 1
                },
            };
            let rec_nv = g_nv.rec_nv;

            // Provably false `_promise(1 ∈ {2})` must be rejected in Static Chirp.
            let bad_promise_belongs(pos x: {1}): int {
                _promise(x ∈ {2});
                x
            }

            // `impl` inside a function must be rejected in Static Chirp (traps on frozen registry).
            let T = trait(Self) { id: (pos s: Self) -> Self };
            let bad_impl(pos x: int): int {
                impl T for int { id(pos s: int): int => s }
                x
            }

            // Duplicate fields in record literal must fold to TrapError in Static Chirp.
            let bad_dup_rec(): _record => { a = 1, a = 2 };

            // Staged closure factory with different param constraints sharing an OriginId.
            let make_id(pos C: _Set) => fn(pos x: C): C => x;
            let id_int = make_id(int);
            let id_str = make_id(string);
            let use_both(): string {
                let a = id_int(1);
                id_str("ok")
            }

            // Recursive closure capturing a data value must still devirtualize.
            let make_adder(pos step: int) => do {
                let g = mutual {
                    loop_add: (pos n: >=0) -> int = fn(pos n: >=0): int {
                        if (n == 0) { 0 } else { step + loop_add(n - 1) }
                    },
                };
                g.loop_add
            };
            let add3 = make_adder(3);
            "#,
        )
        .expect("stage soundness");

    let mut store = IrStore::new();

    // 1. `rec_nv` must NOT be accepted as error-free (GuardValue on recursive call must remain).
    let rec_nv = engine.evaluator.env.get("rec_nv").unwrap().value.clone();
    let r_rec =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "rec_nv", &rec_nv, None)
            .expect("compile rec_nv");
    assert!(
        !r_rec.is_error_free(),
        "recursive function returning NoValue on base case must not verify as error-free"
    );

    // 2. Provably false `_promise(x ∈ {2})` for `x: {1}` must be rejected.
    let bad_pb = engine
        .evaluator
        .env
        .get("bad_promise_belongs")
        .unwrap()
        .value
        .clone();
    let r_pb =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "bad_pb", &bad_pb, None)
            .expect("compile bad_pb");
    assert!(
        !r_pb.is_error_free(),
        "provably false PromiseBelongs must fail static check"
    );

    // 3. `impl` inside frozen function must be rejected.
    let bad_impl = engine.evaluator.env.get("bad_impl").unwrap().value.clone();
    let r_impl = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "bad_impl",
        &bad_impl,
        None,
    )
    .expect("compile bad_impl");
    assert!(
        !r_impl.is_error_free(),
        "Op::ImplTrait must fail static check"
    );

    // 4. Duplicate fields in record literal must be rejected.
    let bad_dup = engine
        .evaluator
        .env
        .get("bad_dup_rec")
        .unwrap()
        .value
        .clone();
    let r_dup =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "bad_dup", &bad_dup, None)
            .expect("compile bad_dup");
    assert!(
        !r_dup.is_error_free(),
        "duplicate record field must fail static check"
    );

    // 5. Staged factory closures with distinct param constraints verify cleanly.
    let use_both = engine.evaluator.env.get("use_both").unwrap().value.clone();
    let r_both = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "use_both",
        &use_both,
        None,
    )
    .expect("compile use_both");
    assert!(
        r_both.is_error_free(),
        "violations: {:?}",
        r_both.violations
    );

    // 6. Recursive closure capturing a data value devirtualizes and verifies cleanly.
    let add3 = engine.evaluator.env.get("add3").unwrap().value.clone();
    let r_add3 =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "add3", &add3, None)
            .expect("compile add3");
    assert!(
        r_add3.is_error_free(),
        "violations: {:?}",
        r_add3.violations
    );
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm
        .exec_instance(
            r_add3.entry,
            &[],
            &[Value::Int(chirp::model::ChirpInt::Small(4))],
        )
        .expect("exec add3(4)");
    assert!(matches!(
        out,
        Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(12)
    ));
}

#[test]
fn regression_long_copy_chain_refinement() {
    use chirp::ir::types::{BasicBlock, BlockId, Inst, Op, Template, Terminator, ValId};

    let mut engine = make_engine();
    let mut store = IrStore::new();

    // Build a 22-hop Copy chain: v0 = Const(42), v1 = Copy(v0), ..., v22 = Copy(v21), return v22.
    let mut insts = vec![Inst {
        result: Some(ValId(0)),
        span: None,
        op: Op::Const(Value::Int(chirp::model::ChirpInt::Small(42))),
    }];
    for i in 1..=22u32 {
        insts.push(Inst {
            result: Some(ValId(i)),
            span: None,
            op: Op::Copy(ValId(i - 1)),
        });
    }
    let tid = store.add_template(Template {
        id: chirp::ir::TemplateId(0),
        name: "long_copy_chain".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: Vec::new(),
        param_order: Vec::new(),
        lexical_finals: Default::default(),
        declared_param_constraints: std::collections::BTreeMap::new(),
        declared_result_constraint: None,
        blocks: vec![BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            insts,
            term: Terminator::Return(Some(ValId(22))),
            is_loop_header: false,
        }],
        next_val: 23,
    });
    let iid = store.materialize(SpecializationKey {
        template: tid,
        capture_constraints: Vec::new(),
        arg_constraints: Vec::new(),
        registry_mode: RegistryMode::Open {
            revision: engine.evaluator.registry.revision(),
        },
    });
    chirp::ir::refine_instance(&mut store, &mut engine.evaluator, iid);
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm
        .exec_instance(iid, &[], &[])
        .expect("exec long copy chain");
    assert!(matches!(
        out,
        Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(42)
    ));
}

#[test]
fn regression_duplicate_named_arg_not_elided_by_devirt() {
    assert_ir_trap(
        r#"
        let f(x: int): int => x + 1;
        f(x = 1, x = 2);
        "#,
        TrapKind::Error,
    );
}

#[test]
fn regression_constrained_do_and_lambda_no_value_traps() {
    assert_ir_trap(
        r#"
        let noop() { let x = 1; }
        do : bool { noop() };
        "#,
        TrapKind::Error,
    );
    assert_ir_trap(
        r#"
        let noop() { let x = 1; }
        let bad(): bool => noop();
        bad();
        "#,
        TrapKind::Error,
    );
}

#[test]
fn regression_devirt_preserves_local_lexical_finals() {
    assert_ir_trap(
        r#"
        let outer() {
            let final k = 1;
            let inner() {
                let k = 2;
                k
            }
            inner()
        }
        outer();
        "#,
        TrapKind::Error,
    );
}

#[test]
fn regression_open_trait_inside_shape_not_folded_in_open_mode() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<open-shape>",
            r#"
            let Tag = trait(Self) { id: (pos self: Self) -> int };
            let check(pos r: has { x: int }): bool => r ∈ has { x: ~Tag };
            "#,
        )
        .expect("stage");
    let check_fn = engine.evaluator.env.get("check").unwrap().value.clone();
    let mut store = IrStore::new();
    let iid = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "check", &check_fn, None)
        .expect("refine_open check");

    // Implement Tag for int AFTER refinement; open-mode refinement must not have folded to `true`.
    engine
        .eval_source(
            "<impl-tag>",
            r#"
            impl Tag for int {
                id(pos self: int): int => self,
            }
            let sample = { x = 7 };
            "#,
        )
        .expect("impl Tag");
    let sample = engine.evaluator.env.get("sample").unwrap().value.clone();
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm.exec_instance(iid, &[], &[sample]).expect("exec check");
    assert!(matches!(out, Completion::Value(Value::Bool(false))));
}

#[test]
fn static_checker_record_ops_and_rejections() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<checker-coverage>",
            r#"
            let update_lit(pos x: int) => { ...{ a = x, b = 1 }, b = 2 };
            let RecA = _record ∩ has { a: int };
            let set_field_lit(pos x: int): int {
                let mut r: RecA = { a = x };
                r.a = x + 1;
                r.a
            }
            let bad_for(pos xs: _seq_of(int)): int {
                let mut acc: int = 0;
                for (v in xs) { acc += v; }
                acc
            }
            let bad_neg(pos x: _any) => -x;
            let bad_dup_update(pos r: _record) => { ...r, a = 1, a = 2 };
            let bad_update_base(pos x: int) => { ...x, a = 1 };
            let S = struct { a: int };
            let bad_set_struct(pos s: S): S {
                let mut m: S = s;
                m.a = 2;
                m
            }
            let mut g: int = 0;
            let bad_global_store(pos x: int) { g = x; }
            let add2(a: int, b: int): int => a + b;
            let bad_spread(pos r: _record) => add2(...r);
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();

    // Positive: non-constant record literal works with UpdateRecord and SetField.
    for ok_name in ["update_lit", "set_field_lit"] {
        let f = engine.evaluator.env.get(ok_name).unwrap().value.clone();
        let rep = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, ok_name, &f, None)
            .expect("compile ok");
        assert!(
            rep.is_error_free(),
            "{ok_name} should verify cleanly, violations: {:?}",
            rep.violations
        );
    }

    // Negative: checker rejects Enum*, non-int Neg, duplicate UpdateRecord, non-record UpdateRecord,
    // SetField on struct, StoreGlobal, and SpreadCall.
    for bad_name in [
        "bad_for",
        "bad_neg",
        "bad_dup_update",
        "bad_update_base",
        "bad_set_struct",
        "bad_global_store",
        "bad_spread",
    ] {
        let f = engine.evaluator.env.get(bad_name).unwrap().value.clone();
        let rep =
            chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, bad_name, &f, None)
                .expect("compile bad");
        assert!(
            !rep.is_error_free(),
            "{bad_name} must be rejected by static checker"
        );
    }
}

#[test]
fn specialize_non_singleton_subsumption_reuses_instance() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<subsumption>",
            r#"
            let inc(pos x: int): int => x + 1;
            let call_int(pos a: int): int => inc(a);
            let call_u8(pos b: u8): int => inc(b);
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();
    let call_int = engine.evaluator.env.get("call_int").unwrap().value.clone();
    let call_u8 = engine.evaluator.env.get("call_u8").unwrap().value.clone();

    let r1 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "call_int",
        &call_int,
        None,
    )
    .expect("compile call_int");
    assert!(r1.is_error_free(), "violations: {:?}", r1.violations);
    let count_after_int = store.instances.len();

    let r2 =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "call_u8", &call_u8, None)
            .expect("compile call_u8");
    assert!(r2.is_error_free(), "violations: {:?}", r2.violations);
    // `call_u8` adds its own entry instance, but should subsume-reuse `inc(int)` instead of
    // materializing a second `inc(u8)` instance.
    assert_eq!(
        store.instances.len(),
        count_after_int + 1,
        "expected inc(u8) to reuse proven-safe inc(int) instance"
    );
}

#[test]
fn premerge_dependent_result_and_direct_call_lexical_finals() {
    // 1. Dependent result constraint violating its result or completing without value must not
    // pass compile_snapshot.
    let mut engine = make_engine();
    engine
        .eval_source(
            "<dep-res>",
            r#"
            let bad_dep(pos T: _nature, pos x: int): T => x;
            let noval_dep(pos T: _nature, pos x: int): T {
                if (x > 0) { x; }
            }
            "#,
        )
        .expect("stage");
    let mut store = IrStore::new();
    let bad_dep = engine.evaluator.env.get("bad_dep").unwrap().value.clone();
    let r_bad =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "bad_dep", &bad_dep, None)
            .expect("compile bad_dep");
    assert!(
        !r_bad.is_error_free(),
        "dependent result violation must not pass compile_snapshot"
    );

    let noval_dep = engine.evaluator.env.get("noval_dep").unwrap().value.clone();
    let r_noval = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "noval_dep",
        &noval_dep,
        None,
    )
    .expect("compile noval_dep");
    assert!(
        !r_noval.is_error_free(),
        "dependent result NoValue fallthrough must not pass compile_snapshot"
    );

    // 2. Op::DirectCall must preserve lexical_finals of the devirtualized closure.
    assert_ir_trap(
        r#"
        let make_outer() {
            let final F = 1;
            let inner(pos x: int): int {
                let F = x;
                F
            }
            inner(2)
        }
        make_outer();
        "#,
        TrapKind::Error,
    );
}

#[test]
fn premerge_panic_non_string_load_global_and_snapshot_env_invalidation() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<check-gaps>",
            r#"
            let bad_panic(pos x: int): {} => _panic(x);
            let dup_enum() => enum { a, a };
            let P = { x: int | x > 0 };
            let pred_in(pos x: int): bool {
                if (x ∈ P) { x ∈ P } else { false }
            }
            let S = struct { a: int, b: int };
            let upd_struct(pos s: S) => { ...s, a = 1 };
            let mut G: int = 1;
            "#,
        )
        .expect("stage");

    let mut store = IrStore::new();

    // _panic(non-string) must fail compile_snapshot (missing string belonging proof).
    let bad_panic = engine.evaluator.env.get("bad_panic").unwrap().value.clone();
    let r_panic = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "bad_panic",
        &bad_panic,
        None,
    )
    .expect("compile bad_panic");
    assert!(
        !r_panic.is_error_free(),
        "_panic(int) must not be error-free"
    );

    // Undefined LoadGlobal must fold to ProvableTrapError in FrozenSnapshot.
    let v0 = chirp::ir::ValId(0);
    let undef_tid = store.add_template(chirp::ir::Template {
        id: chirp::ir::TemplateId(0),
        name: "bad_undef".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: Vec::new(),
        param_order: Vec::new(),
        lexical_finals: Default::default(),
        declared_param_constraints: Default::default(),
        declared_result_constraint: None,
        blocks: vec![chirp::ir::BasicBlock {
            id: chirp::ir::BlockId(0),
            params: Vec::new(),
            insts: vec![chirp::ir::Inst {
                result: Some(v0),
                span: None,
                op: chirp::ir::Op::LoadGlobal("definitely_undefined_var".to_string()),
            }],
            term: chirp::ir::Terminator::Return(Some(v0)),
            is_loop_header: false,
        }],
        next_val: 1,
    });
    let undef_iid = store.materialize(SpecializationKey {
        template: undef_tid,
        capture_constraints: Vec::new(),
        arg_constraints: Vec::new(),
        registry_mode: RegistryMode::FrozenSnapshot {
            revision: engine.evaluator.registry.revision(),
            env_revision: engine.evaluator.env.env_revision(),
        },
    });
    chirp::ir::refine_instance(&mut store, &mut engine.evaluator, undef_iid);
    let r_undef = chirp::ir::verify_reachable_instances(&store, undef_iid);
    assert!(
        r_undef
            .violations
            .iter()
            .any(|v| matches!(v.kind, chirp::ir::StaticViolationKind::ProvableTrapError(_))),
        "undefined global should fold to ProvableTrapError, got {:?}",
        r_undef.violations
    );

    // Duplicate enum symbols must fail compile_snapshot.
    let dup_enum = engine.evaluator.env.get("dup_enum").unwrap().value.clone();
    let r_enum = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "dup_enum",
        &dup_enum,
        None,
    )
    .expect("compile dup_enum");
    assert!(!r_enum.is_error_free(), "duplicate enum symbols must fail");

    // PredicateSet belonging must not be silently folded away and is flagged as unresolved user code.
    let pred_in = engine.evaluator.env.get("pred_in").unwrap().value.clone();
    let r_pred =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "pred_in", &pred_in, None)
            .expect("compile pred_in");
    assert!(
        !r_pred.is_error_free(),
        "PredicateSet belonging must not fold away"
    );

    // UpdateRecord on a struct base is permitted in compile_snapshot.
    let upd_struct = engine
        .evaluator
        .env
        .get("upd_struct")
        .unwrap()
        .value
        .clone();
    let r_upd = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "upd_struct",
        &upd_struct,
        None,
    )
    .expect("compile upd_struct");
    assert!(
        r_upd.is_error_free(),
        "UpdateRecord on struct base should be error-free: {:?}",
        r_upd.violations
    );

    // Reading a mutable global via LoadGlobal in FrozenSnapshot is flagged (LoadGlobal).
    let v_g = chirp::ir::ValId(0);
    let mut_g_tid = store.add_template(chirp::ir::Template {
        id: chirp::ir::TemplateId(0),
        name: "read_mut_g".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: Vec::new(),
        param_order: Vec::new(),
        lexical_finals: Default::default(),
        declared_param_constraints: Default::default(),
        declared_result_constraint: None,
        blocks: vec![chirp::ir::BasicBlock {
            id: chirp::ir::BlockId(0),
            params: Vec::new(),
            insts: vec![chirp::ir::Inst {
                result: Some(v_g),
                span: None,
                op: chirp::ir::Op::LoadGlobal("G".to_string()),
            }],
            term: chirp::ir::Terminator::Return(Some(v_g)),
            is_loop_header: false,
        }],
        next_val: 1,
    });
    let mut_g_iid = store.materialize(SpecializationKey {
        template: mut_g_tid,
        capture_constraints: Vec::new(),
        arg_constraints: Vec::new(),
        registry_mode: RegistryMode::FrozenSnapshot {
            revision: engine.evaluator.registry.revision(),
            env_revision: engine.evaluator.env.env_revision(),
        },
    });
    chirp::ir::refine_instance(&mut store, &mut engine.evaluator, mut_g_iid);
    let r_mut_g = chirp::ir::verify_reachable_instances(&store, mut_g_iid);
    assert!(
        r_mut_g.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UndischargedGuard("LoadGlobal")
        )),
        "mutable LoadGlobal must be flagged, got {:?}",
        r_mut_g.violations
    );

    // FrozenSnapshot specialization cache must invalidate when a non-final global is shadowed.
    engine
        .eval_source("<snap-env-1>", "let K = 10;")
        .expect("stage K=10");
    let v_k = chirp::ir::ValId(0);
    let load_k_tid = store.add_template(chirp::ir::Template {
        id: chirp::ir::TemplateId(0),
        name: "load_k".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: Vec::new(),
        param_order: Vec::new(),
        lexical_finals: Default::default(),
        declared_param_constraints: Default::default(),
        declared_result_constraint: None,
        blocks: vec![chirp::ir::BasicBlock {
            id: chirp::ir::BlockId(0),
            params: Vec::new(),
            insts: vec![chirp::ir::Inst {
                result: Some(v_k),
                span: None,
                op: chirp::ir::Op::LoadGlobal("K".to_string()),
            }],
            term: chirp::ir::Terminator::Return(Some(v_k)),
            is_loop_header: false,
        }],
        next_val: 1,
    });
    let mode1 = RegistryMode::FrozenSnapshot {
        revision: engine.evaluator.registry.revision(),
        env_revision: engine.evaluator.env.env_revision(),
    };
    let k_iid1 = chirp::ir::get_or_specialize(
        &mut store,
        &mut engine.evaluator,
        load_k_tid,
        Vec::new(),
        Vec::new(),
        mode1,
    );
    let mut vm1 = IrVm::new(&store, &mut engine.evaluator);
    let v1 = match vm1.exec_instance(k_iid1, &[], &[]).unwrap() {
        Completion::Value(v) => v,
        Completion::NoValue => panic!("expected value 10"),
    };
    assert!(chirp::model::same(
        &v1,
        &Value::Int(chirp::model::ChirpInt::Small(10))
    ));

    engine
        .eval_source("<snap-env-2>", "let K = 20;")
        .expect("shadow K=20");
    let mode2 = RegistryMode::FrozenSnapshot {
        revision: engine.evaluator.registry.revision(),
        env_revision: engine.evaluator.env.env_revision(),
    };
    let k_iid2 = chirp::ir::get_or_specialize(
        &mut store,
        &mut engine.evaluator,
        load_k_tid,
        Vec::new(),
        Vec::new(),
        mode2,
    );
    assert_ne!(
        k_iid1, k_iid2,
        "shadowing K must invalidate frozen snapshot cache"
    );
    let mut vm2 = IrVm::new(&store, &mut engine.evaluator);
    let v2 = match vm2.exec_instance(k_iid2, &[], &[]).unwrap() {
        Completion::Value(v) => v,
        Completion::NoValue => panic!("expected value 20"),
    };
    assert!(chirp::model::same(
        &v2,
        &Value::Int(chirp::model::ChirpInt::Small(20))
    ));
}

#[test]
fn premerge_open_registry_barrier_and_negative_subsumption_and_top_level_immut() {
    // 1. Open-mode RegistryBarrier must invalidate negative open-trait facts (~T) across an
    // effectful call within the same function body.
    let mut engine = make_engine();
    engine
        .eval_source(
            "<open-barrier>",
            r#"
            let T = trait(Self) { m: (pos self: Self) -> int };
            let register_t() {
                impl T for int { m(pos self: int): int => self }
            }
            let need_not_t(pos a: ~T): int => 1;
            let f(pos x: int): int {
                if (x ∈ ~T) {
                    register_t();
                    need_not_t(x)
                } else {
                    0
                }
            }
            "#,
        )
        .expect("stage");
    let f_val = engine.evaluator.env.get("f").unwrap().value.clone();
    let mut store = IrStore::new();
    let iid = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "f", &f_val, None)
        .expect("refine_open f");
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let err = vm
        .exec_instance(iid, &[], &[Value::Int(chirp::model::ChirpInt::Small(7))])
        .expect_err("after register_t(), x ∈ T so need_not_t(x) must trap!");
    assert!(matches!(err, chirp::eval::Signal::Trap(t) if t.kind == TrapKind::Error));

    // 2. Negative subsumption: wider instance with an undischarged guard (div-by-zero on `int`)
    // must NOT be reused when a narrower call (`>0`) can be proved error-free.
    let mut engine2 = make_engine();
    engine2
        .eval_source(
            "<neg-sub>",
            r#"
            let inv(pos x: int): int => 10 / x;
            let call_int(pos a: int): int => inv(a);
            let call_pos(pos b: int ∩ (>0)): int => inv(b);
            "#,
        )
        .expect("stage");
    let mut store2 = IrStore::new();
    let call_int = engine2.evaluator.env.get("call_int").unwrap().value.clone();
    let call_pos = engine2.evaluator.env.get("call_pos").unwrap().value.clone();
    let r_int = chirp::ir::compile_snapshot(
        &mut store2,
        &mut engine2.evaluator,
        "call_int",
        &call_int,
        None,
    )
    .expect("compile call_int");
    assert!(!r_int.is_error_free(), "inv(int) has div-by-zero guard");
    let r_pos = chirp::ir::compile_snapshot(
        &mut store2,
        &mut engine2.evaluator,
        "call_pos",
        &call_pos,
        None,
    )
    .expect("compile call_pos");
    assert!(
        r_pos.is_error_free(),
        "inv(>0) must materialize a fresh error-free instance instead of reusing unclean inv(int): {:?}",
        r_pos.violations
    );

    // 3. Top-level immutable assignment must trap Error BEFORE evaluating RHS (so `_panic` does not run).
    let mut engine3 = make_engine();
    let err = engine3
        .eval_source(
            "<top-immut>",
            r#"
            let x = 1;
            x = _panic("should not evaluate rhs");
            "#,
        )
        .expect_err("assigning to immutable top-level binding must trap");
    assert_eq!(
        err.kind,
        TrapKind::Error,
        "expected Error before RHS panic, got {:?}",
        err
    );
}

#[test]
fn audit_fix_native_call_checking_and_custom_range_deref_sets() {
    // 1. compile_snapshot must reject fallible Op::NativeCall (e.g. _seq_slice, _record_get)
    // and accept guaranteed-total natives (e.g. _seq_len).
    let mut engine = make_engine();
    engine
        .eval_source(
            "<native-check>",
            r#"
            let bad_slice(pos xs: _seq): _seq => _seq_slice(xs, start=5, end=2);
            let bad_rec_get(pos r: _record): _any => _record_get(r, .missing);
            let good_len(pos xs: _seq): int => _seq_len(xs);
            "#,
        )
        .expect("stage");
    let mut store = IrStore::new();
    let bad_slice = engine.evaluator.env.get("bad_slice").unwrap().value.clone();
    let r1 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "bad_slice",
        &bad_slice,
        None,
    )
    .expect("compile bad_slice");
    assert!(
        !r1.is_error_free(),
        "_seq_slice can raise an error and must not be reported error-free"
    );

    let bad_rec_get = engine
        .evaluator
        .env
        .get("bad_rec_get")
        .unwrap()
        .value
        .clone();
    let r2 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "bad_rec_get",
        &bad_rec_get,
        None,
    )
    .expect("compile bad_rec_get");
    assert!(
        !r2.is_error_free(),
        "_record_get can raise an error and must not be reported error-free"
    );

    let good_len = engine.evaluator.env.get("good_len").unwrap().value.clone();
    let r3 = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "good_len",
        &good_len,
        None,
    )
    .expect("compile good_len");
    assert!(
        r3.is_error_free(),
        "_seq_len on _seq should be error-free: {:?}",
        r3.violations
    );

    // 2. Custom _Orderable RangeSet and custom _Dereferenceable DerefSet must NOT be
    // constant-folded as pure built-in sets or accepted as error-free in compile_snapshot.
    let mut engine2 = make_engine();
    engine2
        .eval_source(
            "<custom-sets>",
            r#"
            let Box = struct { pos v: int };
            impl _Orderable for Box {
                le(pos left: Box, pos right: Box): bool => left.v <= right.v,
            }
            impl _Dereferenceable for Box {
                can_deref(pos self: Box): bool => true,
                deref(pos self: Box): int => self.v,
            }
            let r = Box(1)..=Box(5);
            let check_range(pos b: Box): bool => b ∈ r;
            let check_deref(pos b: Box): bool => b ∈ @int;
            "#,
        )
        .expect("stage custom sets");
    let mut store2 = IrStore::new();
    let check_range = engine2
        .evaluator
        .env
        .get("check_range")
        .unwrap()
        .value
        .clone();
    let rr = chirp::ir::compile_snapshot(
        &mut store2,
        &mut engine2.evaluator,
        "check_range",
        &check_range,
        None,
    )
    .expect("compile check_range");
    assert!(
        !rr.is_error_free(),
        "custom _Orderable RangeSet membership invokes user le and must not be marked error-free"
    );
    let check_deref = engine2
        .evaluator
        .env
        .get("check_deref")
        .unwrap()
        .value
        .clone();
    let rd = chirp::ir::compile_snapshot(
        &mut store2,
        &mut engine2.evaluator,
        "check_deref",
        &check_deref,
        None,
    )
    .expect("compile check_deref");
    assert!(
        !rd.is_error_free(),
        "DerefSet membership invokes user _Dereferenceable and must not be marked error-free"
    );
}

#[test]
fn audit_fix_flow_sensitive_check_and_predicate_set_and_open_loop_barrier() {
    // 1. Flow-sensitive branch narrowing + PredicateSet in compile_snapshot & summary.
    let mut engine = make_engine();
    engine
        .eval_source(
            "<flow-check>",
            r#"
            let Pos = { n: int | n > 0 };
            let narrow_cmp(pos x: int ∪ string): bool {
                if (x ∈ int) { x < 10 } else { false }
            }
            let narrow_ret(pos x: int ∪ string): int {
                if (x ∈ int) { return x; }
                0
            }
            let narrow_rec(pos x: _record ∪ int): _record {
                if (x ∈ _record) { { ...x, a = 1 } } else { { a = 1 } }
            }
            let pred_cmp(pos p: Pos): bool => p < 100 && -p < 0;
            "#,
        )
        .expect("stage");
    let mut store = IrStore::new();
    for name in ["narrow_cmp", "narrow_ret", "narrow_rec", "pred_cmp"] {
        let f_val = engine.evaluator.env.get(name).unwrap().value.clone();
        let rep =
            chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, name, &f_val, None)
                .expect("compile");
        assert!(
            rep.is_error_free(),
            "{name} should be error-free, got violations: {:?}",
            rep.violations
        );
    }

    // 2. Open-mode loop back-edge must invalidate pre-loop open-trait negative facts
    // when a RegistryBarrier occurs later in the loop body.
    let mut engine2 = make_engine();
    engine2
        .eval_source(
            "<open-loop-barrier>",
            r#"
            let T = trait(Self) { m: (pos self: Self) -> int };
            let reg() {
                impl T for int { m(pos self: int): int => self }
            }
            let f(pos x: int): int {
                if (x ∈ ~T) {
                    let mut i: int = 0;
                    while (i < 2) {
                        let y: ~T = x;
                        reg();
                        i += 1;
                    }
                }
                0
            }
            "#,
        )
        .expect("stage open loop");
    let f_val = engine2.evaluator.env.get("f").unwrap().value.clone();
    let mut store2 = IrStore::new();
    let iid = chirp::ir::refine_open(&mut store2, &mut engine2.evaluator, "f", &f_val, None)
        .expect("refine_open");
    let mut vm = IrVm::new(&store2, &mut engine2.evaluator);
    let err = vm
        .exec_instance(iid, &[], &[Value::Int(chirp::model::ChirpInt::Small(1))])
        .expect_err("iteration 2 must trap Error after reg() implemented T for int");
    assert!(matches!(err, chirp::eval::Signal::Trap(t) if t.kind == TrapKind::Error));
}

#[test]
fn audit_fix_lowering_edge_cases_enum_path_assign_decls_and_continue() {
    // 1. Path-assigning an enum nature must trap Error BEFORE evaluating RHS.
    let mut engine2 = make_engine();
    let err = engine2
        .eval_source(
            "<enum-path-assign>",
            r#"
            let E = enum { a };
            let mut e: _any = E;
            e.a = _panic("should not evaluate rhs");
            "#,
        )
        .expect_err("path-assigning enum nature must trap Error before RHS panic");
    assert_eq!(err.kind, TrapKind::Error);

    // 3. Top-level final shadowing & `_`-prefix check must run BEFORE RHS evaluation,
    // and top-level destructuring must not commit partial bindings on error.
    let mut engine3 = make_engine();
    let err = engine3
        .eval_source(
            "<top-final-before-rhs>",
            r#"
            let final x = 1;
            let x = _panic("should not evaluate rhs");
            "#,
        )
        .expect_err("top-level final shadowing must trap Error before RHS");
    assert_eq!(err.kind, TrapKind::Error);

    let mut engine4 = make_engine();
    let err = engine4
        .eval_source(
            "<top-destr-atomic>",
            r#"
            let final b = 0;
            let { a, b } = { a = 1, b = 2 };
            "#,
        )
        .expect_err("destructuring shadowing final b must trap");
    assert_eq!(err.kind, TrapKind::Error);
    assert!(
        engine4.evaluator.env.get("a").is_none(),
        "partial binding `a` must not be committed when `b` fails declaration check"
    );

    // 4. Lambda and PredicateSet `_`-prefix check must run before subexpressions.
    let mut engine5 = make_engine();
    let err = engine5
        .eval_source(
            "<lambda-underscore>",
            r#"let f = fn(_x: _panic("boom")) => 1;"#,
        )
        .expect_err("lambda param _x must trap Error before constraint panic");
    assert_eq!(err.kind, TrapKind::Error);

    let mut engine6 = make_engine();
    let err = engine6
        .eval_source(
            "<pred-underscore>",
            r#"let s = { _x: _panic("boom") | true };"#,
        )
        .expect_err("predicate set var _x must trap Error before domain panic");
    assert_eq!(err.kind, TrapKind::Error);

    // 5. `continue #a` inside shadowing `do #a` must trap instead of continuing outer `for #a`.
    let mut engine7 = make_engine();
    let err = engine7
        .eval_source(
            "<continue-shadow-do>",
            r#"
            for #a (i in [1, 2]) {
                do #a {
                    continue #a;
                };
            }
            "#,
        )
        .expect_err("continue #a targeting shadowing do #a must trap Error");
    assert_eq!(err.kind, TrapKind::Error);
}

#[test]
fn while_condition_break_and_continue_target_inner_while() {
    assert_ir_value(
        r#"
        let mut outer_runs: int = 0;
        let mut inner_steps: int = 0;
        for (i ∈ 1..=2) {
            outer_runs += 1;
            let mut k: int = 0;
            while (do {
                k += 1;
                if (k == 2) { continue; }
                if (k >= 4) { break; }
                true
            }) {
                inner_steps += 1;
            }
        }
        outer_runs * 10 + inner_steps
        "#,
        "24",
    );
}

#[test]
fn open_trait_detection_handles_recursive_knots_and_indirect_captures() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<open-trait-recursive-and-indirect>",
            r#"
            let OpenT = trait(Self) { tag: (pos self: Self) -> int };
            let box_t = { t = OpenT };
            let IndirectPred = { x: int | x ∈ box_t.t };
            let check_indirect(pos x: int): bool => x ∈ IndirectPred;

            let m = mutual {
                S = { x: int | pred(x) },
                pred = fn(pos x: int): bool => if (x <= 0) { false } else { x ∉ S && false },
            };
            let check_rec(pos x: int): bool => x ∈ m.S;
            "#,
        )
        .expect("setup must succeed");

    let mut store = chirp::ir::IrStore::new();
    let check_rec_val = engine.evaluator.env.get("check_rec").unwrap().value.clone();
    // Must not stack-overflow when refining over a cyclic RecursiveKnot predicate.
    let _rec_iid = chirp::ir::refine_open(
        &mut store,
        &mut engine.evaluator,
        "check_rec",
        &check_rec_val,
        None,
    )
    .expect("refine_open on recursive knot predicate must succeed without stack overflow");

    let check_ind_val = engine
        .evaluator
        .env
        .get("check_indirect")
        .unwrap()
        .value
        .clone();
    let ind_iid = chirp::ir::refine_open(
        &mut store,
        &mut engine.evaluator,
        "check_indirect",
        &check_ind_val,
        None,
    )
    .expect("refine_open on indirect open-trait predicate must succeed");
    // In open mode, `x ∈ IndirectPred` must NOT be folded to `false` (an impl could be added later).
    let has_in_op = store.instance(ind_iid).blocks.iter().any(|bb| {
        bb.insts.iter().any(|inst| {
            matches!(
                inst.op,
                chirp::ir::Op::Binary {
                    op: chirp::syntax::ast::BinaryOp::In,
                    ..
                }
            )
        })
    });
    assert!(
        has_in_op,
        "indirect open-trait predicate must not be folded away in Open mode"
    );
}

#[test]
fn env_revision_bumps_on_frame_switches_and_open_verify_rejects_open_trait_in() {
    let mut engine = make_engine();
    let rev0 = engine.evaluator.env.env_revision();
    engine.evaluator.env.push_frame();
    let rev1 = engine.evaluator.env.env_revision();
    engine.evaluator.env.pop_frame();
    let rev2 = engine.evaluator.env.env_revision();
    assert_ne!(rev0, rev1, "push_frame must bump env_revision");
    assert_ne!(rev1, rev2, "pop_frame must bump env_revision");

    engine
        .eval_source(
            "<open-verify-trait>",
            r#"
            let T = trait(Self) { id: (pos self: Self) -> int };
            let f(pos x: int): bool => x ∈ ~T;
            "#,
        )
        .expect("setup must succeed");

    let f_val = engine.evaluator.env.get("f").unwrap().value.clone();
    let mut store = chirp::ir::IrStore::new();
    let open_iid = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "f", &f_val, None)
        .expect("refine_open must succeed");
    let open_report = chirp::ir::verify_reachable_instances(&store, open_iid);
    assert!(
        open_report.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UnresolvedTraitDispatch
        )),
        "Open-mode verify_reachable_instances must not accept `x ∈ ~OpenTrait` as error-free"
    );

    let frozen_report =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "f", &f_val, None)
            .expect("compile_snapshot must succeed");
    assert!(
        frozen_report.is_error_free(),
        "Frozen-snapshot compile_snapshot must accept `x ∈ ~T`, got: {:?}",
        frozen_report.violations
    );
}

#[test]
fn inline_direct_call_does_not_inline_promise_belongs_and_runtime_picks_open_instance() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<promise-belongs-no-inline>",
            r#"
            let helper(pos x: int): int {
                _promise(x ∈ int);
                x + 1
            }
            let caller(pos x: int): int => helper(x);
            "#,
        )
        .expect("setup must succeed");

    let caller_val = engine.evaluator.env.get("caller").unwrap().value.clone();
    let mut store = chirp::ir::IrStore::new();
    let report = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "caller",
        &caller_val,
        None,
    )
    .expect("compile_snapshot must succeed");
    assert!(report.is_error_free());
    // `helper` contains `PromiseBelongs`, so `caller` must retain `DirectCall` rather than inlining it.
    let caller_has_direct_call = store.instance(report.entry).blocks.iter().any(|bb| {
        bb.insts
            .iter()
            .any(|i| matches!(i.op, chirp::ir::Op::DirectCall { .. }))
    });
    assert!(
        caller_has_direct_call,
        "callee containing PromiseBelongs must not be inlined across call frames"
    );

    // Verify `default_open_instance` ignores frozen/specialized instances on the same template.
    let helper_val = engine.evaluator.env.get("helper").unwrap().value.clone();
    let Value::Computation(helper_comp) = &helper_val else {
        panic!("expected computation");
    };
    let tid = chirp::ir::Lowerer::lower_user_lambda(&mut store, "helper", helper_comp)
        .expect("lowering helper must succeed");
    let frozen_iid = store.materialize(chirp::ir::SpecializationKey {
        template: tid,
        capture_constraints: vec![],
        arg_constraints: vec![Value::Nature(chirp::model::Nature::Int)],
        registry_mode: chirp::ir::RegistryMode::FrozenSnapshot {
            revision: (0, 0, 0, true),
            env_revision: 0,
        },
    });
    assert!(
        store.default_open_instance(tid) != Some(frozen_iid),
        "default_open_instance must not return a frozen/specialized instance"
    );
}
