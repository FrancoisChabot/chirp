mod common;

use chirp::EngineConfig;
use common::{expect_core_error, run_core_stdout, run_core_with_config};

#[test]
fn closures_capture_by_value_and_isolate_mutations() {
    let out = run_core_stdout(
        r#"
        let mut delta: int = 5;
        let make_adder(pos d: int) => fn(pos x: int) => x + d;
        let add_five = make_adder(delta);
        delta = 100;
        _print(add_five(10));
        _print(make_adder(5) == make_adder(5));
        _print(make_adder(5) == make_adder(6));
        "#,
    );
    assert_eq!(out, "15\ntrue\nfalse\n");

    // Reassigning a captured binding inside a lambda is an error.
    expect_core_error(
        r#"
        let mut x = 1;
        let bad() => do { x = 2; };
        bad();
        "#,
    );
}

#[test]
fn structs_defaults_invariants_and_origins() {
    let out = run_core_stdout(
        r#"
        let vec3 = struct {
            x: int = 0,
            y: int,
            z: int = 0,
        };
        let other_vec3 = struct {
            x: int = 0,
            y: int,
            z: int = 0,
        };
        let v = vec3(y = 1);
        _print(v.x);
        _print(v.y);
        _print(v.z);
        _print(vec3 == other_vec3);

        let vec3_of(pos T: _nature) => struct { x: T, y: T, z: T };
        _print(vec3_of(int) == vec3_of(int));
        _print(vec3_of(int) == vec3_of(char));
        let v1 = vec3_of(int)(x=0, y=1, z=2);
        let v2 = vec3_of(int)(x=4, y=5, z=6);
        _print(_nature(of=v1) == _nature(of=v2));

        let ordered_pair = struct { min: int, max: int | min <= max };
        let p = ordered_pair(min=2, max=5);
        _print(p.max - p.min);
        "#,
    );
    assert_eq!(out, "0\n1\n0\nfalse\ntrue\nfalse\ntrue\n3\n");

    // Invariant violation on struct construction is an error.
    expect_core_error(
        r#"
        let ordered_pair = struct { min: int, max: int | min <= max };
        ordered_pair(min=10, max=5);
        "#,
    );
    // Default failing slot constraint is an error.
    expect_core_error(
        r#"
        let s = struct { x: 0..=10 = 99 };
        "#,
    );
}

#[test]
fn enums_and_match_exhaustive() {
    let out = run_core_stdout(
        r#"
        let colors = enum { red, green, blue };
        let signals = enum { red, green, blue };
        _print(colors.green ∈ colors);
        _print(signals.red == colors.red);
        let describe(pos c: colors) => match (c) {
            .red => "red",
            {colors.green} => "green",
            colors => "blue",
        };
        _print(describe(colors.blue));
        "#,
    );
    assert_eq!(out, "true\nfalse\nblue\n");

    // Non-exhaustive match traps with error.
    expect_core_error(
        r#"
        match (42) {
            {1} => "one",
            {2} => "two",
        };
        "#,
    );

    // Non-set selector traps with error.
    expect_core_error(
        r#"
        match (1) {
            1 => "bad",
            _any => "ok",
        };
        "#,
    );
}

#[test]
fn shapes_deterministic_evaluation_and_predicate_sets() {
    let out = run_core_stdout(
        r#"
        let named = has { name: string };
        let span = has { min: int, max: int | min != max };
        let person = struct { name: string, email: string };
        let joe = person(name="Joe", email="joe@example.com");

        _print({name="Joe", age=34} ∈ named);
        _print({age=34} ∈ named);
        _print({name=34} ∈ named);
        _print(joe ∈ named);
        _print({min=0, max=10, step=2} ∈ span);
        _print({min=5, max=5} ∈ span);
        _print(42 ∈ has {});
        "#,
    );
    assert_eq!(out, "true\nfalse\nfalse\ntrue\ntrue\nfalse\nfalse\n");
}

#[test]
fn fizzbuzz_and_for_ordered_iteration_and_loops() {
    let out = run_core_stdout(
        r#"
        let fizz = { x: int | x % 3 == 0 };
        let buzz = { x: int | x % 5 == 0 };

        for (v ∈ 1..=15) do {
            let out = match (v) {
                fizz ∩ buzz => "fizzbuzz",
                fizz        => "fizz",
                buzz        => "buzz",
                _any        => v
            };
            _print(out);
        }

        // Order of enumerated sets doesn't matter; int's order iterates ascending.
        for (x ∈ {3, 1, 2}) do {
            _print(x);
        }

        // While with continue & break
        let mut i: int = 0;
        let mut sum: int = 0;
        while (i < 6) {
            i = i + 1;
            if (i % 2 == 0) { continue; }
            if (i > 5) { break; }
            sum = sum + i;
        }
        _print(sum);
        "#,
    );
    assert_eq!(
        out,
        "1\n2\nfizz\n4\nbuzz\nfizz\n7\n8\nfizz\nbuzz\n11\nfizz\n13\n14\nfizzbuzz\n1\n2\n3\n9\n"
    );
}

