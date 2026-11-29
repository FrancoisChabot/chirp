mod common;

use common::{expect_core_error, run_core_stdout};

#[test]
fn make_trait_interface_of_and_cyclic_resolution() {
    let out = run_core_stdout(
        r#"
        let addition = _make_trait(fn(Self: _nature) => struct {
            zero: Self,
            add: fn((left: Self, right: Self) -> Self),
        });
        let iface1 = _interface_of(addition)(int);
        let iface2 = _interface_of(addition)(int);
        _print(iface1 == iface2);

        _implement(
            trait = addition,
            on = int,
            impl = iface1(
                zero = 0,
                add = fn(left: int, right: int) => left + right,
            )
        );
        _print(_implements(trait=addition, nature=int));
        _print(42 ∈ addition);
        _print("hi" ∈ addition);
        _print(_implementation(trait=addition, nature=int).add(left=20, right=22));
        "#,
    );
    assert_eq!(out, "true\ntrue\ntrue\nfalse\n42\n");

    // Calling `_make_trait` with an impure factory or wrong parameter space traps with error
    expect_core_error(
        r#"
        let bad_trait = _make_trait(fn(Self: _nature) => do {
            _print("side effect");
            struct { x: Self }
        });
        "#,
    );
    expect_core_error(
        r#"
        let bad_trait = _make_trait(fn(Self: int) => struct { x: Self });
        "#,
    );
    expect_core_error(
        r#"
        let bad_trait = _make_trait(fn(Self: _nature | true) => struct { x: Self });
        "#,
    );

    // Zero-arg struct construction when all slots have defaults
    let zero_arg = run_core_stdout(
        r#"
        let vec3 = struct { x: int = 1, y: int = 2, z: int = 3 };
        let v = vec3();
        _print(v.x + v.y + v.z);
        "#,
    );
    assert_eq!(zero_arg, "6\n");
}

#[test]
fn cyclic_interface_resolution_api_trap() {
    use chirp::model::{Computation, Nature, Record, Shape, Value};
    use chirp::syntax::ast::{Expr, ExprKind, Stmt, StmtKind};
    use chirp::syntax::OriginId;
    use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    // Build a trait whose factory recursively calls `_interface_of` on itself via evaluator directly,
    // verifying `resolve_interface` catches direct/indirect cycles cleanly!
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let cfg = EngineConfig {
        load_boot: false,
        ..Default::default()
    };
    let mut engine = Engine::new(cfg, io).unwrap();
    engine.seed_core_prelude();

    let mut fields = BTreeMap::new();
    fields.insert("Self".to_string(), Value::Nature(Nature::Nature));
    let ps = Rc::new(Shape {
        fields,
        predicate: None,
    });
    let span = chirp::diag::Span::new(chirp::diag::FileId(0), 0, 0);
    let body = Rc::new(Stmt {
        span,
        kind: StmtKind::Expr(Expr {
            span,
            kind: ExprKind::StructDef {
                origin: OriginId::Builtin(999),
                slots: vec![],
                predicate: None,
            },
        }),
    });
    let comp = Rc::new(Computation::UserLambda {
        origin: OriginId::Builtin(998),
        param_space: ps,
        param_defaults: Rc::new(Record::empty()),
        param_order: vec![],
        param_names: vec!["Self".to_string()],
        captures: vec![],
        lexical_finals: Rc::default(),
        result_constraint: None,
        body,
    });
    let tr = Rc::new(chirp::model::Trait {
        origin: OriginId::Builtin(997),
        factory: comp,
    });
    engine
        .evaluator
        .registry
        .push_resolving(tr.clone(), Nature::Int);
    let err = engine
        .evaluator
        .resolve_interface(&tr, &Nature::Int, None)
        .expect_err("expected cyclic interface resolution trap");
    let trap = engine.evaluator.finish_trap(err);
    assert_eq!(trap.kind, TrapKind::Error);
    assert!(trap.message.contains("cyclic"));
}

#[test]
fn trait_registration_monotonicity_and_sealing() {
    let out = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { tag: int });
        let t_int = _interface_of(T)(int);
        let impl_int = t_int(tag = 7);

        _implement(trait=T, on=int, impl=impl_int);
        // Repeating the exact same implementation before seal is a no-op
        _implement(trait=T, on=int, impl=t_int(tag = 7));

        _seal_trait(T);
        // Repeating the exact same implementation AFTER seal is STILL a no-op!
        _implement(trait=T, on=int, impl=t_int(tag = 7));
        _print(_implements(trait=T, nature=int));
        "#,
    );
    assert_eq!(out, "true\n");

    // Adding a new nature after sealing is an error
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { tag: int });
        _seal_trait(T);
        _implement(trait=T, on=int, impl=_interface_of(T)(int)(tag = 1));
        "#,
    );

    // Registering a conflicting implementation for an already-registered pair is an error
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { tag: int });
        let t_int = _interface_of(T)(int);
        _implement(trait=T, on=int, impl=t_int(tag = 1));
        _implement(trait=T, on=int, impl=t_int(tag = 2));
        "#,
    );
}

