# Why Chirp

## Preamble

Do not take anything in here to the exact letter. The goal of this is to contextualize Chirp.

I am also going to rebuild some familiar ideas from first principles and intentionally avoid jargon for two reasons:

- I want this to be understandable by systems-level coders without a glossary attached to it.
- I find going through every step of the logic chain helps understand WHY things work the way they do.

## The Setup

Chirp is an engineered language. So to trace back where it comes from, we need to approach this from an engineering angle: We are building something that's meant to achieve a goal, under some constraints, by following a strategy. With a lot of rigor and a bit of creativity, that should lead us to something that works.

### The goal

I like Zig's model, and I also like TypeScript's expressiveness. It's hard to imagine two languages further apart (ok, it's pretty easy... but they are still very different beasts), so fusing them together seems like a suitable act of hubris for this vanity project. 

The holy grail would be if we could get something along the lines of Rust’s borrow checker as an emergent feature of a more general correctness engine. I've always felt that it's a shame it has so much syntactical noise just to handle a very specific category of bugs.

And let's try to make this as squeaky-clean as possible. The fewer primitive building blocks and special cases, the better. This is partly because it makes the language's mental model simpler, but it also makes the compiler more robust, and I'd be lying if I tried to pretend aestheticism and personal satisfaction didn't come into it.

### The constraints

#### Constraint 1: Value representability

