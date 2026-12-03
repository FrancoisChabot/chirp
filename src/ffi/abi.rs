use std::collections::BTreeMap;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

use num_traits::ToPrimitive;

use crate::ffi::manifest::is_ordinary_chirp_ident;
use crate::model::{ChirpInt, ChirpString, CodePoint, Record, Value};

pub const CHIRP_ABI_VERSION: u32 = 1;
pub const CHIRP_VAL_INVALID: ChirpVal = 0;

pub type ChirpVal = u64;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChirpStatus {
    Ok = 0,
    NoValue = 1,
    Error = 2,
    Panic = 3,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChirpValKind {
    Invalid = 0,
    Bool = 1,
    Int = 2,
    Char = 3,
    String = 4,
    Seq = 5,
    Record = 6,
    Other = 7,
}

pub type ChirpFfiFn = unsafe extern "C" fn(
    ctx: *mut ChirpCtx,
    argc: usize,
    argv: *const ChirpVal,
    out: *mut ChirpVal,
) -> ChirpStatus;

#[repr(C)]
pub struct ChirpCtx {
    pub abi_version: u32,
    pub _reserved: u32,
    pub _host: *mut c_void,

    pub make_bool: unsafe extern "C" fn(*mut ChirpCtx, bool) -> ChirpVal,
    pub make_i64: unsafe extern "C" fn(*mut ChirpCtx, i64) -> ChirpVal,
    pub make_u64: unsafe extern "C" fn(*mut ChirpCtx, u64) -> ChirpVal,
    pub make_int_decimal: unsafe extern "C" fn(*mut ChirpCtx, *const u8, usize) -> ChirpVal,
    pub make_char: unsafe extern "C" fn(*mut ChirpCtx, u32) -> ChirpVal,
    pub make_string_utf8: unsafe extern "C" fn(*mut ChirpCtx, *const u8, usize) -> ChirpVal,
    pub make_seq: unsafe extern "C" fn(*mut ChirpCtx, *const ChirpVal, usize) -> ChirpVal,
    pub make_record: unsafe extern "C" fn(
        *mut ChirpCtx,
        *const *const u8,
        *const usize,
        *const ChirpVal,
        usize,
    ) -> ChirpVal,

    pub val_kind: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal) -> ChirpValKind,
    pub as_bool: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut bool) -> bool,
    pub as_i64: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut i64) -> bool,
    pub as_u64: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut u64) -> bool,
    pub as_int_decimal:
        unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut *const u8, *mut usize) -> bool,
    pub as_char: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut u32) -> bool,
    pub as_string_utf8:
        unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut *const u8, *mut usize) -> bool,
    pub seq_len: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut usize) -> bool,
    pub seq_get: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, usize, *mut ChirpVal) -> bool,
    pub record_has:
        unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *const u8, usize, *mut bool) -> bool,
    pub record_get:
        unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *const u8, usize, *mut ChirpVal) -> bool,
    pub record_len: unsafe extern "C" fn(*mut ChirpCtx, ChirpVal, *mut usize) -> bool,
    pub record_entry: unsafe extern "C" fn(
        *mut ChirpCtx,
        ChirpVal,
        usize,
        *mut *const u8,
        *mut usize,
        *mut ChirpVal,
    ) -> bool,

    pub set_error: unsafe extern "C" fn(*mut ChirpCtx, *const u8, usize),
}

/// Arena backing all `ChirpVal` handles and borrowed byte buffers for a single FFI call.
#[derive(Default)]
pub struct CallArena {
    values: Vec<Value>,
    buffers: Vec<Box<[u8]>>,
    pub error_message: Option<String>,
}

impl CallArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_value(&mut self, value: Value) -> ChirpVal {
        self.values.push(value);
        self.values.len() as ChirpVal
    }

    pub fn get_value(&self, handle: ChirpVal) -> Option<&Value> {
        let idx = usize::try_from(handle).ok()?.checked_sub(1)?;
        self.values.get(idx)
    }

    fn alloc_bytes(&mut self, bytes: Vec<u8>) -> (*const u8, usize) {
        let boxed = bytes.into_boxed_slice();
        let ptr = boxed.as_ptr();
        let len = boxed.len();
        self.buffers.push(boxed);
        (ptr, len)
    }

    pub fn make_ctx(&mut self) -> ChirpCtx {
        ChirpCtx {
            abi_version: CHIRP_ABI_VERSION,
            _reserved: 0,
            _host: (self as *mut CallArena).cast::<c_void>(),
            make_bool: host_make_bool,
            make_i64: host_make_i64,
            make_u64: host_make_u64,
            make_int_decimal: host_make_int_decimal,
            make_char: host_make_char,
            make_string_utf8: host_make_string_utf8,
            make_seq: host_make_seq,
            make_record: host_make_record,
            val_kind: host_val_kind,
            as_bool: host_as_bool,
            as_i64: host_as_i64,
            as_u64: host_as_u64,
            as_int_decimal: host_as_int_decimal,
            as_char: host_as_char,
            as_string_utf8: host_as_string_utf8,
            seq_len: host_seq_len,
            seq_get: host_seq_get,
            record_has: host_record_has,
            record_get: host_record_get,
            record_len: host_record_len,
            record_entry: host_record_entry,
            set_error: host_set_error,
        }
    }
}

