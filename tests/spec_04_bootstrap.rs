mod common;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};
use common::{expect_error, run_stdout, run_with_config};

#[test]
fn testing_bootstrap_directives_in_disabled_and_enabled_modes() {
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
