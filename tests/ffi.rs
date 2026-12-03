use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};

fn make_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chirp_ffi_{label}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn eval_in_dir(dir: &Path, src: &str) -> Result<chirp::RunOutcome, chirp::Trap> {
    let io = Rc::new(RefCell::new(CapturedIo::default()));
    let config = EngineConfig {
        entry_base_dir: Some(dir.to_path_buf()),
        ..EngineConfig::default()
    };
    let mut engine = Engine::new(config, io).expect("init engine");
    engine.eval_source("<ffi_test>", src)
}

#[test]
fn static_only_manifest_stubs_without_loading_library_and_supports_reflection() {
    let dir = make_temp_dir("static_only");
    let manifest = r#"{
        "schema": "chirp-ffi/v1",
        "abi": "chirp",
        "mode": "static_only",
        "library": {
            "name": "nonexistent_gpu_lib_xyz",
            "linux": "libnonexistent_gpu_lib_xyz.so",
            "macos": "libnonexistent_gpu_lib_xyz.dylib",
            "windows": "nonexistent_gpu_lib_xyz.dll"
        },
        "symbols": [
            {
                "name": "add",
                "symbol": "gpu_add",
                "params": [
                    { "name": "a", "constraint": "i32" },
                    { "name": "b", "constraint": "i32" }
                ],
                "result": "i64",
                "pure": true,
                "terminating": true
            },
            {
                "name": "draw",
                "params": [
                    { "name": "label", "constraint": "string" }
                ],
                "result": "void"
            }
        ]
    }"#;
    fs::write(dir.join("gpu.ffi.json"), manifest).expect("write manifest");

    // Reflection, signatures, purity, termination, and caching all work without dlopen.
    let res = eval_in_dir(
        &dir,
        r#"
        let gpu1 = _import("./gpu.ffi.json", format="ffi");
        let gpu2 = _import("./gpu.ffi.json", format="ffi");
        _promise(gpu1 == gpu2);
        _promise(gpu1.add == gpu2.add);
        _promise(_nature(of=gpu1.add) == _lambda);
        _promise(_is_pure(gpu1.add));
        _promise(_is_terminating(gpu1.add));
        _promise(!_is_pure(gpu1.draw));
        _promise(!_is_terminating(gpu1.draw));
        _promise(gpu1.add ∈ (pos a: i32, pos b: i32) -> i64);
        _promise(gpu1.draw ∈ fn((pos label: string)));
        "#,
    );
    res.expect("static_only reflection should succeed");

    // Actually invoking a static_only symbol traps as an error.
    let err = eval_in_dir(
        &dir,
        r#"
        let gpu = _import("./gpu.ffi.json", format="ffi");
        gpu.add(1, 2);
        "#,
    )
    .expect_err("invoking static_only symbol should error");
    assert_eq!(err.kind, TrapKind::Error);
    assert!(
        err.message.contains("static_only"),
        "unexpected error: {}",
        err.message
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn manifest_validation_errors_are_trapped() {
    let dir = make_temp_dir("validation_errors");

    let cases: &[(&str, &str, &str)] = &[
        (
            "bad_schema.ffi.json",
            r#"{"schema":"chirp-ffi/v99","abi":"chirp","library":{"name":"x"},"symbols":[]}"#,
            "schema",
        ),
        (
            "c_abi.ffi.json",
            r#"{"schema":"chirp-ffi/v1","abi":"c","library":{"name":"x"},"symbols":[]}"#,
            "Phase 1",
        ),
        (
            "underscore_sym.ffi.json",
            r#"{"schema":"chirp-ffi/v1","abi":"chirp","mode":"static_only","library":{"name":"x"},"symbols":[{"name":"_secret","params":[],"result":"void"}]}"#,
            "identifier",
        ),
        (
            "dup_sym.ffi.json",
            r#"{"schema":"chirp-ffi/v1","abi":"chirp","mode":"static_only","library":{"name":"x"},"symbols":[{"name":"f","params":[],"result":"void"},{"name":"f","params":[],"result":"void"}]}"#,
            "duplicate",
        ),
        (
            "dup_param.ffi.json",
            r#"{"schema":"chirp-ffi/v1","abi":"chirp","mode":"static_only","library":{"name":"x"},"symbols":[{"name":"f","params":[{"name":"x","constraint":"int"},{"name":"x","constraint":"int"}],"result":"void"}]}"#,
            "duplicate",
        ),
        (
            "bad_desc.ffi.json",
            r#"{"schema":"chirp-ffi/v1","abi":"chirp","mode":"static_only","library":{"name":"x"},"symbols":[{"name":"f","params":[{"name":"x","constraint":"f64"}],"result":"void"}]}"#,
            "descriptor",
        ),
    ];

    for (filename, content, expected_substr) in cases {
        fs::write(dir.join(filename), content).expect("write manifest");
        let src = format!(r#"let m = _import("./{filename}", format="ffi");"#);
        let err = eval_in_dir(&dir, &src)
            .expect_err(&format!("{filename} should fail validation"));
        assert_eq!(err.kind, TrapKind::Error);
        assert!(
            err.message.contains(expected_substr),
            "manifest {filename}: expected `{expected_substr}` in `{}`",
            err.message
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn dynamic_c_shared_library_roundtrip_and_obligations() {
    let dir = make_temp_dir("c_shared_lib");
    let include_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("include");

    let c_src = r#"
#include "chirp_abi.h"
#include <string.h>

ChirpStatus c_add(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    if (ctx->abi_version != CHIRP_ABI_VERSION || argc != 2) {
        const char* msg = "bad abi or argc";
        ctx->set_error(ctx, msg, strlen(msg));
        return CHIRP_ERROR;
    }
    int64_t a = 0, b = 0;
    if (!ctx->as_i64(ctx, argv[0], &a) || !ctx->as_i64(ctx, argv[1], &b)) {
        const char* msg = "expected i64";
        ctx->set_error(ctx, msg, strlen(msg));
        return CHIRP_ERROR;
    }
    *out = ctx->make_i64(ctx, a + b);
    return CHIRP_OK;
}

ChirpStatus c_is_even(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)argc;
    int64_t x = 0;
    if (!ctx->as_i64(ctx, argv[0], &x)) return CHIRP_ERROR;
    *out = ctx->make_bool(ctx, (x % 2) == 0);
    return CHIRP_OK;
}

ChirpStatus c_noop(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)ctx; (void)argc; (void)argv; (void)out;
    return CHIRP_NO_VALUE;
}

ChirpStatus c_bad_u8(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)argc; (void)argv;
    *out = ctx->make_i64(ctx, 300); /* violates declared u8 result constraint */
    return CHIRP_OK;
}

ChirpStatus c_fail_error(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)argc; (void)argv; (void)out;
    const char* msg = "boom from C error";
    ctx->set_error(ctx, msg, strlen(msg));
    return CHIRP_ERROR;
}

ChirpStatus c_fail_panic(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)argc; (void)argv; (void)out;
    const char* msg = "boom from C panic";
    ctx->set_error(ctx, msg, strlen(msg));
    return CHIRP_PANIC;
}

ChirpStatus c_summarize_record(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)argc;
    ChirpVal rec = argv[0];
    if (ctx->val_kind(ctx, rec) != CHIRP_KIND_RECORD) {
        return CHIRP_ERROR;
    }
    size_t n = 0;
    if (!ctx->record_len(ctx, rec, &n)) return CHIRP_ERROR;
    bool has_tag = false;
    if (!ctx->record_has(ctx, rec, "tag", 3, &has_tag)) return CHIRP_ERROR;

    const char* keys[2] = { "count", "has_tag" };
    size_t key_lens[2] = { 5, 7 };
    ChirpVal vals[2] = {
        ctx->make_u64(ctx, (uint64_t)n),
        ctx->make_bool(ctx, has_tag),
    };
    *out = ctx->make_record(ctx, keys, key_lens, vals, 2);
    return CHIRP_OK;
}

