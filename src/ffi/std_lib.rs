use std::fs;

use crate::ffi::abi::{ChirpCtx, ChirpFfiFn, ChirpStatus, ChirpVal, CHIRP_VAL_INVALID};

/// Looks up a statically linked `libchirp_std` symbol by its C symbol name.
pub fn lookup_static_std_symbol(symbol: &str) -> Option<ChirpFfiFn> {
    match symbol {
        "chirp_std_io_read_file" => Some(chirp_std_io_read_file),
        _ => None,
    }
}

unsafe fn set_err(ctx: *mut ChirpCtx, msg: &str) {
    ((*ctx).set_error)(ctx, msg.as_ptr(), msg.len());
}

unsafe fn make_single_string_record(ctx: *mut ChirpCtx, key: &str, val: &str) -> ChirpVal {
    let str_val = ((*ctx).make_string_utf8)(ctx, val.as_ptr(), val.len());
    if str_val == CHIRP_VAL_INVALID {
        return CHIRP_VAL_INVALID;
    }
    let key_ptr = key.as_ptr();
    let key_len = key.len();
    ((*ctx).make_record)(ctx, &key_ptr, &key_len, &str_val, 1)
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
    let path_handle = *argv;
    let mut ptr: *const u8 = std::ptr::null();
    let mut len: usize = 0;
    if !((*ctx).as_string_utf8)(ctx, path_handle, &mut ptr, &mut len) {
        set_err(ctx, "chirp_std_io_read_file expects a valid UTF-8 string path");
        return ChirpStatus::Error;
    }
    let path_str = if len == 0 {
        ""
    } else {
        match std::str::from_utf8(std::slice::from_raw_parts(ptr, len)) {
            Ok(s) => s,
            Err(_) => {
                set_err(ctx, "invalid UTF-8 path buffer");
                return ChirpStatus::Error;
            }
        }
    };

    let result_handle = match fs::read_to_string(path_str) {
        Ok(contents) => make_single_string_record(ctx, "text", &contents),
        Err(err) => make_single_string_record(ctx, "error", &format!("{path_str}: {err}")),
    };

    if result_handle == CHIRP_VAL_INVALID {
        set_err(ctx, "failed to construct result record in chirp_std_io_read_file");
        return ChirpStatus::Error;
    }
    *out = result_handle;
    ChirpStatus::Ok
}
