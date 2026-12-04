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
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    vm.exec_instance(iid, &[], &[])
        .map_err(|sig| engine.evaluator.finish_trap(sig))
}

fn assert_parity_value(body: &str, expected: &str) {
    let wrapped = format!("let entry() => do {{ {body} }};");

    let mut unrefined_engine = make_engine();
    unrefined_engine
        .eval_source("<unrefined-stage>", &wrapped)
        .unwrap_or_else(|t| panic!("stage failed on:\n{wrapped}\ntrap: {t}"));
    let entry_val = unrefined_engine.evaluator.env.get("entry").unwrap().value.clone();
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
        .unwrap_or_else(|sig| panic!("unrefined IR VM failed: {}", unrefined_engine.evaluator.finish_trap(sig)));

    let mut refined_engine = make_engine();
    refined_engine
        .eval_source("<refined-stage>", &wrapped)
        .expect("refined stage");
    let refined_entry = refined_engine.evaluator.env.get("entry").unwrap().value.clone();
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
        .unwrap_or_else(|sig| panic!("refined IR VM failed: {}", refined_engine.evaluator.finish_trap(sig)));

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

fn assert_parity_trap(src: &str, expected_kind: TrapKind) {
    let mut eval_engine = make_engine();
    let eval_err = eval_engine
        .eval_source("<eval-test>", src)
        .expect_err("expected eval_source trap");
    assert_eq!(eval_err.kind, expected_kind);

    let mut ir_engine = make_engine();
    let ir_err = run_ir_module(&mut ir_engine, src).expect_err("expected IR module trap");
    assert_eq!(ir_err.kind, expected_kind);
}

#[test]
fn parity_arithmetic_and_bindings() {
    assert_parity_value(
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
fn parity_while_loop_and_control_flow() {
    assert_parity_value(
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
fn parity_labeled_do_and_nested_loops() {
    assert_parity_value(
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
fn parity_match_and_short_circuit() {
    assert_parity_value(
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
fn parity_records_destructuring_and_pipes() {
    assert_parity_value(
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
fn parity_staged_function_call() {
    let mut engine = make_engine();
    engine
        .eval_source(
            "<stage>",
            r#"
            let add_one(pos x: int): int => x + 1;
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
fn parity_traps_error_and_panic() {
    // Constraint violation -> Error
    assert_parity_trap(
        r#"
        let mut x: u8 = 250;
        x += 10;
        x;
        "#,
        TrapKind::Error,
    );

    // Division by zero -> Error
    assert_parity_trap("10 / 0;", TrapKind::Error);

    // Non-exhaustive match -> Error
    assert_parity_trap(
        r#"
        match (5) {
            {0} => 1,
            {1} => 2,
        };
        "#,
        TrapKind::Error,
    );

    // Failed _promise -> Panic
    assert_parity_trap(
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
    let safe_fn = engine.evaluator.env.get("safe_count").unwrap().value.clone();
    let safe_report =
        chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "safe_count", &safe_fn, None)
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

    let color_code = engine.evaluator.env.get("color_code").unwrap().value.clone();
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
    let r_bad = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "bad_div",
        &bad_div,
        None,
    )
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
        .staged_origin_templates
        .iter()
        .find(|(o, _, _)| *o == id_comp.origin())
        .map(|(_, _, tid)| *tid)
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
        .staged_origin_templates
        .iter()
        .find(|(o, _, _)| *o == bump_comp.origin())
        .map(|(_, _, tid)| *tid)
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
    let r_sum = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "rec.sum",
        &sum_fn,
        None,
    )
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
    assert!(vm.stats.direct_calls >= 10, "recursive calls should be DirectCall");

    // 2. Snapshot 1: `Tag` implemented for `int` only -> `tag_int` succeeds, `tag_str` fails.
    let tag_int = engine.evaluator.env.get("tag_int").unwrap().value.clone();
    let r_ti = chirp::ir::compile_snapshot(
        &mut store,
        &mut engine.evaluator,
        "tag_int",
        &tag_int,
        None,
    )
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
    let bench_fn = engine.evaluator.env.get("bench_loop").unwrap().value.clone();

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
fn parity_for_loops_break_continue_and_shadowing() {
    assert_parity_value(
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
    assert_parity_trap(
        r#"
        for (x ∈ [1, 2, 3]) {
            let y = x;
        }
        "#,
        TrapKind::Error,
    );
}

#[test]
fn parity_indexed_and_struct_path_assignment() {
    assert_parity_value(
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
    assert_parity_trap(
        r#"
        let mut arr: _seq_of(int) = [1, 2];
        arr[5] = 99;
        "#,
        TrapKind::Error,
    );
    // Struct path assignment violating invariant must trap with Error.
    assert_parity_trap(
        r#"
        let Span = struct { pos lo: int, pos hi: int | lo <= hi };
        let mut s: Span = Span(1, 5);
        s.lo = 10;
        "#,
        TrapKind::Error,
    );
}

#[test]
fn parity_spread_calls() {
    assert_parity_value(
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
    assert_parity_trap(
        r#"
        let f(a: int) => a;
        f(...42);
        "#,
        TrapKind::Error,
    );
}

#[test]
fn parity_defs_enum_struct_trait_impl_shapes_predicates() {
    assert_parity_value(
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
fn parity_param_space_signatures_and_predicated_dependent_lambdas() {
    assert_parity_value(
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
    assert_parity_trap(
        r#"
        let diff = fn(pos a: int, pos b: int | a <= b): int => b - a;
        diff(10, 3);
        "#,
        TrapKind::Error,
    );
    // Dependent result constraint violation must trap with Error.
    assert_parity_trap(
        r#"
        let bad = fn(T: _nature, x: int): T => x;
        bad(T = string, x = 5);
        "#,
        TrapKind::Error,
    );
}

#[test]
fn parity_mutual_recursion_and_dead_code_traps() {
    assert_parity_value(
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
fn refine_newly_lowered_ops_preserves_parity() {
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
            Ok(tid) => {
                // Also verify pretty-printing works on every lowered template.
                let _dumped = chirp::ir::dump_template(store.template(tid));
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
    let err2 = eval_source_err(
        "let x = do #lbl { if (true) { break #lbl; } break #lbl 42; };",
    );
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
    assert!(matches!(res, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(10)));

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
    assert!(matches!(res2, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(10)));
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
    assert!(matches!(res, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(40)));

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
    let err = eval_source_err("let outer() { let final x = 1; let inner(pos x: int) => x; } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Nested lambda local let
    let err = eval_source_err("let outer() { let final x = 1; let inner() { let x = 2; x }; inner(); } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Nested trait self_param
    let err = eval_source_err("let outer() { let final Self = 1; let T = trait(Self) { m: (pos self: Self) -> int }; } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Nested predicate set var
    let err = eval_source_err("let outer() { let final x = 1; let S = { x: int | x > 0 }; } outer();");
    assert_eq!(err.kind, TrapKind::Error);

    // Dependent result constraint
    let err = eval_source_err("let outer() { let final x = 1; let f(pos a: int): { x: int | x > 0 } => a; } outer();");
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
    assert!(matches!(res, Completion::Value(Value::Int(ref i)) if i == &chirp::model::ChirpInt::Small(4)));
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
    assert_ne!(tid1, tid2, "templates with distinct result constraints must not alias");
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
    use chirp::ir::{BasicBlock, BlockId, BlockParam, Inst, Op, Template, TemplateId, Terminator, ValId};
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
        matches!(store.instance(iid).summary.result_constraint, Value::UniversalSet),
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
    let r1 = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "check_sub", &sub_val, None)
        .expect("compile check_sub");
    assert!(r1.is_error_free());
    // Must not fold `else { x == 2 }` to unreachable or constant false.
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out = vm
        .exec_instance(r1.entry, &[], &[Value::Int(chirp::model::ChirpInt::Small(2))])
        .expect("exec check_sub(2)");
    assert!(matches!(out, Completion::Value(Value::Bool(true))));

    let comp_val = engine.evaluator.env.get("check_comp").unwrap().value.clone();
    let r2 = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "check_comp", &comp_val, None)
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
        assert!(
            !rep.is_error_free(),
            "{name} must NOT be proved error-free"
        );
    }

    // Dependent result constraint must not be bypassed by devirtualization.
    let call_dep = engine.evaluator.env.get("call_dep").unwrap().value.clone();
    let rep_dep = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "call_dep", &call_dep, None)
        .expect("compile call_dep");
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let res = vm.exec_instance(rep_dep.entry, &[], &[]);
    assert!(res.is_err(), "dep_fn(5) returning 6 must still fail dependent result check");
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
    let open_pf = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "p_false", &pf_val, None)
        .expect("refine_open");
    assert_eq!(store.instance(open_pf).summary.remaining_trap_errors, 0);
    assert_eq!(store.instance(open_pf).summary.remaining_promises, 1);

    // In FrozenSnapshot mode, `_promise(false)` folds to TrapError.
    let frozen_pf = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "p_false", &pf_val, None)
        .expect("compile_snapshot");
    assert!(!frozen_pf.is_error_free());
    assert!(frozen_pf.violations.iter().any(|v| matches!(
        v.kind,
        chirp::ir::StaticViolationKind::ProvableTrapError(_)
    )));

    // In Open mode, `1 ∈ OpenT` must NOT constant-fold to `false`.
    let open_in_val = engine.evaluator.env.get("open_in").unwrap().value.clone();
    let open_in_inst = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "open_in", &open_in_val, None)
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
    assert!(bad_len.is_err(), "expected arg_constraints length mismatch error");

    // 3. FrozenSnapshot revision invalidation after registering new `impl`
    let r1 = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "use_t", &use_t, None)
        .expect("compile_snapshot 1");
    assert!(matches!(
        singleton_of(&store.instance(r1.entry).summary.result_constraint),
        Some(Value::Bool(false))
    ));

    engine
        .eval_source("<sec2-impl>", "impl T for int { m(pos self: int): int => self }")
        .expect("impl T for int");
    let r2 = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "use_t", &use_t, None)
        .expect("compile_snapshot 2");
    assert_ne!(r1.entry, r2.entry, "snapshot after new impl must not reuse stale cache");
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
    let fn_val = engine.evaluator.env.get("invoke_opaque").unwrap().value.clone();
    let mut store = IrStore::new();
    let rep = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "invoke_opaque", &fn_val, None)
        .expect("compile");
    assert!(
        rep.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UnresolvedDynamicCall
        )),
        "expected UnresolvedDynamicCall, got {:?}",
        rep.violations
    );

    // Build a Template containing Op::TraitDispatch and verify StaticViolationKind::UnresolvedTraitDispatch.
    use chirp::ir::{BasicBlock, BlockId, BlockParam, Inst, Op, Template, TemplateId, Terminator, ValId};
    let v0 = ValId(0);
    let v1 = ValId(1);
    let v2 = ValId(2);
    let tpl = Template {
        id: TemplateId(0),
        name: "unresolved_td".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: vec!["tr".to_string(), "x".to_string()],
        param_order: vec!["tr".to_string(), "x".to_string()],
        declared_param_constraints: Default::default(),
        declared_result_constraint: None,
        blocks: vec![BasicBlock {
            id: BlockId(0),
            params: vec![
                BlockParam {
                    val: v0,
                    name: Some("tr".to_string()),
                    declared_constraint: None,
                },
                BlockParam {
                    val: v1,
                    name: Some("x".to_string()),
                    declared_constraint: None,
                },
            ],
            insts: vec![Inst {
                result: Some(v2),
                span: None,
                op: Op::TraitDispatch {
                    trait_val: v0,
                    field: "m".to_string(),
                    unnamed: vec![v1],
                    named: Vec::new(),
                },
            }],
            term: Terminator::Return(Some(v2)),
            is_loop_header: false,
        }],
        next_val: 3,
    };
    let tid = store.add_template(tpl);
    let iid = store.materialize(SpecializationKey {
        template: tid,
        capture_constraints: Vec::new(),
        arg_constraints: vec![Value::UniversalSet, Value::UniversalSet],
        registry_mode: RegistryMode::FrozenSnapshot {
            revision: engine.evaluator.registry.revision(),
        },
    });
    let td_rep = chirp::ir::verify_reachable_instances(&store, iid);
    assert!(
        td_rep.violations.iter().any(|v| matches!(
            v.kind,
            chirp::ir::StaticViolationKind::UnresolvedTraitDispatch
        )),
        "expected UnresolvedTraitDispatch, got {:?}",
        td_rep.violations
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
        .eval_source("<edge-open-impl>", "impl T for int { m(pos self: int): int => self }")
        .expect("impl");
    let iid2 = chirp::ir::refine_open(&mut store, &mut engine.evaluator, "test_open", &f_val, None)
        .expect("refine_open 2");
    assert_ne!(iid1, iid2, "new impl must advance revision and materialize new instance");
    assert_ne!(rev1, store.instance(iid2).summary.refined_at_revision);
}

#[test]
fn edge_guards_has_field_can_index_can_deref_invariant() {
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
    let r_idx = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "idx_bad", &idx_bad, None)
        .expect("compile idx_bad");
    assert!(r_idx.violations.iter().any(|v| matches!(
        v.kind,
        chirp::ir::StaticViolationKind::UndischargedGuard("GuardCanIndex")
    )));

    let deref_bad = engine.evaluator.env.get("deref_bad").unwrap().value.clone();
    let r_deref = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "deref_bad", &deref_bad, None)
        .expect("compile deref_bad");
    assert!(r_deref.violations.iter().any(|v| matches!(
        v.kind,
        chirp::ir::StaticViolationKind::UndischargedGuard("GuardCanDeref")
    )));

    // Verify GuardInvariant is reported as UndischargedGuard("GuardInvariant") by verify_reachable_instances.
    use chirp::ir::{BasicBlock, BlockId, BlockParam, GuardOp, Inst, Op, Template, TemplateId, Terminator, ValId};
    let v0 = ValId(0);
    let v1 = ValId(1);
    let tpl = Template {
        id: TemplateId(0),
        name: "inv_guard".to_string(),
        origin: None,
        capture_names: Vec::new(),
        param_names: vec!["x".to_string(), "p".to_string()],
        param_order: vec!["x".to_string(), "p".to_string()],
        declared_param_constraints: Default::default(),
        declared_result_constraint: None,
        blocks: vec![BasicBlock {
            id: BlockId(0),
            params: vec![
                BlockParam {
                    val: v0,
                    name: Some("x".to_string()),
                    declared_constraint: None,
                },
                BlockParam {
                    val: v1,
                    name: Some("p".to_string()),
                    declared_constraint: None,
                },
            ],
            insts: vec![Inst {
                result: None,
                span: None,
                op: Op::Guard(GuardOp::Invariant {
                    val: v0,
                    predicate: v1,
                }),
            }],
            term: Terminator::Return(Some(v0)),
            is_loop_header: false,
        }],
        next_val: 2,
    };
    let tid = store.add_template(tpl);
    let iid = store.materialize(SpecializationKey {
        template: tid,
        capture_constraints: Vec::new(),
        arg_constraints: vec![Value::UniversalSet, Value::UniversalSet],
        registry_mode: RegistryMode::FrozenSnapshot {
            revision: engine.evaluator.registry.revision(),
        },
    });
    let inv_rep = chirp::ir::verify_reachable_instances(&store, iid);
    assert!(inv_rep.violations.iter().any(|v| matches!(
        v.kind,
        chirp::ir::StaticViolationKind::UndischargedGuard("GuardInvariant")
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
    let check_even = engine.evaluator.env.get("check_even").unwrap().value.clone();
    let mut store = IrStore::new();
    let rep = chirp::ir::compile_snapshot(&mut store, &mut engine.evaluator, "check_even", &check_even, None)
        .expect("compile check_even");
    let mut vm = IrVm::new(&store, &mut engine.evaluator);
    let out6 = vm
        .exec_instance(rep.entry, &[], &[Value::Int(chirp::model::ChirpInt::Small(6))])
        .expect("exec 6");
    assert!(matches!(out6, Completion::Value(Value::Bool(true))));
    let out7 = vm
        .exec_instance(rep.entry, &[], &[Value::Int(chirp::model::ChirpInt::Small(7))])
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
        .exec_instance(rep.entry, &[], &[Value::Int(chirp::model::ChirpInt::Small(10))])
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