ChirpStatus c_join_seq(ChirpCtx* ctx, size_t argc, const ChirpVal* argv, ChirpVal* out) {
    (void)argc;
    size_t n = 0;
    if (!ctx->seq_len(ctx, argv[0], &n)) return CHIRP_ERROR;
    char buf[256];
    size_t pos = 0;
    for (size_t i = 0; i < n; i++) {
        ChirpVal item = CHIRP_VAL_INVALID;
        if (!ctx->seq_get(ctx, argv[0], i, &item)) return CHIRP_ERROR;
        const char* s = NULL;
        size_t slen = 0;
        if (!ctx->as_string_utf8(ctx, item, &s, &slen)) return CHIRP_ERROR;
        if (i > 0 && pos < sizeof(buf)) buf[pos++] = '-';
        for (size_t j = 0; j < slen && pos < sizeof(buf); j++) {
            buf[pos++] = s[j];
        }
    }
    *out = ctx->make_string_utf8(ctx, buf, pos);
    return CHIRP_OK;
}
"#;

    let c_path = dir.join("testlib.c");
    fs::write(&c_path, c_src).expect("write testlib.c");

    let lib_name = if cfg!(target_os = "macos") {
        "libtestlib.dylib"
    } else {
        "libtestlib.so"
    };
    let lib_path = dir.join(lib_name);

    let status = Command::new("cc")
        .arg("-shared")
        .arg("-fPIC")
        .arg("-I")
        .arg(&include_dir)
        .arg(&c_path)
        .arg("-o")
        .arg(&lib_path)
        .status()
        .expect("invoke cc");
    assert!(status.success(), "cc failed to build test shared library");

    let manifest = r#"{
        "schema": "chirp-ffi/v1",
        "abi": "chirp",
        "mode": "hybrid",
        "library": {
            "name": "testlib",
            "linux": "libtestlib.so",
            "macos": "libtestlib.dylib"
        },
        "symbols": [
            {
                "name": "add",
                "symbol": "c_add",
                "params": [
                    { "name": "a", "constraint": "i64" },
                    { "name": "b", "constraint": "i64" }
                ],
                "result": "i64",
                "pure": true,
                "terminating": true
            },
            {
                "name": "is_even",
                "symbol": "c_is_even",
                "params": [
                    { "name": "x", "constraint": "i64" }
                ],
                "result": "bool",
                "pure": true,
                "terminating": true
            },
            {
                "name": "noop",
                "symbol": "c_noop",
                "params": [],
                "result": "void"
            },
            {
                "name": "bad_u8",
                "symbol": "c_bad_u8",
                "params": [],
                "result": "u8"
            },
            {
                "name": "fail_error",
                "symbol": "c_fail_error",
                "params": [],
                "result": "void"
            },
            {
                "name": "fail_panic",
                "symbol": "c_fail_panic",
                "params": [],
                "result": "void"
            },
            {
                "name": "summarize_record",
                "symbol": "c_summarize_record",
                "params": [
                    { "name": "rec", "constraint": "record" }
                ],
                "result": "record",
                "pure": true
            },
            {
                "name": "join_seq",
                "symbol": "c_join_seq",
                "params": [
                    { "name": "items", "constraint": "seq_of_string" }
                ],
                "result": "string",
                "pure": true
            }
        ]
    }"#;
    fs::write(dir.join("testlib.ffi.json"), manifest).expect("write manifest");

    // 1. Happy path: positional/named args, records, seq_of_string, void, pure predicate set.
    eval_in_dir(
        &dir,
        r#"
        let lib = _import("./testlib.ffi.json", format="ffi");
        _promise(lib.add(10, 32) == 42);
        _promise(lib.add(b=5, a=7) == 12);
        lib.noop();

        let is_even = lib.is_even;
        let evens = { x: i64 | is_even(x) };
        _promise(4 ∈ evens);
        _promise(5 ∉ evens);

        let summary = lib.summarize_record({ tag = "hi", other = 1 });
        _promise(summary == { count = 2, has_tag = true });

        let joined = lib.join_seq(["alpha", "beta", "gamma"]);
        _promise(joined == "alpha-beta-gamma");
        "#,
    )
    .expect("dynamic C FFI roundtrip should succeed");

    // 2. Result constraint obligation enforcement: 300 ∉ u8 -> error.
    let bad_u8_err = eval_in_dir(
        &dir,
        r#"
        let lib = _import("./testlib.ffi.json", format="ffi");
        lib.bad_u8();
        "#,
    )
    .expect_err("bad_u8 should trap");
    assert_eq!(bad_u8_err.kind, TrapKind::Error);
    assert!(bad_u8_err.message.contains("result constraint"));

    // 3. CHIRP_ERROR traps as Error with message.
    let err = eval_in_dir(
        &dir,
        r#"
        let lib = _import("./testlib.ffi.json", format="ffi");
        lib.fail_error();
        "#,
    )
    .expect_err("fail_error should trap");
    assert_eq!(err.kind, TrapKind::Error);
    assert!(err.message.contains("boom from C error"));

    // 4. CHIRP_PANIC traps as Panic with message.
    let panic_err = eval_in_dir(
        &dir,
        r#"
        let lib = _import("./testlib.ffi.json", format="ffi");
        lib.fail_panic();
        "#,
    )
    .expect_err("fail_panic should trap");
    assert_eq!(panic_err.kind, TrapKind::Panic);
    assert!(panic_err.message.contains("boom from C panic"));

    // 5. Impure FFI symbol rejected in predicate set when evaluated.
    let impure_err = eval_in_dir(
        &dir,
        r#"
        let lib = _import("./testlib.ffi.json", format="ffi");
        let f = lib.bad_u8;
        let s = { x: int | f() == x };
        let check = 1 ∈ s;
        "#,
    )
    .expect_err("impure FFI symbol should be rejected in predicate set");
    assert_eq!(impure_err.kind, TrapKind::Error);
    assert!(impure_err.message.contains("pure evaluation"));

    let _ = fs::remove_dir_all(&dir);
}
