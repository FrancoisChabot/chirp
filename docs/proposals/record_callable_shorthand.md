STATUS: Draft

# Proposal: Callable-Slot Shorthand in Record Literals

> [!Note]
> This is a placeholder proposal recording a follow-up deferred from [Trait Definition, Implementation Syntax, and Implementation Lookup](../spec/01_data_model.md#traits).

## Problem

[trait_syntax_and_lookup.md](../spec/01_data_model.md#traits) introduces `name(params) [: R] body` shorthand for callable slots inside `impl T for N { ... }` blocks, desugaring to `name = fn(params) [: R] body`. Ordinary *record* literals (`{ ... }`) currently only accept `IDENT "=" <expression>` entries, creating an asymmetry between `impl` entries and *record* literals.

## Goals

- Allow `name(params) [: R] body` entries inside ordinary *record* literals (e.g., `{ add(a: int, b: int) => a + b }`), matching `impl` blocks symmetrically.
- Keep *record* literal evaluation order, capture semantics, and comma separation consistent with [02_exec_model.md](../spec/02_exec_model.md) and [03_core_language.md](../spec/03_core_language.md).

## Open questions

- **Grammar ambiguity:** Does allowing `IDENT <parameter-list> <opt-result-constraint> <fn-body>` inside `<fields>` introduce any lookahead or disambiguation issues with other `<braced-literal>` forms (such as `<enumerated-set>` or `<predicate-set>`)?
- **Empty and single-entry records:** Confirm that `{ f() => 1 }` and `{ f() { 1 }, }` parse unambiguously as *records* rather than *enumerated sets* or *predicate sets*, and check interaction with [brace_control_flow_and_fn_bodies.md](brace_control_flow_and_fn_bodies.md) arrow bodies.
- **Formatting:** Confirm canonical formatting rules for multi-line and single-line callable entries in *record* literals.
