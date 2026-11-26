# Proposal: Comparison sets and one-sided ranges

> [!Note]
> This draft extends the core language and static analysis. It uses the comparison tokens and ordering operations from [Ordering and ranges](../03_core_language.md#ordering-and-ranges) and [Appendix A](../appendix_a_lexical.md). Comparison sets can be used in any set expression, including the selectors in [set-based matching](label_sets_and_match.md).

## Syntax and evaluation

A prefix comparison constructs the set of candidates satisfying the written comparison against one bound. Add this alternative to the existing prefix grammar in [Appendix B](../appendix_b_grammar.bnf).

```bnf
<prefix> ::= <comparison-prefix> <prefix>
<comparison-prefix> ::= "==" | "!=" | "<" | "≤" | ">" | "≥"
```

The lexer accepts the same ASCII and Unicode spellings in prefix and infix positions. Postfix access and calls bind more tightly than a prefix comparison. Prefix operators group from the right and bind more tightly than binary operators. Thus `==colors.red` takes the bound `colors.red`, `>=-1` takes the bound `-1`, and a computed sum is written `<(a + b)`. Longest-match lexing still applies, as in `let zero = ==0;`.

Evaluate the operand exactly once in a value context. If it yields a value `b`, construct the set described below. Testing the resulting set uses the saved bound.

| Expression | Candidates that belong |
| --- | --- |
| `==b` | Every value the same as `b` |
| `!=b` | Every value other than `b` under sameness |
| `<b` | Values of the bound's nature strictly below `b` |
| `<=b` or `≤b` | Values of the bound's nature at or below `b` |
| `>b` | Values of the bound's nature strictly above `b` |
| `>=b` or `≥b` | Values of the bound's nature at or above `b` |

`==b` constructs the ordinary enumerated set `{b}`. `!=b` constructs the composed set `~{b}`. Both accept any value, including a set. With the label-set proposal, `==.red` and `{.red}` are the same. Under the [recursion proposal](recursion.md), `==_self` and `!=_self` have the formation rules of `{_self}` and `~{_self}` respectively.

## One-sided ranges

Extend the existing [range-set nature](../03_core_language.md#ordering-and-ranges) with four one-bound forms. At construction, the bound's nature MUST implement the orderable trait. When testing a candidate of a different nature, yield false immediately. For a candidate of the bound's nature, perform the corresponding binary ordering comparison with the candidate on the left and the saved bound on the right. The ordering implementation has the existing total-order and normal-completion **obligations**.

Two range sets are the same exactly when their bound positions, inclusivity at each present bound, and corresponding bound values agree under sameness. For example, `(<=3) == (≤3)` is true. The integer ranges `<3` and `<=2` are coextensive and have different bounds. A one-sided range has no implicit endpoint. Operations requiring two endpoints, such as slicing a string between iterators, still require a two-bound range.

> [!Note]
> `"hello" ∈ !=3` and `"hello" ∈ ~(<3)` are true. Both `"hello" ∈ <3` and `"hello" ∈ >=3` are false. Within `int`, the complement of `<3` is coextensive with `>=3`.

## Set queries and static analysis

All six expressions yield sets on normal completion. For an ordered prefix, Static Chirp MUST establish that every possible bound's nature implements the orderable trait. The bound's nature alone is a sound upper bound on the possible candidate natures of a one-sided range. Enumerating a range requires a supported enumeration for its values. An ordering alone supplies neither a starting value nor a way to visit successive values.

The public `belongs_range` operation receives the constructed set and the candidate set. The ordinary enumerated-set and complement rules apply to `==b` and `!=b`. For an ordered range, candidates all of a different nature give `{false}`. An implementation may use known endpoints to bound the Boolean answers for candidates of the bound's nature. The conservative answer `{true, false}` is always available.

When analyzing an expression before its bound is known, the analyzer may reason from the bound's value-range. For example, if that range and the candidate constraint are disjoint, a normally completing test against `==expr` yields false and one against `!=expr` yields true. If both ranges contain only the same value, the answers reverse. These deductions concern the expression and preserve evaluation of its operand. Sameness is registry-stable. For user-supplied ordering, persistent refinements are subject to the ordinary [registry-stability rules](../02_exec_model.md#registry-stability-of-constraints).

```chirp
let safe_div = (num: int, den: int ∩ !=0) => num / den;
let adult_age = >=18;
let between = (lo: int, hi: int) => (>=lo) ∩ (<hi);
```
