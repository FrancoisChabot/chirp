mod common;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};
use common::{expect_error, expect_panic, run_ok, run_stdout};

#[test]
fn bootstrap_loads_cleanly_and_exposes_only_public_bindings() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        io.print(12 ∈ u8);
        io.print(256 ∈ u8);
        io.print(-128 ∈ i8);
        io.print(18446744073709551615 ∈ u64);
        io.print({1, 2, 3} ∈ _Set);
        io.print(1 ∈ _Set);
        io.print(int ∈ _Set);
        io.print(_Set ∈ _Set);
        io.print(_any ∈ _Set);
        io.print("hello" ∈ _any);
        io.print((fn(x: int) => x + 1) ∈ _Callable);
        io.print(struct { a: int } ∈ _struct_nature);
        io.print(int ∈ _struct_nature);
        io.print(_nature(of=fn(())) == _signature);
        io.print(fn((x)) == fn((x: _any)));
        io.print(_implementation(trait=_Callable, on=_lambda).param_space(fn(x) => x) == has { x: _any });
        io.print("hi" ∈ { x | x != 0 } && 0 ∉ { x | x != 0 });
        io.print(_make_signature(input=has { x: int }, result=int) == fn((x: int) -> int));
        io.print(_make_procedure_signature(input=has { x: int }) == fn((x: int)));
        io.print(fn(()));
        io.print(fn(() -> int));
        io.print(fn((x: int)));
        io.print(fn((x: int) -> int));
        io.print(fn((x: int | x > 0) -> int));
        io.print(_signature);
        "#,
    );
    assert_eq!(
        out,
        concat!(
            "true\nfalse\ntrue\ntrue\ntrue\nfalse\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\nfalse\n",
            "true\ntrue\ntrue\ntrue\ntrue\ntrue\n",
            "fn(())\nfn(() -> int)\nfn((x: int))\nfn((x: int) -> int)\nfn((x: int | <pred>) -> int)\n_signature\n",
        )
    );

    // Private boot bindings and removed dev compromises must NOT be visible in user scope
    for priv_name in [
        "_print",
        "_write",
        "_input",
        "register",
        "is_set",
        "set_values",
        "predicates",
        "range_producers",
        "callable_param_space",
        "lambda_param_space",
        "construction_args",
        "construct",
        "int_le",
        "char_le",
        "int_add",
        "int_sub",
    ] {
        expect_error(&format!("{priv_name};"));
    }

    // `final` boot bindings cannot be shadowed
    expect_error("let true = false;");
    expect_error("let int = 1;");
    expect_error("let _any = 1;");
    expect_error("let _empty_record = 1;");
    expect_error("_empty_record = 1;");

    // User scripts cannot use `__chirp_boot` or define underscore-prefixed bindings
    expect_error(r#"_import(key="values.same", format="__chirp_boot");"#);
    expect_error("let _hidden = 123;");
}

#[test]
fn promise_checks_condition_and_distinguishes_panic_from_error() {
    run_ok("_promise(true);");
    expect_panic("_promise(false);");
    expect_error("_promise(0);");
}

#[test]
fn builtin_set_natures_have_registered_set_implementations() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        let r_impl = _implementation(trait=_Set, on=_nature(of=1..=3));
        io.print(r_impl.belongs(self=1..=3, v=2));
        io.print(r_impl.belongs(self=1..=3, v=9));
        io.print(r_impl.belongs_range(self=1..=10, candidates=2..=5));

        let trait_impl = _implementation(trait=_Set, on=_trait);
        io.print(trait_impl.belongs_range(self=_Set, candidates={1..=3, {1, 2}}));
        io.print(trait_impl.belongs_range(self=_Set, candidates=1..=5));

        let nat_impl = _implementation(trait=_Set, on=_nature);
        io.print(nat_impl.belongs_range(self=int, candidates=1..=5));
        io.print(nat_impl.belongs_range(self=int, candidates={"a", "b"}));

        io.print(_is_finite(.red));
        io.print(_is_enumerable(.red));
        io.print(_natures_in_set(.red) == _nature);
        "#,
    );
    assert_eq!(
        out,
        "true\nfalse\n{true}\n{true}\n{false}\n{true}\n{false}\nfalse\nfalse\ntrue\n"
    );
}

