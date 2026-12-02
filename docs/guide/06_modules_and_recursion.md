# 6. Modules, Recursion, and Errors

## Modules (`_import` and `pub`)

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
