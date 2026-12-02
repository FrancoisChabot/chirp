# Chirp: Bootstrapped environment

## Bootstrap scope and registration

At startup, the interpreter initializes a privileged bootstrap scope in which `_import` is the sole pre-bound identifier, and executes the ordered bootstrap modules (`lib/chirp/boot/*.chirp`). Within bootstrap code:

- `_import(key=..., format="__chirp_boot")` resolves built-in native intrinsics; ordinary modules MUST NOT use format `"__chirp_boot"`.
- Bootstrap code MAY define `_`-prefixed identifiers; ordinary modules MAY reference them and MUST NOT define them.
- `system.register` binds protocol traits constructed in Chirp (such as `_Orderable`, `_Dereferenceable`, `_Indexable`, `_Cursor`, `_Enumerable`, and the arithmetic traits) into the interpreter's runtime dispatch table.
- Top-level `let pub` bindings become visible in the initial global scope of every ordinary module (`let pub final` bindings cannot be shadowed in any module); private top-level bindings remain local to bootstrap scope.

## Values, natures, and traits

The bootstrap exposes the core value, nature, origin, and trait primitives:

- **Sameness and core values**: `_same` (`values.same`, `pos left`, `pos right`) dispatches the built-in sameness trait; `_empty_record` (`values.empty_record`) is the empty *record*.
- **Core natures and origins**: `_nature` (the *nature* of *natures*, itself callable as `_nature(of=v)` to obtain the intrinsic *nature* of `v`), `_record` (`_nature(of={a=1})`), `_shape` (`_nature(of=has {})`), `_label` (`_nature(of=.a)`), `_origin` (`natures.origin`), `_mint_origin` (`origins.mint`), `_mint_finite` (`natures.mint_finite`, creating a fresh finite nature with `n ≥ 0` distinct values), `_NatureKind` (`natures.kind_enum`), `_nature_kind` (`natures.kind`), and `_struct_nature` (`{ v: _nature | _nature_kind(v) == _NatureKind.structure }`).
- **Constructive definition factories**: `_make_shape` (`shapes.make`), `_make_struct` (`natures.make_struct`), `_make_enum` (`natures.make_enum`), and `_make_trait` (`traits.make`, accepting an optional `origin`).
- **Record, shape, and label introspection** (each a *pure*, terminating *value producer*):
  - `_label_name(pos label: _label): string` (`labels.name`): yields the code point sequence of `label`'s identifier.
  - `_record_labels(pos record: _record): _seq_of(_label)` (`records.labels`): yields the distinct labels of `record`'s keys, ordered by comparing their `_label_name` *values* code point by code point.
  - `_record_has(pos record: _record, pos label: _label): bool` (`records.has`): yields whether `record` has a key named by `label`.
  - `_record_get(pos record: _record, pos label: _label)` (`records.get`): yields `record`'s *value* at the key named by `label`; that key MUST exist.
  - `_record_with(pos record: _record, pos label: _label, value: _any): _record` (`records.with`): yields the same *record* as `{ ...record, L = value }`, where `L` is the identifier of `label`.
  - `_shape_fields(pos shape: _shape): _record` (`shapes.fields`): yields the *record* mapping each declared field of `shape` to its *constraint*, ignoring any *whole-record predicate* (when `shape` has none, `_make_shape(fields=_shape_fields(shape))` is the *same* as `shape`).
- **Trait registry operations**: `_trait` (`_nature(of=_Set)`), `_interface_of` (`traits.interface`), `_implement` (`traits.implement`, `has { trait: _trait, on: _nature, impl: _any }`), `_exclude` (`traits.exclude`, `has { trait: _trait, on: _nature }`), `_seal_trait` (`traits.seal`), `_implements` (`traits.implements`, `has { trait: _trait, on: _nature }`), and `_implementation` (`traits.implementation`, `has { trait: _trait, on: _nature }`).

## Membership and set queries

The bootstrap exposes the intrinsic *the any set* (`_any`, `sets.any`) and the *set trait* (`_Set`, `traits.set`), whose fixed built-in implementations cover all built-in set *natures*, `_nature`, `_trait`, and `_any`. User-defined *natures* MAY implement `_Set` via `_implement` or `impl`. The initial environment provides no implicit `_Set` implementation for `int`, `char`, `string`, `bool`, or *enum-values*.

## Enumeration, order, and comparison

- `_natures_in_set` (`sets.natures_in_set`) returns a *set* of *natures* (always a *subset* of `_nature`) containing every intrinsic *nature* whose *values* may *belong* to its argument *set*; it may overestimate. For any *struct-definition* `S` (including recursive ones), `_natures_in_set(S)` is `{S}`. For a *recursive set* `V` resolving to `T`, `_natures_in_set(V)` may traverse positive set constructors while tracking visited *recursive sets* (contributing `{}` on an already-visited positive self-edge, and `_nature` on `~` or upon reaching an analysis bound).
- `_Orderable` (registered as `traits.orderable`) connects binary ordering comparisons (`<`, `≤`, `>`, `≥`) and one- or two-bound ranges (`..`, `..=`, prefix `<`, `≤`, `>`, `≥`) to each implementing *nature*'s `le` *predicate*. The bootstrap registers built-in `_Orderable` implementations for `int`, `char`, and `string`.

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

## Dereference, indexing, and standard modules

The bootstrap exposes `_Dereferenceable` (registered as `traits.dereferenceable`), `_Indexable` (registered as `traits.indexable`, with built-in implementations for `string`, `_seq`, and `_trait`), `_seq` (`natures.seq`), `_seq_len` (`seq.len`), and `_seq_of` (`seq.of`).

Standard library modules imported via `_import("std/...")` build on these primitives:

