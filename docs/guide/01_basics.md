(N.B. This guide is for the v0.1 post-proposal state of the language)

# 1. Basics: Values, Natures, and Constraints

## Hello, Chirp

If you save the following into a file (`hello.chirp`) and run it with `chirp hello.chirp`:

```chirp
let io = _import("std/io");

io.print("Hello, Chirp!");
```

It will print "Hello, Chirp!" to stdout.

Observe that:

- `let` creates a binding that stores a value for later.
- The `_` in `_import` simply means that the identifier is reserved for Chirp itself. You can use them, just not define them.
- `_import()` is a function that takes a string and returns a value containing the module's exports. 
- We could also have called `io.print(v="Hello, Chirp!");`, being very explicit about which argument we are passing.

## Values, Natures, Constraints

Programming in Chirp is all about juggling 3 things: *Values*, *Natures*, and *Constraints*. You may have noticed the conspicuous absence of *Types* in that list. That's because the notion has been split in twain between *Natures* and *Constraints*.

- A *Nature* is a value's intrinsic kind. Every value has one.
- A *Constraint* is a *set* of values that can be present at a point in the program. 

But the kicker here is that *Constraints* are also values. Which values qualify is a topic for later. For now, keep in mind that:

*Natures* are a kind of set (the set of values of that nature), so we can use them as constraints. But don't get tunnel-vision here. *Natures* can be constraints because they are a kind of set, but they are far from the only kind of set there is.

```chirp
// _nature(of=v) gives you v's nature.
let nature_of_one = _nature(of=1);
nature_of_one == int;  // true!

// int is a nature, so it can be used as a constraint
let calculate(v: int) : int => v + v;
let value: int = calculate(v=12);

// u8 is just a set, not a separate "type" 
let other_value: u8 = 24; 

value == other_value; // true
_nature(of=value) == _nature(of=other_value); // true, both are int

// {1, 2, 3} is also a set, so it can also be a constraint.
let limited_value : {1, 2, 3} = calculate(v=5); // Error!
```

### Scalar Natures

Currently, Chirp provides the following basic scalar natures.

| Nature | What | Examples |
| --- | --- | --- |
| `int` | Integers | `12` |
| `char` | Unicode values | `'F'` |
| `string` | Character strings | `"Hullo"` |
| `bool` | A boolean | `true`, `false` |


## Bindings and Mutability

We've seen a few `let` bindings so far, so let's properly go over how they work:

The most basic form: `let v = ...` creates an immutable binding in its scope.

You can add a constraint to it: `let v : constraint = ...`.
- `constraint` can be any set of values. 
- `v` is guaranteed to only ever contain values that belong to that set.

If you mark a binding as "final": `let final v = ...`, then any scope that can see it cannot redefine it.

If you mark a binding as `mut`, then it's possible to change the value it refers to. However, you *must* give it a constraint. `let mut i = 0;` is not allowed.

```chirp
let x = 10;
x = 14;                      // Error! x is not mutable
let final PI_APPROX = 3;

if (x > 0) {
    let x = 12;              // No problem
    let PI_APPROX = 4;       // Error! PI_APPROX is final 
}

let mut total: ≥0 = 0;
total += 5;
total *= 2;                  // 10
total = -12;                 // Error! -12 ∉ >=0

```

## Unicode Operators and ASCII Fallbacks

Don't be afraid of the pretty unicode operators like `∈`. You can use the following fallbacks. When you format code using the `chirp fmt` command, the named ones will be automatically converted. 

| Unicode | ASCII fallback | Meaning |
| --- | --- | --- |
| `∈` | `_in` | belongs to |
| `∉` | `_notin` | does not belong to |
| `∪` | `_union` | set union |
| `∩` | `_inter` | set intersection |
| `≤` | `<=` | less than or equal |
| `≥` | `>=` | greater than or equal |

---
[Index](README.md) | [Next: Sets and Matching →](02_sets_and_matching.md)
