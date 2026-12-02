# 4. Functions and Control Flow

## Functions, Named Arguments, `pos`, and Pipes

```chirp
let add(pos a: int, pos b: int, c: int = 0): int => a + b + c;
let inc(pos x: int, step: int = 1): int { x + step }

let r1 = add(a=1, b=2);             // named
let r2 = add(1, 2);                 // positional
let r3 = add(1, a=0);               // `a=0` reserved; positional `1` fills `b`
let r4 = 5 |> inc(step=2) |> add(3); // 10

let make_adder(pos d: int) => fn(pos x: int) => x + d;
let add5 = make_adder(5);
let r5 = 10 |> add5;                // 15
```

## Signatures and Dependent Results

```chirp
let UnaryInt = fn((pos x: u8) -> int);
let widen(pos x: int): int => x + 1;
let cb: UnaryInt = widen;           // u8 ⊆ int

let safe_div(num: int, den: int \ {0}): int => num / den;
let clamp(lo: int, val: int, hi: int | lo <= hi): int {
    if (val < lo) { lo } else if (val > hi) { hi } else { val }
}

// Dependent result constraint:
let keep(T: _nature, x | x ∈ T): T => x;
let two: int = keep(T=int, x=2);
```

## Blocks (`do`), `if`, Loops, and Early Exits

```chirp
let value = do {
    let a = 10;
    a + 5
};

let classify(pos n: int): string {
    if (n < 0) { return "neg"; }
    if (n == 0) { "zero" } else { "pos" }
}

let first_pair = do #done : int {
    for #outer (i ∈ 1..=5) {
        for (j ∈ 1..=5) {
            if (i * j == 12) { break #done (i + j); }
            if (j == 4) { continue #outer; }
        }
    }
    0
};
```

## Flow Refinement and `_promise`

```chirp
let or_zero(pos v: int ∪ bool): int {
    if (v ∈ int) { v } else { 0 }
}

let ensure_byte(pos n: int): u8 {
    _promise(n ∈ u8);
    n
}
```

---
[← Previous: Data and Shapes](03_data_and_shapes.md) | [Index](README.md) | [Next: Traits and Protocols →](05_traits_and_protocols.md)