- `std/string` provides `len`, `char_at`, `Iter`, `begin`, `end`, `next`, `advance`, `has_prefix_at`, `slice_range` (with `Iter` implementing `_Dereferenceable`, `_Indexable`, `_Orderable`, and `_Add`), and lazy `_Enumerable` splitters `lines` and `split`.
- `std/optional` provides `nothing_nature`, `nothing`, and `optional(T)`.
- `std/seq` provides value-semantic operations over `_seq` (`non_empty`, `len`, `is_empty`, `first`, `last`, `get`, `push`, `pop`, `concat`, `flatten`, `slice`, `reverse`, `from`, `map`, `filter`, `fold`, `any`, `all`, `find`, `contains`, `index_of`), backed by `_seq_push`, `_seq_concat`, and `_seq_slice`.
- `std/unicode` provides Unicode scalar-value conversions (`scalar_value`, `code_point`, `from_code_point`), character classification predicates (`is_xid_start`, `is_xid_continue`, `is_whitespace`, `is_alphabetic`, `is_numeric`, `is_alphanumeric`, `is_lowercase`, `is_uppercase`, `is_control`), and corresponding finite-enumerable character *sets* (`ascii`, `xid_start`, `xid_continue`, `whitespace`, `alphabetic`, `numeric`, `alphanumeric`, `lowercase`, `uppercase`, `control`).
- `std/io` provides `stdout`, `stderr`, `IoError`, `print`, `write`, `read_line`, `read_stdin`, and `read_file` (returning `string ∪ IoError`).
- `std/sys` provides `args` and `exit`.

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

The bootstrap defines and registers `_Add` (`traits.add`), `_Sub` (`traits.sub`), `_Mul` (`traits.mul`), `_Div` (`traits.div`), `_Rem` (`traits.rem`), and `_Neg` (`traits.neg`):

- Each binary arithmetic trait interface requires `rhs_domain: _Set` and a *pure* *callable* (`add`, `sub`, `mul`, `div`, or `rem`) satisfying `(pos self: Self, pos rhs: rhs_domain) -> _any`.
- `_Neg` requires a *pure* *callable* `neg` satisfying `(pos self: Self) -> _any`.
- Built-in exact-integer implementations are registered for `int`: `_Add`, `_Sub`, and `_Mul` use `rhs_domain = int`; `_Div` and `_Rem` use `rhs_domain = int \ {0}` with truncation toward zero; and each operation's `result_space` preserves tight range bounds where available.

## Callables, signatures, and constructors

The bootstrap exposes `_lambda` (`_nature(of=fn(args) => true)`), `_invoke` (`compute.invoke`), `_promise` (`compute.promise`), and the intrinsic *callable trait* (`_Callable`, `traits.callable`), whose fixed built-in implementations cover `_lambda` and `_nature` (`param_space`, `param_defaults`, `param_order`, `result_space`, and `invoke`). Under `_Callable` on `_nature`, *struct-definitions* act as their value constructors, and `_nature` itself is callable with `param_space = has { of: _any }`, `param_defaults = _empty_record`, `param_order = []`, and `result_space = _nature`; invoking `_nature(of=v)` is *pure* and *terminating* and yields the intrinsic *nature* of `v`. Other non-struct built-in *natures* are not callable (invoking them is an **error**). The bootstrap also exposes `_param_space` (`_nature(of=())`), `_strip_defaults(pos p: _param_space): _param_space` (`params.strip_defaults`, a *pure*, terminating *value producer* yielding a `_param_space` with the same `shape` and `order` and `_empty_record` defaults), the *signature* constructors `_make_signature` (`compute.make_signature`, `has { input: _shape, result: _Set }`) and `_make_procedure_signature` (`compute.make_procedure_signature`, `has { input: _shape }`) without parameter defaults, together with `_signature` (`_nature(of=fn(()))`). `_panic` (`compute.panic`, `has { message: string }` with default `"explicit panic"`) is a *pure*, terminating *value producer* with empty *value-range* `{}` that raises a **panic** with the supplied message.

### Dependent signature constructor

`_make_dependent_signature(input=S, result_fn=f, order=O)` constructs a signature with input shape `S`, dependent result computation `f`, and positional order `O`, which defaults to the empty sequence. The ordinary signature shape and positional order requirements apply.

`f` MUST be a pure lambda with parameter space the same as `S` and empty defaults. The constructor stores `f` directly. It receives the exact fields of `S` by name. As with the surface form, Dynamic Chirp defers checking whether `f` produces a set until the result declaration is evaluated.

## Trait dispatcher queries

`_is_pure` and `_is_terminating` yield `false` for [*trait dispatchers*](01_data_model.md#trait-dispatchers) in every registry state.

## Predefined constraints and predicates

- **Scalar and boolean globals** (`let pub final`): `int`, `char`, `string`, `bool`, `true`, and `false`.
- **Fixed-width integer ranges** (`let pub final`):
  - Signed: `i8` (`-128..=127`), `i16` (`-32768..=32767`), `i32` (`-2147483648..=2147483647`), `i64` (`-9223372036854775808..=9223372036854775807`).
  - Unsigned: `u8` (`0..=255`), `u16` (`0..=65535`), `u32` (`0..=4294967295`), `u64` (`0..=18446744073709551615`).
- **Callable property queries**: `_is_pure` (`compute.is_pure`), `_is_terminating` (`compute.is_terminating`), and the predicate set `_pure_fn` (`{ v | _is_pure(v) }`).
- **Test directives** (`let pub final`): `_expect`, `_expect_stdout`, `_expect_stderr`, `_expect_exit`, `_expect_test_failure`, `_expect_warning`, `_inject_stdin`, and `_replace_args`. Outside `--test` mode, each directive still validates its argument against its *parameter space* and completes normally without a *value*.
