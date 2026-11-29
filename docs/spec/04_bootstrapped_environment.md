# Chirp: Bootstrapped environment

## Bootstrap scope and registration

Trace startup from the privileged `__chirp_boot` import format through protocol registration. Cover reserved definitions, private bootstrap bindings, and public globals.

## Values, natures, and traits

Cover sameness, the empty *record* binding (`_empty_record`, `values.empty_record`), the *origin nature* (`_origin`, `natures.origin`) and origin minting (`_mint_origin`, `origins.mint`), the *label nature* (`_label`, `_nature_of(.a)`), constructive definition factories (`_make_shape`, `shapes.make`; `_make_struct`, `natures.make_struct`; `_make_enum`, `natures.make_enum`; `_make_trait`, `traits.make`, accepting an optional `origin`), nature queries, finite nature creation, and the primitives for registering implementations, excluding `(trait, nature)` pairs (`_exclude`, `traits.exclude`, `has { trait: _trait, on: _nature }`), sealing traits, and retrieving implementations.

## Membership and set queries

Expose the intrinsic *the any set* (`_any`, `sets.any`) and *set trait* (`_Set`, `traits.set`), whose built-in implementations already cover all built-in set natures, `_nature`, `_trait`, and `_any`. Cover the empty set, natures and traits as sets, and user-defined `_Set` implementations. The initial environment provides no implicit `_Set` implementation for integers, characters, strings, booleans, or enum values.

## Enumeration, order, and comparison

Cover possible-nature queries and how registering `_Orderable` (`traits.orderable`) connects ordering comparisons (`<`, `≤`, `>`, `≥`) and two-bound or one-bound ranges (`..`, `..=`, prefix `<`, `≤`, `>`, `≥`) to each implementing nature's `le` predicate (with built-in implementations for `int`, `char`, and `string`). For any *struct-definition* `S` (including recursive ones), `_natures_in_set(S)` is `{S}`. For a *recursive set* `V` resolving to `T`, `_natures_in_set(V)` may traverse positive set constructors while tracking visited *recursive sets* (contributing `{}` on an already-visited positive self-edge, and `_nature` on `~` or upon reaching an analysis bound).

### Enumeration protocol

The bootstrap exposes two nature-level traits, `_Enumerable` for sources and `_Cursor` for cursor values. Every method below is pure, uses a positional receiver named self of the implementing nature, respects sameness, and yields a value on normal completion.

| Trait | Operation | Domain and result |
| --- | --- | --- |
| `_Enumerable` | can_enumerate(self) | Every receiver. A terminating Boolean decision about this source. |
| `_Enumerable` | is_finite(self) | Every receiver. A terminating Boolean certificate that this enumeration reaches its end. |
| `_Enumerable` | start(self) | Every receiver for which can_enumerate is true. Yields a cursor implementing both _Cursor and _Dereferenceable. |
| `_Cursor` | next(self) | Every dereferenceable cursor for which can_deref is true. Yields a cursor of the same nature. |

The initial cursor represents the first position, including the end for an empty source. An end cursor has can_deref false. For a live cursor deref yields its current element and next yields the following position. Cursors are immutable values. Reading the same cursor twice in the same registry state yields the same element whenever both reads return normally.

The public queries `_is_enumerable(pos v)` and `_is_finite(pos v)` accept any value. The first tests trait implementation, then can_enumerate. The second requires the first query to succeed and then consults is_finite. A missing implementation or false guard yields false. A true finiteness certificate is an **obligation** that uninterrupted traversal, including start, tests, reads and advances, finishes normally after finitely many elements. False permits either infinite traversal or an uncertified finite traversal. The loop never needs this certificate. Positive enumerability and finiteness decisions have to survive permitted registry extensions when used as persistent facts. An absence-based negative decision follows the ordinary sealing and exclusion rules.

For a set source, the implementation has the **obligation** that yielded elements belong to the source, that no two yielded elements are the same, and that a traversal reaching its end covers the whole set in a fixed registry state. An infinite enumeration in a fixed state that keeps making progress must eventually visit each element. These requirements permit divergence in an uncertified filter test. Non-set collections may repeat elements. A traversal in an open environment may retain only facts valid across intervening registry effects. Each yielded set element must belong at the time it is bound. No set coverage claim spans a change to the source's extension.

### Built-in enumeration

| Source | Enumeration |
| --- | --- |
| Sequence or string value | Finite, in increasing index order, including duplicates. Strings yield characters. |
| Enumerated set | Each distinct entry once. For a common nature with _Orderable, use ascending order. Otherwise the order is unspecified. |
| bool, enum-definition, minted finite nature | All values once. For bool use false then true. Enum and minted order is unspecified. |
| char and character ranges | Ascending code point order, including exactly the admitted code points. |
| int | 0, 1, −1, 2, −2, and so on. |
| Integer range | From the least admitted integer upward when lower-bounded. With only an upper bound, start at the greatest admitted integer and descend. A two-bound range is finite, possibly empty. |
| Other ordered ranges | No built-in enumeration. An ordering alone supplies no successor. |
| Empty sequence shape or homogeneous sequence set over the literal empty set | A single element, the empty sequence. |

For the finite traversals in the table, the built-in implementation MUST certify finiteness. Sorting relies on the orderable implementation’s existing **obligation** to complete normally and supply a total order consistent with sameness. An observed contradiction traps in Dynamic Chirp. For int and one-sided integer ranges the query returns false.

