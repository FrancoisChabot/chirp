STATUS: ADOPTED

# Proposal: Brace, Control-Flow, and Arrow Bodies

> [!Note]
> This proposal has been adopted into the core language, grammar, and interpreter.

## 1. Body syntax

### Control bodies

An `if` or `else` branch, a `while` or `for` body, and a control-bodied lambda or named function each accept a *control body*, which takes one of two forms:

- `{ ... }` — a direct block with the same rules as `do { ... }`. Its body ends at the matching `}`.
- A nested control-flow construct — an `if`, `while`, `for`, `match`, or `do` construct.

Each branch chooses its *control body* form independently. Every *control body* ends at a closing `}`.

Because every *control body* is delimited by `}`, a value-producing `if`, `match`, `do`, or control-bodied lambda expression ends at its closing `}`, and any immediately following postfix or binary operator binds outside it (for example, `if (c) { 1 } else { 2 } + 3`, `if (c) { f } else { g }(5)`, and `fn(x) { x }(5)`).

An `else` associates with the nearest eligible `if`.

> [!Note]
> - Requiring braces (or a nested control-flow construct) on `if`, `else`, `while`, and `for` eliminates any ambiguity between block bodies and braced *set*/*record* literals, guarantees every conditional and loop ends in `}`, and removes right-extension precedence subtleties on `if`.
> - Including nested control-flow constructs directly in *control body* supports `else if` chains, nested loops (`for (...) for (...) { ... }`), `do` blocks (including labeled or constrained `do #lbl : R { ... }`), and functions whose body is a `match` or `if` without a special-case carveout for `else if`.
> - Standalone blocks in statement or expression position still require `do { ... }`.

### Arrow bodies

An *arrow body* has the form `=> statement`, introducing a single statement (which may be an expression). The body has the completion behavior of that statement: for example, `=> 12` yields `12`, `=> {x}` yields the singleton *set* `{x}`, `=> {}` yields the empty *set* `{}`, and `=> x = 12` completes without a *value*.

An *arrow body* extends as far right as its enclosing delimiter allows.

### Function and lambda bodies

A lambda literal (`fn(...)`) or named function declaration (`let [pub] [final] name(...)`) accepts either a *control body* or an *arrow body*.

Because a control-bodied lambda ends at its closing `}` while an arrow-bodied lambda extends as far right as its enclosing delimiter allows, following postfix and binary operators bind differently on the two forms: `fn(x) { x }(5)` invokes the lambda and `fn(x) match (x) { ... } == f` compares the lambda to `f`, whereas `fn(x) => x(5)` invokes `x` inside the body and `fn(x) => match (x) { ... } == f` compares the `match` result to `f` inside the body. Parenthesize an arrow-bodied lambda to apply an outer postfix or binary operator (for example, `(fn(x) => x)(5)` and `(fn(x) => x) == f`).

> [!Note]
> Separating *control bodies* from *arrow bodies* disambiguates block bodies from braced *set* and *record* literals with one token of lookahead: `fn(x) { x }` yields `x` and `fn() {}` completes without a *value*, whereas `fn(x) => { x }` yields the singleton *set* `{x}` and `fn() => {}` yields the empty *set* `{}`.

### `match` arms

A `match` arm body MUST be an *arrow body* (`<match-selector> => statement`). Restricting `match` arms to the arrow form keeps selectors syntactically and visually distinct from arm bodies (avoiding adjacent `} {` braces and preventing a nested `if` body from reading like a match guard). Multi-statement `match` arms use `=> do { ... }`.

### Context and statement termination

The enclosing construct determines whether a body is evaluated in a value or statement context, propagating that context to its branches, arms, or trailing expression:

- In a value context, a block's trailing expression is evaluated in a value context and supplies the block's yielded *value*.
- In a statement context (such as a `while` or `for` body, a branch of a statement `if`, or a discarded expression statement), a block's trailing expression is evaluated in a statement context (so a call such as `for (x ∈ xs) { report(x) }` MAY complete without a *value*, and any yielded *value* is discarded).
- For a *lambda* or named function body, the invocation's call-site context (or any inline result *constraint*) determines whether a *value* is required: when invoked in a value context, the body is evaluated in a value context; when invoked in a statement context, the body is evaluated in a statement context (so `let f(x) { report(x) }` MAY complete without a *value* when called as `f(3);`, and triggers an **error** if called in a value context without yielding a *value*).

The existing rules for block tails and statement terminators apply, with the following syntactic rule for omitting a trailing semicolon in a statement list:

- A statement `do { ... }` block (with no trailing expression), a statement `match { ... }` (with at least one action arm), any `while` or `for` loop, an `if` without `else`, an `if ... else ...` whose branches are both unambiguous statement bodies, or a `let` named function with a *control body* is a brace-ended statement and MAY omit its trailing semicolon.
- Bare `{ ... }` is never a standalone statement block in a statement list (it is a braced *set* or *record* literal in expression position).
- A syntactically value-form `do { ... }` (carrying a trailing expression), `match { ... }` (all expression arms), or `if ... else ...`—as well as an `if ... else ...` with at least one non-statement branch (such as `{ report(a) }` with a trailing expression)—is not a brace-ended statement and MUST be followed by `;` when it appears as a non-tail entry in a statement list.
- Any `let` binding (`let f = fn(x) { x };`) or arrow-bodied named function (`let f(x) => { x };`, `let f(x) => match (x) { ... };`) MUST end with a trailing semicolon in statement-list position.

> [!Note]
> **Migration from unbraced control flow:** This proposal replaces unbraced single-statement `if`, `else`, `while`, and `for` bodies (such as `if (c) a else b` and `if (c) return err;`) with braced *control bodies* (`if (c) { a } else { b }` and `if (c) { return err; }`), while single-expression functions and `match` arms continue to use `=>`. Note that existing branches written as bare braced literals (such as `if (flag) { 1 } else { 2 }`, which previously yielded singleton *sets* `{1}` and `{2}`) remain syntactically valid but now parse as *control bodies* yielding `1` and `2`; returning a braced *set* or *record* literal from a branch must be written `{ { 1 } }`.

---

## 2. Core language & grammar integration

### Introduction ([00_introduction.md](../spec/00_introduction.md))

- Update the working-draft grammar note to state that only *arrow bodies* (not conditional branches) extend as far right as their delimiter allows, since every conditional branch ends in `}`.

### Core language ([03_core_language.md](../spec/03_core_language.md))

- Update [Statements, expressions, and blocks](../spec/03_core_language.md#statements-expressions-and-blocks) to cover direct `{ ... }` *control bodies* alongside `do { ... }` blocks and the updated brace-ended statement terminator rules.
- Update [Lambdas, calls, and signatures](../spec/03_core_language.md#lambdas-calls-and-signatures): a named function declaration `let [pub] [final] name(params) body` expands to the declaration `let [pub] [final] name = fn(params) body` at the declaration site, except that a named function declaration with a *control body* MAY omit its trailing semicolon in a statement list.
- Update [Conditional evaluation and iteration](../spec/03_core_language.md#conditional-evaluation-and-iteration) to reference *control body* for `if`, `else`, `while`, and `for`, and *arrow body* for `match` arms.

### Lexical structure ([appendix_a_lexical.md](../spec/appendix_a_lexical.md))

- Describe `=>` as introducing an *arrow body* (for functions, lambdas, and `match` arms).

### Grammar ([appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf))

Add the shared *arrow body*, *control body*, and *function body* productions:

```bnf
<arrow-value-body>     ::= "=>" <expression>
<arrow-action-body>    ::= "=>" <action>
<arrow-statement-body> ::= "=>" <statement>

<value-braced-block>     ::= "{" <entries> <expression> "}"
<statement-braced-block> ::= "{" <entries> "}"

<value-body>     ::= <value-braced-block> | <value-if> | <value-match> | <value-block>
<action-body>    ::= <statement-braced-block> | <action-if> | <loop-statement>
                   | <statement-match> | <statement-block>
<statement-body> ::= <value-body> | <action-body>
<fn-body>        ::= <statement-body> | <arrow-statement-body>

<value-if>                ::= <if-head> <value-body> "else" <value-body>
<brace-ended-action-body> ::= <statement-braced-block> | <brace-ended-if> | <loop-statement>
                            | <statement-match> | <statement-block>
<brace-ended-if>          ::= <if-head> <statement-body>
                            | <if-head> <brace-ended-action-body> "else" <brace-ended-action-body>
<action-if>               ::= <if-head> <statement-body>
                            | <if-head> <action-body> "else" <statement-body>
                            | <if-head> <value-body> "else" <action-body>
<loop-statement>          ::= <loop-head> <statement-body>

<value-arm>  ::= <match-selector> <arrow-value-body>
<action-arm> ::= <match-selector> <arrow-action-body>

<named-function>         ::= "let" <fn-modifiers> IDENT <parameter-list> <fn-body>
<control-lambda-literal> ::= "fn" <parameter-list> <statement-body>
<arrow-lambda-literal>   ::= "fn" <parameter-list> <arrow-statement-body>
<lambda-literal>         ::= <control-lambda-literal> | <arrow-lambda-literal>
```

Remove `<brace-ended-body>` and `<brace-ended-expression>`, and replace `<action>`, `<expression>`, `<primary>`, and `<brace-ended-statement>` accordingly:

```bnf
<action> ::= <declaration> | IDENT "=" <expression> | "break" | "continue"
           | <statement-block> | <loop-statement> | <action-if> | <statement-match>

<expression> ::= <disjunction> | <arrow-lambda-literal>

<primary> ::= IDENT | INTEGER | CHAR | STRING | "(" <expression> ")"
            | <braced-literal> | <struct-definition> | <enum-definition>
            | <shape-expression> | <value-block>
            | <value-if> | <value-match>
            | <control-lambda-literal> | <signature-expression>

<brace-ended-named-function> ::= "let" <fn-modifiers> IDENT <parameter-list> <statement-body>
<brace-ended-statement>      ::= <statement-block> | <statement-match>
                               | <loop-statement> | <brace-ended-if>
                               | <brace-ended-named-function>
```

> [!Note]
> - Because `<statement-braced-block>` is excluded from `<action>` and `<brace-ended-statement>`, bare `{ ... }` is never a standalone statement block in `<entries>`.
> - Keeping `<control-lambda-literal>` in `<primary>` while lifting `<arrow-lambda-literal>` to `<expression>` encodes their precedence directly in the BNF: `<control-lambda-literal>` ends at its closing `}` (so postfix and binary operators bind outside it), whereas `<arrow-lambda-literal>` extends as far right as its enclosing delimiter allows (so following postfix and binary operators bind inside its `<arrow-statement-body>`, and applying an outer operator requires parentheses).

### Interactions with other proposals

- **[Inline result constraints](../spec/03_core_language.md#lambdas-calls-and-signatures):** Already adopted in Chapters 1–3, Chapter 5, and Appendix B (`<opt-result-constraint>` after `<parameter-list>` in `<named-function>`, `<brace-ended-named-function>`, `<control-lambda-literal>`, and `<arrow-lambda-literal>`). With `<arrow-lambda-literal>` lifted to `<expression>` (and `<jump-expr>` at `<expression>` when [early_exits_and_constrained_blocks.md](../spec/03_core_language.md#statements-expressions-and-blocks) is adopted), `<result-constraint-expr>` (matching `<block-constraint-expr>`) is simply `<disjunction>`—excluding unparenthesized `<arrow-lambda-literal>`s and `<jump-expr>`s anywhere inside it—so `: R` parses unambiguously before `{`, `=>`, `if`, `while`, `for`, `match`, and `do`.
- **[Early exits and constrained blocks](../spec/03_core_language.md#statements-expressions-and-blocks):**
  - Direct `{ ... }` bodies cannot carry `#label` or `: R`; use `do #lbl [: R] { ... }` directly as a *control body* when a label or block constraint is needed.
  - When `<value-braced-block>` and `<statement-braced-block>` unify into `<braced-block> ::= "{" <entries> <opt-tail-expr> "}"` (matching `<do-block>`), a `<braced-block>` without a tail expression is permitted in value contexts (for example, `let x = if (c) { return 0; } else { 42 };`).
  - The `<brace-ended-if>` rule carries over unchanged: an `if ... else ...` counts as a `<brace-ended-statement>` **only when both branches are unambiguous statement bodies** (tail-less `<braced-block>`s, unambiguous statement `<do-block>`s, loops, statement `match`es, or nested `<brace-ended-if>`s). An `if ... else ...` with at least one non-statement branch (such as `if (c) { return 0; } else { 42 }` or `if (c) { 1 } else { 2 }`) is therefore not a `<brace-ended-statement>`: it MUST be followed by `;` as a non-tail entry, and unambiguously serves as the tail expression in `{ if (c) { return 0; } else { 42 } }` and `{ if (c) { 1 } else { 2 } }`.
  - When a trailing `if ... else ...` (or `<do-block>`) at the end of a `<braced-block>` or `<do-block>` qualifies as an unambiguous `<brace-ended-statement>` (for example, `do { if (c) { foo(); } else { bar(); } }`), it parses as a `<brace-ended-statement>` in `<entries>` with an empty `<opt-tail-expr>` rather than as `<opt-tail-expr>`, preserving the enclosing block's status as an unambiguous statement block.
  - Direct `{ ... }` bodies are transparent to unlabeled `break` and `continue` (just like unlabeled `do { ... }` blocks), and loop exit resolution stays within the current lambda or module.
- **[Label sets and `match`](label_sets_and_match.md):** `match` arms continue to use `<arrow-*-body>` directly after the label-set selector.
- **[Recursion via `rec { ... }`](../spec/03_core_language.md#recursive-groups):** A `_lambda` entry in `rec { ... }` matches any `<lambda-literal>` (`fn(...) <fn-body>`), including control-bodied lambdas such as `fn(e: Expr): int { ... }` and `fn(e: Expr): int match (e) { ... }`. Because this proposal removes `<brace-ended-expression>`, `recursion.md` only needs to add `<rec-expression>` to `<primary>`.

---

## 3. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// 1. Control flow without `do`, and `match` arms using arrow bodies:
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

for (v ∈ 1..=100) {
    let out = match (v) {
        : fizz ∩ buzz => "fizzbuzz",
        : fizz => "fizz",
        : buzz => "buzz",
        : _any => v,
    };
    _print(out);
}

while (true) {}
while (pending()) { drain_one(); }

// 2. Braced `if`/`else` expressions (including `else if`), and nested set literals
//    (classify uses inline result constraints):
let classify(n: int) : string {
    if (n < 0) { "neg" }
    else if (n == 0) {
        log_zero();
        "zero"
    } else { "pos" }
}

let singleton = if (flag) { {1} } else { {2} };

// 3. Control-bodied and arrow-bodied named functions and lambdas
//    (clamp uses inline result constraints and early exits):
let pub clamp(x: int, lo: int, hi: int) : int {
    if (x < lo) { return lo; }
    if (x > hi) { return hi; }
    x
}

let describe(v: int) match (v) {
    0 => "zero",
    : _any => "nonzero",
}

let noop = fn(node: Node) {};   // ordinary `let` binding: trailing `;` required
let square(x: int) => x * x;    // arrow body: trailing `;` required
let unit_set(x: int) => { x };  // arrow body: yields singleton set {x}
let empty_set() => {};          // arrow body: yields empty set {}

// 4. Multi-statement `match` arms use `=> do { ... }`:
let parsed = match (tok) {
    : Digit => do {
        advance();
        parse_int(tok)
    },
    : _any => 0,
};
```
