use std::fs;
use std::path::PathBuf;

use chirp::syntax::ast::{dump_ast, ExprKind, StmtKind};
use chirp::syntax::{format_text, lex, parse, ModuleId, TokenKind};
use chirp::SourceMap;

fn parse_src(src: &str) -> chirp::syntax::Module {
    let mut sm = SourceMap::new();
    let fid = sm.add_file("<test>", None, src);
    let tokens = lex(fid, src).unwrap_or_else(|t| panic!("lex failed:\n{}", t.render(&sm)));
    parse(ModuleId(0), &tokens).unwrap_or_else(|t| panic!("parse failed:\n{}", t.render(&sm)))
}

fn assert_parse_fails(src: &str) {
    let mut sm = SourceMap::new();
    let fid = sm.add_file("<test>", None, src);
    if let Ok(tokens) = lex(fid, src) {
        if let Ok(m) = parse(ModuleId(0), &tokens) {
            panic!("expected parse failure, but got:\n{}", dump_ast(&m));
        }
    }
}

#[test]
fn parses_bootstrap_files() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("lib")
        .join("chirp")
        .join("boot");

    let mut boot_files: Vec<_> = fs::read_dir(&root)
        .expect("read boot dir")
        .map(|e| e.expect("boot dir entry").path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("chirp"))
        .collect();
    boot_files.sort();
    assert!(
        !boot_files.is_empty(),
        "boot dir should contain .chirp files"
    );

    for path in boot_files {
        let src = fs::read_to_string(&path).expect("read boot file");
        let module = parse_src(&src);
        assert!(
            !module.entries.is_empty(),
            "{} should produce statements",
            path.display()
        );
        let dumped = dump_ast(&module);
        assert!(dumped.contains("Module(id=0)"));
    }

    // The lexer design target is missing std/vec and std/unicode, but its preamble
    // lists no syntax gaps, so it must already parse.
    let lexer_target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join("design_targets")
        .join("lexer.chirp");
    let lexer_src =
        fs::read_to_string(&lexer_target).expect("read docs/design_targets/lexer.chirp");
    let lexer_mod = parse_src(&lexer_src);
    assert!(
        !lexer_mod.entries.is_empty(),
        "docs/design_targets/lexer.chirp should parse cleanly"
    );
}

#[test]
fn lexer_handles_in_fallback_and_longest_match() {
    let src = "0..=255 x _in s _input y _notin t _notin_var a ∉ b <= ≤ >= ≥ || // comment\n";
    let mut sm = SourceMap::new();
    let fid = sm.add_file("<lex>", None, src);
    let tokens = lex(fid, src).unwrap();
    let kinds: Vec<_> = tokens.into_iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::Integer("0".into()),
            TokenKind::DotDotEq,
            TokenKind::Integer("255".into()),
            TokenKind::Ident("x".into()),
            TokenKind::In,
            TokenKind::Ident("s".into()),
            TokenKind::Ident("_input".into()),
            TokenKind::Ident("y".into()),
            TokenKind::NotIn,
            TokenKind::Ident("t".into()),
            TokenKind::Ident("_notin_var".into()),
            TokenKind::Ident("a".into()),
            TokenKind::NotIn,
            TokenKind::Ident("b".into()),
            TokenKind::Le,
            TokenKind::Le,
            TokenKind::Ge,
            TokenKind::Ge,
            TokenKind::OrOr,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn line_endings_terminate_comments_and_locate_tokens() {
    for ending in ["\r", "\r\n", "\n"] {
        let src = format!("// first{ending}// second{ending}let x = 1;{ending}");
        let mut sources = SourceMap::new();
        let id = sources.add_file("<lex>", None, &src);
        let tokens = lex(id, &src).unwrap();
        let file = sources.get(id).unwrap();
        assert_eq!(file.line_col(tokens[0].span.start), (3, 1));
        assert_eq!(file.line_col(src.len()), (4, 1));
        assert_eq!(file.line_text(1), "// first");
        assert_eq!(file.line_text(2), "// second");
        assert_eq!(file.line_text(3), "let x = 1;");
        assert_eq!(file.line_text(4), "");
        assert_eq!(parse(ModuleId(0), &tokens).unwrap().entries.len(), 1);
    }
}

#[test]
fn disjunction_and_comparison_precedence_and_non_associativity() {
    let m = parse_src(
        r#"
        let p = a || b && c;
        let q = x ∉ a ∪ b && y <= z + 1 || w ≥ 0;
        "#,
    );
    assert_eq!(m.entries.len(), 2);
    // `a || b && c` parses as `Or(a, And(b, c))`
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Or,
                right,
                ..
            } => assert!(matches!(
                right.kind,
                ExprKind::Binary {
                    op: chirp::syntax::ast::BinaryOp::And,
                    ..
                }
            )),
            other => panic!("expected Or, got {other:?}"),
        },
        _ => panic!("expected let"),
    }

    // Chained comparisons are non-associative syntax errors
    assert_parse_fails("let bad = a < b < c;");
    assert_parse_fails("let bad = x ∈ s == true;");
    assert_parse_fails("let bad = x ∉ s != false;");
}

#[test]
fn lexer_supports_unicode_identifiers_and_rejects_bare_underscore() {
    let m = parse_src("let αβ_1 = 42;");
    assert_eq!(m.entries.len(), 1);
    assert_parse_fails("let _ = 1;");
}