unsafe fn arena_mut<'a>(ctx: *mut ChirpCtx) -> Option<&'a mut CallArena> {
    if ctx.is_null() {
        return None;
    }
    let host = (*ctx)._host.cast::<CallArena>();
    if host.is_null() {
        return None;
    }
    Some(&mut *host)
}

unsafe fn read_utf8_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if len == 0 {
        return Some("");
    }
    if ptr.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(ptr, len);
    std::str::from_utf8(bytes).ok()
}

unsafe extern "C" fn host_make_bool(ctx: *mut ChirpCtx, value: bool) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        arena.push_value(Value::Bool(value))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_i64(ctx: *mut ChirpCtx, value: i64) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        arena.push_value(Value::Int(ChirpInt::from_i64(value)))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_u64(ctx: *mut ChirpCtx, value: u64) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        arena.push_value(Value::Int(ChirpInt::from_u64(value)))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_int_decimal(
    ctx: *mut ChirpCtx,
    ascii_ptr: *const u8,
    len: usize,
) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        let Some(s) = read_utf8_slice(ascii_ptr, len) else {
            return CHIRP_VAL_INVALID;
        };
        let Ok(int_val) = ChirpInt::from_decimal_str(s) else {
            return CHIRP_VAL_INVALID;
        };
        arena.push_value(Value::Int(int_val))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_char(ctx: *mut ChirpCtx, code_point: u32) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        let Some(cp) = CodePoint::new(code_point) else {
            return CHIRP_VAL_INVALID;
        };
        arena.push_value(Value::Char(cp))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_string_utf8(
    ctx: *mut ChirpCtx,
    utf8_ptr: *const u8,
    len: usize,
) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        let Some(s) = read_utf8_slice(utf8_ptr, len) else {
            return CHIRP_VAL_INVALID;
        };
        arena.push_value(Value::String(ChirpString::from_str(s)))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_seq(
    ctx: *mut ChirpCtx,
    items: *const ChirpVal,
    len: usize,
) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        let handles = if len == 0 {
            &[]
        } else {
            if items.is_null() {
                return CHIRP_VAL_INVALID;
            }
            std::slice::from_raw_parts(items, len)
        };
        let mut out = Vec::with_capacity(len);
        for &h in handles {
            let Some(v) = arena.get_value(h) else {
                return CHIRP_VAL_INVALID;
            };
            out.push(v.clone());
        }
        arena.push_value(Value::Seq(Rc::from(out)))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_make_record(
    ctx: *mut ChirpCtx,
    keys: *const *const u8,
    key_lens: *const usize,
    values: *const ChirpVal,
    len: usize,
) -> ChirpVal {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return CHIRP_VAL_INVALID;
        };
        if len == 0 {
            return arena.push_value(Value::Record(Rc::new(Record::empty())));
        }
        if keys.is_null() || key_lens.is_null() || values.is_null() {
            return CHIRP_VAL_INVALID;
        }
        let key_ptrs = std::slice::from_raw_parts(keys, len);
        let lens = std::slice::from_raw_parts(key_lens, len);
        let vals = std::slice::from_raw_parts(values, len);
        let mut fields = BTreeMap::new();
        for i in 0..len {
            let Some(key) = read_utf8_slice(key_ptrs[i], lens[i]) else {
                return CHIRP_VAL_INVALID;
            };
            if !is_ordinary_chirp_ident(key) || fields.contains_key(key) {
                return CHIRP_VAL_INVALID;
            }
            let Some(val) = arena.get_value(vals[i]) else {
                return CHIRP_VAL_INVALID;
            };
            fields.insert(key.to_owned(), val.clone());
        }
        arena.push_value(Value::Record(Rc::new(Record(fields))))
    }))
    .unwrap_or(CHIRP_VAL_INVALID)
}

unsafe extern "C" fn host_val_kind(ctx: *mut ChirpCtx, val: ChirpVal) -> ChirpValKind {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return ChirpValKind::Invalid;
        };
        match arena.get_value(val) {
            None => ChirpValKind::Invalid,
            Some(Value::Bool(_)) => ChirpValKind::Bool,
            Some(Value::Int(_)) => ChirpValKind::Int,
            Some(Value::Char(_)) => ChirpValKind::Char,
            Some(Value::String(_)) => ChirpValKind::String,
            Some(Value::Seq(_)) => ChirpValKind::Seq,
            Some(Value::Record(_)) => ChirpValKind::Record,
            Some(_) => ChirpValKind::Other,
        }
    }))
    .unwrap_or(ChirpValKind::Invalid)
}