#[test]
fn registry_stability_for_open_and_sealed_traits() {
    // Open trait absence in branch/expression is allowed, and `int ∪ (~T)` is allowed on persistent binding.
    let out = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        _print(42 ∈ (~T));
        let ok: int ∪ (~T) = 42;
        _print(ok);

        _seal_trait(T);
        let persistent: ~T = 42;
        let box_s = struct { x: ~T };
        let b = box_s(x = 42);
        _print(persistent);
        _print(b.x);
        "#,
    );
    assert_eq!(out, "true\n42\n42\n42\n");

    // Persistent binding to `~T` while `T` is open traps with error
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let bad: ~T = 42;
        "#,
    );

    // Struct construction with `~T` slot while `T` is open traps with error
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let box_s = struct { x: ~T };
        box_s(x = 42);
        "#,
    );

    // Fresh interface resolution depending on open-trait absence traps until sealed
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let U = _make_trait(fn(Self: _nature)
            if (_implements(trait=T, nature=Self)) { struct { a: int } }
            else { struct { b: int } }
        );
        _interface_of(U)(int);
        "#,
    );

    let sealed_iface = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let U = _make_trait(fn(Self: _nature)
            if (_implements(trait=T, nature=Self)) { struct { a: int } }
            else { struct { b: int } }
        );
        _seal_trait(T);
        let s = _interface_of(U)(int)(b = 9);
        _print(s.b);
        "#,
    );
    assert_eq!(sealed_iface, "9\n");
}

#[test]
fn transient_predicate_evaluation_rules_from_spec() {
    let out = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let D = ~T;

        let inline_shape = has { x: D | x != 0 };
        _print({x = 42} ∈ inline_shape);

        let non_zero(pos x) => x != 0;
        let ok_shape = has { x: D | non_zero(x) };
        _print({x = 42} ∈ ok_shape);

        // Local let inside inline shape predicate is transient
        let local_shape = has { x: D | do { let y: D = x; y != 0 } };
        _print({x = 42} ∈ local_shape);
        "#,
    );
    assert_eq!(out, "true\ntrue\ntrue\n");

    // Extracted helper repeating D on its parameter traps while T is open
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let D = ~T;
        let non_zero_d(pos x: D) => x != 0;
        let err_shape = has { x: D | non_zero_d(x) };
        {x = 42} ∈ err_shape;
        "#,
    );

    // Succeeds once T is sealed!
    let out2 = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { v: int });
        let D = ~T;
        let non_zero_d(pos x: D) => x != 0;
        let err_shape = has { x: D | non_zero_d(x) };
        _seal_trait(T);
        _print({x = 42} ∈ err_shape);
        "#,
    );
    assert_eq!(out2, "true\n");
}

#[test]
fn signature_belonging_and_effectful_trait_registration() {
    let out = run_core_stdout(
        r#"
        let noop() => do {};
        _print(noop ∈ fn(()));
        _print(noop ∈ fn(() -> int));

        let foo(v: int) => "hello!";
        _print(foo ∈ fn((v: 0..=255) -> string));
        _print(foo ∈ fn((v: int) -> int));

        // Effectful callable registers its result's nature on open trait T before returning
        let T = _make_trait(fn(Self: _nature) => struct { id: int });
        let t_int = _interface_of(T)(int);
        let eff() => do {
            _implement(trait=T, on=int, impl=t_int(id = 1));
            42
        };
        _print(_is_pure(eff));
        _print(eff ∈ fn(() -> T));
        "#,
    );
    assert_eq!(out, "true\nfalse\ntrue\nfalse\nfalse\ntrue\n");
}

#[test]
fn trait_exclusion_and_registry_stability() {
    let out = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { id: int });
        let Password = struct { secret: string };
        _exclude(trait=T, on=Password);
        _exclude(trait=T, on=Password);

        let pw = Password(secret = "abc");
        let hidden: ~T = pw;
        _print(_implements(trait=T, nature=Password));
        _print(hidden == pw);

        // Sealing T then excluding another unimplemented nature is a no-op
        _seal_trait(T);
        _exclude(trait=T, on=string);
        _print(_implements(trait=T, nature=string));
        "#,
    );
    assert_eq!(out, "false\ntrue\nfalse\n");

    // Non-excluded nature still fails registry stability on `~T` while `T` is open
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { id: int });
        let Password = struct { secret: string };
        _exclude(trait=T, on=Password);
        let bad: ~T = 42;
        "#,
    );

    // `_implement` checks exclusion before interface resolution
    expect_core_error(
        r#"
        let T = _make_trait(fn(Self: _nature) => 42);
        _exclude(trait=T, on=int);
        _implement(trait=T, on=int, impl=0);
        "#,
    );

    // Excluding a built-in trait implementation (`_Set` on `_nature`, `_Callable` on `_lambda`) is an error
    expect_core_error(
        r#"
        let s = {1, 2};
        _exclude(trait=_Set, on=_nature_of(s));
        "#,
    );
}
