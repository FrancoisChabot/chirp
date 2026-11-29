# Chirp: Bootstrapped environment

## Bootstrap scope and registration

Trace startup from the privileged `__chirp_boot` import format through protocol registration. Cover reserved definitions, private bootstrap bindings, and public globals.

## Values, natures, and traits

Cover sameness, the empty *record* binding (`_empty_record`, `values.empty_record`), the *origin nature* (`_origin`, `natures.origin`) and origin minting (`_mint_origin`, `origins.mint`), the *label nature* (`_label`, `_nature_of(.a)`), constructive definition factories (`_make_shape`, `shapes.make`; `_make_struct`, `natures.make_struct`; `_make_enum`, `natures.make_enum`; `_make_trait`, `traits.make`, accepting an optional `origin`), nature queries, finite nature creation, and the primitives for registering implementations, excluding `(trait, nature)` pairs (`_exclude`, `traits.exclude`, `has { trait: _trait, on: _nature }`), sealing traits, and retrieving implementations.

## Membership and set queries

Expose the intrinsic *the any set* (`_any`, `sets.any`) and *set trait* (`_Set`, `traits.set`), whose built-in implementations already cover all built-in set natures, `_nature`, `_trait`, and `_any`. Cover the empty set, natures and traits as sets, and user-defined `_Set` implementations. The initial environment provides no implicit `_Set` implementation for integers, characters, strings, booleans, or enum values.

## Enumeration, order, and comparison

Cover possible-nature queries, enumerability, finite enumeration, iteration order, coextensiveness, and how registering `_Orderable` (`traits.orderable`) connects ordering comparisons (`<`, `≤`, `>`, `≥`) and two-bound or one-bound ranges (`..`, `..=`, prefix `<`, `≤`, `>`, `≥`) to each implementing nature's `le` predicate (with built-in implementations for `int`, `char`, and `string`). For any *struct-definition* `S` (including recursive ones), `_natures_in_set(S)` is `{S}`. For a *recursive set* `V` resolving to `T`, `_natures_in_set(V)` may traverse positive set constructors while tracking visited *recursive sets* (contributing `{}` on an already-visited positive self-edge, and `_nature` on `~` or upon reaching an analysis bound).

## Dereference, indexing, and standard string iterators

Expose `_Dereferenceable` (`traits.dereferenceable`) and `_Indexable` (`traits.indexable`, with built-in implementations for `string`, `_seq`, and `_trait`), `_seq` (`natures.seq`), `_seq_len` (`seq.len`), `_seq_of` (`seq.of`), `belongs_range` over *dereference sets*, and `std/string` read-only iterators (`Iter`, `begin`, `end`, `next`, `advance`, `len`, `char_at`, `has_prefix_at`, `slice_range`, implementing `_Dereferenceable`, `_Indexable`, `_Orderable`, and `_Add`).

## Arithmetic protocols

Cover `_Add` (`traits.add`), `_Sub` (`traits.sub`), `_Mul` (`traits.mul`), `_Div` (`traits.div`), `_Rem` (`traits.rem`), and `_Neg` (`traits.neg`), their `rhs_domain` and pure callable invariants, and the standard exact-integer implementations registered for `int` (with `rhs_domain = int \ {0}` and truncation toward zero for `_Div` and `_Rem`, and `result_space` preserving tight range bounds).

## Callables, signatures, and constructors

Expose the intrinsic *callable trait* (`_Callable`, `traits.callable`), whose built-in implementations cover `_lambda` and `_nature` constructors, alongside its parameter space, parameter defaults, result space, and invocation operations. Expose the *signature* constructors `_make_signature` (`compute.make_signature`, `has { input: _shape, result: _Set }`) and `_make_procedure_signature` (`compute.make_procedure_signature`, `has { input: _shape }`) without parameter defaults, together with the *signature nature* `_signature` (`_nature_of(fn(()))`). Expose `_panic` (`compute.panic`, `has { message: string }` with default `"explicit panic"`) as a *pure*, terminating *value producer* with empty *value-range* `{}` that raises a **panic** with the supplied message.

## Predefined constraints and predicates

Identify the scalar natures, signed and unsigned integer ranges, and callable purity and termination queries exposed by the bootstrap.
