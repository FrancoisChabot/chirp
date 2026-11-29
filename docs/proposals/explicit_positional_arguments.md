STATUS: Draft

# Proposal for Explicit Positional Arguments

Chirp resolves an unnamed argument by inspecting the fields left after applying named arguments and checking which fields have defaults. As a result, adding a default can make a previously valid call ambiguous and can break belonging to a single-field signature even when every named call still works. The current rule also limits calls to one unnamed argument and prevents single-parameter APIs from requiring named calls. This proposal makes positional order an explicit, opt-in part of a callable's interface. API authors gain deliberate control over callsite self-documentation—requiring argument names where they clarify intent (e.g., `_nature(of=3)`, `advance(10, count=2)`) while opting into positional calls where the argument's role is obvious (e.g., `sqrt(16)`, `add(1, 2)`). [Current call rules](../spec/03_core_language.md#leading-unnamed-arguments-and-pipes) · [Current signature rules](../spec/01_data_model.md#signatures)

```chirp
let add(pos a: int, pos b: int): int => a + b;
let advance(pos cur: int, count: int = 1): int => cur + count;

add(1, 2);                     // a=1, b=2
add(1, a=0);                   // a=0, b=1
add(b=2, a=1);                 // a=1, b=2
10 |> advance(count=2);        // cur=10, count=2

let combine: fn((pos a: int, pos b: int) -> int) = add;
combine(1, 2);
```

## Data model

Every *callable* exposes a *positional order*, a finite ordered `_seq` of distinct `_label` values whose names are declared in its *parameter space* (e.g., `[.a, .b]`, or `[]` when only named arguments are permitted), constrained by `_seq_of(_label)` from [Unified Single-Nature Sequences](unified_sequences.md#homogeneous-sequence-sets-_seq_of). Each listed field remains available by name, whether or not it has a default. The *parameter space* is still an unordered *shape*. [Callable](../spec/01_data_model.md#callable)

### Callable trait, computations, structs, and recursive groups

The *callable trait* gains a pure operation `param_order: _pure_fn ∩ fn((pos self: Self) -> _seq_of(_label))` (with default `fn(pos self: Self) => []` on `_Callable`'s interface, so named-only custom `_Callable` implementations need not supply it). On resolution:

- Every entry in `param_order` MUST be distinct and name a declared field of `param_space` returned for the same callable; otherwise resolution is an **error**.
- The positional order of a callable MUST stay the same across permitted extensions of the trait registry (checked under strict registry stability, and evaluated in `R_entry` for signature belonging).
- Built-in *computation* and *struct-definition* implementations expose the order stored at formation. Invoking `param_order` on a *nature* that is not a *struct-definition* is an **error**.
- A *computation*'s and a *struct-definition*'s positional order participates in its sameness comparison alongside its shape and defaults (and captures/result constraint for *computations*).
- In a *recursive group* (`mutual { ... }`):
  - Phase 1 forbids inspecting `param_order` on unresolved `_lambda` or `_struct_nature` knots alongside `param_space` and `param_defaults`.
  - Phase 3 synthesizes inductive *signatures* for an inline result-constrained `_lambda` knot (with parameter fields `F`, required non-defaulted fields `F_req`, positional order `O`, and inline result constraint `R`) as follows:
    - `base_sig` has input fields `F`, positional order `O`, and result constraint `R`.
    - When defaults are present and `F` has no whole-record predicate, `req_sig` has input fields `F_req`, result constraint `R`, and positional order equal to the **longest prefix of `O` whose labels all belong to `F_req`** (stopping at the first defaulted positional field). An implementation MAY additionally intersect prefix-completion signatures `(F_req ∪ O[..i], O[..i], R)` for `1 ≤ i < |O|` to cover partial positional calls with trailing defaults. [Registry stability](../spec/02_exec_model.md#registry-stability-of-constraints) · [Struct-definitions](../spec/01_data_model.md#struct) · [Recursive groups](../spec/02_exec_model.md#evaluating-a-recursive-group)

> [!Note]
> Stopping `req_sig`'s positional order at the first defaulted positional field guarantees that the target callable always *belongs* to every synthesized *signature*. For example:
>
> ```chirp
> let group = mutual {
>     f = fn(pos x: int = 0, pos y: int): int =>
>         if (y <= 0) { x } else { f(x, y - 1) },
>     g = fn(pos x: int, pos y: int = 0): int =>
>         if (x <= 0) { y } else { g(x - 1) },
> };
> ```
>
> For `f`, `F_req = {y}` and `O = [.x, .y]`, so `req_sig` receives order `[]` (`fn((y: int) -> int)`, covering `f(y=3)` without falsely promising `f(3)`), while `base_sig` covers `f(x, y - 1)`. For `g`, `F_req = {x}` and `O = [.x, .y]`, so `req_sig` receives order `[.x]` (`fn((pos x: int) -> int)`, covering `g(x - 1)`).

### Signature belonging

A *signature* stores a positional order over its input shape under the same rules. It admits a call form when resolving that form against the signature's order yields a record with exactly the input shape's fields and the record belongs to that shape. Signatures supply no defaults.

A callable belonging to a signature MUST agree with the signature on the destination of every unnamed argument in each call form the signature admits. Non-struct *natures* and parameter-space/default compatibility checks run first (yielding `false` on mismatch without invoking `param_order`). A belonging test with an empty signature order MUST skip the callable's `param_order` lookup. For a nonempty signature order, resolve `param_order` (under strict registry stability) and check agreement structurally, independently of which argument values satisfy the input shape.

1. From the callable's positional order, remove each field that appears in the signature's input shape but is absent from the signature's positional order. Callers must already supply these fields by name.
2. The signature's positional order MUST be a prefix of the resulting callable order. Additional trailing positions therefore work when the callable also satisfies the ordinary argument completion and result requirements.

For example, a signature with input fields `a` and `b` and positional order `[a, b]` accepts that ordering and rejects `[b, a]`. It can accept `[a, b, c]` if `c` can be filled by a default. With order `[a]` over the same two fields, the signature can accept a callable ordered `[b, a]`, since every admitted positional call supplies `b` by name. An empty positional order imposes no ordering requirement.

This replaces the existing single-field default condition. Retain the ordinary requirements for completing admitted argument records and checking results. Two signatures are the same only if their positional orders are the same in addition to their input shapes and optional result constraints. Calls with unnamed arguments use the callable's own order. A signature describes the behavior its callers can rely on. [Signatures](../spec/01_data_model.md#signatures) · [Invocation](../spec/02_exec_model.md#invocation)

```chirp
let step(pos x: int = 0, amount: int = 1): int => x + amount;
let positional: fn((pos x: int) -> int) = step;
let named: fn((x: int) -> int) = step;

positional(3);                // x=3, amount=1
named(x=3);                   // x=3, amount=1
```

## Surface syntax and call resolution

Allow contextual `pos` before a parameter in a lambda, named function, or signature, and before a slot in a struct declaration. In those positions, `pos` followed by an identifier starts a marked declaration. A field can still be named `pos`, as in `let f(pos: int) => pos;`. Take the marked names in source order to form the positional order. Unmarked declarations contribute only to the shape. For example, `struct { pos value: int }` supports both `Box(42)` and `Box(value=42)` when bound to `Box`.

Call syntax allows a list of unnamed arguments followed by zero or more named arguments. Calls without unnamed arguments, including calls with a leading record spread, proceed directly to record completion without resolving `param_order`. Direct invocation takes an already formed argument and likewise skips `param_order` lookup. A call with unnamed arguments MUST NOT use a record spread. [Call grammar](../spec/appendix_b_grammar.bnf) · [Invocation](../spec/02_exec_model.md#invocation)

1. Evaluate the callee and argument expressions in source order, as today. Each argument expression runs once.
2. Verify that `callee` is a *callable* and resolve its `param_space` and `param_defaults`.
3. Check that named keys are distinct and name declared fields. Reserve those fields for their supplied values.
4. Resolve `param_order` if the call supplies unnamed arguments. In positional order, skip the reserved fields and bind the unnamed arguments to the remaining fields, in argument order. If there are more unnamed arguments than remaining positions, the call is an **error**.
5. Complete the resulting argument record using the callable's defaults and apply the existing validation and invocation rules. Defaults supply values only after argument placement, so adding a default can never redirect a supplied argument. [Record completion](../spec/02_exec_model.md#record-completion)

For a pipe, evaluate the left operand first, then the right-hand callee, then any right-hand unnamed and named argument expressions in source order, prepending the left operand's value to the right-hand call's unnamed arguments. A bare callable supplies an empty argument list. The piped value goes to the first unreserved positional field. In `1 |> add(a=0)`, the named argument reserves `a`, so the piped value goes to `b`, just as in `add(1, a=0)`. The call `1 |> add(2)` has the field mapping of `add(1, 2)`. A parenthesized call on the right, as in `1 |> (make_adder(2))`, still uses the callable yielded by that call. Pipes retain their current precedence and associativity. [Pipe operator](../spec/03_core_language.md#pipe-operator)

> [!Note]
> Skipping reserved named fields in positional order (`add(1, a=0)` → `{a=0, b=1}`) is intentional so that direct calls and pipes (`1 |> add(a=0)`) follow a single uniform placement rule and callers can pipe into non-first positional parameters by naming earlier ones.

## Static checking and constructive APIs

For a call with unnamed arguments, Static Chirp must establish a valid field mapping and satisfy the existing argument and completion checks for every possible callee. For a call through a signature, the analyzer can resolve the argument form against the signature's positional order. Belonging guarantees that each callable places those arguments in the same fields. Signature belonging can check the ordering requirement by comparing the finite label sequences.

Constructive APIs (`_make_struct`, `_make_signature`, and `_make_procedure_signature`) accept an optional `order: _seq_of(_label) = []` alongside the existing shape, defaults where applicable, and result constraint where applicable. They MUST validate that every label names a field of the shape and that labels are pairwise distinct in `order`. [Definition factories](../spec/02_exec_model.md#definition-factories-and-origins)

## Migration

The existing inferred shorthand is replaced, including for an unmarked callable with a single parameter. To preserve an unnamed call or pipe, mark the intended parameter `pos` and mark it in any signature that promises such calls. Alternatively, supply the argument by name. Review bootstrap callable metadata and public signatures alongside examples and conformance cases so their intended call forms remain available.

- Preserve `_interface_of(T)(N)` by giving the native `_interface_of` computation order `[.trait]` and its runtime-generated computation order `[.nature]`. Exercise both calls in a fresh interpreter during bootstrap. [Bootstrap call site](../../lib/chirp/boot/00_fundamental.chirp#L162) · [Runtime-generated computation](../../src/eval/call.rs#L1224)
- Bootstrap intrinsic positional orders:
  - `_import` marks `pos key` while keeping `format` named-only (preserving `_import("std/string")`).
  - Single-parameter query/assertion/IO intrinsics (`_nature_of`, `_mint_finite`, `_is_struct_nature`, `_seal_trait`, `_promise`, `_panic`, `_is_pure`, `_is_terminating`, `_natures_in_set`, `_is_enumerable`, `_is_finite`, `_seq_len`, `_seq_of`, `_str_len`, `_range_bounds`, `_print`, `_write`, `_expect`, `_expect_stdout`, `_expect_stderr`, `_expect_exit`, `_expect_test_failure`, `_expect_warning`, `_inject_stdin`) mark their sole parameter `pos`.
  - `_make_trait` marks `pos factory` while keeping `origin` named-only. Constructive factories `_make_struct`, `_make_enum`, `_make_shape`, `_make_signature`, and `_make_procedure_signature` keep all parameters named-only (`shape`/`symbols`/`fields`/`input`/`result`, plus `origin`/`order`/`defaults`/`invariant`).
  - Multi-parameter bootstrap intrinsics (`_same`, `_invoke`, `_implement`, `_exclude`, `_implements`, `_implementation`, `_str_slice`) remain named-only.
  - Standard trait protocols mark their receiver (and primary binary/index operand) `pos`—`pos self` for `_Set`, `_Callable`, `_Dereferenceable`, and `_Neg`; `pos left, pos right` for `_Orderable.le`; `pos self, pos rhs` for `_Add`..`_Rem`; and `pos self, pos index` for `_Indexable` (`can_index`, `index`)—establishing a uniform positional-receiver convention without a magic `self` identifier (aligned with [Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md)). Named calls (`self=x`, `left=a, right=b`, `rhs=y`, `index=i`) remain valid.
- In custom `_Callable` conformance coverage, mark `pos self` on custom protocol methods, exercise a named call with the default empty order, and supply `param_order` explicitly for the existing unnamed call (marking the corresponding field `pos` in the signature that promises it). [Custom callable conformance case](../../tests/conformance/boot/custom_callable_protocol.chirp)
- **Implementation note:** When updating the interpreter's internal *computation* representation to carry `param_order`, consider grouping `(input_shape, param_order, result_constraint)` into a single *signature* component on *computations* (alongside `param_defaults`), which aligns directly with [Parameter-Dependent Result Constraints](dependent_result_constraints.md#proposed-direction) and avoids refactoring `Computation` twice.

## Dependencies

- **Upstream:**
  - [Unified Single-Nature Sequences](unified_sequences.md) — supplies the `_seq` nature and `_seq_of(_label)` constraint used by `param_order` and constructive factories.
  - [Defer Public Set Comparisons](defer_public_set_comparisons.md) — recommended before migration so `_coextensive` is removed rather than migrated.
- **Downstream:**
  - [Dynamic Runtime Proofs](dynamic_runtime_proofs.md) — uses `param_order` compatibility in its signature-belonging proof floor.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — dependent `-> R` in signatures and `_make_signature` must compose with `pos` and `order`.
  - [Module Model, `_import`, and Declaration Modifiers](modules_and_declaration_modifiers.md) — `_import` follows the `pos key` / named `format` convention established here.
  - [Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md) — receiver-first dispatch and `|>` pipe integration depend on explicit `pos` placement and trait-method receiver conventions.
  - [Callable-Slot Shorthand in Record Literals](record_callable_shorthand.md) — callable record entries inherit `pos` via `<parameter-list>`.
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — `_Enumerable` trait methods and `_is_enumerable`/`_is_finite` follow the `pos` vs. named-only conventions established here.
  - [Range and Built-In Set Introspection](set_and_range_introspection.md) — any replacement intrinsics for `_range_bounds` and `_is_struct_nature` follow the `pos` convention.
