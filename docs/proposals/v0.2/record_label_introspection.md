# Record, shape, and label introspection

Status — READY.

Add bootstrap operations that read and build *records* and *shapes* whose labels are only known at runtime. The *callable trait* already exposes `param_space`, `param_defaults`, and `param_order`, but code cannot list a shape's fields, spell a label, or assemble a record field by field. [Callable](../../spec/01_data_model.md#callable)

The motivating use is a command-line parser driven by a function's signature. In the [conformance runner](../../design_targets/test_conformance.chirp), `cli.run` derives positional arguments, flags, conversions, and defaults from `run_suite`'s parameters:

```chirp
process.exit(cli.run(
    run_suite,
    description="Run the Chirp conformance suite against a Chirp executable.",
    help={ chirp_bin="Path to the Chirp executable under test", jobs="Worker count or 'auto'" },
    short={ jobs="j" },
));
```

To implement it, `cli` must enumerate the fields of `param_space(run_suite)` with their constraints, spell each label as a flag, check that the labels of `help` and `short` name declared fields, and build the argument record it passes back through `run_suite(...args)`.

## Operations

Each operation is a *pure*, terminating *value producer* in the [bootstrapped environment](../../spec/04_bootstrapped_environment.md#values-natures-and-traits).

- `_label_name(pos label: _label): string` (`labels.name`) yields the code point sequence of `label`'s identifier. [Identifiers](../../spec/appendix_a_lexical.md#identifiers-and-word-tokens)
- `_record_labels(pos record: _record): _seq_of(_label)` (`records.labels`) yields the distinct labels of `record`'s keys, ordered by comparing their `_label_name` *values* code point by code point.
- `_record_has(pos record: _record, pos label: _label): bool` (`records.has`) yields whether `record` has a key named by `label`.
- `_record_get(pos record: _record, pos label: _label)` (`records.get`) yields `record`'s *value* at the key named by `label`. That key MUST exist.
- `_record_with(pos record: _record, pos label: _label, value: _any): _record` (`records.with`) yields the same *record* as `{ ...record, L = value }`, where `L` is the identifier of `label`.
- `_shape_fields(pos shape: _shape): _record` (`shapes.fields`) yields the *record* mapping each declared field of `shape` to its *constraint*. It ignores any *whole-record predicate*. When `shape` has none, `_make_shape(_shape_fields(shape))` is the *same* as `shape`. [`_make_shape`](../../spec/02_exec_model.md#_make_shapefields-invariant--absent)

## Design notes

*Records* and *shapes* are unordered, so `_record_labels` uses an order that depends only on the spellings. Code that needs a declared order reads `param_order`. A `cli` help listing therefore shows positional arguments in declared order and options in label name order. Showing options in declaration order would require ordered shape fields, which this proposal does not introduce. [Records](../../spec/01_data_model.md#records)

No operation mints a label from a string. Code that resolves user-supplied text, such as a command-line flag, compares it against the `_label_name` of labels it already holds. A decoder that builds records from arbitrary keys, such as `json.decode`, would need such an operation and should motivate it separately.

The `_record_*` operations accept *records* only. A *struct-value* `s` can be inspected through `{ ...s }`. [Callable entries in record literals](../../spec/03_core_language.md#callable-entries-in-record-literals)

## Scope

v0.2 keeps this surface minimal: `_shape_fields` ignores any *whole-record predicate* (no `_shape_invariant` operation is added), and `_record_get` requires the requested key to exist (callers check `_record_has` first when needed).
