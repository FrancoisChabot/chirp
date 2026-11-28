STATUS: Draft (amends recursion.md)

# Proposal: Naming Recursive Groups `mutual { ... }` Instead of `rec { ... }`

> [!Note]
> This proposal amends only the surface keyword in [recursion.md](recursion.md). It introduces no changes to the data model, execution model, or static analysis semantics of *recursive groups* or *recursive sets*.

## Motivation

- **Describe what the construct *is*, not what users do with it:** `rec` names the expected use case (recursion) rather than the construct itself. What the expression actually defines is a group of definitions that are mutually in scope for one another, resolved simultaneously into a *record*. `mutual` directly describes that property (following established precedent such as Agda's `mutual` blocks).
- **Reclaim `rec` as a user identifier:** `rec` is one of the most common local variable names in data-processing code (short for "record"), whereas `mutual` is an adjective (like `final`) with zero existing identifier uses across `lib/`, `examples/`, and `tests/`.
- **Clean separation from future single-item sugar:** `mutual { ... }` handles both single-entry self-reference and multi-entry co-defined groups identically; any future single-item declaration sugar (as noted in [recursion.md](recursion.md)) can keep single self-referential definitions brief while `mutual { ... }` remains the clear primitive for co-defined groups.

## Syntax and semantics

Replace `rec { entries... }` in [recursion.md](recursion.md) with `mutual { entries... }`.

Entry classification (`_struct_nature`, `_lambda`, `_Set`), two-phase knot evaluation, origin-and-capture *sameness*, scope and shadowing rules, and static proof obligations remain identical to [recursion.md](recursion.md).

```chirp
let { Add, Neg, Expr, eval } = mutual {
    Add  = struct { lhs: Expr, rhs: Expr },
    Neg  = struct { inner: Expr },
    Expr = int ∪ Add ∪ Neg,
    eval = fn(e: Expr): int => match (e) {
        int => e,
        Add => eval(e.lhs) + eval(e.rhs),
        Neg => 0 - eval(e.inner),
    },
};

let Node = mutual {
    Node = struct { value: int, next: Node ∪ {null} },
}.Node;

// `rec` remains an ordinary user identifier:
let rec = { id = 1, kind = "entry" };
```

## Lexical and grammar changes

### Lexical structure ([appendix_a_lexical.md](../appendix_a_lexical.md))

Reserve `mutual` instead of `rec` in the word tokens table:

| Role | Spellings |
| --- | --- |
| Nature, shape, lambda, signature, and mutual group forms | `struct`, `enum`, `shape`, `fn`, `sig`, `mutual` |

*(Assuming `shape`/`sig` unless [has_shape_syntax.md](has_shape_syntax.md) and [fn_signature_syntax.md](fn_signature_syntax.md) are also adopted.)* `rec` becomes an ordinary `IDENT`.

### Grammar ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Amend [recursion.md](recursion.md)'s `<rec-expression>` production to `<mutual-expression>` and add `<mutual-expression>` to `<primary>`:

```bnf
<mutual-expression> ::= "mutual" "{" <mutual-entries> <trailing-comma> "}"
<mutual-entries>    ::= <mutual-entry> | <mutual-entry> "," <mutual-entries>
<mutual-entry>      ::= IDENT <constraint> "=" <expression>
```

*(Note: `<brace-ended-expression>` from earlier grammar drafts has since been superseded by [brace_control_flow_and_fn_bodies.md](brace_control_flow_and_fn_bodies.md), so `<mutual-expression>` only needs to be added to `<primary>`.)*

## Interactions and migration

- **[recursion.md](recursion.md):** Direct keyword amendment; if both are adopted together, fold `mutual` directly into [recursion.md](recursion.md) before implementation.
- **[examples/with_proposals/lexer.chirp](../../../examples/with_proposals/lexer.chirp):** Update the preview token table entry from `rec` to `mutual` when adopting.
- **[value_updates_and_destructuring.md](value_updates_and_destructuring.md):** Record destructuring lifts co-defined groups into local scope cleanly as `let { Add, Neg, Expr, eval } = mutual { ... };`.

## Implementation testing

- Verify `mutual { ... }` constructs both single-entry and multi-entry *recursive groups* with identical runtime, *sameness*, and scoping behavior to [recursion.md](recursion.md).
- Verify `rec` is accepted as a binding, parameter, function, and field identifier.
- Verify `mutual` is rejected as an identifier.
