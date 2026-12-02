# 2. Sets and Matching

## Creating Sets

<!-- prose: Enumerated sets, singleton sets `{v}`, predicate sets `{ x: D | pred }`, ranges (`..`, `..=`), and prefix comparison sets (`<`, `<=`, `>`, `>=`, `==`, `!=`). Mention that `{}` is the empty set and `_any` contains every value. -->

```chirp
let primes = {2, 3, 5, 7};
let mixed = {1, "two", true};
let evens = { x: int | x % 2 == 0 };

let pct = 0..=100;           // inclusive
let idx = 0..10;             // half-open [0, 10)
let adult = >=18;            // one-sided range
let nonzero = int ∩ !=0;     // `!=0` is `~{0}`, `==0` is `{0}`
```

## Set Algebra and Belonging

<!-- prose: `∪`, `∩`, `\`, `~`, `∈`, `∉`. Note that `A \ B` is `A ∩ (~B)`, and `==` compares representation/nature (so `{1, 2, 3} == {3, 2, 1}` is true, but `{1, 2, 3} == 1..=3` is false). -->

```chirp
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

let fizzbuzz = fizz ∩ buzz;
let either = fizz ∪ buzz;
let only_fizz = fizz \ buzz;

let a = 15 ∈ fizzbuzz;       // true
let b = 9 ∈ only_fizz;       // true
let c = 10 ∉ fizz;           // true
```

## Set-Based `match`

<!-- prose: Every arm selector is a set expression (evaluated top-to-bottom, exhaustive over subject's constraint). Explain `{v}` / `==v` for single values vs `S` for belonging to a set, and `_any` as catch-all. -->

```chirp
let small = {1, 2};

let describe(pos v): string => match (v) {
    {0}     => "zero",
    small   => "one or two",
    {small} => "the set {1, 2} itself",
    int     => "some other int",
    _any    => "something else",
};
```

```chirp
let io = _import("std/io");
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

for (v ∈ 1..=15) {
    let out = match (v) {
        fizz ∩ buzz => "fizzbuzz",
        fizz        => "fizz",
        buzz        => "buzz",
        _any        => v,
    };
    io.print(out);
}
```

---
[← Previous: Basics](01_basics.md) | [Index](README.md) | [Next: Data and Shapes →](03_data_and_shapes.md)
