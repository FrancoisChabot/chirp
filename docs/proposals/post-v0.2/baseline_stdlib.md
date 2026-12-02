# Baseline standard library sketch

Status — Draft.

A high-level layout for Chirp's baseline `std/` library, grounded in the existing [std/string](../../../lib/chirp/std/string.chirp) module and the [lexer](../../design_targets/lexer.chirp) and [conformance runner](../../design_targets/test_conformance.chirp) design targets.

## Guiding constraints

1. **No heap or memory-management abstractions**: No allocators, raw pointers, pointer ranges, `Box`, `Rc`, or `Arc`. Values in Chirp are immutable and value-semantic ([Values](../../spec/01_data_model.md#values)); storage and lifetime management remain internal to the interpreter and future compiler runtime.
2. **No long-lived mutable OS handles**: Without destructors, RAII, or reference counting, baseline OS APIs avoid open handle objects (`File`, `Child`, sockets). They expose either one-shot value-returning operations (`fs.read_text`, `process.capture`) or scoped callback operations (`fs.with_temp_file`) that clean up on exit.
3. **Sets and shapes first**: Prefer structural record shapes (`has { value: T }`, `has { error: string }`), set-union optionality (`optional(T)`), and built-in protocols (`_Orderable`, `_Enumerable`, `_Cursor`, `_Dereferenceable`, `_Indexable`) over heavy nominal wrappers.
4. **Clear purity boundary**: Pure modules (Tiers 0–1) have no host I/O and work identically during staging, in sandboxed runs, and in compiled programs. Impure host modules (Tier 2) are isolated behind explicit imports.

## Tier 0 — Pure foundations

No OS or host dependencies.

### `std/optional`
Flat set-union optionality (shipped in `std/optional`).
- `nothing`, `nothing_nature`, `optional(pos T: _Set): _Set => T ∪ {nothing}`.
- Candidate future addition: a tagged `Some` *struct* for generic containers that need nestable optionality over `_any`.

### `std/result`
Lightweight structural conventions for fallible operations (matching `fs`, `json`, and `process` in the design targets).
- Shapes: `Ok(pos T: _Set) => has { value: T }`, `Err(pos E: _Set) => has { error: E }`, `Result(pos T: _Set, pos E: _Set) => Ok(T) ∪ Err(E)`.
- Helpers: `ok(v)`, `err(e)`, `is_ok(r)`, `is_err(r)`, `unwrap_or(r, default)`, `map(r, f)`.

### `std/math`
Exact integer utilities over `int` and `_Orderable`, ready to expand once real numbers exist.
- `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `gcd`, `div_rem` (with divisor constrained to `int \ {0}`).
- Text conversion: `parse_int(pos s: string, radix: 2..=36 = 10)`, `format_int(pos n: int, radix: 2..=36 = 10)`.

### `std/iter`
Pure combinators over `_Enumerable`, `_Cursor`, and `_Dereferenceable` ([Enumeration protocol](../../spec/04_bootstrapped_environment.md#enumeration-protocol)).
- Queries and folds: `count`, `any`, `all`, `find`, `fold`, `collect` (into `_seq`).
- Adapters: `map`, `filter`, `take`, `skip`, `enumerate`, `zip`.

### `std/seq`
Value-semantic operations on `_seq` (extending bootstrap's `_seq_len` and `_seq_of`; core v0.2 proposal in [std_seq.md](../v0.2/std_seq.md)).
- Access and construction: `len`, `is_empty`, `get(xs, i, default = nothing)`, `first`, `last`, `push`, `pop`, `concat`, `flatten`, `slice`, `reverse`, `from`.
- Transforms and queries: `map`, `filter`, `fold`, `any`, `all`, `find`, `contains`, `index_of`, plus future additions `sort` (for `_Orderable` elements), `dedup`, and `subtract` (multiset difference preserving order, used by `test_conformance.chirp`).

### `std/map`
Value-semantic associative map for dynamic runtime keys (complementing `_record`, whose keys are identifier labels).
- `empty`, `len`, `contains`, `get`, `insert`, `remove`, `keys`, `values`, `entries`.
- Implements `_Indexable` and `_Enumerable`.

## Tier 1 — Text, paths, and data formats

Pure modules with no OS I/O.

### `std/string` and `std/text`
- `std/string` (existing): read-only string indexing, `Iter`, `begin`, `end`, `next`, `advance`, `len`, `char_at`, `has_prefix_at`, `slice_range`.
- `std/text`: higher-level string utilities (`contains`, `starts_with`, `ends_with`, `trim`, `trim_start`, `trim_end`, `split`, `lines`, `join`, `replace`, `format`).

### `std/unicode`
Unicode character classification and code-point helpers (motivated by [lexer.chirp](../../design_targets/lexer.chirp); v0.2 proposal in [std_unicode.md](../v0.2/std_unicode.md)).
- Predicates: `is_xid_start`, `is_xid_continue`, `is_whitespace`, `is_alphabetic`, `is_numeric`, `is_alphanumeric`, `is_lowercase`, `is_uppercase`, `is_control`.
- Pre-built character *sets* (`ascii`, `xid_start`, `xid_continue`, `whitespace`, `alphabetic`, `numeric`, `alphanumeric`, `lowercase`, `uppercase`, `control`) and scalar-value conversions (`scalar_value`, `code_point`, `from_code_point`).

### `std/path`
Pure path manipulation without touching the filesystem.
- `join`, `dirname`, `basename`, `stem`, `extension`, `normalize`, `is_absolute`, `split`, `to_slash`.

### `std/json`
JSON decoding and encoding into native Chirp values (`null` -> `std/optional.nothing`, booleans -> `bool`, numbers -> `int`/real, strings -> `string`, arrays -> `_seq`, objects -> `_record` or `std/map`).
- `decode(pos source: string)` -> `{ value = ... } | { error = string }`.
- `encode(pos value, pretty: bool = false)` -> `{ text = string } | { error = string }`.
- `get(pos obj, pos key, default = nothing)`.
- Depends on dynamic label creation (or `std/map`) for arbitrary object keys (not included in [record, shape, and label introspection](../../spec/04_bootstrapped_environment.md#values-natures-and-traits)) and on real numbers for non-integer JSON numbers.

## Tier 2 — Host and OS services

Impure modules that interact with the host environment through value-returning and scoped APIs.

### `std/io`
Already shipped in v0.1 (replacing the former temporary `_print`/`_write`/`_input` bootstrap bindings); future extensions may add formatting/stream conveniences.
- `print`, `write`, `read_line`, `read_stdin`, `read_file`.

### `std/fs`
Whole-value and scoped filesystem operations (no open file handles).
- File and directory I/O: `read_text`, `write_text`, `exists`, `is_file`, `is_dir`, `remove_file`, `create_dir_all`, `list_dir`, `walk_files(root, prune = {})`.
- Scoped temporary resources: `with_temp_file(body)` and `with_temp_dir(body)` create a unique path, invoke `body`, and remove the resource when `body` exits.

### `std/process`
Host process queries and child-process execution (no open child handles).
- Environment: `args`, `env(name)` (yielding `optional(string)`), `cwd`, `platform`, `cpu_count(default = ...)`, `exit(code)`.
- Execution: `capture(argv, cwd = ..., env = ..., timeout = ...)` -> `{ code, stdout, stderr } | { timed_out = true } | { error = string }`.

### `std/cli`
Signature-driven command-line parser (motivated by [test_conformance.chirp](../../design_targets/test_conformance.chirp) and [record, shape, and label introspection](../../spec/04_bootstrapped_environment.md#values-natures-and-traits)).
- `run(pos f: _Callable, ...)`, `parse(pos f: _Callable, ...)`, `program_file`.
- Derives positional arguments, `--flags`, defaults, and constraint-based conversions from `f`'s parameter space, positional order, and defaults.

### `std/time`
Minimal value-based time primitives (no calendar or timezone database in baseline).
- `monotonic_ns(): u64`, `now_unix_ms(): int`, `sleep_ms(pos ms: u64)`.

### `std/work` (Tier 2b — structured concurrency)
Scoped, value-in/value-out parallel execution (`map_completed(items, jobs, f)` as used in [test_conformance.chirp](../../design_targets/test_conformance.chirp)).
- Because Chirp *values* are immutable and closures capture by value, worker tasks do not require shared mutable heap state, `Arc`, or locks.
- Placed in Tier 2b because it depends on defining isolation/purity rules for cross-thread invocation and host thread scheduling.

## Explicitly out of scope for baseline

- **Heap, allocators, pointers, and reference counting**: No `std/alloc`, `std/mem`, `std/ptr`, `std/box`, `std/rc`, `std/arc`, or pointer-range (`ptr_from..=ptr_to`) APIs. These wait for Static Chirp's compiled runtime and memory model.
- **Resource handles and RAII**: No long-lived open `File`, `Child`, or stream objects requiring explicit close or drop semantics.
- **Networking, cryptography, regex, async/await, and FFI wrappers**: Post-baseline.
- **Dedicated byte buffers (`std/bytes`)**: Deferred until a compact binary *nature* is specified (byte sequences can use `_seq_of(u8)` conceptually in the meantime).

## Open questions

1. **`std/string` vs. `std/text`**: Keep `std/string` (low-level cursor/iterator layer) and `std/text` (high-level string utilities) separate as in the current design targets, or merge them into a single `std/string` module?
2. **`std/seq` vs. `std/vec`**: [std_seq.md](../v0.2/std_seq.md) proposes consolidating on `std/seq` over `_seq` and `_seq_of(T)` (retrofitting [lexer.chirp](../../design_targets/lexer.chirp) away from `std/vec` and aligning [test_conformance.chirp](../../design_targets/test_conformance.chirp) on `push` / `flatten`).
3. **Formatting vs. f-strings**: Coordinate `std/text.format` with [fstrings.md](fstrings.md) so display formatting is not duplicated across two incompatible mini-languages.
4. **JSON object representation**: Decide whether `std/json.decode` maps JSON objects to `_record` (requiring a string-to-label primitive) or to `std/map` (or offers both), since arbitrary JSON keys are not always valid Chirp identifiers.
