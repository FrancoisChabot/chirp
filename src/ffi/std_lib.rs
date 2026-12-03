use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::ffi::abi::{ChirpCtx, ChirpFfiFn, ChirpStatus, ChirpVal, CHIRP_VAL_INVALID};
use crate::ffi::manifest::is_ordinary_chirp_ident;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Looks up a statically linked `libchirp_std` symbol by its C symbol name.
pub fn lookup_static_std_symbol(symbol: &str) -> Option<ChirpFfiFn> {
    match symbol {
        "chirp_std_io_read_file" => Some(chirp_std_io_read_file),
        "chirp_std_fs_exists" => Some(chirp_std_fs_exists),
        "chirp_std_fs_is_file" => Some(chirp_std_fs_is_file),
        "chirp_std_fs_is_dir" => Some(chirp_std_fs_is_dir),
        "chirp_std_fs_absolute" => Some(chirp_std_fs_absolute),
        "chirp_std_fs_read_text" => Some(chirp_std_fs_read_text),
        "chirp_std_fs_write_text" => Some(chirp_std_fs_write_text),
        "chirp_std_fs_remove_file" => Some(chirp_std_fs_remove_file),
        "chirp_std_fs_create_dir_all" => Some(chirp_std_fs_create_dir_all),
        "chirp_std_fs_read_dir_entries" => Some(chirp_std_fs_read_dir_entries),
        "chirp_std_fs_create_temp_file" => Some(chirp_std_fs_create_temp_file),
        "chirp_std_sys_platform" => Some(chirp_std_sys_platform),
        "chirp_std_sys_cpu_count" => Some(chirp_std_sys_cpu_count),
        "chirp_std_sys_env" => Some(chirp_std_sys_env),
        "chirp_std_sys_cwd" => Some(chirp_std_sys_cwd),
        "chirp_std_process_capture" => Some(chirp_std_process_capture),
        "chirp_std_json_decode" => Some(chirp_std_json_decode),
        _ => None,
    }
}

unsafe fn set_err(ctx: *mut ChirpCtx, msg: &str) {
    ((*ctx).set_error)(ctx, msg.as_ptr(), msg.len());
}

unsafe fn read_string_arg(ctx: *mut ChirpCtx, handle: ChirpVal) -> Option<String> {
    let mut ptr: *const u8 = std::ptr::null();
    let mut len: usize = 0;
    if !((*ctx).as_string_utf8)(ctx, handle, &mut ptr, &mut len) {
        return None;
    }
    if len == 0 {
        return Some(String::new());
    }
    std::str::from_utf8(std::slice::from_raw_parts(ptr, len))
        .ok()
        .map(str::to_owned)
}

unsafe fn make_record(ctx: *mut ChirpCtx, pairs: &[(&str, ChirpVal)]) -> ChirpVal {
    if pairs.iter().any(|(_, v)| *v == CHIRP_VAL_INVALID) {
        return CHIRP_VAL_INVALID;
    }
    let key_ptrs: Vec<*const u8> = pairs.iter().map(|(k, _)| k.as_ptr()).collect();
    let key_lens: Vec<usize> = pairs.iter().map(|(k, _)| k.len()).collect();
    let vals: Vec<ChirpVal> = pairs.iter().map(|(_, v)| *v).collect();
    ((*ctx).make_record)(
        ctx,
        key_ptrs.as_ptr(),
        key_lens.as_ptr(),
        vals.as_ptr(),
        pairs.len(),
    )
}

unsafe fn make_single_string_record(ctx: *mut ChirpCtx, key: &str, val: &str) -> ChirpVal {
    let str_val = ((*ctx).make_string_utf8)(ctx, val.as_ptr(), val.len());
    make_record(ctx, &[(key, str_val)])
}

unsafe fn make_ok_record(ctx: *mut ChirpCtx) -> ChirpVal {
    let ok_val = ((*ctx).make_bool)(ctx, true);
    make_record(ctx, &[("ok", ok_val)])
}

unsafe fn finish_result(
    ctx: *mut ChirpCtx,
    out: *mut ChirpVal,
    handle: ChirpVal,
    fn_name: &str,
) -> ChirpStatus {
    if handle == CHIRP_VAL_INVALID {
        set_err(ctx, &format!("failed to construct result in {fn_name}"));
        return ChirpStatus::Error;
    }
    *out = handle;
    ChirpStatus::Ok
}

