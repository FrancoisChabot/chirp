# Chirp

I *hate* defensive programming. If you know that a pointer can be null at a point in the program, checking it is flow control. If you know the pointer can't be null, why bother checking it? And if you can't tell what values a given variable can be holding, then what are we even doing?

Chirp is my attempt at nipping this in the bud. If knowing what values a variable can be holding at a given point in the program is so important, what happens if we encode this knowledge in the program itself *as much as possible*? I'm not going to pretend that's a new idea or anything. Chirp is me taking a crack at it.

There's an aesthetic angle here, too. I think that a programming language where formal rigor and readability are two sides of the same coin would be something to behold.

So...

## What is chirp?

Chirp is a set-theoretic programming language based on two ideas:

- What a value *is* (its nature, as in `1` is an integer, `true` is a boolean, etc...) and what a binding (a variable, function argument, etc...) *allows* (its constraint) are separate things.
- Being a set is a trait (in the rust sense of the word).

These two ideas are all chirp needs to be an "everything-is-a-value" language that can (in principle at least, we aren't there yet) compile down to C-equivalent code.

And Chirp takes everything-is-a-value *very* seriously. For example, binding constraints are expressions that must return a set. But since being a set is a *trait*, one that natures, traits, ranges, shapes, enumerations, set-combining operators, etc... all implement, you get to use all of them there naturally. A function that accepts an `int` and one that accepts "any struct that has a vec3 member called position, as long as it doesn't also have a member called private" operate using the exact same syntax you'd use to implement runtime code.

How does that make sense in a language that wants to compile one day? The trick is that the compiler is first and foremost an interpreter. You can stage the runtime data structures dynamically and then freeze that environment into a static program and emit a subset of it to compiled code. All this is done in one fell swoop, using a single consistent language.

## Current State

- The fundamental data model is looking good for the functional and pseudo-functional parts of the language.
  - pseudo-functional as in local mutable variables are in, messing with memory/FFI is not.
- The baseline syntax is pretty much solid as far as directly mapping the underlying model.
- Once all the current set of proposals are integrated, we should be very close to a v0.1 syntax.
- The Rust interpreter *works* for the current spec of Dynamic Chirp. We'll try to keep them 1-to-1 aligned from now on.
- Absolutely 0 work has been done on performance yet beyond not being *completely* stupid while writing the proof of concept interpreter.
- The stdlib is currently non-existent.
- Work on Static Chirp is intentionally delayed until we are happy with Dynamic Chirp.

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
let nonzero  = int \ {0};
let safe_div(num: int, den: nonzero) => num / den;
```

Function signatures support preconditions, using the same syntax (mechanism, actually!) as predicate sets:

```chirp
let clamp(min: int, val: int, max: int | min <= max)
    if (val < min) { min } else if (val > max) { max } else { val }
```

Shapes are sets of member requirements that work across plain records and unrelated structs:

```chirp
let named  = shape { name: string };
let person = struct { name: string, email: string };
let pet    = struct { name: string, species: string };

let joe   = person(name = "Joe", email = "joe@example.com");
let polly = pet(name = "Polly", species = "Derpatiel");

{ name = "Joe", age = 34 } ∈ named;  // true
joe ∈ named;                         // true

let greet(who: named) => _print(who.name);
greet(joe);
greet(polly);

let that_thing_i_said_earlier = shape{ position: vec3 } \ shape{ private: _any };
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

Curious? Start with the [quick intro](docs/guide/quick_intro.md) or browse the [specification](docs/spec/00_introduction.md).
