# 3. Data: Records, Shapes, Structs, and Enums

## Records, Updates, and Destructuring

```chirp
let user = { name = "Ada", score = 10 };
let updated = { ...user, score = 20 };

let { name, score = mut pts: >=0 } = updated;
pts += 5;

let mut state: has { count: >=0 } = { count = 0 };
state.count += 1;
```

## Open Shapes (`has`)

```chirp
let Named = has { name: string };
let NonEmptySpan = has { min: int, max: int | min < max };

let ok1 = { name = "Ada", age = 36 } ∈ Named;          // true
let ok2 = { min = 0, max = 10, step = 2 } ∈ NonEmptySpan; // true

let Pair = has [int, string];
let Tagged = has [string, { id: int }];  // shorthand for has [string, has { id: int }]
let nums: _seq_of(int) = [1, 2, 3];
let ok3 = [42, "hi"] ∈ Pair;                           // true
```

## Structs

```chirp
let Vec2 = struct {
    pos x: int = 0,
    pos y: int = 0,
};

let origin = Vec2();
let a = Vec2(3, 4);                // positional (`pos` slots)
let b = Vec2(y=10);                // named (`x` defaults to 0)
let c = Vec2(...{ x = 1, y = 2 }); // spread construction

let Range = struct {
    lo: int,
    hi: int,
    | lo <= hi
};
let r = Range(lo=1, hi=5);

// Parameterized struct factory: same origin + same components => same nature.
let Box(pos T: _nature) => struct { pos value: T };
let same_nature = (Box(int) == Box(int)); // true
```

## Enums and Label Sets

```chirp
let Color = enum { red, green, blue };
let warm = Color \ .blue;

let label(pos c: Color): string => match (c) {
    .red   => "red",
    .green => "green",
    .blue  => "blue",
};

let ok = Color.red ∈ warm; // true
```

---
[← Previous: Sets and Matching](02_sets_and_matching.md) | [Index](README.md) | [Next: Functions and Control Flow →](04_functions_and_control_flow.md)
