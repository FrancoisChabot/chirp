STATUS: Draft

# Named struct construction

> [!Note]
> This proposal records a surface syntax goal. The mechanism is open.
>
> When constructing a *struct-value* inline, allow the caller to supply slot values directly by name. This uses the same `name = value` notation as named arguments and removes a layer of braces at sites such as the lexer’s `Span` construction.
>
> ```chirp
> Span({ start = start.pos, end = end.pos })
> Span(start = start.pos, end = end.pos)
> ```
>
> Both forms should be valid and equivalent in Dynamic and Static Chirp, with the same evaluation behavior, slot defaults, constraint checks, and invariant checks. The record form also lets callers pass a record computed elsewhere. See [Construction](../spec/01_data_model.md#construction).
>
> The current call model gives struct constructors a single parameter named `fields`. A struct can also declare a slot named `fields`, so `S(fields = r)` could mean passing `r` as the entire construction record or supplying `r` as the value of that slot. How to resolve that overlap is open. See [Single-argument calls](../spec/03_core_language.md#single-argument-calls).