At the end of the day, this needs to compile down to machine code. I will be shoving `int64`s and `double`s into registers, and storing struct-equivalents in memory. As such, sooner or later, a value needs to break down to a **predictable** layout without a mandatory level of indirection (indirection is acceptable, as long as it's an opt-in).

#### Constraint 2: Polymorphism

Unions, traits, protocols, etc... are just too useful to be left on the table. This clashes against constraint 1, so it bears calling out.

#### Constraint 3: Top-to-bottom semantic consistency

In a perfect world, compile-time meta-programming should be indistinguishable from runtime code. 

This one has a lot more wiggle room for compromises. But this project is my "ship in a bottle", so if I have to relax it, it won't be for lack of trying to preserve it.

### The Strategy

Generalize the crap out of everything and mess with the model and the syntax until:
- Syntax starts breaking down
- Implementation becomes impossible
- Runtime performance is compromised
- One of the constraints is broken

I think of it as a gradient descent through the design space.

## The Journey

### The red herring

Off the get-go, Constraint 2 forces our hand:

**If we need a variable to act differently based on what happens to be stored in it (polymorphism), then it can hold values of different types.**

Taking this to the extreme would be "any variable can hold a value of any type" which is JavaScript/Python and... just... **NO**.

Walking it back a bit would be "A variable can hold some values, but not necessarily all of them", which is really just a fancy way to say that a variable has a **set** of values it's allowed to have. That's nice because it allows for anything between a single value (a const), all the way to `any` if we ever need it. 

Nevertheless, practically speaking (constraint 1), I still need to have control over the type of a variable. I must be able to say `let x: i64 = 3;` and be able to *trust* that this optimizes all the way down to registers. So... types are sets, I guess.  

Leaning into types-as-sets, we can immediately see `let x: i64 ∪ bool = foo();` as a pretty sweet syntax for declaring unions. 

Actually... if we also assume types are values (which is sort-of required for constraint 3 anyways), we get:

```chirp
let int_or_bool = i64 ∪ bool;

let x: int_or_bool = foo();
```

No need for a union keyword! That's a win, we can probably generalize that to type definitions at large:

```chirp
let Point = struct {
  x: float,
  y: float,
};

// Why the hell not?
let point_list = Vector(Point);

let v : point_list = point_list(); // Roughly
```

Nothing new under the sun here. We are in clear TypeScript land. But I do like the look and feel of it, and constraint 3 is on the right track. The compilation rules needed for this to bake down reliably to machine code will be tricky, but them's the breaks. If I want constraint 3, I'll have to reckon with that sooner or later, so there's no reason to toss this. I *like* it.

If `int_or_bool` is *just* a set by joining two types, can we just generalize and throw in arbitrary sets where a type normally fits?

```chirp
let u : {1,2,3} = 1;
let v : 0..9 = 3;
```

Looks like it! And it looks *slick*. I can already see the curly brace set literals causing grammar issues (especially if I want to support expression blocks). But this is so *good* that I have to see where it goes.

(insert part-time years of throwing spaghetti at the wall, I'll spare you the endless dead-ends).

This is a complete local minimum. 

The main problem boils down to creating a sensible type hierarchy for the various flavors of sets that can participate in variable constraints. Try as I might, I never managed to square that circle.

`let u: int = 1` needs to work, so `int` has to be a set.
`let v: _Printable = foo();` needs to work, so traits have to be sets.
`let callback : _whatever_function_signatures_are = bar();` needs to work, so function signatures have to be sets. But also their arguments need to be sets as well.

There are just too many things that need to *be* sets. And getting into the quagmire of determining what types are compatible with one-another makes it just too hard to keep constraint 3 working.

### The epiphany: Actually types are NOT sets (except when we need them to be)

You know what? This whole Type <-> Set equivalency is suspect. 

It doesn't even make practical sense. There are a myriad of situations where I'd use a set as a value instead of a type. So sets are value-like first and foremost, using them in a type-ish context is secondary. But at the same time, I still need to be able to express "the set of all ints" cleanly, and types are well suited for that. 

Let's pull on that: `{1,2,3}` is a *value*, which means it has a *type* (that type being StaticallyEnumeratedSet or something along these lines). Same goes for `0..9`, which is a *value* of *type* IntRange or whatever. So right off the bat, I have two different types whose values behave like sets, so I need these types to have a property that allows their instances to be used as sets. A sort of set-ness, defined by a function that determines if a value belongs to the set: A *Belonging Predicate* (`belongs` or `bp`). 

That's basically a trait (Rust)/interface (Java)/protocol (ObjC) etc... I know those! And they are explicitly something I'm supposed to support eventually (see Constraint #2). Nothing stops me from recursively using trait-like capabilities as part of the definition of the system itself, as long as the loop closes eventually.

So... What **if** sets weren't a *thing*, and set-ness was instead a capability that certain types provide for their instances? Then types don't have to be sets, they only need to supply `belongs`. It would also mean that sets don't have to be types either. Let's keep pulling on that thread and see what happens.

We can start laying down some rules. But first, let's ditch the word "Type" altogether. It's just making things confusing at this point. We'll use **Nature** to describe a value's intrinsic identity. And **Constraint** to describe sets of possible values that interact with the syntax. 

- Every Value has an intrinsic Nature
- Sets are values whose intrinsic Nature supplies a `belongs` method, roughly `belongs(this, v: _any) : bool`
- Variables (or whatever the fundamental building block they are made of, let's call that **bindings**) have a *current value* and *a set of values they can have*

### The wrinkle

The dicey thing this introduces is that now 1 has to be 1 no matter what. There's no more distinction between 1 as a u8 and 1 as a u64. But this *might* be a blessing in disguise. Casting has always been a minefield anyways.

But it does mean that what used to be "simple" code (more like code with hidden complexity if you ask me...) now needs to become more explicit.

```chirp
// Can't compile this statically!
let foo(v: u8) : u8 => v + 1; 

// we need to either:

// Explicitly request looping/saturating addition
let foo(v: u8) : u8 => looping_addition(range=u8, lhs=v, rhs=1);

// or rely on a really smart flow refinement process.
let foo(v: u8) : u8
  if (v < 255) { v + 1 }
  else {
    // Find an alternative
  }
```

It's not a blocker, but something to keep track of.

### Bindings

I've written enough TypeScript to know that we can generalize this even more. In TS, which values a Binding can hold when you use it doesn't depend only on how it's declared, but also *where* in the code it is used. 

So really, a Binding has:
- A set of values it can have *in general* (a fundamental constraint, `fc`)
- A set of values it can have *at this specific point in the program* (a local constraint, `lc`)
- A single value it has *right now* in a real temporal, wall-clock, sense. (a current value, `cv`)

and `cv ∈ lc` and `lc ⊆ fc`.

Flow-refinement has a clear job: "find the tightest `lc` you can that keeps both relations true at all times".

Error checking and optimization becomes "just" a matter of making smart use of `lc`.

### The payoff

From here, we can plausibly satisfy constraint #1:

```chirp
let or_zero(value: i64 ∪ bool): i64 {
    if (value ∈ i64) {
        value
    } else {
        0
    }
}
```

Could become something along the lines of:
```c
struct i64_or_bool {
  union {
    int64_t as_int;
    bool as_bool;
  };
  bool has_int;
};

int64_t or_zero(i64_or_bool value) {
  if(value.has_int) {
    return value.as_int;
  }
  else {
    return 0;
  }
}
```

Constraint #2 is also plausibly in a good place:

You can write a `fc` that guarantees the values in a binding support an API; that takes care of validation. Then, dispatching should be just a matter of looking at what's inside of `lc`. If `lc` says that only a single nature can be present: direct dispatch, otherwise a vtable is needed, but that's fine since we know for sure that all possible values support the API. 

Constraint #3 is also still plausible:

Sets are values implementing a trait, and validation goes through the trait. The trait can't just be "does this value belong to me?". That's not enough for static analysis. However, we can introduce a second method to the setness trait: `belongs_range`

> Given a set of possible values to test against, which of `{true}`, `{false}` or `{true, false}` is the set of possible values the belonging test can yield.

For example: 

```chirp
let v : 0..10 = foo();

// We can know the possible answers without calling foo() using belongs_range
let test_a = v ∈ 0..100; // (0..100).belongs_range(0..10) => {true}
let test_b = v ∈ 20..30; // (20..30).belongs_range(0..10) => {false}
let test_c = v ∈ 6..12;  // (6..12).belongs_range(0..10) => {true, false}, MUST be a runtime test.
```

The fact that `belongs_range` is expressed in terms of sets (the set of values to test against and the set of possible answers) is really encouraging. That means the trait can *really* be a garden-variety userland trait, and not some exotic compiler-only trait. 

Users should be able to create brand new "kinds" of sets. e.g. "The set of valid json strings". `{true, false}` is an easy fallback for any user set's `belongs_range()` if push comes to shove.

#### What about the borrow checker?

None of that allows us to get a borrow checker for "free". But that was always a nice to have in the first place.

## Conclusion

Putting all of that together, we end up with an architecture that looks like this:

```text
                ┌────────────────────────────────────────────────────┐
                │                     Traits                         │◄──┐
                └────────────────────────────────────────────────────┘   │
                ┌────────────────────────────────────────────────────┐   │
                │                   Computation                      │   │
                └────────────────────────────────────────────────────┘   │
                                        ...                              │
                ┌────────────────────────────────────────────────────┐   │
                │                     CORE                           │   │
                │  ┌─────────┐                        ┌─────────┐    │   │
                │  │  VALUE  │◄───────────────────────│ BINDING │    │   │
                │  └─────────┘                fc/lc/cv└─────────┘    │   │
                │   has│▲   ▲                               ▲ │ fc/lc│   │
                │      ││   │                               │ │      │   │
                │      ││   │              checking uses lc │ │      │   │
                │      ││   │ bp tests values               │ ▼      │   │
                │      ▼│is └─────────────────────────┌─────────┐    │   │
                │  ┌─────────┐                        │ SETNESS │────│───┘ is
                │  │ Nature  │-----------------------►└─────────┘    │
                │  └─────────┘ can implement                         │
                └────────────────────────────────────────────────────┘
```



That's a **lot** of circular dependencies, but I have yet to find a way to break the model (Even paradoxical code like Russel's paradox behaves predictably). This could really use a proper proof, but I'm not really a theorem kind of guy.

Computation is its own can of worms and may eventually get a similar companion reasoning file. But you should now be equipped with all of the intuition you need to go through the rest of the spec.
