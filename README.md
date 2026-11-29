# Chirp

Chirp is a set-theoretic programming language built on two ideas.

- A value has one immutable *nature*. A *constraint* is a set of values that a binding or parameter can accept, or that an expression can yield.
- Being a set is a trait.

Constraints on variables are ordinary expressions that yield sets. A function parameter can use `int`, the range `-128..=127`, or a set of values that have a `position` member of nature `vec3` and no `private` member. And since they are ordinary expressions, those are also all tests you can do in an `if()` or a `match()`.

Just like in TypeScript, while a value can satisfy any number of constraint sets, that never alters the value in any way. `let v : 0..10 ∪ bool = 3;` doesn't create a new *kind* of value, the value within is still just a 3.

How does that make sense in a language that is meant to be compiled? The trick is that the compiler will first and foremost be an interpreter. It reads and *runs* the code provided to it much like a Python interpreter. After this the environment is frozen and a subset of it can be emitted to machine code. Staging and runtime code use the same language.

## Current State

- The fundamental data model is looking good for the most part.
  - Messing with memory and FFI are not part of it yet.
- The baseline syntax is pretty solid.
  - The [proposal index](docs/proposals/README.md) tracks open proposals by release target.
- The Rust interpreter *works* for the current spec of Dynamic Chirp (effectively the staging environment). We'll try to keep them 1-to-1 aligned from now on.
- Absolutely 0 work has been done on performance yet beyond not being *completely* stupid while writing the proof of concept interpreter.
- The stdlib is currently non-existent.
- Work on Static Chirp (the subset of Dynamic Chirp that is elligible for machine code emmision) is intentionally delayed until we are happy with Dynamic Chirp.

## Examples

```chirp
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

for (v ∈ 1..=100) {
    let out = match (v) {
        fizz ∩ buzz => "fizzbuzz",
        fizz        => "fizz",
        buzz        => "buzz",
        _any        => v
    };
    _print(out);
}
```

Set algebra works anywhere a constraint does:

```chirp
let nonzero  = int ∩ !=0;   // !=0 is "the set of all values not equal to 0:
let safe_div(num: int, den: nonzero) => num / den;
```

Function signatures support preconditions, using the same syntax (mechanism, actually!) as predicate sets:

```chirp
let clamp(min: int, val: int, max: int | min <= max)
    if (val < min) { min } else if (val > max) { max } else { val }
```

Shapes are sets of member requirements that work across plain records and unrelated structs:

```chirp
let named  = has { name: string };
let person = struct { name: string, email: string };
let pet    = struct { name: string, species: string };

let joe   = person(name = "Joe", email = "joe@example.com");
let polly = pet(name = "Polly", species = "Derpatiel");

{ name = "Joe", age = 34 } ∈ named;  // true
joe ∈ named;                         // true

let greet(who: named) => _print(who.name);
greet(who=joe);
greet(who=polly);

let that_thing_i_said_earlier = has { position: vec3 } \ has { private: _any };
```

## Building & Testing

Build the Dynamic Chirp interpreter and run all Rust unit tests plus the end-to-end `.chirp` [conformance suite](tests/conformance/README.md):

```bash
cargo test
```

You can also invoke the parallel conformance runner directly against a built binary:

```bash
python3 scripts/test_conformance.py -j auto target/debug/chirp
```

Curious? Read the [motivation](docs/motivation.md), start with the [quick intro](docs/guide/quick_intro.md), or browse the [specification](docs/spec/00_introduction.md).
