# 7. Standard Library and Testing

## `std/io` and `std/sys`

```chirp
let io = _import("std/io");
let sys = _import("std/sys");

let argv = sys.args(); // arguments passed after `--`
io.write("arg count: ");
io.print(_seq_len(argv));
```

## `std/string`

```chirp
let io = _import("std/io");
let str = _import("std/string");

let csv = "ada,95\ngrace,99\n";
for (line in str.lines(csv)) {
    for (field in str.split(line, ",")) {
        io.print(field);
    }
}

let s = "hello";
let sub = str.slice_range(str.begin(s)..(str.begin(s) + 3)); // "hel"
```

## `std/optional`

`std/optional` provides a shared singleton absence value `nothing` (of minted nature `nothing_nature`) and a flat optionality helper `optional(T)` (`T ∪ {nothing}`).

```chirp
let { nothing, optional } = _import("std/optional");

let find_port(pos cfg: has { port: optional(int) }): int {
    let p = cfg.port;
    if (p != nothing) { p } else { 8080 }
}

let p1 = find_port({ port = 3000 });    // 3000
let p2 = find_port({ port = nothing }); // 8080
```

## `std/seq`

`std/seq` provides value-semantic operations on `_seq` values: queries (`non_empty`, `len`, `is_empty`, `contains`, `index_of`), element access (`first`, `last`, `get`), construction/updates (`push`, `pop`, `concat`, `flatten`, `slice`, `reverse`, `from`), and higher-order transforms (`map`, `filter`, `fold`, `any`, `all`, `find`).

```chirp
let seq = _import("std/seq");

let doubled_evens = seq.from(1..=6)
    |> seq.filter(fn(pos n: int) => n % 2 == 0)
    |> seq.map(fn(pos n: int) => n * 2); // [4, 8, 12]

let total = doubled_evens |> seq.fold(fn(pos acc: int, pos n: int) => acc + n, initial=0); // 24
```

## `std/unicode`

`std/unicode` provides Unicode character classification sets (`ascii`, `xid_start`, `xid_continue`, `whitespace`, `alphabetic`, `numeric`, `alphanumeric`, `lowercase`, `uppercase`, `control`), matching boolean predicates (`is_*`), and `char` ↔ Unicode scalar value conversions (`scalar_value`, `code_point`, `from_code_point`).

```chirp
let unicode = _import("std/unicode");

let word_start = {'_'} ∪ unicode.xid_start;
let ok = 'λ' ∈ word_start; // true
let cp = unicode.code_point('λ'); // 955
let ch = unicode.from_code_point(cp); // 'λ'
```

## Writing Tests with `chirp test`

```chirp
let io = _import("std/io");

let double(pos x: int): int => x * 2;

_expect(double(21) == 42);
io.print("ok");
_expect_stdout("ok\n");
```

---
[← Previous: Modules, Recursion, and Errors](06_modules_and_recursion.md) | [Index](README.md)
