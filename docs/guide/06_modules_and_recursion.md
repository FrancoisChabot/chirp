# 6. Modules, Recursion, and Errors

## Modules (`_import` and `pub`)

<!-- prose: Top-level `let pub` bindings become the module's export record (cached per canonical path). Relative paths (`"./math"`), stdlib paths (`"std/io"`), and module authority for `impl`/`_exclude`. -->

```chirp
// In math.chirp:
let secret_offset = 10;
let pub add_offset(pos x: int): int => x + secret_offset;
```

```chirp
// In main.chirp:
let io = _import("std/io");
let math = _import("./math");
io.print(math.add_offset(5));
```

## Mutually Recursive Data and Functions (`mutual`)

<!-- prose: Because constraints are eagerly evaluated expressions, mutually referential structs, unions, and recursive functions are grouped in `mutual { ... }`, which yields a record of the resolved definitions. -->

```chirp
let calc = mutual {
    Add = struct { left: Expr, right: Expr },
    Neg = struct { inner: Expr },
    Expr = int ∪ Add ∪ Neg,

    eval: fn((pos e: Expr) -> int) = fn(pos e: Expr) => match (e) {
        int => e,
        Add => eval(e.left) + eval(e.right),
        Neg => -eval(e.inner),
    },
};

let expr = calc.Add(left=10, right=calc.Neg(inner=3));
let result = calc.eval(expr); // 7
```

## Error Handling with Set Unions

<!-- prose: No special `Result`/`Option` wrapper — return a union of the success constraint and a nominal error struct, then narrow exhaustively with `match`. Diverging exits (like `sys.exit(1)` or `return`) contribute `{}` to the result constraint. -->

```chirp
let io = _import("std/io");
let sys = _import("std/sys");

let res = io.read_file("examples/data/scores.csv");
let text: string = match (res) {
    string => res,
    io.IoError => do {
        io.print(res.error, to=io.stderr);
        sys.exit(1);
    },
};
```

---
[← Previous: Traits and Protocols](05_traits_and_protocols.md) | [Index](README.md) | [Next: Standard Library and Testing →](07_stdlib_and_testing.md)