#[test]
fn composed_sets_short_circuit_and_ranges() {
    let out = run_core_stdout(
        r#"
        let u8 = 0..=255;
        _print(0 ∈ u8);
        _print(255 ∈ u8);
        _print(256 ∈ u8);
        _print(3 ∈ (3..3));
        _print(3 ∈ (3..=3));
        _print('b' ∈ ('a'..'c'));
        _print('c' ∈ ('a'..'c'));
        _print((int \ {0}) == (int ∩ (~{0})));
        _print(0 ∈ (int \ {0}));
        _print(5 ∈ (int \ {0}));

        // Left-to-right short circuit: `_any ∪ D` returns true even if D would fail/diverge on candidates
        let bad = { x: int | 1 / x == 0 };
        _print(0 ∈ (_any ∪ bad));
        "#,
    );
    assert_eq!(
        out,
        "true\ntrue\nfalse\nfalse\ntrue\ntrue\nfalse\ntrue\nfalse\ntrue\ntrue\n"
    );
}

#[test]
fn composed_set_short_circuit_exact() {
    let out = run_core_stdout(
        r#"
        let bad = { x: int | 1 / x == 0 };
        _print(0 ∈ (_any ∪ bad));
        _print(0 ∈ ({1} ∩ bad));
        "#,
    );
    assert_eq!(out, "true\nfalse\n");

    expect_core_error(
        r#"
        let bad = { x: int | 1 / x == 0 };
        0 ∈ (bad ∪ _any);
        "#,
    );
}

#[test]
fn single_argument_calls_and_value_context_rules() {
    let out = run_core_stdout(
        r#"
        let square(pos x: int) => x * x;
        let greet(pos name: string = "world") => name;
        let inc(pos x: int, step: int = 1) => x + step;
        let vec3   = struct { x: int = 0, y: int = 0, z: int = 0 };

        _print(square(5));
        _print(greet("Chirp"));
        _print(greet());
        _print(inc(5));
        let v = vec3(y = 1);
        _print(v.y);

        // Statement call discards NoValue cleanly
        let report(pos v: int) => do { _print(v); };
        report(42);
        "#,
    );
    assert_eq!(out, "25\nChirp\nworld\n6\n1\n42\n");

    // Unmarked parameters -> positional call is an error
    expect_core_error(
        r#"
        let sum2(a: int = 0, b: int = 0) => a + b;
        sum2(5);
        "#,
    );

    // NoValue in a value context traps with error
    expect_core_error(
        r#"
        let report(pos v: int) => do { _print(v); };
        let x = report(1);
        "#,
    );
}

#[test]
fn set_comparisons_mandatory_floor_with_zero_budget() {
    let cfg = EngineConfig {
        proof_budget: 0,
        ..Default::default()
    };

    // Internal subset proofs tested via signature belonging:
    // `(fn(x: B) => 0) ∈ fn((x: A) -> int)` checks `A ⊆ B`.
    let (res, stdout) = run_core_with_config(
        r#"
        _print((fn(x: int) => 0) ∈ fn((x: int) -> {0}));
        _print((fn(x: {3, 2, 1}) => 0) ∈ fn((x: {1, 2}) -> {0}));
        _print((fn(x: {1, 2}) => 0) ∈ fn((x: {3, 2, 1}) -> {0}));
        "#,
        cfg.clone(),
    );
    res.expect("mandatory floor must succeed even with proof_budget = 0");
    assert_eq!(stdout, "true\ntrue\nfalse\n");

    let (result, output) = run_core_with_config(
        r#"
        _print((fn(x: int) => 0) ∈ fn((x: 0..=10) -> int));
        _print((fn(pos x: {1, 2, 3}, extra: int = 0): int => x) ∈ fn((pos x: 1..=3) -> int));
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
        (fn(x: a) => 0) ∈ fn((x: b) -> int);
        "#,
    );
}

#[test]
fn binding_modifiers_and_underscore_restrictions() {
    // Underscore definitions forbidden outside boot
    expect_core_error("let _my_secret = 1;");
    // Final cannot be shadowed
    expect_core_error("let true = false;");
    expect_core_error("let final k = 1; let k = 2;");
    // Immutable cannot be reassigned
    expect_core_error("let x = 1; x = 2;");
    // Reassignment failing constraint traps with error
    expect_core_error("let mut x: 0..=10 = 5; x = 20;");
}

