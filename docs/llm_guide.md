# Chirp v0.1 — LLM Reference (`chirp --llm-man`)

Condensed, by-LLMs-for-LLMs manual for **Dynamic Chirp v0.1**, baked into the `chirp` binary. Every rule below matches this interpreter version.

## 1. Mental Model (3 Rules)
1. **Nature vs. Constraint** (never say "type"): every value has one immutable intrinsic **nature** (`int`, `char`, `string`, `bool`, `_seq`, `_record`, a `struct`, an `enum`, ...). A **constraint** (`: C`) is any expression yielding a **set** (a value whose nature implements `_Set`).
2. **Values are immutable; bindings hold values.** `1` is always `1` (`int`); `u8` is literally the range `0..=255`. Closures capture outer bindings **by value**.
3. **Sets all the way down.** Natures, traits, ranges (`0..=255`, `>=0`), shapes (`has { ... }`), signatures (`(...) -> R`, `fn(P)`), label sets (`.red`), dereference sets (`@T`), and predicates (`{ x: int | x % 2 == 0 }`) are all first-class set values usable in constraints, `∈`, and `match`.

## 2. Top Gotchas (Read Before Writing Code)
- **Named args by default.** Parameters and struct slots require named calls (`f(a=1, b=2)`) unless marked `pos` (`let f(pos a: int, b: int = 0) => ...;`).
- **Match arms MUST be sets.** Never write `0 => "zero"`. Write `{0} => "zero"` or `==0 => "zero"`. Use `_any => ...` as the catch-all arm.
- **`let mut` MUST declare `: C`.** `let mut i = 0;` is a syntax error; write `let mut i: int = 0;` (or `>=0`). Same for `mut` items in destructuring.
- **Braces disambiguation:**
  - `{}` = empty **set** (for empty record use `_empty_record`).
  - `{1, 2}` = enumerated set; `{ x: int | x > 0 }` = predicate set.
  - `{ a = 1, b = 2 }` / `{ ...base, a = 3 }` = record literal / update.
  - Standalone code blocks MUST use `do { ... }` (direct `{ ... }` is only allowed as a control body on `if`/`else`/`while`/`for`/`fn`/`let f()`).
- **Semicolons:** Arrow-bodied named functions (`let f(pos x: int) => x + 1;`) and value-form `do`/`if`/`match` require trailing `;`. Control-bodied `let f(pos x: int) { x + 1 }`, `while`, `for`, `impl`, and statement-only `if`/`do`/`match` may omit `;`.
- **Loops:** `for (x in col)` traverses any `_Enumerable` (strings, sequences, custom iterators; keeps duplicates). `for (x ∈ set)` additionally requires `set ∈ _Set` and checks belonging per element.
- **No `null` / `Result` / `Option`:** Model errors and optionality with set unions (`int ∪ ParseError`, or `optional(string)` / `nothing` from `std/optional`) and narrow with `match` or `if (x ∈ ...)` / `if (x != nothing)`.
- **No `_`-prefixed definitions:** Ordinary modules may *use* `_`-prefixed names (`_any`, `_import`, `_Set`, `_seq_len`, ...) but MUST NOT define them (nor `#_` labels).
- **ASCII operator fallbacks:** `_in` (`∈`), `_notin` (`∉`), `_union` (`∪`), `_inter` (`∩`), `<=` (`≤`), `>=` (`≥`). Run `chirp fmt` to canonicalize to Unicode.

## 3. Core Syntax by Example

### Bindings, Destructuring, Path Assignment
```chirp
let x = 42;                          // immutable; constraint inferred ({42})
let pub final ANSWER: int = 42;      // module export, unshadowable locally (`pub` = module top-level, immutable)
let mut n: >=0 = 0;                  // explicit constraint required on `mut`
n += 1;                              // +=, -=, *=, /=, %=

let rec = { a = 1, b = "hi" };
let { a, b = mut msg: string } = rec; // destructure & rename (`pub` forbids `mut`)
let rec2 = { ...rec, a = 2 };        // functional record update

let mut arr: _seq_of(int) = [10, 20];
arr[0] = 99;                         // path update on mut binding (reconstructs immutably)
```

