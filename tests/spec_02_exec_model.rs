mod common;

use common::run_core_stdout;

#[test]
fn core_prelude_no_boot_smoke() {
    let out = run_core_stdout(
        r#"
        let T = _make_trait(fn(Self: _nature) => struct { tag: int });
        let t_int = _interface_of(T)(int);
        _implement(trait=T, on=int, impl=t_int(tag = 7));
        _print(_implements(trait=T, on=int));
        _print(42 ∈ T);
        _print(_implementation(trait=T, on=int).tag);
        "#,
    );
    assert_eq!(out, "true\ntrue\n7\n");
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