#[test]
fn braced_form_disambiguation() {
    let m = parse_src(
        r#"
        let empty = {};
        let enum_set = {1, 2, 3,};
        let rec = {a = 1, b = "hi",};
        let pred_typed = {x: int | x % 2 == 0};
        let pred_untyped = {x | foo(x)};
        "#,
    );
    assert_eq!(m.entries.len(), 5);

    let kinds: Vec<_> = m
        .entries
        .iter()
        .map(|s| match &s.kind {
            StmtKind::Let { init, .. } => &init.kind,
            _ => panic!("expected let"),
        })
        .collect();

    assert!(matches!(kinds[0], ExprKind::EnumeratedSet(v) if v.is_empty()));
    assert!(matches!(kinds[1], ExprKind::EnumeratedSet(v) if v.len() == 3));
    assert!(matches!(kinds[2], ExprKind::RecordLit(f) if f.len() == 2));
    assert!(matches!(
        kinds[3],
        ExprKind::PredicateSet {
            domain: Some(_),
            ..
        }
    ));
    assert!(matches!(
        kinds[4],
        ExprKind::PredicateSet { domain: None, .. }
    ));
}

#[test]
fn parenthesized_forms_lambdas_and_signatures() {
    let m = parse_src(
        r#"
        let grouped = (1 + 2) * 3;
        let f0 = fn() => 1;
        let f1 = fn(x: int, y: int = 0 | x != y) => x + y;
        let named(x: int) => x + 1;
        let pub pnamed(x: int) => x;
        let final fnamed(x: int) => x;
        let pub final pfnamed(x: int) => do { x };
        let c0 = fn(());
        let c0r = () -> int;
        let c1 = (v: u8) -> string;
        let c1_trail = (x: int,) -> int;
        let c2 = fn((self: Self, params | params ∈ space(self)));
        let c2_r = (x: int | x > 0) -> int;
        let c3 = ((a: int) -> int) ∩ ((a: int, b: int) -> int);
        let nested = (x: int) -> (y: int) -> int;
        let fname = 1;
        let signal = 2;
        let neg_sig = ~fn(());
        "#,
    );
    assert_eq!(m.entries.len(), 18);

    // Reject invalid syntax: `let mut f(...) => ...`, missing `;` after named fn block,
    // invalid signatures, and old lambda/callable-set syntax.
    assert_parse_fails("let mut f(x: int) => x;");
    assert_parse_fails("let f() => do {} let y = 1;");
    assert_parse_fails("let bad = () ->;");
    assert_parse_fails("let bad = (x: int) ->;");
    assert_parse_fails("let bad = fn((| true));");
    assert_parse_fails("let bad = (x = 0);");
    assert_parse_fails("let old_lam = (x: int) => x;");
}

#[test]
fn statement_vs_expression_blocks_and_dangling_else() {
    let m = parse_src(
        r#"
        let v = if (a) if (b) { 1 } else { 2 } else { 3 };
        let blk = do {
            let x = 1;
            x + 2
        };
        for (v ∈ 1..=10) {
            if (v == 5) { break; }
            _print(v);
        }
        while (true) {
            continue;
        }
        match (x) {
            {1} => y = 1,
            int => do { y = 2; }
        }
        "#,
    );
    assert_eq!(m.entries.len(), 5);

    // Value block without tail expression parses as DoBlock (runtime/static error if control falls off end).
    parse_src("let ok = do { return 1; };");
    parse_src("let ok2 = do : int { let x = 1; x };");
    // Missing semicolon after simple statement.
    assert_parse_fails("let x = 1 let y = 2;");
    // Invalid modifier combination `pub mut`.
    assert_parse_fails("let pub mut x = 1;");
}

#[test]
fn parses_all_readme_and_spec_examples() {
    let fizzbuzz_and_readme = r#"
        let fizz = { x: int | x % 3 == 0 };
        let buzz = { x: int | x % 5 == 0 };

        for (v ∈ 1..=100) {
            let out = match (v) {
                fizz ∩ buzz => "fizzbuzz",
                fizz        => "fizz",
                buzz        => "buzz",
                _any        => v
            };
            _print(out);
        }

        let nonzero  = int \ {0};
        let safe_div(num: int, den: nonzero) => num / den;
        let clamp(min: int, val: int, max: int | min <= max)
            if (val < min) { min } else if (val > max) { max } else { val }

        let named  = has { name: string };
        let person = struct { name: string, email: string };
        let colors = enum { red, green, blue };
        let ptr_set = @int;
    "#;
    let m = parse_src(fizzbuzz_and_readme);
    assert_eq!(m.entries.len(), 10);
}

#[test]
fn computes_free_variables_for_lambdas_and_predicates() {
    let m = parse_src(
        r#"
        let make(delta: int) => do {
            let local = 10;
            fn(x: int) => x + delta + local + global_var
        };
        let p = { x: int | x % n == 0 };
        let s = struct { min: int, max: int | min <= max && max <= limit };
        "#,
    );
    // Outer lambda `make` captures `global_var` (since `delta` is param, `local` is local let).
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Lambda {
                free_vars, body, ..
            } => {
                assert_eq!(
                    free_vars,
                    &vec!["global_var".to_string(), "int".to_string()]
                );
                if let StmtKind::Expr(e) = &body.kind {
                    if let ExprKind::DoBlock {
                        tail: Some(tail), ..
                    } = &e.kind
                    {
                        if let ExprKind::Lambda { free_vars, .. } = &tail.kind {
                            assert_eq!(
                                free_vars,
                                &vec![
                                    "delta".to_string(),
                                    "global_var".to_string(),
                                    "local".to_string(),
                                ]
                            );
                        } else {
                            panic!("expected inner lambda");
                        }
                    } else {
                        panic!("expected do block");
                    }
                }
            }
            _ => panic!("expected lambda"),
        },
        _ => panic!("expected let"),
    }

    // Predicate set `{ x: int | x % n == 0 }` captures `n` (not `x`).
    match &m.entries[1].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::PredicateSet { predicate, .. } => {
                assert_eq!(predicate.free_vars, vec!["n".to_string()]);
            }
            _ => panic!("expected predicate set"),
        },
        _ => panic!("expected let"),
    }

    // Struct invariant captures `limit` (not `min` or `max`).
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::StructDef { predicate, .. } => {
                assert_eq!(
                    predicate.as_ref().unwrap().free_vars,
                    vec!["limit".to_string()]
                );
            }
            _ => panic!("expected struct"),
        },
        _ => panic!("expected let"),
    }
}

