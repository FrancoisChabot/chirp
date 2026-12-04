## Unreleased (v0.2)

### Interpreter & IR
- Replaced the AST execution tree-walker (`src/eval/exec/`) with a CFG/SSA intermediate representation (`src/ir/lower.rs`) and slot-based VM (`src/ir/vm.rs`) using explicit **error** guard instructions.
- Added in-place IR constraint refinement (`src/ir/refine.rs`), multi-materialization specialization with subsumption reuse and budget widening (`src/ir/specialize.rs`), and snapshot-frozen Static Chirp verification (`src/ir/check.rs`).
- Migrated all semantic analysis queries (`_is_pure`, `_is_terminating`, value-producer/predicate classification, enumeration finiteness, `result_space`, signature belonging, and recursive dependent-result validation) and lexical `disjoint-natures` warnings onto `src/ir/` (`query.rs`, `signatures.rs`, `warnings.rs`), retiring `src/eval/analysis/` and `src/eval/warnings.rs`.

### Language
- Positional sequence shapes `has [...]` now accept nested record shape shorthand `{ field: C, ... }` (desugaring to `has { field: C, ... }`).
- Added bootstrap record, shape, and label introspection operations: `_label_name`, `_record_labels`, `_record_has`, `_record_get`, `_record_with`, and `_shape_fields`.
- Added first-class parameter spaces (`_param_space`, `( ... )` / `()`, `_strip_defaults`) and the right-associative `->` signature operator (`P -> R`, replacing `fn((...) -> R)`), with `fn(P)` for procedure signatures.

### Standard Library
- `std/optional`
  - Added `nothing_nature`, `nothing`, and `optional(T)` for flat set-based optionality.
- `std/seq`
  - Added value-semantic sequence operations over `_seq` (`non_empty`, `len`, `is_empty`, `first`, `last`, `get`, `push`, `pop`, `concat`, `flatten`, `slice`, `reverse`, `from`, `map`, `filter`, `fold`, `any`, `all`, `find`, `contains`, `index_of`), backed by `_seq_push`, `_seq_concat`, and `_seq_slice`.
- `std/unicode`
  - Added Unicode character classification sets (`ascii`, `xid_start`, `xid_continue`, `whitespace`, `alphabetic`, `numeric`, `alphanumeric`, `lowercase`, `uppercase`, `control`), boolean predicates (`is_xid_start`, `is_xid_continue`, `is_whitespace`, `is_alphabetic`, `is_numeric`, `is_alphanumeric`, `is_lowercase`, `is_uppercase`, `is_control`), and scalar-value conversions (`scalar_value`, `code_point`, `from_code_point`).

## v0.1

This is the initial reference release. Not everything will be listed in the changelog.

> [!WARNING]
> This is an early pre-release checkpoint. Don't expect backwards compatibility with this release.

### Language
- Dynamic Chirp is complete for most functional/declarative computations:
  - Natures vs. constraints, sets-as-traits (`_Set`), enumerated/predicate/composed/range/comparison/label/dereference sets, and flow-sensitive constraint refinement.
  - Records, shapes (`has { ... }`, `has [ ... ]`), structs, enums, traits, `mutual` recursive groups, and `_import` modules.
  - Lambdas, named functions, signatures, positional arguments (`pos`), pipes (`|>`), dependent result constraints, and value-dispatched trait calls.
  - Core protocols: `_Orderable`, `_Add`/`_Sub`/`_Mul`/`_Div`/`_Rem`/`_Neg`, `_Dereferenceable`, `_Indexable`, `_Enumerable`, and `_Cursor`.
- Everything is still subject to change.

### Interpreter
- `chirp` implements the entirety of Dynamic Chirp v0.1 as a reference interpreter (no performance optimization work yet).
- All examples and the conformance test suite parse and execute as expected.

### Documentation
- The Dynamic Chirp specification (Chapters 1–4) represents the *current* state of the interpreter; any divergence is a bug. Chapters 5–6 (Static Chirp and compiled runtime) remain outlines.
- The user guide is functional but unpolished.

### Tooling
- `chirp <file>` and `chirp -e <code>` execute Chirp programs (with `--tokens` and `--ast-dump` for inspection).
- `chirp fmt <file>... | - | -e <code>` converts transient ASCII fallbacks into their corresponding Unicode operators.
- `chirp test [<path>...]` runs Chirp test files.
- `chirp --llm-man` prints a condensed, version-locked LLM reference manual.

## Standard Library
- `std/io`
  - Standard stream I/O (`print`, `write` with `stdout`/`stderr`, `read_line`, `read_stdin`) and whole-file UTF-8 text reading (`read_file` returning `string ∪ IoError`).
- `std/sys`
  - `args()` lets you access argv
  - `exit()` lets you exit
- `std/string`
  - String indexing/iterators (`len`, `char_at`, `Iter`, `slice_range`) and lazy `_Enumerable` splitting (`lines`, `split`).
    