/// `chirp_std_io_read_file(path: string) -> record`
///
/// Reads a UTF-8 text file and yields `{ text = ... }` on success or `{ error = ... }` on I/O / UTF-8 failure.
unsafe extern "C" fn chirp_std_io_read_file(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_io_read_file expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(
            ctx,
            "chirp_std_io_read_file expects a valid UTF-8 string path",
        );
        return ChirpStatus::Error;
    };

    let result_handle = match fs::read_to_string(&path_str) {
        Ok(contents) => make_single_string_record(ctx, "text", &contents),
        Err(err) => make_single_string_record(ctx, "error", &format!("{path_str}: {err}")),
    };
    finish_result(ctx, out, result_handle, "chirp_std_io_read_file")
}

unsafe extern "C" fn chirp_std_fs_exists(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_exists expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(ctx, "chirp_std_fs_exists expects a UTF-8 string path");
        return ChirpStatus::Error;
    };
    let handle = ((*ctx).make_bool)(ctx, Path::new(&path_str).exists());
    finish_result(ctx, out, handle, "chirp_std_fs_exists")
}

unsafe extern "C" fn chirp_std_fs_is_file(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_is_file expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(ctx, "chirp_std_fs_is_file expects a UTF-8 string path");
        return ChirpStatus::Error;
    };
    let handle = ((*ctx).make_bool)(ctx, Path::new(&path_str).is_file());
    finish_result(ctx, out, handle, "chirp_std_fs_is_file")
}

unsafe extern "C" fn chirp_std_fs_is_dir(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_is_dir expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(ctx, "chirp_std_fs_is_dir expects a UTF-8 string path");
        return ChirpStatus::Error;
    };
    let handle = ((*ctx).make_bool)(ctx, Path::new(&path_str).is_dir());
    finish_result(ctx, out, handle, "chirp_std_fs_is_dir")
}

unsafe extern "C" fn chirp_std_fs_absolute(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_absolute expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(ctx, "chirp_std_fs_absolute expects a UTF-8 string path");
        return ChirpStatus::Error;
    };
    let handle = match std::path::absolute(&path_str) {
        Ok(abs) => make_single_string_record(ctx, "path", &abs.to_string_lossy()),
        Err(err) => make_single_string_record(ctx, "error", &format!("{path_str}: {err}")),
    };
    finish_result(ctx, out, handle, "chirp_std_fs_absolute")
}

unsafe extern "C" fn chirp_std_fs_read_text(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    chirp_std_io_read_file(ctx, argc, argv, out)
}

unsafe extern "C" fn chirp_std_fs_write_text(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 2 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_write_text expects 2 arguments");
        return ChirpStatus::Error;
    }
    let args = std::slice::from_raw_parts(argv, 2);
    let (Some(path_str), Some(content)) =
        (read_string_arg(ctx, args[0]), read_string_arg(ctx, args[1]))
    else {
        set_err(
            ctx,
            "chirp_std_fs_write_text expects UTF-8 string path and content",
        );
        return ChirpStatus::Error;
    };
    let handle = match fs::write(&path_str, content.as_bytes()) {
        Ok(()) => make_ok_record(ctx),
        Err(err) => make_single_string_record(ctx, "error", &format!("{path_str}: {err}")),
    };
    finish_result(ctx, out, handle, "chirp_std_fs_write_text")
}

unsafe extern "C" fn chirp_std_fs_remove_file(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_remove_file expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(ctx, "chirp_std_fs_remove_file expects a UTF-8 string path");
        return ChirpStatus::Error;
    };
    let handle = match fs::remove_file(&path_str) {
        Ok(()) => make_ok_record(ctx),
        Err(err) => make_single_string_record(ctx, "error", &format!("{path_str}: {err}")),
    };
    finish_result(ctx, out, handle, "chirp_std_fs_remove_file")
}

unsafe extern "C" fn chirp_std_fs_create_dir_all(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_create_dir_all expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(
            ctx,
            "chirp_std_fs_create_dir_all expects a UTF-8 string path",
        );
        return ChirpStatus::Error;
    };
    let handle = match fs::create_dir_all(&path_str) {
        Ok(()) => make_ok_record(ctx),
        Err(err) => make_single_string_record(ctx, "error", &format!("{path_str}: {err}")),
    };
    finish_result(ctx, out, handle, "chirp_std_fs_create_dir_all")
}