#[test]
fn comparison_sets_prefix_precedence_and_grouping() {
    let m = parse_src(
        r#"
        let zero = ==0;
        let red = ==colors.red;
        let ge_neg = >=-1;
        let not_lt = ~<3;
        let sum_bound = <(a + b);
        let prod_vs_prefix = <a + b;
        let safe_div(num: int, den: int ∩ !=0) => num / den;
        let non_neg_fn = (x: int) -> >=0;
        let uni = ≤10 ∪ ≥20;
        let nested = ==!=0;
        "#,
    );
    assert_eq!(m.entries.len(), 10);

    // `==colors.red` parses postfix `.red` inside prefix `==`
    match &m.entries[1].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Unary {
                op: chirp::syntax::ast::UnaryOp::CmpEq,
                expr,
            } => assert!(matches!(expr.kind, ExprKind::Member { .. })),
            other => panic!("expected CmpEq(Member), got {other:?}"),
        },
        _ => panic!("expected let"),
    }

    // `>=-1` groups right-to-left as `CmpGe(Neg(1))`
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Unary {
                op: chirp::syntax::ast::UnaryOp::CmpGe,
                expr,
            } => assert!(matches!(
                expr.kind,
                ExprKind::Unary {
                    op: chirp::syntax::ast::UnaryOp::Neg,
                    ..
                }
            )),
            other => panic!("expected CmpGe(Neg), got {other:?}"),
        },
        _ => panic!("expected let"),
    }

    // `<a + b` parses as `(<a) + b`
    match &m.entries[5].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Add,
                left,
                ..
            } => assert!(matches!(
                left.kind,
                ExprKind::Unary {
                    op: chirp::syntax::ast::UnaryOp::CmpLt,
                    ..
                }
            )),
            other => panic!("expected Add(CmpLt(a), b), got {other:?}"),
        },
        _ => panic!("expected let"),
    }

    // Longest-match lexing turns `===0` into `==` then `=`, and `=>=1` into `=>` then `=`
    assert_parse_fails("let zero ===0;");
    assert_parse_fails("f(a=>=1);");
}

#[test]
fn lexer_supports_all_transient_ascii_set_operators_and_preserves_longer_idents() {
    let src = "_in _notin _union _inter _input _interface_of _union_of _intersection _subseteq _subset _subseteq_x _subset_x";
    let mut sm = SourceMap::new();
    let fid = sm.add_file("<lex>", None, src);
    let kinds: Vec<_> = lex(fid, src).unwrap().into_iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::In,
            TokenKind::NotIn,
            TokenKind::Union,
            TokenKind::Intersect,
            TokenKind::Ident("_input".into()),
            TokenKind::Ident("_interface_of".into()),
            TokenKind::Ident("_union_of".into()),
            TokenKind::Ident("_intersection".into()),
            TokenKind::Ident("_subseteq".into()),
            TokenKind::Ident("_subset".into()),
            TokenKind::Ident("_subseteq_x".into()),
            TokenKind::Ident("_subset_x".into()),
            TokenKind::Eof,
        ]
    );
}

#[test]
fn format_text_canonicalizes_transient_operators_losslessly() {
    let input = concat!(
        "// `_in` inside comments and \"_union\" inside strings stay untouched\n",
        "let label = \"_union\";\n",
        "let fizz = { x: int | x % 3 == 0 };\n",
        "let buzz = { x: int | x % 5 == 0 };\n",
        "\n",
        "_promise(0 _in u8 && 0 <= 1 && 2 >= 1);\n",
        "\n",
        "for (v _in 1..=15) do {\n",
        "    if (v _notin (fizz _union buzz)) continue;\n",
        "    if (v _in (fizz _inter buzz)) _print(label);\n",
        "}\n",
        "// trailing comment with _in",
    );
    let expected = concat!(
        "// `_in` inside comments and \"_union\" inside strings stay untouched\n",
        "let label = \"_union\";\n",
        "let fizz = { x: int | x % 3 == 0 };\n",
        "let buzz = { x: int | x % 5 == 0 };\n",
        "\n",
        "_promise(0 ∈ u8 && 0 <= 1 && 2 >= 1);\n",
        "\n",
        "for (v ∈ 1..=15) do {\n",
        "    if (v ∉ (fizz ∪ buzz)) continue;\n",
        "    if (v ∈ (fizz ∩ buzz)) _print(label);\n",
        "}\n",
        "// trailing comment with _in",
    );

    let mut sm = SourceMap::new();
    let fid = sm.add_file("<fmt>", None, input);
    let formatted = format_text(fid, input).expect("format_text should succeed");
    assert_eq!(formatted, expected);

    // Idempotence
    let fid2 = sm.add_file("<fmt2>", None, &formatted);
    assert_eq!(format_text(fid2, &formatted).unwrap(), formatted);

    // Token-stream equivalence
    let orig_kinds: Vec<_> = lex(fid, input)
        .unwrap()
        .into_iter()
        .map(|t| t.kind)
        .collect();
    let fmt_kinds: Vec<_> = lex(fid2, &formatted)
        .unwrap()
        .into_iter()
        .map(|t| t.kind)
        .collect();
    assert_eq!(orig_kinds, fmt_kinds);

    // Lexical error propagates without formatting
    let bad = "let s = \"unterminated;";
    let bad_fid = sm.add_file("<bad>", None, bad);
    assert!(format_text(bad_fid, bad).is_err());
}

