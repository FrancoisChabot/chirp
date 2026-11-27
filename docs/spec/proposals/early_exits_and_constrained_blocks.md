STATUS: READY TO GO

# Proposal: Early Exits, Labeled Blocks, and Constrained `do` Blocks

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 2–3, Chapter 5, and Appendices A–B once adopted.
>
> **Summary of approach:**
> - **Lambda early exit (`return [expr]`, Layer 2 & 3):** Exits the innermost lexically enclosing *lambda* invocation immediately, either with a yielded *value* or without a *value*, enforcing any inline result *constraint* ([inline_result_constraints.md](inline_result_constraints.md)).
> - **Constrained `do` blocks (`do [: R] { ... }`, Layer 2 & 3):** Attaches an explicit result *constraint* `R` to a `do` block—using the same `:` syntax as bindings, parameters, and lambdas—to prevent accidental widening of a block's *value-range* and enforce belonging at the block boundary.
> - **Labeled blocks and loops (`do @lbl [: R] { ... }`, `while @lbl (...)`, `for @lbl (...)`, Layer 2 & 3):** Allows `break @lbl [expr]` to exit a labeled `do` block (with or without a *value*) and `break @lbl` / `continue @lbl` to target outer loops, while keeping unlabeled `break` and `continue` strictly bound to the innermost enclosing loop so unlabeled `do` blocks remain completely transparent.
> - **Diverging jump expressions (Layer 2, 3 & 5):** Permits `return`, `break`, and `continue` in expression positions with *constraint* `{}` (the empty *set*), allowing early-exit branches in `if` and `match` expressions without widening surviving branch *constraints*.

---

## 1. Data model impact ([01_data_model.md](../01_data_model.md))

This proposal introduces **no new natures or traits** to the data model. Labels are lexical control-flow targets and are not *values*.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Diverging jump expressions

A *jump expression* (`return [expr]`, `break [@label] [expr]`, or `continue [@label]`) transfers control directly to its lexically resolved target instead of completing normally at its evaluation site.

- If a *jump expression* carries an operand `expr`, `expr` is evaluated first in a value context. If evaluating `expr` diverges, **panics**, triggers an **error**, or executes an inner jump, that outcome takes precedence and the outer jump does not occur.
- A *jump expression* never yields a *value* to its immediately enclosing expression; its *value-range* at the jump site is `{}`.
- Any intermediate scopes, loops, or `do` blocks crossed while transferring control to the target are exited immediately without evaluating remaining statements or checking intermediate `do`-block *constraints*.

### Lambda early exit (`return`)

