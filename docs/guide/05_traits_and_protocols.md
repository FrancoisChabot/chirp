# 5. Traits and Protocols

## Defining and Implementing Traits

<!-- prose: A trait maps an implementing nature `Self` to an interface struct-definition. `impl T for N { ... }` registers an implementation. Traits are also sets (`v ∈ T` holds iff `_nature_of(v)` implements `T`). -->

```chirp
let Describable = trait(Self) {
    describe: fn((pos self: Self) -> string),
};

let Point = struct { x: int, y: int };

impl Describable for Point {
    describe(pos self: Point): string => "Point",
}

impl Describable for int {
    describe(pos self: int): string => "int",
}
```

## Explicit Lookup vs. Value-Dispatched Calls

<!-- prose: `T[N]` looks up `N`'s implementation struct (via `_Indexable` on `_trait`). `T.op` produces a *trait dispatcher* that dispatches on the first positional argument's nature (great with `|>`). -->

```chirp
let p = Point(x=1, y=2);

let a = Describable[Point].describe(p); // explicit nature lookup
let b = p |> Describable.describe;      // value-dispatched on `p`'s nature
let c = 42 |> Describable.describe;     // "int"
```

## Built-in Protocols (`_Set`, `_Orderable`, `_Dereferenceable`, `_Enumerable`)

<!-- prose: Highlight that being a set (`_Set`), being callable (`_Callable`), ordering (`_Orderable`), dereferencing (`_Dereferenceable` + `@S`), indexing (`_Indexable`), arithmetic (`_Add`..`_Neg`), and lazy iteration (`_Enumerable` + `_Cursor`) are all ordinary traits. -->

```chirp
let Counter = struct { limit: >=0 };
let CounterCursor = struct { i: >=0, limit: >=0 };

impl _Dereferenceable for CounterCursor {
    can_deref(pos self: CounterCursor): bool => self.i < self.limit,
    deref(pos self: CounterCursor): >=0 => self.i,
}

impl _Cursor for CounterCursor {
    next(pos self: CounterCursor): CounterCursor =>
        CounterCursor(i=self.i + 1, limit=self.limit),
}

impl _Enumerable for Counter {
    can_enumerate(pos self: Counter): bool => true,
    is_finite(pos self: Counter): bool => true,
    start(pos self: Counter): CounterCursor => CounterCursor(i=0, limit=self.limit),
}

for (n in Counter(limit=3)) {
    // yields 0, 1, 2
}
```

## Open-World Staging and `_seal_trait`

<!-- prose: Explain why `~T` cannot constrain a persistent binding while `T` is still open (a later `impl` could invalidate it), and how `_seal_trait(T)` or `_exclude(trait=T, on=N)` closes it. -->

```chirp
let Tag = trait(Self) {
    label: string,
};
impl Tag for int {
    label = "int",
}

_seal_trait(Tag);
let non_tag: ~Tag = "hello"; // valid once `Tag` is sealed
```

---
[← Previous: Functions and Control Flow](04_functions_and_control_flow.md) | [Index](README.md) | [Next: Modules, Recursion, and Errors →](06_modules_and_recursion.md)