#[test]
fn brace_control_flow_and_fn_body_precedence_and_semicolons() {
    let m = parse_src(
        r#"
        // Control bodies on loops, conditionals, named functions, and lambdas
        while (true) {}
        for (x ∈ {1, 2}) for (y ∈ {3, 4}) { _print(x + y); }
        if (c) { a(); }
        if (c) { 1 }
        if (c) { a(); } else { b(); }
        do { a(); }
        match (x) { {0} => a = 1, _any => b = 2 }

        let f(x: int) {
            let y = x + 1;
            y
        }
        let pub final describe(v: int) match (v) {
            {0} => "zero",
            _any => "nonzero",
        }
        let noop = fn(node: Node) {};
        let unit_set(x: int) => { x };
        let empty_set() => {};

        // Postfix and binary operators bind outside `}` on value if/match/do and control lambdas
        let e1 = if (c) { 1 } else { 2 } + 3;
        let e2 = if (c) { f } else { g }(5);
        let e3 = fn(x) { x }(5);
        let e4 = fn(x) match (x) { {0} => 1, _any => 2 } == f;
        let e5 = fn(x) => x(5);
        let e6 = fn(x) => match (x) { {0} => 1, _any => 2 } == f;
        let e7 = (fn(x) => x)(5);
        let e8 = (fn(x) => x) == f;
        let singleton = if (flag) { { 1 } } else { { 2 } };
        if (c) { f } else { g }(5);
        do { 1 } + 2;
        "#,
    );
    assert_eq!(m.entries.len(), 23);

    // Check `e1`: `(if (c) { 1 } else { 2 }) + 3`
    match &m.entries[12].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Add,
                left,
                ..
            } if matches!(left.kind, ExprKind::IfExpr { .. })
        )),
        other => panic!("expected let e1, got {other:?}"),
    }

    // Check `e3`: `(fn(x) { x })(5)`
    match &m.entries[14].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Call { callee, .. } if matches!(callee.kind, ExprKind::Lambda { .. })
        )),
        other => panic!("expected let e3, got {other:?}"),
    }

    // Check `e4`: `(fn(x) match (x) { ... }) == f`
    match &m.entries[15].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Eq,
                left,
                ..
            } if matches!(left.kind, ExprKind::Lambda { .. })
        )),
        other => panic!("expected let e4, got {other:?}"),
    }

    // Check `e5`: `fn(x) => (x(5))`
    match &m.entries[16].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Lambda { body, .. } => assert!(matches!(
                &body.kind,
                StmtKind::Expr(e) if matches!(e.kind, ExprKind::Call { .. })
            )),
            other => panic!("expected lambda for e5, got {other:?}"),
        },
        other => panic!("expected let e5, got {other:?}"),
    }

    // Check `e6`: `fn(x) => (match (x) { ... } == f)`
    match &m.entries[17].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Lambda { body, .. } => assert!(matches!(
                &body.kind,
                StmtKind::Expr(e) if matches!(
                    e.kind,
                    ExprKind::Binary {
                        op: chirp::syntax::ast::BinaryOp::Eq,
                        ..
                    }
                )
            )),
            other => panic!("expected lambda for e6, got {other:?}"),
        },
        other => panic!("expected let e6, got {other:?}"),
    }

    // Reject unbraced control flow
    assert_parse_fails("if (c) a();");
    assert_parse_fails("let x = if (c) 1 else 2;");
    assert_parse_fails("while (c) break;");
    assert_parse_fails("for (x ∈ s) _print(x);");

    // Reject missing `;` on non-brace-ended statements
    assert_parse_fails("let f = fn(x) { x } let y = 1;");
    assert_parse_fails("let f(x) => { x } let y = 1;");
    assert_parse_fails("let f(x) => match (x) { {0} => 1, _any => 2 } let y = 1;");
    assert_parse_fails("if (c) { 1 } else { 2 } let y = 1;");
    assert_parse_fails("if (c) { a(); } else { report(b) } let y = 1;");
    assert_parse_fails("do { 1 } let y = 1;");
    assert_parse_fails("match (x) { {0} => 1, _any => 2 } let y = 1;");

    // Reject bare `{ ... }` as a standalone statement block
    assert_parse_fails("{ a(); }");

    // Reject unparenthesized arrow-bodied lambda in sub-expression position
    assert_parse_fails("let x = 1 + fn(y) => y;");
    assert_parse_fails("let x = a == fn(y) => y;");

    // Reject `match` arm without `=>` and `let mut` named control function
    assert_parse_fails("let x = match (v) { {0} { 1 }, _any => 2 };");
    assert_parse_fails("let mut f(x) { x }");
}