#[test]
fn notin_disjunction_and_ordering_comparisons() {
    let out = run_core_stdout(
        r#"
        _print(3 ∉ {1, 2});
        _print(2 ∉ {1, 2});
        _print(5 _notin (0..=4));
        _print(4 _notin (0..=4));
        _print("hi" ∉ int);

        // Short-circuit `||` and `&&` skip right-hand side errors when decided
        _print(true || (1 / 0 == 0));
        _print(false && (1 / 0 == 0));
        _print(false || (2 < 3));

        // Ordering comparisons (ASCII and Unicode) on `int`, `char`, and `string`
        _print(2 < 3 && 3 ≤ 3 && 3 <= 3);
        _print(5 > 4 && 5 ≥ 5 && 5 >= 5);
        _print('a' < 'z' && 'z' ≥ 'z' && !('b' < 'b'));
        _print("abc" < "def" && "abc" <= "abc" && !("def" < "abc"));
        "#,
    );
    assert_eq!(
        out,
        "true\nfalse\ntrue\nfalse\ntrue\ntrue\nfalse\ntrue\ntrue\ntrue\ntrue\ntrue\n"
    );

    // Non-set RHS on `∉` is an error
    expect_core_error("1 ∉ 2;");
    // Error inside predicate set propagates through `∉`
    expect_core_error("0 ∉ { x: int | 1 / x == 0 };");
    // Cross-nature or unorderable ordering comparisons are errors
    expect_core_error("3 < 'a';");
    expect_core_error("true < false;");
}

