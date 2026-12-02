# Chirp examples

Runnable examples showcasing Dynamic Chirp v0.1. Run any example from the repository root with `cargo run -- examples/<file>.chirp` (or `chirp examples/<file>.chirp`):

| File | Highlights |
|---|---|
| [01_fizzbuzz.chirp](01_fizzbuzz.chirp) | Predicate sets, set intersection (`∩`), set-based `match`, and ordered range iteration (`∈ 1..=30`). |
| [02_shapes_and_structs.chirp](02_shapes_and_structs.chirp) | Natures vs. constraints, closed `struct` invariants and defaults, open `has` shapes, enums, and `int \ {0}`. |
| [03_traits_and_dispatch.chirp](03_traits_and_dispatch.chirp) | Operator protocols (`_Add`, `_Orderable`), custom traits, and value-dispatched trait calls with pipes (`|>`). |
| [04_custom_enumerable.chirp](04_custom_enumerable.chirp) | Pure lazy iteration by implementing `_Enumerable`, `_Cursor`, and `_Dereferenceable`. |
| [05_mutual_recursive_ast.chirp](05_mutual_recursive_ast.chirp) | Recursive algebraic data via `mutual` groups and closed-struct unions (`int ∪ Add ∪ Mul ∪ Neg`). |
| [06_csv_summary.chirp](06_csv_summary.chirp) | End-to-end CLI script using `std/io`, `std/sys`, and lazy `std/string` (`lines`, `split`) on [data/scores.csv](data/scores.csv). |
| [07_lexer.chirp](07_lexer.chirp) | Standalone Chirp lexer CLI using `std/string` iterators, `std/seq`, `std/unicode`, `std/optional`, `std/io`, and `std/sys`. |

For larger draft programs targeting post-v0.1 standard library modules, see [docs/design_targets/](../docs/design_targets/README.md).