- A `return` expression MUST appear lexically inside a *lambda* body. A `return` at module top level, or inside a non-lambda *shape*/*struct*/*predicate-set* *invariant* clause without an enclosing *lambda*, is an **error**.
- A `return` targets the innermost lexically enclosing *lambda* body. It MUST NOT cross a nested *lambda* or *invariant* boundary to target an outer *lambda*.
- `return expr` evaluates `expr` in a value context to `v` and completes the target *lambda* *invocation* normally with *value* `v`.
- Bare `return` completes the target *lambda* *invocation* normally without a *value*.
- If the target *lambda* carries an inline result *constraint* `R` ([inline_result_constraints.md](inline_result_constraints.md)):
  - Bare `return` is an **error**.
  - `return expr` MUST satisfy `v ∈ R` under the same rules as normal body completion (including [registry stability](../02_exec_model.md#registry-stability-of-constraints) when the *trait registry* is open and the result is committed to a persistent context; the checked result MUST hold in `R_return`).

### Constrained `do` blocks (`do [@label] : R { ... }`)

When evaluating a constrained `do` block `do [@label] : R { ... }`:

1. Evaluate `R` once on block entry in the surrounding scope (before any binding introduced inside the block). `R` MUST yield a *set*.
2. Execute the block body.
3. Whenever the block completes normally—either via its trailing expression or via a targeted `break @label expr`:
   - Normal completion MUST yield a *value* `v`. Falling off the end without a trailing expression, or exiting via bare `break @label`, is an **error**.
   - In Dynamic Chirp, `v` MUST *belong* to `R` (with [registry stability](../02_exec_model.md#registry-stability-of-constraints) if the *trait registry* is open and the block is evaluated in a persistent commitment context; the checked result MUST hold in the registry state at block completion).
4. If execution leaves the block via divergence, **panic**, **error**, or a jump targeting an enclosing construct (such as `return`, an enclosing loop's `break`/`continue`, or `break @outer`), `R` is NOT checked on that exit.

### Labels, `break`, and `continue`

A label `@name` MAY be attached to a `do` block (`do @name [: R] { ... }`) or a loop (`while @name (...) ...`, `for @name (x ∈ s) ...`).

- Labels are resolved lexically to the innermost enclosing labeled construct bearing the same `@name` within the current *lambda* or top-level module. Label lookup MUST NOT cross a *lambda* or *invariant* boundary.
- A nested labeled construct MAY reuse an outer label name; within its body, `@name` resolves to the inner construct. (Implementations MAY warn when a label shadows an outer label.)
- **Unlabeled `break` and `continue`:**
  - MUST target the innermost lexically enclosing loop (`while` or `for`). If no enclosing loop exists within the current *lambda* or module, it is an **error**.
  - Unlabeled `do` blocks are transparent to unlabeled `break` and `continue`.
  - Unlabeled `break` MUST NOT carry a value expression (loops are always statements and never yield values).
- **Labeled `break @name [expr]`:**
  - `@name` MUST resolve to an enclosing loop or `do` block.
  - If `@name` resolves to a **loop**: `break @name` exits that loop without a *value*. Supplying an operand expression (`break @name expr`) targeting a loop is an **error**.
  - If `@name` resolves to a **`do` block**:
    - `break @name expr` evaluates `expr` in a value context to `v` and completes that `do` block normally with *value* `v` (subject to its `: R` *constraint* if present).
    - Bare `break @name` completes that `do` block normally without a *value* (an **error** if that `do` block carries `: R` or is evaluated in a value context; valid in a statement context).
- **Labeled `continue @name`:**
  - `@name` MUST resolve to an enclosing **loop** (`while` or `for`). Targeting a `do` block with `continue @name` is an **error**.

> [!Note]
> Requiring a label to break out of a `do` block is essential in Chirp because multi-statement `while`, `for`, `if`, and `match` bodies are themselves `do { ... }` blocks. Keeping unlabeled `break` tied exclusively to loops ensures that `while (cond) do { if (stop) do { cleanup(); break; } }` continues to exit the `while` loop, and that `do @out : int { if (fast) do { log(); break @out 42; } ... }` unambiguously targets `@out` rather than the `if` branch's `do` block.

---

## 3. Core language & grammar additions ([03_core_language.md](../03_core_language.md), [appendix_a_lexical.md](../appendix_a_lexical.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

### Lexical additions ([appendix_a_lexical.md](../appendix_a_lexical.md))

1. Add `return` to the reserved word table:

| Role | Spellings |
| --- | --- |
| Control transfer | `break`, `continue`, `return` |

2. Add the `LABEL` token class:

| Token class | Source form | Examples |
| --- | --- | --- |
| `LABEL` | `@` followed immediately (no intervening whitespace) by an optional `_`, one Unicode `XID_Start` code point, and zero or more Unicode `XID_Continue` code points | `@out`, `@scan_loop` |

Labels beginning with `@_` are implementation-reserved and MAY only be defined by the interpreter or bootstrap, mirroring `_`-prefixed identifiers. A bare `@` not followed immediately by a valid identifier start is a lexical **error**.

> [!Note]
> Using `@name` rather than `'name` keeps character literals (`'a'`, `'\n'`) lexically unambiguous with zero lookahead special-casing.

### Grammar additions ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Update `<expression>`, `<do-block>`, `<loop-head>`, and `<action>` in [appendix_b_grammar.bnf](../appendix_b_grammar.bnf):

```bnf
<expression> ::= <jump-expr> | <disjunction>

<jump-expr> ::= "return" <opt-expr>
              | "break" <opt-label-break>
              | "continue" <opt-label>

<opt-expr> ::= ε | <expression>
<opt-label> ::= ε | LABEL
<opt-label-break> ::= ε | LABEL <opt-expr>

<do-block> ::= "do" <opt-label> <opt-block-constraint> "{" <entries> <opt-tail-expr> "}"
<opt-block-constraint> ::= ε | ":" <block-constraint-expr>
<opt-tail-expr> ::= ε | <expression>

<loop-head> ::= "while" <opt-label> "(" <expression> ")"
              | "for" <opt-label> "(" IDENT "∈" <expression> ")"
```

Where `<block-constraint-expr>` matches any `<expression>` whose outermost `<primary>` is not an unparenthesized lambda literal (matching `<result-constraint-expr>` in [inline_result_constraints.md](inline_result_constraints.md)).

**Disambiguation and context rules:**

- **Operand presence on `return` and `break @label`:** Because statements in `<entries>` are terminated by `;` (and newlines do not terminate statements), `<opt-expr>` parses an `<expression>` whenever the next token can begin an `<expression>`, and parses `ε` otherwise (before `;`, `,`, `}`, `)`, `]`, or `else`).
- **Block constraints and `{`:** Because `{` never follows a `<postfix>` expression in Chirp's grammar (`struct` construction uses `S({ ... })`), `do : {1, 2} { ... }`, `do : Token ∪ LexError { ... }`, and `do @out : make_set(a=1) { ... }` parse unambiguously.
- **`<do-block>` in value vs. statement positions:**
  - A `<do-block>` is valid in `<primary>` (value position) even when `<opt-tail-expr>` is `ε`—for example, when every path exits via `return` or `break @label expr`. Dynamic Chirp traps with an **error** if control actually falls off the end without a *value* in a value context; Static Chirp MUST rule out any reachable valueness violation.
  - In `<entry>`, a `<do-block>` MAY omit the trailing `;` (acting as a `<brace-ended-statement>`) only when it is unambiguously a statement block: `<opt-block-constraint>` is `ε`, `<opt-tail-expr>` is `ε`, and it contains no targeted value `break @label expr`.
- **Jump expressions in `if` and `match`:** Because `<jump-expr>` is an `<expression>`, an `if`/`else` or `match` arm whose body is `return expr`, `break [@label] [expr]`, or `continue [@label]` is valid in `<value-match>` and value-producing `if`/`else` expressions.

---

## 4. Static analysis additions ([05_static_analysis.md](../05_static_analysis.md))

- **Diverging jumps and reachability:**
  - Every `return`, `break`, and `continue` expression has *constraint* `{}` at its evaluation site and terminates the current sequential control-flow path. Statements immediately following an unconditional jump in the same block are statically unreachable and do not contribute to the block's fallthrough completion or *constraint* (implementations MAY emit a warning).
- **Flow-sensitive refinement after conditional jumps:**
  - When one branch of an `if` or `match` unconditionally exits via `return`, `break`, or `continue` (or otherwise diverges), the facts established for the non-exiting path carry forward to all code following the conditional. For example, after `if (cur ∉ ->xid_start) return err;`, `cur ∈ ->xid_start` is established for subsequent statements.
- **Constrained `do` blocks (`do [@label] : R { ... }`):**
  - Static Chirp MUST establish that `R` yields a *set*, that no reachable path completes the block normally without a *value* (either by falling off the end or via bare `break @label`), and that every reachable normal exit (trailing expression and targeted `break @label expr`) yields a *constraint* that is a *subset* of `R`.
  - The block's *constraint* as an expression is bounded above by `R` (the analyzer MAY refine it to `exits_union ∩ R`, where `exits_union` is the union of constraints of all reachable normal exits, or `{}` if no normal exit is reachable).
- **Unconstrained `do` blocks (`do [@label] { ... }`):**
  - In a value context, Static Chirp MUST rule out any reachable normal completion without a *value*. The block's *constraint* is the union of the *constraints* of all reachable normal exits (`{}` if none).
- **Lambda `return`s:**
  - Every reachable `return expr` contributes `expr`'s flow-refined *constraint* to the lambda's `result_space` and MUST be a *subset* of any inline result *constraint* `R`.
  - Any reachable bare `return` marks the lambda as able to complete normally without a *value* (an **error** if the lambda carries `: R`, or if invoked in a value context).

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// 1. Flat guard clauses + flow-sensitive narrowing via early `return`:
let scan_word(start: str.Iter) : StepOutcome = do {
    let mut cur: str.Iter = start;

    if (cur ∈ ->{'_'}) do {
        cur += 1;
        if (cur ∈ at_eof) return emit_error(
            LexErrorKind.BareUnderscore,
            start   = start,
            end     = cur,
            message = "bare `_` is not a valid identifier",
        );
        if (cur ∉ ->xid_start) return emit_error(
            LexErrorKind.InvalidUnderscoreIdent,
            start   = start,
            end     = cur + 1,
            message = "leading `_` must be followed by a Unicode XID_Start character",
        );
        // `cur ∈ ->xid_start` is established here.
    }

    cur += 1;
    while (cur ∈ ->xid_continue) do {
        cur += 1;
    }
    let kind = start..cur |> str.slice_range |> classify_word;
    emit(kind, start=start, end=cur)
};

// 2. Constrained labeled `do` block + diverging `return` in `match` arms:
let scan_char_literal(start: str.Iter) : StepOutcome = do {
    let cur1 = start + 1;

    let after_ch = do @body : str.Iter {
        match (cur1) {
            ->{'\''} => return emit_error(
                LexErrorKind.EmptyCharLiteral,
                start   = start,
                end     = cur1 + 1,
                message = "empty character literal",
            ),
            ->{'\\'} => do {
                let esc = scan_escape(cur1, lit_start=start);
                match (esc) {
                    LexError => return StepOutcome({ item = esc, next = cur1 + 1 }),
                    str.Iter => break @body esc,
                }
            },
            ->char_body => cur1 + 1,
            _any => return emit_error(
                LexErrorKind.UnterminatedChar,
                start   = start,
                end     = cur1,
                message = "unterminated character literal",
            ),
        }
    };

    if (after_ch ∉ ->{'\''}) return emit_error(
        LexErrorKind.UnterminatedChar,
        start   = start,
        end     = after_ch,
        message = "unterminated or multi-character literal",
    );

    emit(TokenKind.Char, start=start, end=after_ch + 1)
};

// 3. Labeled outer loop break + unlabeled inner `do` transparency:
let find_pair(rows: Rows, target: int) : Pair ∪ None = do {
    let mut found: Pair ∪ None = none;

    for @outer (row ∈ rows) do {
        for (cell ∈ row) do {
            if (cell.value == target) do {
                found = Pair({ row = row.id, col = cell.id });
                break @outer;
            }
        }
    }

    found
};
```