#[test]
fn comparison_sets_and_one_sided_ranges() {
    let out = run_core_stdout(
        r#"
        // `==b` constructs `{b}`, `!=b` constructs `~{b}`, and accepts any value including sets
        _print((==3) == {3});
        _print((!=3) == (~{3}));
        _print(_nature(of = (==3)) == _nature(of={3}));
        _print(_nature(of = (!=3)) == _nature(of=~{3}));
        let pair = {1, 2};
        _print({2, 1} ∈ ==pair);
        _print(1 ∈ ==pair);
        _print(1 ∈ !=pair);
        _print({2, 1} ∈ !=pair);

        // Operand is evaluated once at set construction time
        let mut evals: int = 0;
        let lt_ten = <do {
            evals = evals + 1;
            10
        };
        _print(evals);
        _print(9 ∈ lt_ten);
        _print(10 ∈ lt_ten);
        _print(evals);

        // One-sided ranges, ASCII/Unicode equivalence, cross-nature behavior, and internal subset proofs
        let is_sub(a: _Set, b: _Set) => (fn(x: b) => 0) ∈ fn((x: a) -> int);
        let is_coext(a: _Set, b: _Set) => is_sub(a=a, b=b) && is_sub(a=b, b=a);
        _print((<=3) == (≤3));
        _print((>=3) == (≥3));
        _print((<3) == (<=2));
        _print(is_coext(a=<3, b=<=2));
        _print(is_coext(a=int \ (<3), b = >=3));
        _print(is_coext(a=(>=0) ∩ (<256), b=0..=255));
        _print(is_sub(a = >=1, b = >=0) && !is_sub(a = >=0, b = >=1));
        _print(is_sub(a = <3, b = int) && !is_sub(a = int, b = <3));

        _print("hello" ∈ !=3);
        _print("hello" ∈ ~(<3));
        _print("hello" ∈ <3);
        _print("hello" ∈ >=3);

        // Spec examples and match selectors
        let safe_div(num: int, den: int ∩ !=0) => num / den;
        let adult_age = >=18;
        let between(lo: int, hi: int) => (>=lo) ∩ (<hi);
        _print(safe_div(num=20, den=-4));
        _print(18 ∈ adult_age && !(17 ∈ adult_age));
        _print(5 ∉ between(lo=0, hi=5) && 4 ∈ between(lo=0, hi=5));

        let classify_len(pos n: int) => match (n) {
            ==0 => "empty",
            >6  => "overlong",
            _any => "ok",
        };
        _print(classify_len(0));
        _print(classify_len(4));
        _print(classify_len(7));
        "#,
    );
    assert_eq!(
        out,
        concat!(
            "true\ntrue\ntrue\ntrue\ntrue\nfalse\ntrue\nfalse\n",
            "1\ntrue\nfalse\n1\n",
            "true\ntrue\nfalse\ntrue\ntrue\ntrue\ntrue\ntrue\n",
            "true\ntrue\nfalse\nfalse\n",
            "-5\ntrue\ntrue\n",
            "empty\nok\noverlong\n",
        )
    );

    // Unorderable bound in ordered prefix is an error at construction
    expect_core_error(r#"<{1};"#);
    expect_core_error(r#">={a = 1};"#);
    expect_core_error("<=true;");

    // Operand completing without a value is an error
    expect_core_error("let noop() => do {}; ==noop();");
    expect_core_error(
        "let safe_div(num: int, den: int ∩ !=0) => num / den; safe_div(num=1, den=0);",
    );
}

#[test]
fn signatures_constructors_omitted_any_and_single_field_rules() {
    let out = run_core_stdout(
        r#"
        // Omitted constraints equal `_any`
        _print(fn((x)) == fn((x: _any)));
        _print((fn(x) => x) ∈ fn((x: _any) -> _any));
        _print(_implementation(trait=_Callable, on=_lambda).param_space(fn(x) => x) == has { x: _any });
        _print("hi" ∈ { x | x != 0 } && 0 ∉ { x | x != 0 });

        // Signature constructors and `_signature` nature
        let req = has { x: int };
        let proc_s = _make_procedure_signature(input=req);
        let val_s = _make_signature(input=req, result=int);
        let any_s = _make_signature(input=req, result=_any);
        _print(proc_s == fn((x: int)));
        _print(val_s == fn((x: int) -> int));
        _print(proc_s != any_s);
        _print(_nature(of=fn(())) == _signature);

        // Explicit positional signature rules & abstract positional call
        let apply(pos f: fn((pos x: int) -> int)) => f(4);
        let one: fn((pos x: int) -> int) = fn(pos x: int = 0) => x;
        let offset: fn((pos x: int) -> int) = fn(pos x: int, y: int = 0) => x + y;
        let named_only(x: int = 0, y: int = 0) => x + y;
        _print(one ∈ fn((pos x: int)));
        _print(offset ∈ fn((pos x: int)));
        _print(named_only ∈ fn((pos x: int) -> int));
        _print(named_only ∈ fn((x: int)));
        _print(named_only ∈ _make_procedure_signature(input=has { x: int }, order=[.x]));
        _print(apply(one));
        _print(apply(offset));

        // Statement-only callable belongs to `fn(())` but not `fn(() -> _any)`
        let say_yo = fn() => _print("yo");
        _print(say_yo ∈ fn(()));
        _print(say_yo ∈ fn(() -> _any));
        "#,
    );
    assert_eq!(
        out,
        concat!(
            "true\ntrue\ntrue\ntrue\n",
            "true\ntrue\ntrue\ntrue\n",
            "true\ntrue\nfalse\ntrue\nfalse\n4\n4\n",
            "true\nfalse\n",
        )
    );

    // Reject assigning named-only callable to positional signature
    expect_core_error(
        r#"
        let sum(x: int = 0, y: int = 0) => x + y;
        let bad: fn((pos x: int) -> int) = sum;
        "#,
    );

    // Reject assigning statement-only callable to `fn(() -> _any)`
    expect_core_error(
        r#"
        let bad: fn(() -> _any) = fn() => _print("yo");
        "#,
    );

    // `_make_signature` / `_make_procedure_signature` argument validation errors
    expect_core_error("_make_signature(input=has { x: int });");
    expect_core_error("_make_signature(input=has { x: int }, result=123);");
    expect_core_error("_make_signature(input=int, result=int);");
    expect_core_error("_make_signature(input=has { x: int }, result=int, extra=1);");
    expect_core_error("_make_procedure_signature(input=int);");

    // Built-in `_Set` and `_Callable` implementations cannot be overridden
    expect_core_error(
        r#"
        _implement(
            trait=_Set,
            on=_nature,
            impl=_interface_of(_Set)(_nature)(
                belongs = fn(pos self: _nature, v) => false,
                belongs_range = fn(pos self: _nature, candidates: _Set) => {false},
            )
        );
        "#,
    );
    expect_core_error(
        r#"
        _implement(
            trait=_Callable,
            on=_lambda,
            impl=_interface_of(_Callable)(_lambda)(
                param_space = fn(pos self: _lambda) => has {},
                param_defaults = fn(pos self: _lambda) => _empty_record,
                result_space = fn(pos self: _lambda, params: _Set) => _any,
                invoke = fn(pos self: _lambda, params) => 0,
            )
        );
        "#,
    );
}

#[test]
fn enum_label_sets_and_set_only_match_selectors() {
    let out = run_core_stdout(
        r#"
        let colors = enum { red, green, blue };
        let signals = enum { red, stop };
        let sole = enum { only };
        let Boxed = struct { red: int };

        // Label-set sameness, nature, and `_Set` belonging
        _print(.red == .red);
        _print(.red != .green);
        _print(_nature(of=.red) == _nature(of=.green));
        _print(.red ∈ _Set);

        // Stage 1 belonging: enum-values with symbol L only (not records, structs, or scalars)
        _print(colors.red ∈ .red);
        _print(signals.red ∈ .red);
        _print(colors.green ∈ .red);
        _print({ red = 1 } ∈ .red);
        _print(Boxed(red = 1) ∈ .red);
        _print("red" ∈ .red);
        _print(42 ∈ .red);

        // Nominal subsetting and enumeration via intersection / difference
        let is_sub(a: _Set, b: _Set) => (fn(x: b) => 0) ∈ fn((x: a) -> int);
        let is_coext(a: _Set, b: _Set) => is_sub(a=a, b=b) && is_sub(a=b, b=a);
        let warm = colors ∩ (.red ∪ .blue);
        _print(is_coext(a=warm, b={colors.red, colors.blue}));
        _print(is_coext(a=colors \ .blue, b={colors.red, colors.green}));
        for (c ∈ warm) {
            _print(c == colors.red || c == colors.blue);
        }

        // `belongs_range` on `.L`
        let lbl_impl = _implementation(trait=_Set, on=_nature(of=.red));
        _print(lbl_impl.belongs_range(self=.red, candidates={colors.red, signals.red}));
        _print(lbl_impl.belongs_range(self=.red, candidates={colors.green, 42}));
        _print(lbl_impl.belongs_range(self=.red, candidates={colors.red, colors.green}));
        _print(lbl_impl.belongs_range(self=.only, candidates=sole));
        _print(lbl_impl.belongs_range(self=.red, candidates=colors));
        _print(lbl_impl.belongs_range(self=.missing, candidates=colors));
        _print(lbl_impl.belongs_range(self=.red, candidates=int));
        _print(lbl_impl.belongs_range(self=.red, candidates=_record));
        _print(lbl_impl.belongs_range(self=.red, candidates=Boxed));

        // Registry stability with open `_Set`
        let r_pick: .red = colors.red;
        let not_red: ~.red = colors.green;
        let rec_not_red: ~.red = { red = 1 };
        _print(r_pick == colors.red);
        _print(not_red == colors.green);
        _print(rec_not_red.red);
        "#,
    );
    assert_eq!(
        out,
        concat!(
            "true\ntrue\ntrue\ntrue\n",
            "true\ntrue\nfalse\nfalse\nfalse\nfalse\nfalse\n",
            "true\ntrue\ntrue\ntrue\n",
            "{true}\n{false}\n{true, false}\n{true}\n{true, false}\n{false}\n{false}\n{false}\n{false}\n",
            "true\ntrue\n1\n",
        )
    );

    // Non-set match selector traps with error
    expect_core_error(
        r#"
        match (1) {
            1 => "bad",
            _any => "ok",
        };
        "#,
    );
    expect_core_error(
        r#"
        let colors = enum { red, green };
        match (colors.red) {
            colors.red => "bad",
            _any => "ok",
        };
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
        io.print((fn(x: _seq_of(int)) => 0) ∈ fn((x: has [1..=3, {5}]) -> int));
        io.print((fn(x: _seq_of(>=0)) => 0) ∈ fn((x: _seq_of(1..=3)) -> int));
    "#,
        cfg,
    );
    result.unwrap();
    assert_eq!(output, "true\ntrue\n");
}

#[test]
fn trait_dispatch_rejects_invalid_receivers_and_operations() {
    let definitions = r#"
        let T = trait(Self) { ordinary: _Callable, named: _Callable, data: int };
        impl T for int {
            ordinary(pos first: int, pos second: int = 0) => first + second,
            named(n: int) => n,
            data = 7,
        }
    "#;
    for (call, message) in [
        ("T.ordinary()", "positional receiver"),
        ("T.ordinary(first=1)", "positional receiver"),
        ("T.ordinary(...{first=1})", "positional receiver"),
        ("T.ordinary(1, first=2)", "supplied by name"),
        ("1 |> T.ordinary(first=2)", "supplied by name"),
        ("T.ordinary(true)", "no implementation"),
        ("T.missing(1)", "has no field"),
        ("T.named(1)", "has no positional receiver parameter"),
        ("T.data(1)", "does not implement `_Callable`"),
    ] {
        let trap = common::expect_error(&format!("{definitions}\n{call};"));
        assert!(trap.message.contains(message), "{call}: {trap:?}");
    }
}
