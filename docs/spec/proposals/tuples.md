STATUS: PROPOSED

# Proposal: Tuples and positional constraints

> [!Note]
> This proposal is informational until adopted.

`[1, "yo", true]` constructs an ordered, immutable *tuple*. `[]` is the empty tuple, and `[1]` is a tuple with one position. A comma after the last expression is optional in a nonempty tuple. Parentheses continue to group expressions.

`shape [int, string, bool]` is the *set* of all three-position tuples with an integer, a string, and a Boolean in that order. Use it anywhere a constraint or `match` selector is expected.

```chirp
let row: shape [int, string, bool] = [1, "yo", true];
let message = row[1]; // "yo"
let boxed = [row];
let flag = boxed[0][2]; // true

let describe(value) => match (value) {
    {[1, "yo", true]} => "exact row",
    shape [int, string, bool] => "another row",
    _any => "something else"
};
```

## Data model

A *tuple* is a finite sequence of *values*. Its *arity* is the number of positions, which are numbered from zero. Every position can hold an arbitrary *value*, including another *tuple*.

There is one built-in *tuple nature* per arity. Tuple natures share a built-in origin and have arity as their single component for [sameness](../01_data_model.md#sameness-by-origin-and-components). Two tuples are the *same* exactly when their arities match and the *values* at each corresponding position are the *same*. The empty tuple is the sole *value* of arity zero. For example, `_nature_of([1]) == _nature_of(["yo"])` is true, and `[1, 2] == [2, 1]` is false.

A *tuple shape* has a distinct built-in *nature* implementing the *set trait*. It stores a finite sequence of *constraints*, each of which MUST be a *set*. A *value* belongs to a *tuple shape* exactly when it is a *tuple* of the same arity and the *value* at each position belongs to the corresponding *constraint*. Two *tuple shapes* are the *same* exactly when they have the same arity and the corresponding *constraints* are the *same*.

An explicit belonging test yields `false` immediately if the candidate is of a different *nature* than the tuple nature for that arity. Otherwise it tests the positions in increasing order, stopping at the first `false` or propagating divergence, a **panic**, or an **error**. If all tests yield `true`, the test yields `true`. Thus `shape []` is coextensive with `{[]}`. Belonging to a *tuple shape* in a persistent context follows the ordinary [registry stability rules](../02_exec_model.md#registry-stability-of-constraints).

## Core language and evaluation

Add `<tuple-literal>` and `<tuple-shape-expression>` as alternatives of `<primary>` in [Appendix B](../appendix_b_grammar.bnf). Both use the existing bracket and comma tokens.

```bnf
<tuple-literal>          ::= "[" <tuple-items> "]"
<tuple-shape-expression> ::= "shape" "[" <tuple-items> "]"
<tuple-items>           ::= ε | <expressions> <trailing-comma>
```

An opening `[` where a primary is expected starts a tuple literal. An opening `[` following a postfix expression starts indexing. For example, `[1][0]` indexes the one-position tuple `[1]`. In `a[[1, 2]]`, the outer brackets delimit the index expression and the inner brackets construct the tuple used as the index.

Both forms evaluate their expressions once, from left to right, in value contexts. A tuple literal yields the tuple of the resulting *values*. For a tuple shape, each expression MUST yield a *set* before evaluation proceeds to the next expression. The form then yields the tuple shape with those *sets* in order. Both forms are available before bootstrap.

## Indexing

Every tuple nature has a fixed, non-overridable implementation of `_Indexable`. A tuple of arity `n` admits exactly the integer indices `k` for which `0 ≤ k < n`. Reading at an admitted index yields the *value* at that position. Indexing with any other *value*, including a negative integer, is an **error**. Tuple indexing follows the shared evaluation order and dispatch rules. [Dereference Sets, Indexing, and Read-Only Iterators](dereference_and_iterators.md)

## Static Chirp

The result of a tuple literal belongs to the tuple nature for its arity. If the analyzer can establish that each element lies within a positional constraint in the state where the literal returns, the corresponding tuple shape bounds the literal's result. A proof MAY retain correlations among positions.

For a tuple constrained to `shape [S0, S1, ...]`, a read at a proven in-bounds constant `k` has result constraint `Sk`. For a varying index, Static Chirp MUST establish that the index is in bounds for every reachable tuple and index pair. The union of the constraints at the possible positions is a sound result constraint. Facts correlating the tuple and index MAY narrow this range.

```chirp
let label(row: shape [int, string, bool]): string => row[1];
let pick(row: shape [int, string, bool], i: 0..=2): int ∪ string ∪ bool => row[i];
```

For equal-arity tuple shapes, proving inclusion of the corresponding constraints at every position is sufficient to prove inclusion of the tuple shapes. Tuple shapes of different arities are disjoint. These are facts about the sets' extensions. Removing an explicit belonging test also requires establishing that the test completes normally.

> [!Note]
> Positional destructuring such as `let [id, message, ok] = row;` is a follow-on to [Value-Oriented State Updates and Record/Struct Destructuring](value_updates_and_destructuring.md).