unsafe extern "C" fn chirp_std_fs_read_dir_entries(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_read_dir_entries expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(path_str) = read_string_arg(ctx, *argv) else {
        set_err(
            ctx,
            "chirp_std_fs_read_dir_entries expects a UTF-8 string path",
        );
        return ChirpStatus::Error;
    };

    let read_dir = match fs::read_dir(&path_str) {
        Ok(rd) => rd,
        Err(err) => {
            let handle = make_single_string_record(ctx, "error", &format!("{path_str}: {err}"));
            return finish_result(ctx, out, handle, "chirp_std_fs_read_dir_entries");
        }
    };

    let mut rows: Vec<(String, bool, bool, bool)> = Vec::new();
    for entry_res in read_dir {
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                let handle = make_single_string_record(ctx, "error", &format!("{path_str}: {err}"));
                return finish_result(ctx, out, handle, "chirp_std_fs_read_dir_entries");
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(err) => {
                let handle =
                    make_single_string_record(ctx, "error", &format!("{path_str}/{name}: {err}"));
                return finish_result(ctx, out, handle, "chirp_std_fs_read_dir_entries");
            }
        };
        rows.push((name, ft.is_dir(), ft.is_file(), ft.is_symlink()));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    let mut entry_vals = Vec::with_capacity(rows.len());
    for (name, is_dir, is_file, is_symlink) in rows {
        let name_v = ((*ctx).make_string_utf8)(ctx, name.as_ptr(), name.len());
        let is_dir_v = ((*ctx).make_bool)(ctx, is_dir);
        let is_file_v = ((*ctx).make_bool)(ctx, is_file);
        let is_symlink_v = ((*ctx).make_bool)(ctx, is_symlink);
        let rec = make_record(
            ctx,
            &[
                ("name", name_v),
                ("is_dir", is_dir_v),
                ("is_file", is_file_v),
                ("is_symlink", is_symlink_v),
            ],
        );
        if rec == CHIRP_VAL_INVALID {
            return finish_result(ctx, out, CHIRP_VAL_INVALID, "chirp_std_fs_read_dir_entries");
        }
        entry_vals.push(rec);
    }

    let seq_val = ((*ctx).make_seq)(ctx, entry_vals.as_ptr(), entry_vals.len());
    let handle = make_record(ctx, &[("entries", seq_val)]);
    finish_result(ctx, out, handle, "chirp_std_fs_read_dir_entries")
}

unsafe extern "C" fn chirp_std_fs_create_temp_file(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 2 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_fs_create_temp_file expects 2 arguments");
        return ChirpStatus::Error;
    }
    let args = std::slice::from_raw_parts(argv, 2);
    let (Some(prefix), Some(suffix)) =
        (read_string_arg(ctx, args[0]), read_string_arg(ctx, args[1]))
    else {
        set_err(
            ctx,
            "chirp_std_fs_create_temp_file expects UTF-8 prefix and suffix strings",
        );
        return ChirpStatus::Error;
    };

    let tmp_dir = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    for _ in 0..256 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = tmp_dir.join(format!("{prefix}{pid}_{nanos}_{seq}{suffix}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                drop(file);
                let handle = make_single_string_record(ctx, "path", &candidate.to_string_lossy());
                return finish_result(ctx, out, handle, "chirp_std_fs_create_temp_file");
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                let handle = make_single_string_record(
                    ctx,
                    "error",
                    &format!("could not create temporary file: {err}"),
                );
                return finish_result(ctx, out, handle, "chirp_std_fs_create_temp_file");
            }
        }
    }

    let handle = make_single_string_record(
        ctx,
        "error",
        "could not create unique temporary file after 256 attempts",
    );
    finish_result(ctx, out, handle, "chirp_std_fs_create_temp_file")
}

unsafe extern "C" fn chirp_std_sys_platform(
    ctx: *mut ChirpCtx,
    argc: usize,
    _argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 0 || out.is_null() {
        set_err(ctx, "chirp_std_sys_platform expects 0 arguments");
        return ChirpStatus::Error;
    }
    let os = std::env::consts::OS;
    let handle = ((*ctx).make_string_utf8)(ctx, os.as_ptr(), os.len());
    finish_result(ctx, out, handle, "chirp_std_sys_platform")
}

unsafe extern "C" fn chirp_std_sys_cpu_count(
    ctx: *mut ChirpCtx,
    argc: usize,
    _argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 0 || out.is_null() {
        set_err(ctx, "chirp_std_sys_cpu_count expects 0 arguments");
        return ChirpStatus::Error;
    }
    let count = std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(0);
    let handle = ((*ctx).make_u64)(ctx, count);
    finish_result(ctx, out, handle, "chirp_std_sys_cpu_count")
}

