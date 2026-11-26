# Chirp Examples

These are non-trivial Chirp source files meant to show what the
language is intended to feel like at realistic scale.

While the interpreter is fully capable of executing Chirp code, these specific examples cannot be run yet because they rely on standard library features that have not been implemented. Treat them as syntactically correct design examples, not runnable programs.

In particular lexer.chirp contains how a chirp lexer would be written in chirp using the current state of the interpreter, and from_older_design contains the equivalent from an older iteration of chirp, in order to highlight ergonomic niceties that have been lost when building the current iteration. Once we are satisfied there is nothing left we want to inherit from it, we'll toss it.

with_proposals/ contains chirp code that WILL be valid if/when the relevant proposals are integrated, as previews.

The [proposal lexer](with_proposals/lexer.chirp) uses [comparison sets](../docs/spec/03_core_language.md#comparison-sets) to distinguish empty and overlong Unicode escapes. It uses [label sets and set-based matching](../docs/spec/proposals/label_sets_and_match.md) to recognize the end-of-file token with `item.kind ∈ .Eof`.
