#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, RunOutcome, Trap, TrapKind};

pub fn run_with_config(src: &str, cfg: EngineConfig) -> (Result<RunOutcome, Trap>, String) {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = match Engine::new(cfg, io.clone()) {
        Ok(e) => e,
        Err(trap) => return (Err(trap), io.borrow().stdout.clone()),
    };
    let res = engine.eval_source("<test>", src);
    let stdout = io.borrow().stdout.clone();
    (res, stdout)
}

pub fn run_ok(src: &str) -> RunOutcome {
    let (res, _) = run_with_config(src, EngineConfig::default());
    res.expect("expected Chirp snippet to succeed")
}

pub fn run_stdout(src: &str) -> String {
    let (res, stdout) = run_with_config(src, EngineConfig::default());
    res.expect("expected Chirp snippet to succeed");
    stdout
}

pub fn expect_error(src: &str) -> Trap {
    let (res, _) = run_with_config(src, EngineConfig::default());
    let trap = res.expect_err("expected Chirp snippet to trap with error");
    assert_eq!(trap.kind, TrapKind::Error, "expected error, got {trap:?}");
    trap
}

pub fn expect_panic(src: &str) -> Trap {
    let (res, _) = run_with_config(src, EngineConfig::default());
    let trap = res.expect_err("expected Chirp snippet to trap with panic");
    assert_eq!(trap.kind, TrapKind::Panic, "expected panic, got {trap:?}");
    trap
}

pub fn run_core_with_config(
    src: &str,
    mut cfg: EngineConfig,
) -> (Result<RunOutcome, Trap>, String) {
    cfg.load_boot = false;
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(cfg, io.clone()).unwrap();
    engine.seed_core_prelude();
    let res = engine.eval_source("<core-test>", src);
    let stdout = io.borrow().stdout.clone();
    (res, stdout)
}

pub fn run_core_stdout(src: &str) -> String {
    let (res, stdout) = run_core_with_config(src, EngineConfig::default());
    res.expect("expected core Chirp snippet to succeed");
    stdout
}

pub fn expect_core_error(src: &str) -> Trap {
    let (res, _) = run_core_with_config(src, EngineConfig::default());
    let trap = res.expect_err("expected core Chirp snippet to trap with error");
    assert_eq!(trap.kind, TrapKind::Error, "expected error, got {trap:?}");
    trap
}
