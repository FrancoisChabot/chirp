# Chirp

Chirp is a set-theoretic programming language built on two ideas:

- A value's *nature* and a variable's *constraints* are two fundamentally different things. A `1` is always a value of *nature* `int`, no matter where it sits.
- Being a set is a trait, not an identity.

Chirp is also allergic to special cases. For example: constraints on variables are sets of allowable values, so *anything* that represents a set is fair game, including calling a function that returns one. A set is a set, regardless of whether it's used for checking the validity of a program or as a runtime value.

In practice, that makes Chirp both really powerful and easy to reason about. For example, since constraints don't introduce new kinds of values, a function returning either a value or an error is straightforward:

```chirp
// data could contain any value that's part of the `int` set or the `DataError` set.
let data: int ∪ DataError = get_data(from="some_file.txt");

// matching is literally just checking which set the value belongs to.
match (data) {
  >12 => process(data), // the set of numbers greater than 12
  int => process(12),   // any other number
  DataError => io.print("oh no!")
}
```

And the kicker is that Chirp is meant to (eventually, we aren't there yet) be used as a compiled systems-level language. That sample can be compiled to C-equivalent code, and the compiler gets to use basic set operations to optimize error-handling branches away when it can.

How does that make sense? The trick is that the compiler is first and foremost an interpreter. It reads and *runs* the code provided to it much like a Python interpreter. After this the environment is frozen and a subset of it can be emitted to machine code. Staging and runtime code use the same language.

## Current State

- The fundamental data model is looking good for the most part.
  - Initial manifest-driven FFI is in place (backing host stdlib modules); low-level memory, pointers and direct C support are still pending.
- The baseline syntax is pretty solid.
  - The [proposals](docs/proposals/) can give you an idea of what's next.
- The Rust reference interpreter *works* for the current spec of Dynamic Chirp (the staging environment) and is kept 1-to-1 aligned with the spec.
- The stdlib has grown from bare-bones to a usable baseline.
  - A proper API pass will happen once the language settles a bit.
- Dynamic Chirp now executes and analyzes through the CFG/SSA IR and slot-based `IrVm` (`src/ir/`), with the old AST execution walker (`src/eval/exec/`), AST semantic analyzer (`src/eval/analysis/`), and AST warning pass (`src/eval/warnings.rs`) all retired. Refinement, specialization, and snapshot-based Static Chirp verification are implemented in `src/ir/` (not yet auto-triggered on hot calls), while full Static Chirp native compilation is still ahead.
  - See [refinable_ir](docs/proposals/v0.2/refinable_ir.md) for the IR architecture and remaining migration milestones.

## Examples

Here's another example. For more, go check out the [examples](examples/) directory.

```chirp
let io = _import("std/io");

let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

// N.B. don't worry about the unicode ∈ and ∩. You can type _in and _inter and the autoformatter takes care of it.
for (v ∈ 1..=100) {
    let out = match (v) {
        fizz ∩ buzz => "fizzbuzz",
        fizz        => "fizz",
        buzz        => "buzz",
        _any        => v
    };
    io.print(out);
}
```

## Building

```bash
cargo build -r
```

## Running

Simply pass an entrypoint script to the interpreter.

```bash
./target/release/chirp examples/01_fizzbuzz.chirp
```

## Getting started

If you are still scratching your head about what the idea behind Chirp is, go check out [motivation](docs/motivation.md).

If you want to see code, go check out the [examples](examples/README.md).

If you want to learn chirp, the [guide](docs/guide/README.md) is short and to the point.

## Note for coding agents

`chirp --llm-man` will spit out the contents of docs/llm_guide.md as it was when that interpreter was compiled. It's a condensed guide to load in a context window and hit the ground running.