#[test]
fn inline_result_constraint_parsing_and_free_vars() {
    let m = parse_src(
        r#"
        let square(x: int): int => x * x;
        let pub final clamp(x: int): u8 {
            if (x < 0) { 0 } else if (x > 255) { 255 } else { x }
        }
        let f1 = fn(x: int): u8 ∪ {256} => x;
        let f2 = fn(x: int): {1, 2} { x };
        let f3 = fn(x: int): (y: int) -> int => fn(y: int): int => x + y;
        let f4 = fn(x: int): >=0 => x;
        let f5 = fn(x: int): if (c) { int } else { string } => x;
        let f6 = fn(x: int): make_set(a=1) match (x) { {0} => 1, _any => 2 };
        let call_ctrl = fn(x: int): int { x }(5) + 1;
        let cmp_ctrl = fn(x: int): int match (x) { {0} => 1, _any => 2 } == f;

        let outer(R: _Set) => fn(x: int): R ∪ Extra => x;
        "#,
    );
    assert_eq!(m.entries.len(), 11);

    // `square` has result_constraint `int`
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Lambda {
                result_constraint, ..
            } => assert!(result_constraint.is_some()),
            other => panic!("expected lambda, got {other:?}"),
        },
        other => panic!("expected let, got {other:?}"),
    }

    // `call_ctrl`: `(fn(x: int): int { x })(5) + 1`
    match &m.entries[8].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Add,
                left,
                ..
            } if matches!(
                &left.kind,
                ExprKind::Call { callee, .. } if matches!(
                    &callee.kind,
                    ExprKind::Lambda { result_constraint: Some(_), .. }
                )
            )
        )),
        other => panic!("expected let call_ctrl, got {other:?}"),
    }

    // `cmp_ctrl`: `(fn(x: int): int match (x) { ... }) == f`
    match &m.entries[9].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Eq,
                left,
                ..
            } if matches!(
                &left.kind,
                ExprKind::Lambda { result_constraint: Some(_), .. }
            )
        )),
        other => panic!("expected let cmp_ctrl, got {other:?}"),
    }

    // Free variables: `R ∪ Extra` in `fn(x: int): R ∪ Extra => x` is evaluated in `outer`'s scope,
    // so `outer` captures `Extra` and `int` (not `R`), and the inner lambda's `free_vars` is empty.
    match &m.entries[10].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Lambda {
                free_vars, body, ..
            } => {
                assert_eq!(free_vars, &vec!["Extra".to_string(), "int".to_string()]);
                if let StmtKind::Expr(e) = &body.kind {
                    if let ExprKind::Lambda {
                        free_vars: inner_free,
                        result_constraint,
                        ..
                    } = &e.kind
                    {
                        assert!(result_constraint.is_some());
                        assert!(inner_free.is_empty());
                    } else {
                        panic!("expected inner lambda");
                    }
                } else {
                    panic!("expected expr body");
                }
            }
            other => panic!("expected lambda, got {other:?}"),
        },
        other => panic!("expected let outer, got {other:?}"),
    }

    // Unparenthesized arrow lambda inside `: R` must be rejected cleanly
    assert_parse_fails("let bad = fn(x: int): ==fn(y) => 1 => x;");
    assert_parse_fails("let bad(x: int): fn(y) => 1 => x;");
    assert_parse_fails("let bad = 1 + fn(x: int): int => x;");
}

#[test]
fn label_sets_and_set_based_match_selectors() {
    let m = parse_src(
        r#"
        let l = .red;
        let member = colors.red;
        let subset = TokenKind ∩ (.Let ∪ .Pub);
        let m1 = match (c) {
            .red => 1,
            .green ∪ .blue => 2,
            (fn(x) => x ∈ colors) => 3,
        };
        "#,
    );
    assert_eq!(m.entries.len(), 4);
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::LabelSet(s) if s == "red"));
        }
        other => panic!("expected let l, got {other:?}"),
    }
    match &m.entries[1].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::Member { field, .. } if field == "red"));
        }
        other => panic!("expected let member, got {other:?}"),
    }

    // Legacy `:` match selector prefix, `->` match arrow, unparenthesized arrow lambda selector, and bare `.` must fail.
    assert_parse_fails("match (x) { : _any => 1 };");
    assert_parse_fails("match (x) { 1 -> 2, _any => 3 };");
    assert_parse_fails("match (x) { fn(y) => y => 1 };");
    assert_parse_fails("let bad = .;");
    assert_parse_fails("let bad = .123;");
}

