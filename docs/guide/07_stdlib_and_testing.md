# 7. Standard Library and Testing

## `std/io` and `std/sys`

<!-- prose: Brief overview of `std/io` (`print`, `write`, `stdout`/`stderr`, `read_line`, `read_stdin`, `read_file`) and `std/sys` (`args`, `exit`). -->

```chirp
let io = _import("std/io");
let sys = _import("std/sys");

let argv = sys.args(); // arguments passed after `--`
io.write("arg count: ");
io.print(_seq_len(argv));
```

## `std/string`

<!-- prose: Brief overview of `len`, `char_at`, `Iter` (`begin`, `end`, `next`, `advance`, `has_prefix_at`, `slice_range`), and lazy `_Enumerable` splitters `lines` and `split`. -->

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

## Writing Tests with `chirp test`

<!-- prose: How `chirp test [<path>...]` enables `_expect`, `_expect_stdout`, `_expect_stderr`, `_expect_exit`, `_inject_stdin`, and `_replace_args` (and that outside `--test` mode they validate arguments and no-op). -->

```chirp
let io = _import("std/io");

let double(pos x: int): int => x * 2;

_expect(double(21) == 42);
io.print("ok");
_expect_stdout("ok\n");
```

---
[← Previous: Modules, Recursion, and Errors](06_modules_and_recursion.md) | [Index](README.md)