### Sets, Ranges, Operators
```chirp
let evens = { x: int | x % 2 == 0 }; // predicate set (`{ x | pred(x) }` uses domain `_any`)
let nonzero = int \ {0};             // difference (`A \ B` == `A ∩ (~B)`)
let small = 0..10;                   // half-open [0, 10); `0..=10` is closed [0, 10]
let adult = >=18;                    // one-bound ranges: `<b`, `<=b`, `>a`, `>=a`
let eq_and_neq = (==5) ∪ (!=5);      // `==b` is `{b}`, `!=b` is `~{b}`
let ok = 4 ∈ evens && 3 ∉ small;     // belonging / non-belonging
```
Precedence (tightest → loosest): postfix (`.f`, `[i]`, `(...)`) → prefix (`~`, `!`, `-`, `@`, `*`, prefix `==`/`!=`/`<`/`<=`/`>`/`>=`) → `* / %` → `+ -` → `.. ..=` → `∩` → `∪ \` → `->` (right-assoc) → `|>` → binary comparisons (`== != ∈ ∉ < <= > >=`) → `&&` → `||` → arrow lambdas / `return` / `break` / `continue`.

### Structs, Enums, Shapes
```chirp
let Color = enum { red, green, blue };
let warm = Color \ .blue;            // `.blue` is the label set matching any enum value named `blue`

let Named = has { name: string };    // open structural shape (matches records & structs)
let Pair = has [int, string];        // fixed-arity sequence shape (nested `{ k: C }` omits `has`)

let Span = struct {
    pos lo: int = 0,                 // `pos` opts slot into positional construction
    pos hi: int,
    | lo <= hi                       // optional whole-record invariant
};
let s1 = Span(1, 5);                 // positional
let s2 = Span(hi=5);                 // named (`lo` defaults to 0)
let s3 = Span(...{ lo = 2, hi = 4 }); // spread construction
// Struct/enum/trait sameness = definition-site origin + components:
// a function `let Box(pos T: _nature) => struct { pos v: T };` yields `Box(int) == Box(int)`.
```

### Functions, Lambdas, Pipes, Signatures
```chirp
let add(pos a: int, pos b: int, c: int = 0): int => a + b + c;
let inc(pos x: int, step: int = 1): int { x + step } // control body: no trailing `;`

let r1 = add(1, 2);                  // 3
let r2 = add(1, a=0);                // named `a=0` reserved; positional `1` fills `b` -> 1
let r3 = 5 |> inc(step=2) |> add(3); // `|>` prepends lhs as first positional arg -> 10
let r4 = 5 |> (fn(pos x: int) => x * 2); // parenthesize call/arrow lambda on rhs of `|>`

// Parameter spaces (`_param_space`, non-set) & signatures (`_signature`): `P -> R` and `fn(P)`
let BinaryInt = (pos left: int, pos right: int); // first-class `_param_space` (use `_strip_defaults(P)` to drop defaults)
let Cb = (pos x: u8) -> int;         // right-associative `->`; procedure signature uses `fn((pos x: int))` or `fn(BinaryInt)`
let keep(T: _nature, x | x ∈ T): T => x; // dependent result constraint (`T` references parameter)
```

### Traits, `impl`, Value-Dispatched Calls
```chirp
let Show = trait(Self) {
    fmt: (pos self: Self) -> string,
};
impl Show for int {
    fmt(pos self: int): string => "int",
}
let s_a = Show[int].fmt(42);         // explicit trait lookup (`_Indexable` on `_trait`)
let s_b = 42 |> Show.fmt;            // value-dispatched via first positional arg's nature
// Open-world negation: to bind a value to `~T`, seal `T` first via `_seal_trait(T)` (or `_exclude`).
```

### Control Flow, Early Exits, Labeled Blocks
```chirp
let sign(pos n: int): string {
    if (n < 0) { return "neg"; }
    match (n) {
        {0} => "zero",
        >0  => "pos",
    }
}

let found = do #search : int {
    for #outer (i ∈ 1..=5) {
        for (j ∈ 1..=5) {
            if (i * j == 12) { break #search (i + j); }
            if (j == 4) { continue #outer; }
        }
    }
    0
};
```
- `return [expr]` exits innermost lambda. Bare `return` is an error in result-constrained lambdas or value contexts.
- `break #lbl expr` exits a labeled `do` block with a value; loops only take bare `break [#lbl]` and `continue [#lbl]`.
- `_promise(cond)` checks `cond` at runtime (**panic** if false) and refines constraints afterward. `_panic("...")` aborts.

### Mutual Recursion (`mutual`)
```chirp
let calc = mutual {
    Add = struct { left: Expr, right: Expr },
    Expr = int ∪ Add,
    eval: (pos e: Expr) -> int = fn(pos e: Expr) => match (e) {
        int => e,
        Add => eval(e.left) + eval(e.right),
    },
};
// Access via record fields: `calc.Add(left=1, right=2)`, `calc.eval(...)`.
```

### Modules
```chirp
let io = _import("std/io");          // stdlib (`std/...`)
let util = _import("./util");        // relative to calling file (`.chirp` optional)
// Imports return a record of the module's top-level `pub` bindings (cached per canonical path).
```