unsafe extern "C" fn chirp_std_sys_env(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 1 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_sys_env expects 1 argument");
        return ChirpStatus::Error;
    }
    let Some(name) = read_string_arg(ctx, *argv) else {
        set_err(ctx, "chirp_std_sys_env expects a UTF-8 variable name");
        return ChirpStatus::Error;
    };
    let handle = match std::env::var(&name) {
        Ok(val) => make_single_string_record(ctx, "value", &val),
        Err(_) => {
            let absent = ((*ctx).make_bool)(ctx, true);
            make_record(ctx, &[("absent", absent)])
        }
    };
    finish_result(ctx, out, handle, "chirp_std_sys_env")
}

unsafe extern "C" fn chirp_std_sys_cwd(
    ctx: *mut ChirpCtx,
    argc: usize,
    _argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 0 || out.is_null() {
        set_err(ctx, "chirp_std_sys_cwd expects 0 arguments");
        return ChirpStatus::Error;
    }
    let handle = match std::env::current_dir() {
        Ok(dir) => make_single_string_record(ctx, "path", &dir.to_string_lossy()),
        Err(err) => make_single_string_record(ctx, "error", &format!("{err}")),
    };
    finish_result(ctx, out, handle, "chirp_std_sys_cwd")
}

fn normalize_captured_stream(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    if !text.contains('\r') {
        return text.into_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

fn exit_status_code(status: std::process::ExitStatus) -> i64 {
    if let Some(code) = status.code() {
        return i64::from(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return -i64::from(sig);
        }
    }
    -1
}

unsafe extern "C" fn chirp_std_process_capture(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 3 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_process_capture expects 3 arguments");
        return ChirpStatus::Error;
    }
    let args = std::slice::from_raw_parts(argv, 3);

    let mut seq_len: usize = 0;
    if !((*ctx).seq_len)(ctx, args[0], &mut seq_len) || seq_len == 0 {
        set_err(
            ctx,
            "chirp_std_process_capture expects a non-empty argv sequence",
        );
        return ChirpStatus::Error;
    }
    let mut cmd_args = Vec::with_capacity(seq_len);
    for i in 0..seq_len {
        let mut item = CHIRP_VAL_INVALID;
        if !((*ctx).seq_get)(ctx, args[0], i, &mut item) {
            set_err(ctx, "failed to read argv element");
            return ChirpStatus::Error;
        }
        let Some(s) = read_string_arg(ctx, item) else {
            set_err(ctx, "argv elements must be UTF-8 strings");
            return ChirpStatus::Error;
        };
        cmd_args.push(s);
    }

    let mut timeout_secs: i64 = 0;
    if !((*ctx).as_i64)(ctx, args[1], &mut timeout_secs) {
        set_err(ctx, "chirp_std_process_capture expects i64 timeout");
        return ChirpStatus::Error;
    }
    let Some(cwd) = read_string_arg(ctx, args[2]) else {
        set_err(ctx, "chirp_std_process_capture expects UTF-8 cwd string");
        return ChirpStatus::Error;
    };

    let mut cmd = Command::new(&cmd_args[0]);
    cmd.args(&cmd_args[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if !cwd.is_empty() {
        cmd.current_dir(&cwd);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let handle =
                make_single_string_record(ctx, "error", &format!("{}: {err}", cmd_args[0]));
            return finish_result(ctx, out, handle, "chirp_std_process_capture");
        }
    };

    let mut child_stdout = child.stdout.take();
    let mut child_stderr = child.stderr.take();

    let (status_res, stdout_bytes, stderr_bytes, timed_out) = std::thread::scope(|s| {
        let out_handle = s.spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut r) = child_stdout.take() {
                let _ = r.read_to_end(&mut buf);
            }
            buf
        });
        let err_handle = s.spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut r) = child_stderr.take() {
                let _ = r.read_to_end(&mut buf);
            }
            buf
        });

        let mut timed_out = false;
        let status_res = if timeout_secs > 0 {
            let deadline = Instant::now() + Duration::from_secs(timeout_secs as u64);
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            timed_out = true;
                            let _ = child.kill();
                            break child.wait();
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(err) => break Err(err),
                }
            }
        } else {
            child.wait()
        };

        let stdout_bytes = out_handle.join().unwrap_or_default();
        let stderr_bytes = err_handle.join().unwrap_or_default();
        (status_res, stdout_bytes, stderr_bytes, timed_out)
    });

    let handle = if timed_out {
        let t = ((*ctx).make_bool)(ctx, true);
        make_record(ctx, &[("timed_out", t)])
    } else {
        match status_res {
            Ok(status) => {
                let code = exit_status_code(status);
                let stdout_str = normalize_captured_stream(&stdout_bytes);
                let stderr_str = normalize_captured_stream(&stderr_bytes);
                let code_v = ((*ctx).make_i64)(ctx, code);
                let stdout_v =
                    ((*ctx).make_string_utf8)(ctx, stdout_str.as_ptr(), stdout_str.len());
                let stderr_v =
                    ((*ctx).make_string_utf8)(ctx, stderr_str.as_ptr(), stderr_str.len());
                make_record(
                    ctx,
                    &[("code", code_v), ("stdout", stdout_v), ("stderr", stderr_v)],
                )
            }
            Err(err) => make_single_string_record(ctx, "error", &format!("{}: {err}", cmd_args[0])),
        }
    };

    finish_result(ctx, out, handle, "chirp_std_process_capture")
}

