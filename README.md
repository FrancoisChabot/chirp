# Chirp

Chirp is a set-theoretic programming language built on two ideas.

- A value has one immutable *nature*. A *constraint* is a set of values that a binding or parameter can accept, or that an expression can yield.
- Being a set is a trait.

Constraints on variables and arguments are ordinary expressions that yield sets. A function parameter can use `int`, the range `-128..=127`, or a set of values that have a `position` member of nature `vec3` and no `private` member. And since they are ordinary expressions, those are also all tests you can do in an `if()` or a `match()`.

I will now attempt to demonstrate why I think that's pretty cool.

```chirp
let colors = enum {red, green, blue};
let color_name(v: colors) => match (v) {
  .red   => "red",
  .green => "green",
  .blue  => "blue",
};
```
That might not look like much but here's the thing: There's nothing special about `.red`, `.green` or `.blue`. They aren't magic contextual things that work when you match on an enum. They are just "The set of values with that label". So you can use them as a set *anywhere*.

```chirp
let not_green = colors \ .green; 
if (get_color() ∈ not_green) { io.print("it might as well be brown"); }
```

How does that make sense in a language that is meant to be compiled? The trick is that the compiler will first and foremost be an interpreter. It reads and *runs* the code provided to it much like a Python interpreter. After this the environment is frozen and a subset of it can be emitted to machine code. Staging and runtime code use the same language.

## Current State

- The fundamental data model is looking good for the most part.
  - Messing with memory and FFI are not part of it yet.
- The baseline syntax is pretty solid.
  - The [proposals](docs/proposals/) can give you an idea of what's next.
- The Rust interpreter *works* for the current spec of Dynamic Chirp (effectively the staging environment). We'll try to keep them 1-to-1 aligned from now on.
- Absolutely 0 work has been done on performance yet beyond not being *completely* stupid while writing the proof of concept interpreter.
- The stdlib is bare-bones and is currently being gradually populated by what we need next.
  - A proper API pass will happen once the language settles a bit.
- Work on Static Chirp (the subset of Dynamic Chirp that is eligible for machine code emission) is intentionally delayed until we are happy with Dynamic Chirp.

## Examples

Here's another example. For more, go check out the [examples](examples/) directory.

```chirp
let io = _import("std/io");

let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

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

If you want to see code, go check out the [examples](docs/examples/README.md)

If you want to learn chirp, the [guide](docs/guide/README.md) is short and to the point.

## Note for coding agents

`chirp --llm-man` will give you a condensed guide to load in a context window and hit the ground running. This will always be in-sync with what how that version of the interpreter is compiled with. 