## 4. Built-in Globals & Protocols (v0.1)
- **Natures & Values (`final`):** `int`, `char`, `string`, `bool`, `true`, `false`, `_any`, `_nature`, `_record`, `_empty_record`, `_shape`, `_label`, `_origin`, `_lambda`, `_param_space`, `_signature`, `_trait`, `_seq`, `_range`, `_NatureKind` (`builtin`, `structure`, `enumeration`, `minted`).
- **Integer Ranges (`final`):** `i8` (`-128..=127`), `i16`, `i32`, `i64`, `u8` (`0..=255`), `u16`, `u32`, `u64`.
- **Core Traits:** `_Set` (`belongs`, `belongs_range`), `_Callable` (`param_space`, `param_defaults`, `param_order`, `result_space`, `invoke`), `_Orderable` (`le`), `_Dereferenceable` (`can_deref`, `deref`), `_Indexable` (`can_index`, `index`), `_Cursor` (`next`), `_Enumerable` (`can_enumerate`, `is_finite`, `start`), `_Add`/`_Sub`/`_Mul`/`_Div`/`_Rem` (`rhs_domain`, op), `_Neg` (`neg`).
- **Key Functions:** `_same(pos left, pos right)`, `_nature(of=v)`, `_nature_kind(pos n)`, `_struct_nature`, `_natures_in_set`, `_is_enumerable`, `_is_finite`, `_is_pure`, `_is_terminating`, `_pure_fn`, `_describe_range`, `_seq_len(pos s)`, `_seq_of(pos C)`, `_seq_push(pos xs, pos value)`, `_seq_concat(pos left, pos right)`, `_seq_slice(pos xs, start, end)`, `_label_name(pos label)`, `_record_labels(pos record)`, `_record_has(pos record, pos label)`, `_record_get(pos record, pos label)`, `_record_with(pos record, pos label, value)`, `_shape_fields(pos shape)`, `_strip_defaults(pos p)`, `_invoke`, `_promise`, `_panic`, `_seal_trait`, `_exclude(trait, on)`, `_implements(trait, on)`, `_implementation(trait, on)`, `_interface_of`, `_mint_origin`, `_mint_finite`, `_make_shape`, `_make_struct`, `_make_enum`, `_make_trait`, `_make_signature`, `_make_procedure_signature`, `_make_dependent_signature`.

## 5. Standard Library (v0.1)
- **`std/io`**:
  - `IoError = struct { error: string }`, `ReadResult = string ∪ IoError`
  - `Output = enum { stdout, stderr }`, `stdout`, `stderr`
  - `print(pos v, to: Output = stdout)`, `write(pos v, to: Output = stdout)`
  - `read_line(): string`, `read_stdin(): string`, `read_file(pos path: string): ReadResult`
- **`std/sys`**:
  - `SysError = struct { error: string }`
  - `args(): _seq_of(string)` (script args after `--`), `program_file(): optional(string)`
  - `platform: string`, `cpu_count(default: int ∩ (>=1) = 1): int ∩ (>=1)`, `env(pos name: string): optional(string)`, `cwd(): string ∪ SysError`
  - `exit(pos code: u8 = 0): {}`
- **`std/optional`**:
  - `nothing_nature` (1-element minted nature), `nothing` (singleton absence value; not a set), `optional(pos T: _Set): _Set` (`T ∪ {nothing}`)
- **`std/seq`**:
  - `non_empty` (`{ xs: _seq | _seq_len(xs) > 0 }`), `len(pos xs)`, `is_empty(pos xs)`
  - `first(pos xs: non_empty)`, `last(pos xs: non_empty)`, `get(pos xs, pos index: u64, default = nothing)`
  - `push(pos xs, pos value)`, `pop(pos xs: non_empty)` (`{ rest, value }`), `concat(pos left, pos right)`, `flatten(pos seqs: _seq_of(_seq))`, `slice(pos xs, start: u64 = 0, end: optional(u64) = nothing)`, `reverse(pos xs)`, `from(pos source)` (finite `_Enumerable`)
  - `map(pos xs, pos f)`, `filter(pos xs, pos pred)`, `fold(pos xs, initial, pos f)`, `any(pos xs, pos pred)`, `all(pos xs, pos pred)`, `find(pos xs, pos pred, default = nothing)`, `contains(pos xs, pos value)`, `index_of(pos xs, pos value): optional(u64)`, `sort(pos xs: _seq_of(_Orderable)): _seq`, `subtract(pos left, pos right): _seq`
