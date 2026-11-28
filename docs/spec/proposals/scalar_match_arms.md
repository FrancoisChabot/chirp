STATUS: Draft

# Proposal: Scalar Match Arms

> [!Note]
> This proposal adds exact-value arms to the existing set-based `match`. Scalar literals motivate the syntax. An exact-value selector can evaluate to any *value*.

## Match arms

- `expr -> body` selects the saved subject when it is the *same* as the *value* yielded by `expr`.
- `expr => body` selects the saved subject when it *belongs* to the *set* yielded by `expr`, under the existing [match rules](../03_core_language.md#conditional-evaluation-and-iteration).

```chirp
let keyword = "let";
let modifiers = {"pub", "mut", "final"};

let classify_word(word: string): TokenKind match (word) {
    keyword   -> TokenKind.Let,
    modifiers => classify_modifier(word),
    _any      => TokenKind.Ident,
}

let classify_delimiter(ch: {'(', ')'}): TokenKind match (ch) {
    '(' -> TokenKind.LParen,
    ')' -> TokenKind.RParen,
}
```

The arrow determines how to use the selector's result. If `S` yields a *set*, `S -> body` matches that *set* as a *value* under *sameness*, while `S => body` matches the *values* that *belong* to it. An enum symbol projection can select one exact *value* (`TokenKind.Eof -> body`), and a label set can select matching symbols across enum natures (`.Eof => body`).

## Evaluation and analysis

After parsing, lower `expr -> body` to a set arm with the singleton *enumerated set* `{expr}` as its selector. Each reached selector evaluates once in a value context, in source order, against the subject saved before the first arm. The body of the first successful arm runs in the enclosing match context. The existing rules for refinements, reachability, and exhaustiveness apply to the lowered arm. A successful exact-value arm narrows the saved subject to the selector's *value-range* at evaluation, just as a [comparison-set selector](../03_core_language.md#comparison-sets) does.

> [!Note]
> When matching an iterator against a dereference set, use a set arm such as `@=='/' => body`. The selector `@==slash` works the same way if `slash` is a binding holding `'/'`.

## Grammar

Replace the two arm productions in [Appendix B](../appendix_b_grammar.bnf) and add a shared separator for match arms:

```bnf
<match-arrow> ::= "->" | "=>"
<value-arm>   ::= <match-selector> <match-arrow> <expression>
<action-arm>  ::= <match-selector> <match-arrow> <action>
```

Both selectors use the existing `<match-selector>` production. An arrow-bodied lambda used as a selector requires parentheses. The lexer already recognizes both arrows, and `->` within a signature's parentheses continues to introduce its result constraint. Lambda and named function bodies continue to use their existing productions.

## Implementation testing

- Mix exact-value and set arms in one match and verify that the first successful arm wins.
- Verify that a literal, a binding holding that literal, and a parenthesized expression yielding the same *value* select the same arm. Verify that a reached selector evaluates once and later selectors are skipped after a match.
- Compare `S -> body` and `S => body` using both `S` itself and a *value* that *belongs* to `S`.
- Cover both action and value bodies, a parenthesized arrow-bodied lambda selector, and a signature selector containing `->`.
- Verify exhaustiveness and refinement for exact-value arms under the same rules as singleton set arms.