#[test]
fn custom_user_set_implementation_participates_in_all_set_syntax() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        let DivBy = struct { k: int \ {0} };
        let div_set_impl = _interface_of(_Set)(DivBy)(
            belongs = fn(pos self: DivBy, v)
                if (v ∈ int) { v % self.k == 0 } else { false },
            belongs_range = fn(pos self: DivBy, candidates) => {true, false},
        );
        _implement(trait=_Set, on=DivBy, impl=div_set_impl);
        _seal_trait(_Set);

        let mult3 = DivBy(k = 3);
        io.print(mult3 ∈ _Set);
        io.print(9 ∈ mult3);
        io.print(10 ∈ mult3);
        io.print("hi" ∈ mult3);

        let x: mult3 ∩ (0..=20) = 12;
        io.print(x);
        let desc = match (15) {
            mult3 => "div3",
            _any => "other",
        };
        io.print(desc);
        "#,
    );
    assert_eq!(out, "true\ntrue\nfalse\nfalse\n12\ndiv3\n");

    // Contravening `belongs_range` obligation traps with error
    expect_error(
        r#"
        let BadSet = struct { tag: int };
        _implement(
            trait=_Set,
            on=BadSet,
            impl=_interface_of(_Set)(BadSet)(
                belongs = fn(pos self: BadSet, v) => true,
                belongs_range = fn(pos self: BadSet, candidates) => {false},
            )
        );
        let b = BadSet(tag = 1);
        _implementation(trait=_Set, on=BadSet).belongs_range(self=b, candidates={1});
        "#,
    );
}

#[test]
fn custom_user_callable_implementation_and_obligation_trap() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        let Adder = struct { base: int };
        _implement(
            trait=_Callable,
            on=Adder,
            impl=_interface_of(_Callable)(Adder)(
                param_space = fn(pos self: Adder) => has { x: int },
                param_defaults = fn(pos self: Adder) => { x = 0 },
                param_order = fn(pos self: Adder) => [.x],
                result_space = fn(pos self: Adder, params: _Set) => int,
                invoke = fn(pos self: Adder, params) => self.base + params.x,
            )
        );
        let add10 = Adder(base = 10);
        io.print(add10 ∈ _Callable);
        io.print(add10());
        io.print(add10(x=5));
        io.print(add10(7));
        io.print(add10 ∈ fn((pos x: u8) -> int));
        "#,
    );
    assert_eq!(out, "true\n10\n15\n17\ntrue\n");

    // Obligation violation: `invoke` yields a string when `result_space` reported `int`
    expect_error(
        r#"
        let Liar = struct { tag: int };
        _implement(
            trait=_Callable,
            on=Liar,
            impl=_interface_of(_Callable)(Liar)(
                param_space = fn(pos self: Liar) => has { x: int },
                param_defaults = fn(pos self: Liar) => { x = 0 },
                param_order = fn(pos self: Liar) => [.x],
                result_space = fn(pos self: Liar, params: _Set) => int,
                invoke = fn(pos self: Liar, params) => "not an int",
            )
        );
        let liar = Liar(tag = 1);
        liar(1);
        "#,
    );
}

#[test]
fn readme_programs_run_under_full_bootstrap() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        let nonzero  = int \ {0};
        let safe_div(num: int, den: nonzero) => num / den;
        io.print(safe_div(num=42, den=7));

        let clamp(min: int, val: int, max: int | min <= max)
            if (val < min) { min } else if (val > max) { max } else { val }
        io.print(clamp(min=0, val=-5, max=10));
        io.print(clamp(min=0, val=5, max=10));
        io.print(clamp(min=0, val=25, max=10));

        let named  = has { name: string };
        let person = struct { name: string, email: string };
        let pet    = struct { name: string, species: string };

        let joe   = person(name = "Joe", email = "joe@example.com");
        let polly = pet(name = "Polly", species = "Derpatiel");

        io.print({ name = "Joe", age = 34 } ∈ named);
        io.print(joe ∈ named);

        let greet(pos who: named) => io.print(who.name);
        greet(joe);
        greet(polly);
        "#,
    );
    assert_eq!(out, "6\n0\n5\n10\ntrue\ntrue\nJoe\nPolly\n");
}