A predicate set over an enumerable domain filters that domain in its traversal order. An intersection takes the first certified finite enumerable operand in left-to-right order and filters it against the other. It is unavailable if neither operand qualifies. Difference uses its existing intersection-with-complement expansion. A complement on its own has no built-in enumeration. A union requires two enumerable operands. Alternate pulling one element from each, starting on the left, omit already yielded values by sameness, and drain the surviving stream once the other ends. This avoids starving the right operand when the left stream is infinite and productive. Filters certify finiteness only with a finite traversal and a guaranteed normally completing test over the driving domain. Unions certify it when both operands do. Other built-in sources have no enumeration unless explicitly specified. User collections participate by registering the protocols under the [module authority rules](02_exec_model.md#registry-authority).

The built-in enumerable and cursor implementations are fixed. Select the enumerated-set order when starting traversal and retain it for that cursor, including if the body later registers an ordering.

## Dereference, indexing, and standard string iterators

Expose `_Dereferenceable` (`traits.dereferenceable`) and `_Indexable` (`traits.indexable`, with built-in implementations for `string`, `_seq`, and `_trait`), `_seq` (`natures.seq`), `_seq_len` (`seq.len`), `_seq_of` (`seq.of`), `belongs_range` over *dereference sets*, and `std/string` read-only iterators (`Iter`, `begin`, `end`, `next`, `advance`, `len`, `char_at`, `has_prefix_at`, `slice_range`, implementing `_Dereferenceable`, `_Indexable`, `_Orderable`, and `_Add`).

## Range and nature inspection

`_range` is the intrinsic *nature* shared by one- and two-bound [*range sets*](03_core_language.md#ordering-and-ranges). A *value* belongs to `_range` exactly when its intrinsic *nature* is `_range`.

`_describe_range(pos r: _range)` yields a plain *record* with exactly the fields `lower` and `upper`. An absent endpoint is the empty *record*. A present endpoint is a plain *record* with exactly the fields `value` and `inclusive`. The `value` is the original bound by *sameness*, and `inclusive` is a Boolean. At least one endpoint is present. Inspection is pure, terminating, and independent of registry extension. It performs no comparison, normalization, or test of belonging to the range. Reversed ranges retain their original bounds. An argument outside `_range` is an **error**.

| Range expression | Lower endpoint | Upper endpoint |
| --- | --- | --- |
| `a..b` | inclusive a | exclusive b |
| `a..=b` | inclusive a | inclusive b |
| `<b` | absent | exclusive b |
| `<=b` | absent | inclusive b |
| `>a` | exclusive a | absent |
| `>=a` | inclusive a | absent |

The public enum-definition `_NatureKind` has the symbols `builtin`, `structure`, `enumeration`, and `minted`. The pure, terminating query `_nature_kind(pos n: _nature)` returns the corresponding *enum-value* of `_NatureKind` for the supplied *nature*.

- A *struct-definition*, including a recursive one, yields `_NatureKind.structure`.
- An *enum-definition* yields `_NatureKind.enumeration`.
- A *nature* produced by `_mint_finite` yields `_NatureKind.minted`.
- Every other *nature* yields `_NatureKind.builtin`.

The result is independent of registry extension. Passing a *value* outside `_nature` is an **error**. The set `_struct_nature` contains exactly the *natures* for which `_nature_kind` yields `_NatureKind.structure`.

In `std/string`, `slice_range` accepts a range with an inclusive lower endpoint and an exclusive upper endpoint, both of nature `Iter`. The iterators MUST refer to the same source string by *sameness*, and the lower position MUST be at most the upper position. The result is the half-open span of characters at those positions. Equal positions yield the empty string.

## Arithmetic protocols

Cover `_Add` (`traits.add`), `_Sub` (`traits.sub`), `_Mul` (`traits.mul`), `_Div` (`traits.div`), `_Rem` (`traits.rem`), and `_Neg` (`traits.neg`), their `rhs_domain` and pure callable invariants, and the standard exact-integer implementations registered for `int` (with `rhs_domain = int \ {0}` and truncation toward zero for `_Div` and `_Rem`, and `result_space` preserving tight range bounds).

## Callables, signatures, and constructors

Expose the intrinsic *callable trait* (`_Callable`, `traits.callable`), whose built-in implementations cover `_lambda` and `_nature` constructors, alongside its parameter space, parameter defaults, result space, and invocation operations. Expose the *signature* constructors `_make_signature` (`compute.make_signature`, `has { input: _shape, result: _Set }`) and `_make_procedure_signature` (`compute.make_procedure_signature`, `has { input: _shape }`) without parameter defaults, together with the *signature nature* `_signature` (`_nature_of(fn(()))`). Expose `_panic` (`compute.panic`, `has { message: string }` with default `"explicit panic"`) as a *pure*, terminating *value producer* with empty *value-range* `{}` that raises a **panic** with the supplied message.

### Dependent signature constructor

`_make_dependent_signature(input=S, result_fn=f, order=O)` constructs a signature with input shape `S`, dependent result computation `f`, and positional order `O`, which defaults to the empty sequence. The ordinary signature shape and positional order requirements apply.

`f` MUST be a pure lambda with parameter space the same as `S` and empty defaults. The constructor stores `f` directly. It receives the exact fields of `S` by name. As with the surface form, Dynamic Chirp defers checking whether `f` produces a set until the result declaration is evaluated.

## Trait dispatcher queries

`_is_pure` and `_is_terminating` yield `false` for [*trait dispatchers*](01_data_model.md#trait-dispatchers) in every registry state.

## Predefined constraints and predicates

Identify the scalar natures, signed and unsigned integer ranges, and callable purity and termination queries exposed by the bootstrap.
