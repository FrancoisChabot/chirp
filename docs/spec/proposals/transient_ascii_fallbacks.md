STATUS: Needs review

# Proposal: Transient ASCII Operator Fallbacks and Canonicalizing Formatter

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapter 0, Appendix A, `quick_intro.md`, and the `chirp` CLI once adopted.
>
> **Summary of approach:**
> - **Complete 1-to-1 `_`-prefixed ASCII operator table (Chapter 0 & Appendix A):** Extends `_in` (`∈`) and `_notin` (`∉`) with `_union` (`∪`), `_inter` (`∩`), `_subseteq` (`⊆`), and `_subset` (`⊂`) so every non-ASCII operator in Chirp has an unambiguous single-token ASCII input spelling.
> - **Transient input model (zero dialect split, zero stolen identifiers):** Keeps `_`-prefixed operator spellings inside the implementation-reserved `_` namespace—leaving `in`, `union`, `subset`, `and`, `or`, and `not` available as ordinary identifiers and avoiding any confusion with boolean `&&`, `||`, and `!`.
> - **Token-stream canonicalizing formatter (`chirp fmt`):** Introduces a lossless lexer-level source formatter (initial scope: rewriting transient `_`-prefixed operator tokens to their canonical Unicode symbols while preserving comments, strings, and whitespace byte-for-byte, extensible to full layout formatting later).

---

## 1. Data, execution, & core language impact

This proposal makes **no changes** to the data model, execution model, or AST grammar. Every transient ASCII spelling maps 1-to-1 to the exact same lexer token as its canonical Unicode operator before parsing.

---

## 2. Lexical additions ([00_introduction.md](../00_introduction.md), [appendix_a_lexical.md](../appendix_a_lexical.md))

### Complete transient ASCII operator table

Scan the entire word (`_? XID_Start XID_Continue*`) before classifying it. Update the ASCII operator entry in [appendix_a_lexical.md](../appendix_a_lexical.md#identifiers-and-word-tokens) and [00_introduction.md](../00_introduction.md#appendices):

| Canonical operator | Transient ASCII spelling | Grammatical role |
| --- | --- | --- |
| `∈` | `_in` | Belonging (`x ∈ S`) and `for`-loop head (`for (x ∈ S)`) |
| `∉` | `_notin` | Non-belonging (`x ∉ S`) |
| `∪` | `_union` | Set union (`A ∪ B`) |
| `∩` | `_inter` | Set intersection (`A ∩ B`) |
| `⊆` | `_subseteq` | Subset inclusion (`A ⊆ B`) |
| `⊂` | `_subset` | Proper subset inclusion (`A ⊂ B`) |

Ordering comparisons and one-sided ranges continue to accept both `<=` / `≤` and `>=` / `≥`. Set difference (`\`) and set complement (`~`) are already single-character ASCII tokens and require no fallback spelling.

> [!Note]
> - Because classification inspects the full word, `_in`, `_notin`, `_union`, `_inter`, `_subseteq`, and `_subset` match only those exact words; longer identifiers such as `_input` or `_interface_of` continue to lex as `IDENT`.
> - Unlike `_`-prefixed spellings, `<=` and `>=` are idiomatic ASCII punctuation rather than transient placeholders and are preserved as written by the canonicalizer below.

---

## 3. Canonicalizing source formatter (`chirp fmt`)

### Formatting rule (Phase 1: canonical operator rewrite)

Given valid UTF-8 Chirp source text `src`:

1. Lex `src` into its token stream `tokens` (recording exact byte spans `start..end` for each token). If lexing fails with a lexical **error**, formatting fails with that diagnostic and MUST NOT modify any file.
2. Reconstruct the output text by walking `tokens` in order:
   - Copy all leading trivia (`&src[prev_end..tok.span.start]`, including whitespace and `//` comments) byte-for-byte.
   - If `&src[tok.span.start..tok.span.end]` is one of the six transient spellings (`_in`, `_notin`, `_union`, `_inter`, `_subseteq`, `_subset`), emit its canonical Unicode operator (`∈`, `∉`, `∪`, `∩`, `⊆`, `⊂`).
   - Otherwise (including string literals `"_in"`, character literals, comments `// _in`, `<=`, `>=`, and all other tokens), copy `&src[tok.span.start..tok.span.end]` verbatim.
3. Copy any trailing trivia after the final token before `Eof` (`&src[prev_end..src.len()]`) byte-for-byte.

**Properties:**

- **Idempotence:** `format(format(src)) == format(src)` for all lexically valid `src`.
- **Semantic & token-stream preservation:** `lex(format(src))` produces the exact same `TokenKind` sequence as `lex(src)`.
- **Comment and literal safety:** Because rewriting operates on classified lexer tokens rather than raw substring replacement, occurrences inside `"..."` string literals and `//` comments are never altered.

### CLI surface

Add a `fmt` mode to the `chirp` CLI:

- `chirp fmt <file>...`: Canonicalizes each `<file>` in place (writing back only when contents change).
- `chirp fmt --check <file>...`: Verifies that each `<file>` is already in canonical form without modifying files; exits with code `0` if all files are canonical and code `1` (listing non-canonical files) otherwise.
- `chirp fmt -e <code>` (or stdin `-`): Writes canonicalized source to stdout for editor buffer filters.

> [!Note]
> Starting `chirp fmt` as a lossless token-stream canonicalizer matches the prototype's `format_text` design and immediately enforces canonical Unicode operators across the repository and CI (`chirp fmt --check`), while establishing the CLI entrypoint that full AST/CST layout formatting can extend later.

---

## 4. Worked example

> [!Note]
> Informational example showing transient ASCII input before and after `chirp fmt`.

**Input (typed with ASCII-only keybindings):**

```chirp
// `_in` inside comments and "_union" inside strings stay untouched
let label = "_union";
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

_promise(u8 _subseteq int && u8 _subset int);

for (v _in 1..=15) do {
    if (v _notin (fizz _union buzz)) continue;
    if (v _in (fizz _inter buzz)) _print(label);
}
```

**Output after `chirp fmt`:**

```chirp
// `_in` inside comments and "_union" inside strings stay untouched
let label = "_union";
let fizz = { x: int | x % 3 == 0 };
let buzz = { x: int | x % 5 == 0 };

_promise(u8 ⊆ int && u8 ⊂ int);

for (v ∈ 1..=15) do {
    if (v ∉ (fizz ∪ buzz)) continue;
    if (v ∈ (fizz ∩ buzz)) _print(label);
}
```
