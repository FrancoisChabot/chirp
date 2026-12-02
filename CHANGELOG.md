## v0.1 - Next Version

N.B. Do not interpret this as the current state of the repo. It reflects what *will* ship with v0.1. Only once the release is cut does it become official.

This is the initial reference release. Not everything will be listed in the changelog.

> [!WARNING]
> This is an early pre-release checkpoint. Don't expect backwards compatibility with this release.

### Language
- Dynamic Chirp is complete for most functional/declarative computations:
  - Natures vs. constraints, sets-as-traits (`_Set`), enumerated/predicate/composed/range/comparison/label/dereference sets, and flow-sensitive constraint refinement.
  - Records, shapes (`has { ... }`, `has [ ... ]`), structs, enums, traits, `mutual` recursive groups, and `_import` modules.
  - Lambdas, named functions, signatures, positional arguments (`pos`), pipes (`|>`), dependent result constraints, and value-dispatched trait calls.
  - Core protocols: `_Orderable`, `_Add`/`_Sub`/`_Mul`/`_Div`/`_Rem`/`_Neg`, `_Dereferenceable`, `_Indexable`, `_Enumerable`, and `_Cursor`.
- Not included in v0.1:
  - Static Chirp and the compiled runtime (ahead-of-time static verification and machine-code emission).
  - Real numbers.
  - Memory, pointers, and FFI.
  - Public set-comparison operators (`⊆`, `⊂`, `_coextensive`).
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
    