#[test]
fn dereference_sets_and_unary_deref_parsing() {
    let m = parse_src(
        r#"
        let s1 = @int;
        let s2 = @{'/'};
        let s3 = @a ∪ @b;
        let s4 = @(a ∪ b);
        let d1 = *cur;
        let d2 = **p;
        let d3 = *a + b;
        let d4 = *(a + b);
        let idx = arr[i];
        "#,
    );
    assert_eq!(m.entries.len(), 9);

    // `let s1 = @int;` -> Unary(DerefSet, Ident("int"))
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Unary {
                op: chirp::syntax::ast::UnaryOp::DerefSet,
                expr,
            } if matches!(&expr.kind, ExprKind::Ident(n) if n == "int")
        )),
        other => panic!("expected let s1, got {other:?}"),
    }

    // `let s3 = @a ∪ @b;` -> Union(DerefSet(a), DerefSet(b))
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Union,
                left,
                right,
            } if matches!(left.kind, ExprKind::Unary { op: chirp::syntax::ast::UnaryOp::DerefSet, .. })
                && matches!(right.kind, ExprKind::Unary { op: chirp::syntax::ast::UnaryOp::DerefSet, .. })
        )),
        other => panic!("expected let s3, got {other:?}"),
    }

    // `let d2 = **p;` -> Deref(Deref(p))
    match &m.entries[5].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::Unary {
                op: chirp::syntax::ast::UnaryOp::Deref,
                expr,
            } => assert!(matches!(
                expr.kind,
                ExprKind::Unary {
                    op: chirp::syntax::ast::UnaryOp::Deref,
                    ..
                }
            )),
            other => panic!("expected Deref(Deref(p)), got {other:?}"),
        },
        other => panic!("expected let d2, got {other:?}"),
    }

    // `let d3 = *a + b;` -> Add(Deref(a), b)
    match &m.entries[6].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Add,
                left,
                ..
            } if matches!(left.kind, ExprKind::Unary { op: chirp::syntax::ast::UnaryOp::Deref, .. })
        )),
        other => panic!("expected let d3, got {other:?}"),
    }

    // `let idx = arr[i];` -> Index(arr, i)
    match &m.entries[8].kind {
        StmtKind::Let { init, .. } => assert!(matches!(&init.kind, ExprKind::Index { .. })),
        other => panic!("expected let idx, got {other:?}"),
    }

    // Old provisional `->S` syntax must be rejected outside `(...) -> R`
    assert_parse_fails("let old = ->int;");
    assert_parse_fails("let old = ->{'a'};");
}

#[test]
fn early_exits_labels_and_constrained_do_blocks() {
    let m = parse_src(
        r#"
        let f(x: int): int => do #out : int {
            if (x < 0) { return 0; }
            if (x == 0) { break #out 1; }
            let mut s: int = 0;
            for #outer (i ∈ 1..=3) {
                while #inner (s < 10) {
                    if (i == 2) { continue #outer; }
                    if (s == 5) { break #inner; }
                    s = s + 1;
                }
            }
            s
        };
        let g() {
            do #stmt_only {
                break #stmt_only;
            }
            return;
        }
        let h(c: bool) => if (c) { 1 } else { return 2; };
        let m(v: int) => match (v) {
            {0} => return 10,
            _any => 20,
        };
        let deref_break = do #b : _Set { break #b @int; };
        "#,
    );
    assert_eq!(m.entries.len(), 5);

    // Lexical errors for invalid labels
    assert!(lex(chirp::diag::FileId(0), "do # {}").is_err());
    assert!(lex(chirp::diag::FileId(0), "do #1 {}").is_err());
    assert!(lex(chirp::diag::FileId(0), "do #_ {}").is_err());
    assert!(lex(chirp::diag::FileId(0), "do #_1 {}").is_err());

    // Unlabeled `break` cannot carry a value expression
    assert_parse_fails("while (true) { break 42; }");
    // Constrained `do` block in statement position still requires `;`
    assert_parse_fails("do : int { 1 } let x = 2;");
    // Labeled `do` with targeted value `break` requires `;`
    assert_parse_fails("do #out { break #out 1; } let x = 2;");
}

#[test]
fn tuples_and_positional_shapes() {
    let m = parse_src(
        r#"
        let empty = [];
        let one = [1];
        let trailing = [1,];
        let row = [1, "yo", true,];
        let s0 = has [];
        let s1 = has [int];
        let s3 = has [int, string, bool,];
        let first = [1][0];
        let nested = a[[1, 2]];
        "#,
    );
    assert_eq!(m.entries.len(), 9);
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::TupleLit(v) if v.is_empty()));
        }
        other => panic!("expected TupleLit([]), got {other:?}"),
    }
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::TupleLit(v) if v.len() == 1));
        }
        other => panic!("expected TupleLit([1,]), got {other:?}"),
    }
    match &m.entries[4].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::TupleShapeExpr(v) if v.is_empty()));
        }
        other => panic!("expected TupleShapeExpr([]), got {other:?}"),
    }
    match &m.entries[6].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::TupleShapeExpr(v) if v.len() == 3));
        }
        other => panic!("expected TupleShapeExpr(3), got {other:?}"),
    }
    match &m.entries[7].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::Index { .. }));
        }
        other => panic!("expected Index([1][0]), got {other:?}"),
    }
    match &m.entries[8].kind {
        StmtKind::Let { init, .. } => {
            assert!(
                matches!(&init.kind, ExprKind::Index { index, .. } if matches!(index.kind, ExprKind::TupleLit(ref v) if v.len() == 2))
            );
        }
        other => panic!("expected Index(a, [1, 2]), got {other:?}"),
    }

    assert_parse_fails("let bad = [,];");
    assert_parse_fails("let bad = has [,];");
}

#[test]
fn has_keyword_and_reclaimed_shape_identifier() {
    let m = parse_src(
        r#"
        let s0 = has {};
        let s1 = has { name: string };
        let s2 = has { min: int, max: int | min != max };
        let diff = has { position: int } \ has { private: _any };
        let f(): has { x: int } { { x = 1 } }
        let shape = 42;
        let g(shape: int) => { shape = shape }.shape;
        let has_prefix_at = true;
    "#,
    );
    assert_eq!(m.entries.len(), 8);

    // `has` is reserved as a keyword and rejected as an identifier
    assert_parse_fails("let has = 1;");
    assert_parse_fails("let f(has: int) => 1;");
    assert_parse_fails("let r = { has = 1 };");
    assert_parse_fails("let s = shape { x: int };");
    assert_parse_fails("let t = shape [int, string];");
}

