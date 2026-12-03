use std::fs::{self, OpenOptions};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ffi::abi::{ChirpCtx, ChirpFfiFn, ChirpStatus, ChirpVal, CHIRP_VAL_INVALID};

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
