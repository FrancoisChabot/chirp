# Modular bootstrap stages

Status — Draft.

Target — v0.1.

Split [00_fundamental.chirp](../../../lib/chirp/boot/00_fundamental.chirp) into focused, lexicographically ordered bootstrap stages so that arithmetic operator protocols, canonical fixed-width integer *constraints*, and stdlib-support intrinsics each live in their own file.

## Motivation

`00_fundamental.chirp` currently spans ~365 lines and mixes four distinct concerns:

1. Core language primitives (values, *natures*, traits, shapes, computations, sets, ordering, dereference/indexing/enumeration protocols).
2. Arithmetic operator protocols (`_Add`, `_Sub`, `_Mul`, `_Div`, `_Rem`, `_Neg`) and their `int` implementations (~100 lines).
3. Canonical fixed-width integer range *constraints* (`i8`..`i64`, `u8`..`u64`).
4. Intrinsics that exist specifically to back `std/` modules (`_str_len`, `_str_slice`, and upcoming `std/sys` / `std/io` intrinsics from [std_sys.md](std_sys.md) and [std_io.md](std_io.md)).

Because [src/boot/mod.rs](../../../src/boot/mod.rs) already loads `lib/chirp/boot/*.chirp` in lexicographical order within a single shared boot frame (promoting only `pub` bindings to globals at the end), splitting these into dedicated stages requires no changes to the bootstrap loader or to user-visible semantics, while making each layer easier to read, maintain, and extend.

## Proposed layout

| Stage | Contents | Depends on |
|---|---|---|
| `00_fundamental.chirp` | Core primitives (`register`, `_same`, `_nature_of`, `int`, `char`, `string`, `bool`, `true`, `false`), trait/shape/struct/enum/signature primitives, `_any`, `_Set`, `_Callable`, `_Orderable`, `_Dereferenceable`, `_Indexable`, `_Cursor`, `_Enumerable`, `_seq`, `_seq_len`, `_seq_of`, `_range`, `_describe_range`. | Interpreter `_import` |
| `01_arithmetic.chirp` | Arithmetic operator traits (`_Add`, `_Sub`, `_Mul`, `_Div`, `_Rem`, `_Neg`), built-in `int` implementations (`math.int_*`), and `register(key="traits.*", ...)` hooks. | `00_fundamental` (`int`, `_make_trait`, `_implement`, `_pure_fn`, `_Callable`, `register`) |
| `02_integers.chirp` | Canonical fixed-width integer range *constraints* (`i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`). | `00_fundamental` (`_Orderable` for `..=`), `01_arithmetic` (`_Neg` for signed lower bounds) |
| `03_stdlib_support.chirp` | Bootstrap intrinsics present specifically to support `std/` modules (`_str_len`, `_str_slice`, plus `_sys_*` / `_io_*` from [std_sys.md](std_sys.md) and [std_io.md](std_io.md)). | `00_fundamental`–`02_integers` |
| `05_testing.chirp` | Test harness directives (`_expect*`, `_inject_stdin`). Unchanged. | `00_fundamental` |
| `99_dev_compromises.chirp` | Legacy development I/O bindings (`_print`, `_write`, `_input`). Unchanged. | `00_fundamental` |

## Semantic and implementation notes

- **No user-visible changes**: Every `let pub` binding promoted to globals remains identical in name, value, *constraint*, and `final` status. Private boot helpers (`register`, `predicates`, `int_add`, etc.) remain visible across boot stages in the shared boot frame and are discarded when the boot frame is popped after `promote_pub_to_globals()`.
- **Origin / module ownership**: Every file in `lib/chirp/boot/` is registered as `Owner::Boot` ([src/boot/mod.rs](../../../src/boot/mod.rs#L70)), so trait registration (`_implement`) and `format="__chirp_boot"` imports work identically across all stages.
- **`_seq_len` and `_seq_of` placement**: Kept in `00_fundamental.chirp` alongside `_seq` because `_seq_of` is part of the core sequence *constraint* vocabulary used directly in signatures and specs, whereas `_str_len` and `_str_slice` exist specifically to back `std/string` and move to `03_stdlib_support.chirp`.
- **Tests**: Update [tests/parser_tests.rs](../../../tests/parser_tests.rs#L32) so the boot-file parse test covers all `lib/chirp/boot/*.chirp` files automatically instead of a hardcoded list.
- **Future growth**: Future numeric *natures* (e.g., real/floating-point) or bitwise operator traits fit naturally into `01_arithmetic.chirp` (or a sibling stage) without bloating `00_fundamental.chirp`.
