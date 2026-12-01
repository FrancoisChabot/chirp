# Nested record shapes in `has` sequences

Status — Draft.

Allow a nested record shape to omit its `has` when it occupies a position in `has [...]`. A single selector can then describe a sequence and the named fields of an element. In the conformance runner, the match on `[phase, event]` would read:

```chirp
has [==Phase.header, { schema: _any }] => do {
    report.schema = event.schema;
    phase = Phase.diagnostics;
},
has [==Phase.diagnostics, { event: =="diagnostic" }] => do {
    // Handle the diagnostic.
},
```

The first selector expands to `has [==Phase.header, has { schema: _any }]`. The existing comparison set `==Phase.header` is equivalent to `{Phase.header}`. [Comparison sets](../../spec/03_core_language.md#comparison-sets)

## Syntax

In `has [...]`, each position accepts an ordinary expression or the shorthand `{ field: C, ... }`. The shorthand occupies an entire position and contains one or more `IDENT : <expression>` entries, with an optional trailing comma. Use an explicit `has { ... }` for a whole-record predicate, an empty record shape, or a record shape used as an operand in a larger expression. [Grammar](../../spec/appendix_b_grammar.bnf)

Inside a positional constraint, `{}` denotes the empty set and `{value}` denotes a singleton set. A top-level `|` after the first constraint in `{x: C | predicate}` introduces a predicate set. A bare `[ ... ]` denotes a sequence expression. Use `has [ ... ]` for a nested positional constraint, including as a field constraint in the shorthand.

```chirp
let batch = has [string, { rows: has [int, int] }];
let positive_pair = has [{x: int | x > 0}, int];
let record_pair = has [has {}, has { low: int, high: int | low <= high }];
```

## Meaning

Translate each shorthand form to the corresponding `has { ... }` expression before evaluating or analyzing it. Shape construction, sameness, and checks in Dynamic and Static Chirp follow from the expansion.

In the runner example, the candidate must be a sequence of exactly two elements. The positional constraint checks the first element against `==Phase.header` before testing the second. If the phase matches, the second element must be a record or struct-value with a `schema` field. `_any` accepts any value in that field, and the shape permits additional fields. [Sequences](../../spec/01_data_model.md#sequences-_seq), [Shapes](../../spec/01_data_model.md#shapes)