- **`std/string`**:
  - `len(pos src: string): u64`, `is_empty(pos src: string): bool`, `char_at(pos src: string, pos index: u64): char`, `concat(pos left: string, pos right: string): string`, `from_chars(pos chars: _seq_of(char)): string`, `display(pos value: _any): string`
  - `Iter = struct { src: string, pos: u64 = 0 | pos <= len(src) }` (implements `_Dereferenceable`, `_Indexable`, `_Orderable`, `_Add` with `u64`)
  - `begin(pos src: string): Iter`, `end(pos src: string): Iter`, `next(pos it: Iter): Iter`, `advance(pos it: Iter, count: u64): Iter`
  - `has_prefix_at(pos it: Iter, pos prefix: string): bool`, `slice_range(pos range): string` (half-open `it1..it2` on same `src`)
  - `lines(pos src: string): Lines` and `split(pos src: string, pos sep): Split` (lazy `_Enumerable`; `sep` must be non-empty)
  - `starts_with`, `ends_with`, `index_of`, `contains`, `trim_start`, `trim_end`, `trim`, `join(pos parts, sep = "")`, `repeat(pos src, pos count)`, `replace(pos src, pos from, pos to)`, `ascii_repr(pos value)`, `format(pos template, pos args = [])`
- **`std/path`**:
  - Pure lexical paths: `to_slash`, `is_absolute`, `join`, `parent`, `basename`, `extension` (`optional(string)`), `stem`, `normalize`
- **`std/fs`**:
  - `FsError = struct { error: string }`
  - `exists`, `is_file`, `is_dir`, `absolute`, `read_text`, `write_text`, `remove_file`, `create_dir_all`, `list_dir`, `walk_files(pos root, prune = {})`, `with_temp_file(pos body, prefix = "chirp_", suffix = "")`
- **`std/process`**:
  - `Output = struct { code: int, stdout: string, stderr: string }`, `TimedOut = struct { timeout: int ∩ (>=1) }`, `ProcessError = struct { error: string }`, `CaptureResult = Output ∪ TimedOut ∪ ProcessError`
  - `capture(pos argv: non_empty_argv, timeout: optional(i64 ∩ (>=1)) = nothing, cwd: optional(string) = nothing): CaptureResult`
- **`std/json`**:
  - `null` (re-export of `nothing`), `JsonError = struct { error: string }`
  - `decode(pos source: string)`, `encode(pos value: _any): string ∪ JsonError`, `get(pos obj: _record, pos key: string, default = nothing)`
- **`std/cli`**:
  - `HelpRequested = struct { text: string }`, `UsageError = struct { message: string, usage: string }`
  - `parse_argv(pos f, pos argv, program = "program", description = "", help = _empty_record, short = _empty_record)`
  - `parse(pos f, description = "", help = _empty_record, short = _empty_record): _record`, `run(pos f, ...)`
- **`std/unicode`**:
  - `scalar_value` (`(0..=55295) ∪ (57344..=1114111)`), `code_point(pos c: char): scalar_value`, `from_code_point(pos cp: scalar_value): char`
  - Predicates `(pos c: char) -> bool`: `is_xid_start`, `is_xid_continue`, `is_whitespace`, `is_alphabetic`, `is_numeric`, `is_alphanumeric`, `is_lowercase`, `is_uppercase`, `is_control`
  - Finite character sets over `char`: `ascii`, `xid_start`, `xid_continue`, `whitespace`, `alphabetic`, `numeric`, `alphanumeric`, `lowercase`, `uppercase`, `control`

## 6. Not in v0.1 (Do Not Emit)
- No floating-point / real numbers (`3.14` is invalid).
- No string interpolation / f-strings (use repeated `io.write` / `io.print`).
- No public set-comparison operators (`⊆`, `⊂`, `_coextensive`).
- No pointers, memory management, user-facing FFI, or ahead-of-time compilation (Dynamic Chirp interpreter only).
- No methods attached to structs (use standalone functions + `|>` or traits).
- No integer base prefixes (`0x10`, `0b10`) or digit separators (`1_000`).

## 7. CLI & Testing
- Run file: `chirp path/to/file.chirp [-- script_arg...]`
- Eval inline: `chirp -e 'let io = _import("std/io"); io.print(1 + 2);'`
- Format ASCII operators to Unicode: `chirp fmt <file>...` (or `--check`, `-e`, `-`)
- Run tests: `chirp test [<path>...]` (enables `_expect(cond)`, `_expect_stdout(s)`, `_expect_stderr(s)`, `_expect_exit(code)`, `_expect_warning(...)`, `_inject_stdin(s)`, `_replace_args(seq)`)
