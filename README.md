# Chirp

Chirp is a set-theoretic programming language built on two ideas:

- What a value *is* (its nature) and what a binding *allows* (its constraint) are separate things.
- Being a set is a trait.

Natures, ranges, shapes, traits, and predicates are all sets, and constraints are ordinary expressions that evaluate to them. There is no wall between your code and the constraints checking it.

```chirp
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

for (v ∈ 1..=100) do {
    let out = match (v) {
        : fizz ∩ buzz => "fizzbuzz",
        : fizz        => "fizz",
        : buzz        => "buzz",
        : _any        => v
    };
    _print(out);
}
```

Set algebra works anywhere a constraint does (in the prelude, `u8` is literally `0..=255`):

```chirp
let nonzero  = int \ {0};
let safe_div = (num: int, den: nonzero) => num / den;
```

Function signatures take whole-record invariants, just like predicate sets:

```chirp
let clamp = (min: int, val: int, max: int | min <= max) =>
    if (val < min) min else if (val > max) max else val;
```

Shapes are structural sets that work across plain records and unrelated structs:

```chirp
let named  = shape { name: string };
let person = struct { name: string, email: string };
let pet    = struct { name: string, species: string };

let joe   = person({ name = "Joe", email = "joe@example.com" });
let polly = pet({ name = "Polly", species = "Derpatiel" });

{ name = "Joe", age = 34 } ∈ named;  // true
joe ∈ named;                         // true

let greet = (who: named) => _print(who.name);
greet(joe);
greet(polly);
```

Curious? Start with the [quick intro](docs/guide/quick_intro.md) or browse the [specification](docs/spec/00_introduction.md).