unsafe fn json_value_to_chirp(
    ctx: *mut ChirpCtx,
    val: &serde_json::Value,
    null_val: ChirpVal,
) -> Result<ChirpVal, String> {
    match val {
        serde_json::Value::Null => Ok(null_val),
        serde_json::Value::Bool(b) => {
            let h = ((*ctx).make_bool)(ctx, *b);
            if h == CHIRP_VAL_INVALID {
                Err("failed to construct bool".to_owned())
            } else {
                Ok(h)
            }
        }
        serde_json::Value::Number(n) => {
            let h = if let Some(i) = n.as_i64() {
                ((*ctx).make_i64)(ctx, i)
            } else if let Some(u) = n.as_u64() {
                ((*ctx).make_u64)(ctx, u)
            } else {
                return Err(format!("floating-point JSON number `{n}` is not supported"));
            };
            if h == CHIRP_VAL_INVALID {
                Err("failed to construct integer".to_owned())
            } else {
                Ok(h)
            }
        }
        serde_json::Value::String(s) => {
            let h = ((*ctx).make_string_utf8)(ctx, s.as_ptr(), s.len());
            if h == CHIRP_VAL_INVALID {
                Err("failed to construct string".to_owned())
            } else {
                Ok(h)
            }
        }
        serde_json::Value::Array(items) => {
            let mut handles = Vec::with_capacity(items.len());
            for item in items {
                handles.push(json_value_to_chirp(ctx, item, null_val)?);
            }
            let h = ((*ctx).make_seq)(ctx, handles.as_ptr(), handles.len());
            if h == CHIRP_VAL_INVALID {
                Err("failed to construct sequence".to_owned())
            } else {
                Ok(h)
            }
        }
        serde_json::Value::Object(map) => {
            let mut key_ptrs = Vec::with_capacity(map.len());
            let mut key_lens = Vec::with_capacity(map.len());
            let mut vals = Vec::with_capacity(map.len());
            for (k, v) in map {
                if !is_ordinary_chirp_ident(k) {
                    return Err(format!(
                        "JSON object key `{k}` is not a valid Chirp record label"
                    ));
                }
                let vh = json_value_to_chirp(ctx, v, null_val)?;
                key_ptrs.push(k.as_ptr());
                key_lens.push(k.len());
                vals.push(vh);
            }
            let h = ((*ctx).make_record)(
                ctx,
                key_ptrs.as_ptr(),
                key_lens.as_ptr(),
                vals.as_ptr(),
                map.len(),
            );
            if h == CHIRP_VAL_INVALID {
                Err("failed to construct record".to_owned())
            } else {
                Ok(h)
            }
        }
    }
}

unsafe extern "C" fn chirp_std_json_decode(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus {
    if argc != 2 || argv.is_null() || out.is_null() {
        set_err(ctx, "chirp_std_json_decode expects 2 arguments");
        return ChirpStatus::Error;
    }
    let args = std::slice::from_raw_parts(argv, 2);
    let Some(source) = read_string_arg(ctx, args[0]) else {
        set_err(ctx, "chirp_std_json_decode expects a UTF-8 JSON string");
        return ChirpStatus::Error;
    };
    let null_val = args[1];

    let handle = match serde_json::from_str::<serde_json::Value>(&source) {
        Ok(parsed) => match json_value_to_chirp(ctx, &parsed, null_val) {
            Ok(decoded) => make_record(ctx, &[("value", decoded)]),
            Err(msg) => make_single_string_record(ctx, "error", &msg),
        },
        Err(err) => make_single_string_record(ctx, "error", &format!("{err}")),
    };
    finish_result(ctx, out, handle, "chirp_std_json_decode")
}