#[test]
fn fn_signature_syntax_and_reclaimed_sig_identifier() {
    let m = parse_src(
        r#"
        let s0 = fn(());
        let s1 = () -> int;
        let s2 = fn((x: int));
        let s3 = (x: int) -> int;
        let s4 = (x: int, y: int | x < y) -> bool;
        let s5 = (x: int) -> int ∩ !=0;
        let s6 = ((a: int) -> int) ∩ ((a: int, b: int) -> int);
        let make(): fn((x: int)) { fn(x: int) {} }
        let l0 = fn() => 1;
        let l1 = fn() {};
        let l2 = fn(x: int) => x;
        let sig = fn(x: int) => x;
        let r = { sig = sig };
        let m = match (s2) { ==fn((x: int)) => 1, _any => 0 };
    "#,
    );
    assert_eq!(m.entries.len(), 14);

    assert_parse_fails("let bad = (x: int) ->;");
    assert_parse_fails("let bad = (x = 0);");
    assert_parse_fails("let bad = (| true) -> int;");
}

#[test]
fn first_class_param_spaces_and_sig_arrow() {
    let m = parse_src(
        r#"
        let empty = ();
        let grouped_x = (x);
        let grouped_pos = (pos);
        let grouped_ps = ((T: _nature));
        let pair_ps = (x, y);
        let pred_ps = (x | x != 0);
        let defaulted = (pos x: int = 0, pos y: int = 0 | x != y);
        let curried = (pos x: int) -> (pos y: int) -> int;
        let union_ret = (pos x: int) -> int ∪ string;
        let bound_proc = fn(pair_ps);
        let make(): fn(pair_ps) { fn(x, y) {} }
        let matched = match (f) {
            (pos x: int) -> int => 1,
            fn(pair_ps) => 2,
            _any => 3,
        };
        "#,
    );
    assert_eq!(m.entries.len(), 12);

    // `empty`: ParamSpace with 0 params, grouped=false
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::ParamSpace {
                params,
                param_predicate: None,
                grouped: false,
            } if params.is_empty()
        )),
        other => panic!("expected empty param space, got {other:?}"),
    }

    // `grouped_x`: Ident("x"), NOT ParamSpace
    match &m.entries[1].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::Ident(s) if s == "x"))
        }
        other => panic!("expected Ident(x), got {other:?}"),
    }

    // `grouped_pos`: Ident("pos"), NOT ParamSpace
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => {
            assert!(matches!(&init.kind, ExprKind::Ident(s) if s == "pos"))
        }
        other => panic!("expected Ident(pos), got {other:?}"),
    }

    // `grouped_ps`: ParamSpace with grouped=true
    match &m.entries[3].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::ParamSpace { grouped: true, .. }
        )),
        other => panic!("expected grouped ParamSpace, got {other:?}"),
    }

    // `curried`: right-associative SignatureArrow(_, SignatureArrow(_, _))
    match &m.entries[7].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::SignatureArrow { rhs, .. } => {
                assert!(matches!(rhs.expr.kind, ExprKind::SignatureArrow { .. }));
            }
            other => panic!("expected SignatureArrow, got {other:?}"),
        },
        other => panic!("expected let curried, got {other:?}"),
    }

    // `union_ret`: `->` binds looser than `∪`
    match &m.entries[8].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::SignatureArrow { rhs, .. } => {
                assert!(matches!(
                    rhs.expr.kind,
                    ExprKind::Binary {
                        op: chirp::syntax::ast::BinaryOp::Union,
                        ..
                    }
                ));
            }
            other => panic!("expected SignatureArrow, got {other:?}"),
        },
        other => panic!("expected let union_ret, got {other:?}"),
    }

    assert_parse_fails("let bad = (x = 0);");
    assert_parse_fails("if (x = 0) { 1 }");
}

#[test]
fn leading_unnamed_args_and_pipe_operator() {
    let m = parse_src(
        r#"
        let a = f(1, y=2, z=3,);
        let b = x |> f |> g(k=1);
        let c = x |> f(k=1) == y |> g;
        let d = 5 |> (make_adder(3));
        let e = 5 |> (f)(k=1);
        let h = a ∪ b |> f;
        let i = if (ok) { 1 } else { 2 } |> f;
    "#,
    );
    assert_eq!(m.entries.len(), 7);

    // `a`: Call with LeadingUnnamed
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Call {
                args: chirp::syntax::ast::CallArgs::Positional { unnamed, named },
                ..
            } if unnamed.len() == 1 && named.len() == 2
        )),
        other => panic!("expected let a, got {other:?}"),
    }

    // `b`: left-associative `(x |> f) |> g(k=1)`
    match &m.entries[1].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Pipe {
                lhs,
                named,
                is_call_form: true,
                ..
            } if named.len() == 1
                && matches!(lhs.kind, ExprKind::Pipe { is_call_form: false, .. })
        )),
        other => panic!("expected let b, got {other:?}"),
    }

    // `c`: `(x |> f(k=1)) == (y |> g)`
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Binary {
                op: chirp::syntax::ast::BinaryOp::Eq,
                left,
                right,
            } if matches!(left.kind, ExprKind::Pipe { is_call_form: true, .. })
                && matches!(right.kind, ExprKind::Pipe { is_call_form: false, .. })
        )),
        other => panic!("expected let c, got {other:?}"),
    }

    // `d`: parenthesized call `(make_adder(3))` is bare callable form
    match &m.entries[3].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Pipe {
                callee,
                named,
                is_call_form: false,
                ..
            } if named.is_empty() && matches!(callee.kind, ExprKind::Call { .. })
        )),
        other => panic!("expected let d, got {other:?}"),
    }

    // `e`: `(f)(k=1)` is top-level call form
    match &m.entries[4].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Pipe {
                named,
                is_call_form: true,
                ..
            } if named.len() == 1
        )),
        other => panic!("expected let e, got {other:?}"),
    }

    // `h`: `(a ∪ b) |> f`
    match &m.entries[5].kind {
        StmtKind::Let { init, .. } => assert!(matches!(
            &init.kind,
            ExprKind::Pipe { lhs, .. }
                if matches!(lhs.kind, ExprKind::Binary { op: chirp::syntax::ast::BinaryOp::Union, .. })
        )),
        other => panic!("expected let h, got {other:?}"),
    }

    // Multi-positional calls and piped multi-positional calls are valid
    let _ = parse_src("f(1, 2);");
    let _ = parse_src("x |> f(y);");
    let _ = parse_src("x |> f(y, k=v);");
    let _ = parse_src("let add(pos a: int, pos b: int): int => a + b;");
    let _ = parse_src("let Box = struct { pos value: int };");
    let _ = parse_src("let f(pos: int) => pos;");

    // Rejected forms
    assert_parse_fails("f(x=1, 2);");
    assert_parse_fails("f(1, ...r);");
    assert_parse_fails("x |> f(...r);");
    assert_parse_fails("x |> f(...r, k=v);");
}