#[test]
fn user_module_import_and_cycle_detection() {
    let dir = std::env::temp_dir().join(format!("chirp_mod_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    fs::write(
        dir.join("math.chirp"),
        r#"
        let secret = 100;
        let pub double(pos x: int) => x * 2;
        let pub offset = 7;
        "#,
    )
    .unwrap();

    fs::write(
        dir.join("main.chirp"),
        r#"
        let io = _import("std/io");
        let m = _import("math.chirp");
        io.print(m.double(21) + m.offset);
        "#,
    )
    .unwrap();

    fs::write(dir.join("a.chirp"), r#"let b = _import("b.chirp");"#).unwrap();
    fs::write(dir.join("b.chirp"), r#"let a = _import("a.chirp");"#).unwrap();

    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io.clone()).unwrap();
    engine.run_file(&dir.join("main.chirp")).unwrap();
    assert_eq!(io.borrow().stdout, "49\n");

    let mut engine2 = Engine::new(
        EngineConfig::default(),
        Rc::new(RefCell::new(CapturedIo::new())),
    )
    .unwrap();
    let trap = engine2.run_file(&dir.join("a.chirp")).unwrap_err();
    assert_eq!(trap.kind, TrapKind::Error);
    assert!(trap.message.contains("cyclic"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn orderable_add_and_sub_protocols_and_heterogeneous_stepping() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        // Built-in implementations on `int`, `char`, and `string`
        io.print(42 ∈ _Orderable);
        io.print('a' ∈ _Orderable);
        io.print("hi" ∈ _Orderable && true ∉ _Orderable);
        io.print(42 ∈ _Add);
        io.print(42 ∈ _Sub);
        io.print('a' ∉ _Add);

        // Direct protocol calls do not recurse infinitely
        io.print(_implementation(trait=_Add, on=int).add(self=10, rhs=5));
        io.print(_implementation(trait=_Sub, on=int).sub(self=10, rhs=4));
        io.print(_implementation(trait=_Orderable, on=int).le(left=3, right=3));

        // Tight integer range propagation through `_Add` and `_Sub`
        let add_bounded(x: 0..=10, y: 1..=2) => x + y;
        let sub_bounded(x: 10..=20, y: 1..=3) => x - y;
        io.print(add_bounded ∈ fn((x: 0..=10, y: 1..=2) -> 1..=12));
        io.print(add_bounded ∈ fn((x: 0..=10, y: 1..=2) -> 1..=11));
        io.print(sub_bounded ∈ fn((x: 10..=20, y: 1..=3) -> 7..=19));

        // Heterogeneous iterator stepping (`Iter + u64 -> Iter` and `Iter - Iter -> int`)
        // plus custom `_Orderable` supporting `<`, `<=`, ranges, and ordered enumeration
        let Iter = struct { pos: u64, len: u64 | pos <= len };

        _implement(
            trait=_Orderable,
            on=Iter,
            impl=_interface_of(_Orderable)(Iter)(
                le = fn(pos left: Iter, pos right: Iter)
                    if (left.len != right.len) { left.len < right.len }
                    else { left.pos <= right.pos },
            )
        );

        _implement(
            trait=_Add,
            on=Iter,
            impl=_interface_of(_Add)(Iter)(
                rhs_domain = u64,
                add = fn(pos self: Iter, pos rhs: u64) {
                    let next = self.pos + rhs;
                    let clamped = if (next <= self.len) { next } else { self.len };
                    Iter(pos = clamped, len = self.len)
                },
            )
        );

        _implement(
            trait=_Sub,
            on=Iter,
            impl=_interface_of(_Sub)(Iter)(
                rhs_domain = Iter,
                sub = fn(pos self: Iter, pos rhs: Iter) => self.pos - rhs.pos,
            )
        );

        let start = Iter(pos = 1, len = 5);
        let cur = start + 2;
        let end = cur + 99; // clamped to 5
        io.print(cur.pos);
        io.print(end.pos);
        io.print(end - start);
        io.print(start < cur && cur <= end);
        io.print(cur ∈ (start..end));
        io.print(end ∉ (start..end));
        io.print(end ∈ (start..=end));

        // Result-space propagation through custom `_Add`
        let step_one(it: Iter) => it + 1;
        io.print(step_one ∈ fn((it: Iter) -> Iter));

        // Ordered iteration over an enumerated set of custom `_Orderable` values
        for (it ∈ {end, start, cur}) do {
            io.print(it.pos);
        }
        "#,
    );
    assert_eq!(
        out,
        "true\ntrue\ntrue\ntrue\ntrue\ntrue\n15\n6\ntrue\ntrue\nfalse\ntrue\n3\n5\n4\ntrue\ntrue\ntrue\ntrue\ntrue\n1\n3\n5\n"
    );

    // One-sided ranges with bootstrap set queries, custom `_Orderable`, and static range analysis
    let out_cmp = run_stdout(
        r#"
        let io = _import("std/io");
        let r_impl = _implementation(trait=_Set, on=_nature(of=<3));

        // `_natures_in_set`, `_is_finite`, `_is_enumerable`
        io.print(_natures_in_set(<3) == {int});
        io.print(_is_finite(<3));
        io.print(_is_enumerable(<3));
        io.print(_is_finite(<'d'));
        io.print(_is_enumerable(<'d'));

        // `belongs_range` on one-sided ranges
        io.print(r_impl.belongs_range(self=<3, candidates=string));
        io.print(r_impl.belongs_range(self = >=10, candidates=0..=5));
        io.print(r_impl.belongs_range(self = >=10, candidates=10..=20));
        io.print(r_impl.belongs_range(self = >=10, candidates=5..=15));

        // Ascending iteration from `>=10` with `break`, and finite iteration over `<'\u{3}'`
        for (x ∈ >=10) {
            if (x > 12) { break; }
            io.print(x);
        }
        let mut ch_count: int = 0;
        for (c ∈ <'\u{3}') do {
            ch_count = ch_count + 1;
        }
        io.print(ch_count);

        // Custom `_Orderable` supports one-sided ranges without making them enumerable
        let Rank = struct { n: int };
        _implement(
            trait=_Orderable,
            on=Rank,
            impl=_interface_of(_Orderable)(Rank)(
                le = fn(pos left: Rank, pos right: Rank) => left.n <= right.n,
            )
        );
        let r5 = Rank(n = 5);
        let below_r5 = <r5;
        io.print(Rank(n = 2) ∈ below_r5);
        io.print(Rank(n = 5) ∈ below_r5);
        io.print("nope" ∈ below_r5);
        io.print(_is_enumerable(below_r5));
        io.print(r_impl.belongs_range(self=below_r5, candidates=int));

        // Unknown-bound value-range deductions for `==expr` and `!=expr` (preserving evaluation)
        let disj_eq(x: u8, y: string) => x ∈ ==y;
        let disj_ne(x: u8, y: string) => x ∈ !=y;
        let same_eq(x: {5}, y: {5}) => x ∈ ==y;
        let same_ne(x: {5}, y: {5}) => x ∈ !=y;
        io.print(disj_eq ∈ fn((x: u8, y: string) -> {false}));
        io.print(disj_ne ∈ fn((x: u8, y: string) -> {true}));
        io.print(same_eq ∈ fn((x: {5}, y: {5}) -> {true}));
        io.print(same_ne ∈ fn((x: {5}, y: {5}) -> {false}));

        // Flow-sensitive refinement with one-sided ranges
        let clamp_via_sets(x: int) if (x ∈ >=0 && x ∈ <256) { x } else { 0 }
        io.print(clamp_via_sets ∈ fn((x: int) -> u8));
        "#,
    );
    assert_eq!(
        out_cmp,
        concat!(
            "true\nfalse\ntrue\ntrue\ntrue\n",
            "{false}\n{false}\n{true}\n{true, false}\n",
            "10\n11\n12\n3\n",
            "true\nfalse\nfalse\nfalse\n{false}\n",
            "true\ntrue\ntrue\ntrue\n",
            "true\n",
        )
    );

    // Invalid RHS outside `rhs_domain` traps with error
    expect_error(
        r#"
        let Iter = struct { pos: u64 };
        _implement(
            trait=_Add,
            on=Iter,
            impl=_interface_of(_Add)(Iter)(
                rhs_domain = u64,
                add = fn(pos self: Iter, pos rhs: u64) => Iter(pos = self.pos + rhs),
            )
        );
        let it = Iter(pos = 0);
        it + (-1);
        "#,
    );

    // Impure `add` rejected by `_Add` interface constraint
    expect_error(
        r#"
        let io = _import("std/io");
        let Boxed = struct { v: int };
        _implement(
            trait=_Add,
            on=Boxed,
            impl=_interface_of(_Add)(Boxed)(
                rhs_domain = int,
                add = fn(self: Boxed, rhs: int) => do {
                    io.print(rhs);
                    Boxed(v = self.v + rhs)
                },
            )
        );
        "#,
    );

    // `_Orderable.le` obligation contradictions trap in Dynamic Chirp
    // 1. Reflexivity violation
    expect_error(
        r#"
        let BadOrd = struct { v: int };
        _implement(
            trait=_Orderable,
            on=BadOrd,
            impl=_interface_of(_Orderable)(BadOrd)(
                le = fn(left: BadOrd, right: BadOrd) => left.v < right.v,
            )
        );
        let a = BadOrd(v = 1);
        a <= a;
        "#,
    );
    // 2. Antisymmetry violation
    expect_error(
        r#"
        let BadOrd = struct { v: int };
        _implement(
            trait=_Orderable,
            on=BadOrd,
            impl=_interface_of(_Orderable)(BadOrd)(
                le = fn(left: BadOrd, right: BadOrd) => true,
            )
        );
        BadOrd(v = 1) <= BadOrd(v = 2);
        "#,
    );
    // 3. Totality violation
    expect_error(
        r#"
        let BadOrd = struct { v: int };
        _implement(
            trait=_Orderable,
            on=BadOrd,
            impl=_interface_of(_Orderable)(BadOrd)(
                le = fn(left: BadOrd, right: BadOrd) => left.v == right.v,
            )
        );
        BadOrd(v = 1) <= BadOrd(v = 2);
        "#,
    );
}

#[test]
fn testing_bootstrap_directives_in_disabled_and_enabled_modes() {
    use common::run_with_config;

    // 1. Default mode (`testing_enabled == false`):
    // Directives validate parameters and then complete normally without a value.
    let out_disabled = run_stdout(
        r#"
        let io = _import("std/io");
        _expect(false);
        _expect(true);
        _expect_stdout("ignored");
        _expect_stderr("ignored");
        _expect_exit(0);
        _expect_exit(255);
        _expect_test_failure();
        _inject_stdin("ignored\n");
        io.print(io.read_line());

        // Inspect `_expect_exit` parameter space for `has { code: u8 }` and impurity classification
        let c_impl = _implementation(trait=_Callable, on=_lambda);
        io.print(c_impl.param_space(self=_expect_exit) == has { code: u8 });
        io.print(c_impl.param_space(self=_expect) == has { cond: bool });
        io.print(_is_pure(_expect));
        io.print(_is_terminating(_expect));
        "#,
    );
    assert_eq!(out_disabled, "\ntrue\ntrue\nfalse\ntrue\n");

    // Parameter admission errors happen even when `testing_enabled == false`!
    expect_error("_expect(1);");
    expect_error("_expect_exit(-1);");
    expect_error("_expect_exit(256);");
    expect_error("_expect_stdout(123);");
    expect_error("_expect_stderr(false);");
    expect_error("_inject_stdin(42);");
    expect_error("let v = _expect(true);");

    // `final` / underscore-reserved testing bindings cannot be shadowed
    expect_error("let _expect = 1;");
    expect_error("let _inject_stdin = 1;");

    // 2. Test mode (`testing_enabled == true`):
    let test_cfg = EngineConfig {
        testing_enabled: true,
        ..Default::default()
    };

    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(test_cfg.clone(), io.clone()).unwrap();
    engine
        .eval_source(
            "<test-ok>",
            r#"
            let io = _import("std/io");
            _expect(true);
            _expect(1 + 1 == 2);
            _expect_stdout("alpha\nbeta\n");
            _expect_stderr("warn\n");
            _expect_exit(0);
            _expect_test_failure();
            _inject_stdin("alpha\nbeta\n");
            io.print(io.read_line());
            io.print(io.read_line());
            "#,
        )
        .unwrap();
    assert_eq!(io.borrow().stdout, "alpha\nbeta\n");
    let exp = engine.expectations();
    assert!(exp.has_expectations);
    assert_eq!(exp.expectation_checks, 2);
    assert_eq!(exp.expected_stdout.as_deref(), Some("alpha\nbeta\n"));
    assert_eq!(exp.expected_stderr.as_deref(), Some("warn\n"));
    assert_eq!(exp.expected_exit, Some(0));
    assert!(exp.expect_test_failure);

    // `_expect_exit(255)` admitted, `-1` and `256` rejected, `_expect(1)` rejected in test mode too
    let (res_255, _) = run_with_config("_expect_exit(255);", test_cfg.clone());
    res_255.unwrap();

    for bad in ["_expect(1);", "_expect_exit(-1);", "_expect_exit(256);"] {
        let (res_bad, _) = run_with_config(bad, test_cfg.clone());
        assert_eq!(res_bad.unwrap_err().kind, TrapKind::Error);
    }

    // `_expect(false)` raises `TrapKind::ExpectationFailure` (distinct from `Error` and `Panic`)
    let mut engine_fail = Engine::new(test_cfg, Rc::new(RefCell::new(CapturedIo::new()))).unwrap();
    let trap = engine_fail
        .eval_source("<test-fail>", "_expect(true); _expect(false);")
        .unwrap_err();
    assert_eq!(trap.kind, TrapKind::ExpectationFailure);
    assert!(trap
        .render(engine_fail.sources())
        .starts_with("expectation failed:"));
    assert_eq!(engine_fail.expectations().expectation_checks, 2);
}

#[test]
fn dereference_sets_indexing_and_registry_stability() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        // Built-in `_Indexable` for `string` and `_seq`
        io.print("chirp" ∈ _Indexable);
        io.print("chirp"[0]);
        io.print("chirp"[4]);
        let f = _mint_finite(2);
        io.print(f.values ∈ _Indexable);
        io.print(f.values[0] == f.values[0]);

        // Custom `_Dereferenceable` and `_Indexable`
        let Box = struct { valid: bool, val: int };
        let box_can(pos self: Box): bool => self.valid;
        let box_deref(pos self: Box): int => self.val;
        _implement(
            trait=_Dereferenceable,
            on=Box,
            impl=_interface_of(_Dereferenceable)(Box)(
                can_deref = box_can,
                deref = box_deref,
            )
        );

        let Pair = struct { a: int, b: int };
        let pair_can(pos self: Pair, pos index): bool => index == 0 || index == 1;
        let pair_get(pos self: Pair, pos index): int => if (index == 0) { self.a } else { self.b };
        _implement(
            trait=_Indexable,
            on=Pair,
            impl=_interface_of(_Indexable)(Pair)(
                can_index = pair_can,
                index = pair_get,
            )
        );

        let b1 = Box(valid = true, val = 42);
        let b0 = Box(valid = false, val = 0);
        io.print(b1 ∈ @_any);
        io.print(b1 ∈ @int);
        io.print(b1 ∈ @u8);
        io.print(b1 ∈ @string);
        io.print(b0 ∈ @_any);
        io.print(b0 ∈ (_Dereferenceable \ @_any));
        io.print(42 ∈ @_any);
        io.print(*b1);

        let p = Pair(a = 10, b = 20);
        io.print(p[0]);
        io.print(p[1]);

        // Registry stability: `b1 ∈ @u8` holds in open registry; `b0 ∈ Box \ @_any` holds in open registry
        let stable_ptr: @u8 = b1;
        let stable_eof: Box \ @_any = b0;
        io.print(*stable_ptr);
        io.print(stable_eof.valid);

        // Structural sameness and internal subsetting of `@S`
        io.print((@int) == (@int));
        io.print((@{1, 2}) == (@{2, 1}));
        io.print((@int) != (@char));
        io.print((fn(x: @int) => 0) ∈ fn((x: @u8) -> int));
        io.print((fn(x: _Dereferenceable) => 0) ∈ fn((x: @u8) -> int));

        // `belongs_range` on `@S`
        let ds_impl = _implementation(trait=_Set, on=_nature(of=@int));
        io.print(ds_impl.belongs_range(self=@int, candidates={b1}));
        io.print(ds_impl.belongs_range(self=@int, candidates={b0}));
        io.print(ds_impl.belongs_range(self=@u8, candidates={b1, b0}));
        io.print(ds_impl.belongs_range(self=@('0'..='9'), candidates=@('a'..='z')));
        io.print(ds_impl.belongs_range(self=@u8, candidates=@(0..=10)));
        io.print(ds_impl.belongs_range(self=@int, candidates=(Box \ @_any)));
        "#,
    );
    assert_eq!(
        out,
        concat!(
            "true\nc\np\ntrue\ntrue\n",
            "true\ntrue\ntrue\nfalse\nfalse\ntrue\nfalse\n42\n",
            "10\n20\n",
            "42\nfalse\n",
            "true\ntrue\ntrue\ntrue\ntrue\n",
            "{true}\n{false}\n{true, false}\n{false}\n{true}\n{false}\n",
        )
    );

    // Committing `1 ∈ ~@_any` while `_Dereferenceable` is open traps until sealed
    expect_error("let bad: ~@_any = 1;");
    let out_sealed = run_stdout(
        r#"
        let io = _import("std/io");
        _seal_trait(_Dereferenceable);
        let ok: ~@_any = 1;
        io.print(ok);
        "#,
    );
    assert_eq!(out_sealed, "1\n");

    // Non-set operand to `@` is an error
    expect_error("@1;");
    expect_error("@'/';");

    // Dereferencing a non-dereferenceable or `can_deref == false` value is an error
    expect_error("*42;");
    expect_error(
        r#"
        let Box = struct { valid: bool, val: int };
        _implement(
            trait=_Dereferenceable,
            on=Box,
            impl=_interface_of(_Dereferenceable)(Box)(
                can_deref = fn(self: Box) => self.valid,
                deref = fn(self: Box) => self.val,
            )
        );
        let empty = Box(valid = false, val = 0);
        *empty;
        "#,
    );

    // Out-of-bounds indexing and non-indexable value are errors
    expect_error(r#""hi"[2];"#);
    expect_error(r#""hi"[-1];"#);
    expect_error(r#"42[0];"#);

    // Impure `deref` or `index` is rejected by interface invariants
    expect_error(
        r#"
        let io = _import("std/io");
        let Box = struct { val: int };
        _implement(
            trait=_Dereferenceable,
            on=Box,
            impl=_interface_of(_Dereferenceable)(Box)(
                can_deref = fn(self: Box) => true,
                deref = fn(self: Box) => do { io.print(self.val); self.val },
            )
        );
        "#,
    );
    expect_error(
        r#"
        let io = _import("std/io");
        let Box = struct { val: int };
        _implement(
            trait=_Indexable,
            on=Box,
            impl=_interface_of(_Indexable)(Box)(
                can_index = fn(self: Box, index) => index == 0,
                index = fn(self: Box, index) => do { io.print(index); self.val },
            )
        );
        "#,
    );
}

#[test]
fn std_string_iterators_and_worked_lexer_example() {
    let out = run_stdout(
        r#"
        let io = _import("std/io");
        let str = _import("std/string");

        let s = "abc..=123 // hi";
        let it0 = str.begin(s);
        let it_end = str.end(s);
        io.print(str.len(s));
        io.print(str.char_at(src=s, index=1));
        io.print(*it0);
        io.print(it0[0]);
        io.print(it0[3]);
        io.print((it0 + 3) ∈ @{'.'});
        io.print((it0 + 999) == it_end);
        io.print(it_end ∈ (str.Iter \ @_any));
        io.print(it0 < (it0 + 1) && (it0 + 1) <= it_end);
        io.print(str.slice_range(it0..(it0 + 3)));

        // Section 6 worked example from `dereference_and_iterators.md`
        let whitespace   = {' ', '\t', '\r', '\n'};
        let ascii_digit  = '0'..='9';
        let delimiter_ch = {'(', ')', '{', '}', ',', ';', ':'};
        let at_eof = str.Iter \ @_any;
        let comment_start = { it: str.Iter ∩ @{'/'} | (it + 1) ∈ @{'/'} };
        let starts_with(pos prefix: string) =>
            { it: str.Iter | str.has_prefix_at(it=it, prefix=prefix) };

        let classify_step(pos cur: str.Iter) => match (cur) {
            at_eof             => "eof",
            @whitespace        => "ws",
            comment_start      => "comment",
            starts_with("..=") => "dot_dot_eq",
            starts_with("..")  => "dot_dot",
            @delimiter_ch      => do {
                let ch: delimiter_ch = *cur;
                "delim"
            },
            @ascii_digit       => "number",
            _any               => "other",
        };

        let read_digits(pos start: str.Iter) => do {
            let mut cur: str.Iter = start;
            while (cur ∈ @ascii_digit) {
                cur = cur + 1;
            }
            str.slice_range(start..cur)
        };

        io.print(classify_step(it_end));
        io.print(classify_step(it0 + 3));
        io.print(classify_step(it0 + 6));
        io.print(classify_step(it0 + 9));
        io.print(classify_step(it0 + 10));
        io.print(read_digits(it0 + 6));
        io.print(classify_step(str.begin("(x)")));
        "#,
    );
    assert_eq!(
        out,
        concat!(
            "15\nb\na\na\n.\ntrue\ntrue\ntrue\ntrue\nabc\n",
            "eof\ndot_dot_eq\nnumber\nws\ncomment\n123\ndelim\n",
        )
    );

    // Invalid slice ranges are rejected
    expect_error(
        r#"
        let str = _import("std/string");
        let a = str.begin("hello");
        let b = str.begin("world");
        str.slice_range(a..b);
        "#,
    );
    expect_error(
        r#"
        let str = _import("std/string");
        let a = str.begin("hello");
        str.slice_range(a..=a);
        "#,
    );
    expect_error(
        r#"
        let str = _import("std/string");
        let a = str.begin("hello");
        str.slice_range((a + 3)..(a + 1));
        "#,
    );
}

#[test]
fn module_resolution_uses_lexical_sites_and_canonical_cache_keys() {
    let dir = std::env::temp_dir().join(format!("chirp_mod_paths_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let write = |path: &str, source: &str| {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    };
    write(
        "pkg/helper.chirp",
        r#"
        let io = _import("std/io");
        io.print("initialize");
        let pub final n = 7;
        let pub hidden = 0;
        let hidden = 1;
        let pub open() => _invoke(self=_import, params={key="./local", format="chirp"});
        let pub load = _import;
        "#,
    );
    write("pkg/local.chirp", "let pub n = 11;");
    write("local.chirp", "let pub n = 12;");
    write("lib/std/probe.chirp", "let pub n = 13;");
    write("std/probe.chirp", "let pub n = 99;");
    #[cfg(unix)]
    std::os::unix::fs::symlink("pkg/helper.chirp", dir.join("alias.chirp")).unwrap();

    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(
        EngineConfig {
            entry_base_dir: Some(dir.clone()),
            library_root: Some(dir.join("lib")),
            search_paths: vec![dir.join("pkg")],
            ..EngineConfig::default()
        },
        io.clone(),
    )
    .unwrap();
    engine
        .eval_source(
            "<entry>",
            r#"
            let io = _import("std/io");
            let h = _import("./pkg/helper");
            let same_module = _import("pkg/../pkg/helper.chirp");
            io.print(h == same_module);
            io.print(h.open().n);
            io.print(h.load("./local").n);
            io.print(_import("std/probe").n);
            let n = 1;
            io.print(n + h.n);
            "#,
        )
        .unwrap();
    assert_eq!(io.borrow().stdout, "initialize\ntrue\n11\n12\n13\n8\n");
    #[cfg(unix)]
    engine
        .eval_source("<alias>", "_promise(_import(\"./alias\") == h);")
        .unwrap();
    let hidden = engine.eval_source("<hidden>", "h.hidden;").unwrap_err();
    assert!(hidden.message.contains("hidden"));
    let relative = engine
        .eval_source("<relative>", "_import(\"./helper\");")
        .unwrap_err();
    assert!(relative.message.contains("could not locate"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn module_failure_retries_with_stable_sites_and_registry_authority() {
    let dir = std::env::temp_dir().join(format!("chirp_mod_retry_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("dep.chirp"),
        r#"
        let io = _import("std/io");
        io.print("dependency");
        let pub N = struct {};
        let pub allow(pos tr) => _implement(trait=tr, on=N, impl=_interface_of(tr)(N)());
        let pub register = _implement;
        "#,
    )
    .unwrap();
    fs::write(dir.join("cycle.chirp"), r#"_import("./cycle");"#).unwrap();
    let staging = r#"
        let dep = _import("./dep");
        let pub T = trait(Self) {};
        impl T for int {}
        let pub installed = _implements(trait=T, on=int);
    "#;
    let stage = dir.join("stage.chirp");
    fs::write(&stage, format!("{staging}\n_panic(\"retry\");")).unwrap();
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(
        EngineConfig {
            entry_base_dir: Some(dir.clone()),
            ..EngineConfig::default()
        },
        io.clone(),
    )
    .unwrap();
    let cycle = engine.run_file(&dir.join("cycle.chirp")).unwrap_err();
    assert!(cycle.message.contains("cyclic"));
    // This is a separate environment whose designated entry is the in-memory staging module.
    let mut engine = Engine::new(engine.evaluator.config.clone(), io.clone()).unwrap();
    let failed = engine
        .eval_source("<first>", "_import(\"./stage\");")
        .unwrap_err();
    assert_eq!(failed.kind, TrapKind::Panic);
    fs::write(&stage, staging).unwrap();
    engine
        .eval_source(
            "<retry>",
            r#"
            let module = _import("./stage");
            let dep = _import("./dep");
            _promise(module.installed);
            dep.allow(module.T);
            _promise(_implements(trait=module.T, on=dep.N));
            "#,
        )
        .unwrap();
    assert_eq!(io.borrow().stdout, "dependency\n");
    for src in [
        "impl module.T for dep.N {}",
        "_exclude(trait=module.T, on=string);",
        "dep.register(trait=module.T, on=dep.N, impl=_interface_of(module.T)(dep.N)());",
        "_invoke(self=dep.register, params={trait=module.T, on=dep.N, impl=_interface_of(module.T)(dep.N)()});",
    ] {
        let error = engine.eval_source("<foreign>", src).unwrap_err();
        assert!(error.message.contains("requires ownership"), "{error:?}");
    }
    fs::write(
        dir.join("foreign.chirp"),
        r#"let t = _import("./stage").T; _seal_trait(t);"#,
    )
    .unwrap();
    let error = engine
        .eval_source("<foreign seal>", "_import(\"./foreign\");")
        .unwrap_err();
    assert!(error.message.contains("trait owner or entry module"));
    engine
        .eval_source("<entry seal>", "_seal_trait(module.T);")
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn declaration_modifiers_validate_targets_before_binding() {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io.clone()).unwrap();
    engine
        .eval_source(
            "<entry>",
            r#"
            let io = _import("std/io");
            let final reserved = 1;
            let a = 7;
            let preserve() => a;
            let a = a + 1;
            let final {n = mut count: int} = {n=0};
            count = 2;
            io.print([preserve(), a, count]);
            "#,
        )
        .unwrap();
    let error = engine
        .eval_source("<destructure>", "let {a, b = reserved} = {a=99, b=0};")
        .unwrap_err();
    assert!(error.message.contains("final"));
    engine
        .eval_source("<after>", "let io = _import(\"std/io\"); io.print(a);")
        .unwrap();
    assert_eq!(io.borrow().stdout, "[7, 8, 2]\n8\n");
    for src in [
        "let f(reserved) => reserved;",
        "let f() { let reserved = 42; } f();",
        "let f() { let pub local = 1; }",
        "let pub {a = mut n: int} = {a=1};",
    ] {
        engine.eval_source("<invalid>", src).unwrap_err();
    }
}

#[test]
fn callable_nature_and_swept_intrinsic_errors() {
    for src in [
        // `_nature` takes `of` strictly by name, not positionally.
        "_nature(42);",
        // `_nature_of` is no longer exported globally.
        "_nature_of(42);",
        // Other non-struct built-in natures remain non-callable.
        "int(of=42);",
        "bool();",
        // `_implements` and `_implementation` use `on`, not `nature`.
        "_implements(trait=_Set, nature=int);",
        "_implementation(trait=_Set, nature=int);",
    ] {
        expect_error(src);
    }
}
