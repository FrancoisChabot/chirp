# Inspecting ranges and nature definitions

Proposed bootstrap interface for consumers of [range sets](../spec/03_core_language.md#ordering-and-ranges), including [string iterator slicing](../../lib/chirp/std/string.chirp).

## Range descriptors

Expose the existing intrinsic nature shared by all one- and two-bound range sets as `_range`. Test `r ∈ _range` before inspection when r can be an arbitrary set. An enumerated or composed set coextensive with a range retains its own nature.

Expose `_describe_range(pos r: _range)`. It yields a plain record with exactly the fields lower and upper. Each field holds a plain record. An absent endpoint is the empty record. A present endpoint has exactly two fields, value (the original bound) and inclusive (a Boolean). At least one endpoint is present. Inspection is pure, terminating, independent of registry extension and preserves bound values by sameness. It performs no comparison, belonging test, enumeration or normalization. Passing a non-range is an **error**.

| Source | Lower | Upper |
| --- | --- | --- |
| `a..b` | inclusive a | exclusive b |
| `a..=b` | inclusive a | inclusive b |
| `<b` or `<=b` | absent | exclusive or inclusive b respectively |
| `>a` or `>=a` | exclusive or inclusive a respectively | absent |

For example, the descriptor for `4..2` retains 4 and 2 even though the range is empty. The descriptor for `==4` is unavailable because that expression constructs an enumerated set. A consumer can first test the descriptor against a shape and then read fields known to be present.

```chirp
let half_open_iters = has {
    lower: has { value: Iter, inclusive: {true} },
    upper: has { value: Iter, inclusive: {false} },
};
let sliceable = {r: _range | do {
    let d = _describe_range(r);
    d ∈ half_open_iters && d.lower.value.src == d.upper.value.src
        && d.lower.value.pos <= d.upper.value.pos
}};
```

For std/string, slice_range accepts exactly sliceable above and takes the half-open character span in the shared source. Equal positions yield the empty string. The same shape with int in place of Iter describes half-open integer endpoints for sequence utilities. Each consumer checks its own domain, including length and endpoint order. Introspection itself adds no indexing operation.

## Nature categories and migration

Expose `_nature_kind(pos n: _nature)`, a pure, terminating intrinsic returning a symbol of the public enum `_NatureKind = enum { builtin, structure, enumeration, minted }`. Classify struct-definitions (including recursive ones) as structure, enum-definitions as enumeration, natures created by a finite mint as minted, and all other intrinsic natures as builtin. Classify the supplied nature itself. For a struct-definition S the query returns structure for S and builtin for its own nature. An ordinary struct-value is outside the parameter constraint. The result depends only on the nature's formation.

Define the existing public _struct_nature set by the structure category. During migration _is_struct_nature(v) is equivalent to testing v against that set. Migrate std/string to the descriptor before removing its dependency on the flag record. Existing clients of the public _range_bounds binding may use its existing flag interface during migration. The target v0.1 interface exposes _describe_range and _nature_kind in place of the two legacy queries.

Other built-in sets remain inspectable through existing operations such as nature lookup, belonging, and enumeration where supported. This interface exposes neither predicate bodies nor closure captures, signature internals, or the operands of composed sets.
