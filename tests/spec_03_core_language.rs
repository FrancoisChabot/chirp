mod common;

use chirp::EngineConfig;
use common::{expect_core_error, run_core_with_config};

#[test]
fn set_comparisons_mandatory_floor_with_zero_budget() {
    let cfg = EngineConfig {
        proof_budget: 0,
        ..Default::default()
    };

    // Internal subset proofs tested via signature belonging:
    // `(fn(x: B) => 0) ∈ (x: A) -> int` checks `A ⊆ B`.
    let (res, stdout) = run_core_with_config(
        r#"
        _print((fn(x: int) => 0) ∈ (x: int) -> {0});
        _print((fn(x: {3, 2, 1}) => 0) ∈ (x: {1, 2}) -> {0});
        _print((fn(x: {1, 2}) => 0) ∈ (x: {3, 2, 1}) -> {0});
        "#,
        cfg.clone(),
    );
    res.expect("mandatory floor must succeed even with proof_budget = 0");
    assert_eq!(stdout, "true\ntrue\nfalse\n");

    let (result, output) = run_core_with_config(
        r#"
        _print((fn(x: int) => 0) ∈ (x: 0..=10) -> int);
        _print((fn(pos x: {1, 2, 3}, extra: int = 0): int => x) ∈ (pos x: 1..=3) -> int);
        _print((fn(x: {1, 3}) => 0) ∈ fn((x: 1..=3)));
        _print((fn(x: {}) => 0) ∈ fn((x: 2..1)));
        _print((fn(x: >=0) => 0) ∈ fn((x: >=1)));
        "#,
        cfg,
    );
    result.unwrap();
    assert_eq!(output, "true\ntrue\nfalse\ntrue\ntrue\n");

    expect_core_error(
        r#"
        let a = { x: int | x % 2 == 0 };
        let b = { x: int | x % 4 == 0 };
        (fn(x: a) => 0) ∈ (x: b) -> int;
        "#,
    );
}

#[test]
fn integer_proofs_compose_with_sequence_constraints_at_zero_budget() {
    let cfg = EngineConfig {
        proof_budget: 0,
        ..Default::default()
    };
    let (result, output) = common::run_with_config(
        r#"
        let io = _import("std/io");
        io.print((fn(x: _seq_of(int)) => 0) ∈ (x: has [1..=3, {5}]) -> int);
        io.print((fn(x: _seq_of(>=0)) => 0) ∈ (x: _seq_of(1..=3)) -> int);
    "#,
        cfg,
    );
    result.unwrap();
    assert_eq!(output, "true\ntrue\n");
}
