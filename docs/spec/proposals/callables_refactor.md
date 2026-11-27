STATUS: READY TO GO

# Proposal: Callable syntax and construction

> [!Note]
> This proposal is informational as a standalone design document. Its sections use normative specification style to show how they integrate into Chapters 1–4 and Appendices A and B once adopted.

Declare a named function with `let name(params) => body;` or write a lambda expression with `fn(params) => body`. A callable signature describes the calls a caller may make and an optional result *constraint*. Write it as `sig(...)` to construct the corresponding *callable set*. Use the constructors below when the *input shape* is already available as a *value*.

```chirp
let square(x: int) => x * x;
let cb: sig() = fn() => _print("yo");
let read: sig(-> u16) = fn() => 42;
let transform: sig(x: u8 -> int) = fn(x: int) => x + 1;
```

## Sameness by origin and components

Rename [Origin/signature sameness](../01_data_model.md#originsignature-sameness) to “Sameness by origin and components.” Two values governed by this rule are the *same* if and only if their *origins* are the *same* and their corresponding components are the *same*. Each *nature* specifies which components participate in the comparison.

For example, with `let make_adder(delta: int) => fn(x: int) => x + delta;`, the closures returned by `make_adder(5)` and `make_adder(6)` both satisfy `sig(x: int -> int)`. They have the same *origin* and different captured values, so they compare unequal.

## The any set

Every *value* belongs to *the any set*. It is a particular intrinsic *value*, available to the core language before bootstrap binds any name to it. An omitted parameter *constraint* in a lambda or callable signature denotes *the any set*.

The bootstrap imports this same *value* and binds it as `_any`, replacing the current `_mint_finite(1).values[0]` construction. Making the traits bound as `_Set` and `_Callable` intrinsic is a separate proposal. Lower-layer rules use *set constraint* for a *constraint* admitting exactly the *sets*, and *callable constraint* for one admitting exactly the *callables*.

## Constructing callable sets

`00_fundamental.chirp` exposes two *callable-set* constructors and binds the *callable-set nature*:

```chirp
let pub _make_signature = _import(key="compute.make_signature", format="__chirp_boot");
let pub _make_procedure_signature = _import(key="compute.make_procedure_signature", format="__chirp_boot");
let pub final _signature = _nature_of(sig());
```

Both constructors are ordinary *pure*, terminating *value producers* whose *value-range* over any *set* of valid *arguments* is contained in `_signature`. Each declares its *parameter space* as a *shape*. In both, the field `input` is constrained to the *shape nature*. In `_make_signature`, the field `result` has a *set constraint*. The bootstrap expresses those spaces as follows.

| Constructor | *Parameter space* | Yields |
| --- | --- | --- |
| `_make_signature` | `shape { input: _shape, result: _Set }` | The *callable set* with *input shape* `input` and *result constraint* `result` |
| `_make_procedure_signature` | `shape { input: _shape }` | The *callable set* with *input shape* `input` and no *result constraint* |

Neither constructor has *parameter defaults*. The ordinary [Invocation](../02_exec_model.md#invocation) rules govern calls, so a missing, additional, or non-*belonging* argument is an **error** at the call site.

```chirp
let request = shape { x: u8 };
let observer = _make_procedure_signature(request);
let transform = _make_signature(input=request, result=int);
```

*Sameness* of the resulting *callable sets* follows [Callable sets](../01_data_model.md#callable-sets). Both constructors yield *values* of the same *nature*. Thus `_make_procedure_signature(request)` is never the *same* as `_make_signature(input=request, result=_any)`.

| Signature | Constructor | Guarantee for an admitted call |
| --- | --- | --- |
| `sig()` | `_make_procedure_signature(shape {})` | No result guarantee. The call may finish with or without a *value*. Using it in a value context requires establishing value production separately. |
| `sig(-> _any)` | `_make_signature(input=shape {}, result=_any)` | Every normal completion yields one *value*. |
| `sig(-> {})` | `_make_signature(input=shape {}, result={})` | An admitted call cannot complete normally. Every normal completion would have to yield a *value* *belonging* to the empty *set*. |

For example, `fn() => _print("yo")` *belongs* to `sig()`. Assigning it to a *binding* constrained to `sig(-> _any)` is an **error** because printing can finish without yielding a *value*. A lambda that accepts a zero-argument call and always diverges on that call *belongs* to all three *callable sets*. The *callable* protocol's `result_space` operation bounds the *values* a call can yield over given arguments. Checking an explicit result *constraint* also requires establishing value production on normal completion over the admitted calls (see [Value producers](../01_data_model.md#value-producers) and [Establishing facts](../02_exec_model.md#establishing-facts)).

## Core syntax

Add the complete words `fn` and `sig` to the word-classification table in [Appendix A](../appendix_a_lexical.md#identifiers-and-word-tokens), replacing the existing nature and shape row:

| Role | Spellings |
| --- | --- |
| Nature, shape, lambda, and signature forms | `struct`, `enum`, `shape`, `fn`, `sig` |

Identifiers such as `fname` and `signal` keep their ordinary meaning. `_make_signature`, `_make_procedure_signature`, and `_signature` are ordinary implementation-reserved bootstrap *bindings*.

In the operator table of Appendix A, replace the row for `=>` and `->`:

| Role | Tokens |
| --- | --- |
| Function body and match arm | `=>` |
| Signature result and dereference-set prefix | `->` |

In [Appendix B](../appendix_b_grammar.bnf), replace the three lambda and callable-set alternatives in `<primary>` with `<lambda-literal>` and `<signature-expression>`, and delete `<callable-params>`. `"(" <expression> ")"` then remains pure grouping with no backtracking. Rename the existing lambda parameter production `<signature>` to `<parameter-list>`. Extend `<declaration>` with the named-function alternative shown below.

```bnf
<declaration> ::= "let" <modifiers> IDENT <constraint> "=" <expression>
                | <named-function>
<named-function> ::= "let" <fn-modifiers> IDENT <parameter-list> "=>" <statement>
<fn-modifiers> ::= ε | "pub" | "final" | "pub" "final"
<lambda-literal> ::= "fn" <parameter-list> "=>" <statement>
<signature-expression> ::= "sig" "(" <signature-input> <signature-result> ")"
<signature-input> ::= ε | <required-parameters> <record-tail>
<signature-result> ::= ε | "->" <expression>
```

A declaration `let name(params) => body;` expands to `let name = fn(params) => body;` at the declaration site, carrying through any `pub` and `final` modifiers. Like other `let` declarations, it requires a terminating semicolon even when the body ends in a block. A mutable binding uses the ordinary initializer form, as in `let mut f: sig(x: int -> int) = fn(x: int) => x;`.

Both spellings follow the existing rules for lambda parameter defaults, captures, body completion, and sameness. [Lambdas, calls, and callable sets](../03_core_language.md#lambdas-calls-and-callable-sets)

A signature expression constructs its *input shape* from the listed parameters. Parameters MUST omit defaults and MAY end with a *whole-record predicate* (`| predicate`). As with `shape`, a predicate requires at least one parameter, and a trailing comma MAY follow the last parameter, as in `sig(x: int, -> int)`. `->` with no result expression is a syntax **error**.

Evaluating `sig(x: A, y: B | p -> R)` proceeds as follows:

1. Evaluate the parameter *constraints* once in declaration order in the surrounding scope. Each MUST yield a *set*. Parameter identifiers MUST be pairwise distinct. An omitted parameter *constraint* denotes *the any set* without name lookup.
2. Form the optional *whole-record predicate* under the usual *shape* capture and definition-site rules, with parameter names in scope within `p` (see [Structs, enums, and definition sites](../03_core_language.md#structs-enums-and-definition-sites)).
3. If `-> R` is present, evaluate `R` once in the surrounding scope. Parameter names are not in scope within `R`. `R` MUST yield a *set*.
4. Construct the *input shape* from these fields and predicate. Then construct the *callable set* with the built-in operations underlying `_make_signature` (when `-> R` is present) or `_make_procedure_signature` (when it is absent). Construction does not look up any *binding*, so `sig(...)` works during bootstrap before those *bindings* exist.

The *input shape* follows the usual [shape sameness rules](../01_data_model.md#shapes).

> [!Note]
> After bootstrap, `sig(x)` and `sig(x: _any)` are the *same* callable set. Both input shapes have one field named `x` constrained to *the any set*.

The arrow `->` introduces the result after a complete input list. Inside `<expression>`, `->` appears only as a prefix operator, so parameter *constraints* and predicates end cleanly before the result `->`. The prefix dereference-set spelling remains available in operand position, as in `sig(p: ->int -> int)`. The closing parenthesis makes the scope of composition visible. In `sig(x: u8 -> A ∩ B)`, the intersection constrains the result. In `sig(x: u8 -> A) ∩ P`, it constrains the *callable*.

## Interaction with other proposals

[Inline result constraints](inline_result_constraints.md) extends both function forms with an optional `: R` between the parameter list and `=>`. For example, `let square(x: int): int => x * x;` annotates the result of the named function.

With [Early exits and constrained blocks](early_exits_and_constrained_blocks.md), a constrained `do` block can yield a callback with no ambiguity between its *constraint* and its `{ ... }` body:

```chirp
do : sig() { fn() => _print("yo") }
```

In a current `match` arm, `: sig() => body` selects a *callable* that admits a zero-argument call. With [Structural label sets and set-based matching](label_sets_and_match.md#match-selectors), the arm becomes `sig() => body`. In either spelling, the arm arrow `=>` follows a closed signature expression.

## Migration

| Current spelling | Proposed spelling |
| --- | --- |
| `let inc = (x: int) => x + 1;` | `let inc(x: int) => x + 1;` |
| `(x: int) => x + 1` | `fn(x: int) => x + 1` |
| `(x: int) ->` | `sig(x: int)` |
| `() -> {}` | `sig(-> {})` |
| `(x: int) -> R` | `sig(x: int -> R)` |
| `(x: int) -> (y: int) -> R` | `sig(x: int -> sig(y: int -> R))` |

Update the lexer and parser, then migrate lambda literals and callable-set expressions throughout all Chirp code in the repository. This includes standalone sources, bootstrap code, examples, conformance fixtures, Chirp snippets embedded in other languages, and code in the README, guides, specification, and proposals.

Sweep the specification, guides, proposals, examples, implementation, and tests for every use of “signature” that names data compared for *sameness*. This includes standalone uses such as a lambda’s capture signature, identifiers, comments, and links to the renamed section. Use “components” or name the specific components, such as captured values. Preserve “signature” where it describes admitted calls.

Runtime `Display` of a *callable set* renders the contents of its *input shape* using the same formatting as the body of a `shape { ... }` display. Enclose those contents in `sig(...)`, appending `-> R` inside the parentheses when a *result constraint* is present.

Replace the minted `_any` in the bootstrap and make the core-language test prelude bind `_any` to the same intrinsic used for omitted constraints. Cover both pre-bootstrap omission and post-bootstrap sameness with an explicit `_any` constraint.

Seed `_make_signature`, `_make_procedure_signature`, and `_signature` in both `00_fundamental.chirp` and the core-language test prelude, so Layer 3 and Layer 4 tests exercise `sig(...)` and both constructors.