#[test]
fn literal_escapes_decode_in_both_delimiters() {
    for (escape, value) in [
        (r"\n", '\n'),
        (r"\r", '\r'),
        (r"\t", '\t'),
        (r"\\", '\\'),
        (r"\'", '\''),
        (r#"\""#, '"'),
        (r"\0", '\0'),
        (r"\u{10ffff}", '\u{10ffff}'),
    ] {
        let source = format!("'{escape}' \"{escape}\"");
        let mut sources = SourceMap::new();
        let id = sources.add_file("escapes", None, &source);
        let tokens = lex(id, &source).unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Char(value));
        assert_eq!(tokens[1].kind, TokenKind::String(value.to_string()));
    }
    for escape in [
        r"\u{}",
        r"\u{1234567}",
        r"\u{D800}",
        r"\u{110000}",
        r"\x41",
        r"\u{g}",
        r"\q",
    ] {
        assert_parse_fails(&format!("'{escape}';"));
        assert_parse_fails(&format!("\"{escape}\";"));
    }
}

#[test]
fn raw_line_endings_cannot_continue_a_quoted_literal() {
    for quote in ['\'', '"'] {
        for ending in ["\r", "\r\n", "\n"] {
            let source = format!("{quote}\\{ending}{quote}");
            let trap = lex(chirp::diag::FileId(0), &source).unwrap_err();
            assert_eq!(trap.message, "unterminated escape sequence");
            assert_eq!(trap.span.unwrap().end, 2);
        }
    }
}

#[test]
fn nested_record_shapes_in_has_sequences() {
    let m = parse_src(
        r#"
        let a = has [int, { name: string, age: int, }];
        let b = has [{ x: int | x > 0 }, { y: int } ];
        let c = has [{ x: int | x > 0 } ∪ {0}, {}, {1}];
        let d = has [string, { rows: has [int, { k: string }] }];
        "#,
    );
    assert_eq!(m.entries.len(), 4);

    // `a` second element is ShapeExpr with 2 fields, predicate None
    match &m.entries[0].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::TupleShapeExpr(items) => {
                assert_eq!(items.len(), 2);
                assert!(matches!(
                    &items[1].kind,
                    ExprKind::ShapeExpr {
                        fields,
                        predicate: None
                    } if fields.len() == 2 && fields[0].name == "name" && fields[1].name == "age"
                ));
            }
            other => panic!("expected TupleShapeExpr, got {other:?}"),
        },
        other => panic!("expected let, got {other:?}"),
    }

    // `b` first element is SetPred, second is ShapeExpr
    match &m.entries[1].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::TupleShapeExpr(items) => {
                assert_eq!(items.len(), 2);
                assert!(matches!(&items[0].kind, ExprKind::PredicateSet { .. }));
                assert!(matches!(
                    &items[1].kind,
                    ExprKind::ShapeExpr {
                        fields,
                        predicate: None
                    } if fields.len() == 1
                ));
            }
            other => panic!("expected TupleShapeExpr, got {other:?}"),
        },
        other => panic!("expected let, got {other:?}"),
    }

    // `c` has Union(PredicateSet, EnumeratedSet), empty EnumeratedSet, singleton EnumeratedSet
    match &m.entries[2].kind {
        StmtKind::Let { init, .. } => match &init.kind {
            ExprKind::TupleShapeExpr(items) => {
                assert_eq!(items.len(), 3);
                assert!(matches!(
                    &items[0].kind,
                    ExprKind::Binary {
                        op: chirp::syntax::ast::BinaryOp::Union,
                        ..
                    }
                ));
                assert!(matches!(&items[1].kind, ExprKind::EnumeratedSet(v) if v.is_empty()));
                assert!(matches!(&items[2].kind, ExprKind::EnumeratedSet(v) if v.len() == 1));
            }
            other => panic!("expected TupleShapeExpr, got {other:?}"),
        },
        other => panic!("expected let, got {other:?}"),
    }

    // Rejected forms: whole-record predicate in shorthand, shorthand as binary operand
    assert_parse_fails("has [{ a: int, b: int | a < b }];");
    assert_parse_fails("has [{ a: int } ∪ has { b: string }];");
    assert_parse_fails("has [int ∪ { a: int }];");
}
