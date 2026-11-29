# Chirp: Introduction

## Document structure

We describe Chirp in five layers, each building on the previous one. The first three describe Dynamic Chirp and the last two describe Static Chirp.

```
-------------------- \
| Compiled Runtime |  |
--------------------  | - Static Chirp
|  Static analysis |  |
-------------------- /
-------------------- \
| Bootstrapped env |  |
--------------------  |
|   Core Language  |  |  - Dynamic Chirp
--------------------  |
|  Data/exec Model |  |
-------------------- /
```

Dynamic Chirp is executed on-demand. Constraints can be checked empirically by testing whether values belong to their constraints at the moment of binding, construction, or invocation. Constraint inference and propagation are still present; static proof is simply not required ahead of execution.

- Data/exec Model: The conceptual foundations used to express Chirp itself.
- Core Language: What a Chirp interpreter is capable of doing before it starts consuming the bootstrap code.
- Bootstrapped env: How Chirp operates once the interpreter has consumed the standard bootstrap.

Dynamic Chirp can stage an environment by computing interfaces and registering trait implementations. Freezing the environment closes its trait registry for static analysis and compiled execution. A staging program may [seal an individual trait](02_exec_model.md#sealing-and-freezing) earlier.

In Static Chirp, the analyzer must establish that the program cannot lead to any **error**. For a binding initialization or reassignment, it must establish that the possible values of the assigned expression form a subset of the binding's constraint. Belonging tests that select a branch, such as a match arm, may run at runtime.

- Static Analysis: The rules governing static guarantee evaluation, constraint refinement, promises, etc.
- Compiled Runtime: How the various Chirp constructs translate into runtime behavior.

### Chapters

1. [Data model](01_data_model.md)
2. [Execution model](02_exec_model.md)
3. [Core language](03_core_language.md)
4. [Bootstrapped environment](04_bootstrapped_environment.md)
5. [Static analysis](05_static_analysis.md)
6. [Compiled runtime](06_compiled_runtime.md)

> [!Note]
> Chapters 2–6 are informational outlines of planned coverage except for the following sections and their subsections. The execution model specifies [Bindings and constraints](02_exec_model.md#bindings-and-constraints), [Invocation](02_exec_model.md#invocation), [Interface resolution](02_exec_model.md#interface-resolution), [Open trait registry and staging](02_exec_model.md#open-trait-registry-and-staging), [Registry stability of dereference sets](02_exec_model.md#registry-stability-of-dereference-sets), [Evaluating dereference and indexing](02_exec_model.md#evaluating-dereference-and-indexing), [Definition factories and origins](02_exec_model.md#definition-factories-and-origins), [Recursive groups](02_exec_model.md#recursive-groups), and [Establishing facts](02_exec_model.md#establishing-facts). The core language specifies [Declarations and scope](03_core_language.md#declarations-and-scope), [Modules and the initial environment](03_core_language.md#modules-and-the-initial-environment), [Callable entries in record literals](03_core_language.md#callable-entries-in-record-literals), [Scalar and string natures](03_core_language.md#scalar-and-string-natures), [Boolean and arithmetic operators](03_core_language.md#boolean-and-arithmetic-operators), [Enums](03_core_language.md#enums), [Belonging and non-belonging](03_core_language.md#belonging-and-non-belonging), [Predicate sets](03_core_language.md#predicate-sets), [Composed sets](03_core_language.md#composed-sets), [Label sets](03_core_language.md#label-sets), [Dereference sets](03_core_language.md#dereference-sets), [Ordering and ranges](03_core_language.md#ordering-and-ranges), [Comparison sets](03_core_language.md#comparison-sets), [Unary dereference and indexing](03_core_language.md#unary-dereference-and-indexing), [Dependent result syntax](03_core_language.md#dependent-result-syntax), [Explicit positional arguments and pipes](03_core_language.md#explicit-positional-arguments-and-pipes), [Value-dispatched trait invocation](03_core_language.md#value-dispatched-trait-invocation), [Collection and set loops](03_core_language.md#collection-and-set-loops), and [Recursive groups](03_core_language.md#recursive-groups).
> The bootstrapped environment specifies [Enumeration protocol](04_bootstrapped_environment.md#enumeration-protocol), [Built-in enumeration](04_bootstrapped_environment.md#built-in-enumeration), [Range and nature inspection](04_bootstrapped_environment.md#range-and-nature-inspection), [Dependent signature constructor](04_bootstrapped_environment.md#dependent-signature-constructor), and [Trait dispatcher queries](04_bootstrapped_environment.md#trait-dispatcher-queries). Static analysis specifies [Dependent result constraints](05_static_analysis.md#dependent-result-constraints), [Value-dispatched trait invocation](05_static_analysis.md#value-dispatched-trait-invocation), and [Collection and set loops](05_static_analysis.md#collection-and-set-loops).

### Appendices

- [Appendix A. Lexical structure](appendix_a_lexical.md)
- [Appendix B. Grammar (raw BNF)](appendix_b_grammar.bnf)

Appendix B starts at `<module>`. Quoted terminals match their literal spelling, uppercase terminals name token classes from Appendix A, and `ε` denotes the empty sequence. The lexer maps `_in` to `∈`, `_notin` to `∉`, `_union` to `∪`, `_inter` to `∩`, `<=` to `≤`, and `>=` to `≥` before parsing.

> [!Note]
> The grammar is a working draft. Where the examples leave grouping open, it proposes operator precedence, associates an `else` with the nearest eligible `if`, and extends an arrow body as far right as its delimiter allows (every conditional branch ends in `}`). Modifier combinations and trailing commas are provisional. The core language chapter governs which contexts require a value.

## Normativity

These documents are the source of truth for the language.

- Note and code blocks are informational only; everything else is normative unless stated otherwise.
- *Italicized* terms operate under their spec-defined meaning.
- **Bold** terms are reserved for bad program states and enforcement conditions (**error**, **panic**, **obligation**).
- `MUST` and `MUST NOT` denote mandatory requirements; `MAY` denotes permitted behavior.

## Errors

The spec uses the following terms to describe bad program states and enforcement conditions.

- **error**: Runtime trap in Dynamic Chirp. Failure to compile in Static Chirp.
- **panic**: Runtime trap in Dynamic Chirp. Program termination in Static Chirp.
- **obligation**: A semantic condition that a program-supplied implementation is responsible for upholding. Dynamic Chirp traps when it observes a contradiction of that condition. Static Chirp may assume the condition holds; violating it has undefined behavior in Static Chirp.

Whenever the spec states that something MUST or MUST NOT happen, violating that requirement is always implicitly an **error**.

## Paradoxical programs

Since chirp supports predicate-based sets, it's not particularly hard to code paradoxes. However, the behavior of paradoxical code actually resolves predictably.

Let's have a look at the classic Russell's paradox in chirp form, and see what happens:

```chirp
let r = {x : _Set | !(x ∈ x)};
let probe() => r ∈ r;
```

Evaluating the *value-range* of `r ∈ r` is simple. It's only obligated to be a *conservative approximation* of which subset of `{true, false}` it can yield. `{true, false}` itself is a perfectly legitimate answer to that. One that the interpreter will reach via some resource exhaustion threshold. 

Because the *value-range* is neither `{true}` or `{false}`, resolving `probe()` becomes mandatorily a runtime computation, one that just happens not to terminate in the same sense as `while (true) {}`.

## Author annotations

N.B. annotations in draft chapters are there for the author's benefit, and will all be removed by the time those chapters are finalized.