unsafe extern "C" fn host_as_bool(ctx: *mut ChirpCtx, val: ChirpVal, out: *mut bool) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Bool(b)) = arena.get_value(val) else {
            return false;
        };
        *out = *b;
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_as_i64(ctx: *mut ChirpCtx, val: ChirpVal, out: *mut i64) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Int(i)) = arena.get_value(val) else {
            return false;
        };
        let Some(v) = (match i {
            ChirpInt::Small(v) => Some(*v),
            ChirpInt::Big(b) => b.to_i64(),
        }) else {
            return false;
        };
        *out = v;
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_as_u64(ctx: *mut ChirpCtx, val: ChirpVal, out: *mut u64) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Int(i)) = arena.get_value(val) else {
            return false;
        };
        let Some(v) = (match i {
            ChirpInt::Small(v) => u64::try_from(*v).ok(),
            ChirpInt::Big(b) => b.to_u64(),
        }) else {
            return false;
        };
        *out = v;
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_as_int_decimal(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out_ptr.is_null() || out_len.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Int(i)) = arena.get_value(val) else {
            return false;
        };
        let bytes = i.to_string().into_bytes();
        let (ptr, len) = arena.alloc_bytes(bytes);
        *out_ptr = ptr;
        *out_len = len;
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_as_char(ctx: *mut ChirpCtx, val: ChirpVal, out: *mut u32) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Char(cp)) = arena.get_value(val) else {
            return false;
        };
        *out = cp.as_u32();
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_as_string_utf8(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out_ptr.is_null() || out_len.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::String(s)) = arena.get_value(val) else {
            return false;
        };
        let mut utf8 = String::with_capacity(s.len());
        for &cp in s.as_slice() {
            let Some(ch) = cp.as_char() else {
                // Unpaired surrogate cannot be encoded as valid UTF-8.
                return false;
            };
            utf8.push(ch);
        }
        let (ptr, len) = arena.alloc_bytes(utf8.into_bytes());
        *out_ptr = ptr;
        *out_len = len;
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_seq_len(ctx: *mut ChirpCtx, val: ChirpVal, out_len: *mut usize) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out_len.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Seq(items)) = arena.get_value(val) else {
            return false;
        };
        *out_len = items.len();
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_seq_get(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    index: usize,
    out: *mut ChirpVal,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let item = {
            let Some(Value::Seq(items)) = arena.get_value(val) else {
                return false;
            };
            let Some(item) = items.get(index) else {
                return false;
            };
            item.clone()
        };
        *out = arena.push_value(item);
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_record_has(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    key_ptr: *const u8,
    key_len: usize,
    out: *mut bool,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(key) = read_utf8_slice(key_ptr, key_len) else {
            return false;
        };
        let Some(Value::Record(rec)) = arena.get_value(val) else {
            return false;
        };
        *out = rec.0.contains_key(key);
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_record_get(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    key_ptr: *const u8,
    key_len: usize,
    out: *mut ChirpVal,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(key) = read_utf8_slice(key_ptr, key_len) else {
            return false;
        };
        let field_val = {
            let Some(Value::Record(rec)) = arena.get_value(val) else {
                return false;
            };
            let Some(v) = rec.0.get(key) else {
                return false;
            };
            v.clone()
        };
        *out = arena.push_value(field_val);
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_record_len(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    out_len: *mut usize,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out_len.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let Some(Value::Record(rec)) = arena.get_value(val) else {
            return false;
        };
        *out_len = rec.0.len();
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_record_entry(
    ctx: *mut ChirpCtx,
    val: ChirpVal,
    index: usize,
    out_key_ptr: *mut *const u8,
    out_key_len: *mut usize,
    out_val: *mut ChirpVal,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if out_key_ptr.is_null() || out_key_len.is_null() || out_val.is_null() {
            return false;
        }
        let Some(arena) = arena_mut(ctx) else {
            return false;
        };
        let (key_bytes, field_val) = {
            let Some(Value::Record(rec)) = arena.get_value(val) else {
                return false;
            };
            let Some((k, v)) = rec.0.iter().nth(index) else {
                return false;
            };
            (k.as_bytes().to_vec(), v.clone())
        };
        let (ptr, len) = arena.alloc_bytes(key_bytes);
        *out_key_ptr = ptr;
        *out_key_len = len;
        *out_val = arena.push_value(field_val);
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_set_error(ctx: *mut ChirpCtx, utf8_ptr: *const u8, len: usize) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(arena) = arena_mut(ctx) else {
            return;
        };
        let msg = if len == 0 {
            String::new()
        } else if utf8_ptr.is_null() {
            "<null FFI error message>".to_owned()
        } else {
            let bytes = std::slice::from_raw_parts(utf8_ptr, len);
            String::from_utf8_lossy(bytes).into_owned()
        };
        arena.error_message = Some(msg);
    }));
}
