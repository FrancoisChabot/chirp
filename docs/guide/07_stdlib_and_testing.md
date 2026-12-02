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
