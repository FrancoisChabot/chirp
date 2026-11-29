# Modules, imports and declaration modifiers

Proposed rules for [declarations and scope](../spec/03_core_language.md#declarations-and-scope) and the [open trait registry](../spec/02_exec_model.md#open-trait-registry-and-staging).

## Scope and exports

A module starts with the public bootstrap bindings in scope. Its top level and each nested block introduce lexical scopes. Evaluate declarations in source order. For an ordinary initializer and its constraint, resolve names before introducing the new binding. Same-block redeclaration of a non-final name introduces a fresh binding from that point onward, including when it shadows a parameter. Existing closures retain their original captures. The separate rules for named recursion and recursive groups apply during their formation. A binding goes out of scope at the end of its block. Captured values survive it.

An immutable binding permits no reassignment. Each mutable binding requires an explicit constraint. A visible final binding forbids introduction of the same name, including by a parameter, loop variable or destructuring target. Public bootstrap final bindings have this protection in every module. A final export from an ordinary module conveys its value to importers, with no restriction on their local names.

Only top-level declarations may be public. On successful completion export a plain record of the visible top-level bindings declared public, keyed by their local names. A later private declaration shadowing a public name therefore removes it from the export record. Records compare by ordinary record sameness, including across modules. An empty export yields the empty record. Private mutable state may be initialized during staging.

For destructuring, validate all targets and their constraints before introducing any binding. Targets MUST be distinct. The declaration-wide modifiers are empty, `final`, `pub`, or `pub final`. With either public form every item MUST use one of the two immutable productions below. The other forms also admit the existing explicitly constrained mutable items in [Appendix B](../spec/appendix_b_grammar.bnf). This restriction includes renamed targets. Ordinary public mutable declarations are likewise an **error**.

```bnf
<immutable-item> ::= IDENT <constraint> | IDENT "=" IDENT <constraint>
```

## Resolution and loading

The bootstrap provides `_import(pos key: string, format: string = "chirp")`. For the chirp format the key is a nonempty slash-separated path. An absolute key names a filesystem path directly. Resolve an explicit relative key (first component dot or double dot) only against the directory of the module containing the import expression. For an in-memory entry module its configured base directory defaults to the working directory at entry. Resolve a key beginning with `std/` only against the configured library root containing the standard library directory. For other keys try the importing directory, then the environment's ordered search roots, then the entry working directory. At each location try the exact file and then, unless the key ends in `.chirp`, the file with that suffix appended. Select the first regular file. Missing files, unreadable selected files, and unknown formats are **errors**. The reserved format `__chirp_boot` requires a lexical import site in privileged bootstrap code. Ordinary modules may use reserved bindings but MUST NOT define them.

The lexical site of a native operation is the call expression or other source construct that invokes it. Native forwarding such as `_invoke` preserves the originating lexical site until execution enters a source body. Calls made by that body use their own lexical sites, even when the body was declared in another module. Apply this rule to import resolution, bootstrap privilege, origin minting, and registry authority. A bare native value can be stored, passed, or exported, and carries no invocation site.

Canonicalize the selected existing path, resolving dot components and symbolic links, before checking the environment cache. Key ordinary Chirp modules by this canonical path, including the entry module while it is evaluating. An active import on the same initialization chain is a cycle and an **error**. Share one successful initialization among all imports in the environment. Execute the module with its own lexical scope and the environment's shared registry. A cache hit returns the export record without executing declarations again.

On failure remove the active marker, discard the failed module's scope and publish no exports. Completed effects, including registrations and successfully cached dependencies, persist. A subsequent import retries from the beginning. Definition sites retain their canonical module and site identity on retry. Freshly minted origins remain fresh, so replay can encounter an ordinary registration conflict.

## Registry authority

Each definition site belongs to its defining module. A minted origin belongs to the lexical module of the mint operation. A definition constructed with an explicit origin inherits that origin's owner. Intrinsic definitions belong to the privileged bootstrap. Calling a factory, importing a value or re-exporting it preserves ownership.

For registration or exclusion the lexical module performing the operation MUST own either the trait or the implementing nature. This applies equally to intrinsic calls and implementation declarations. For sealing it MUST own the trait or be the environment's designated entry module. Apply authority checks even to an otherwise idempotent request. Authorized operations still obey conflict, exclusion and sealing rules. An exported helper can perform an authorized registration for its defining module when called from elsewhere.

For example, an importer may implement its own trait for an imported nature. It may also call the nature owner's exported lambda whose body calls `_implement`. If the owner instead exports the bare `_implement` value as `register`, a call to `register` from the importer uses the importer's authority, including when forwarded through `_invoke`. Registering a foreign trait for a foreign nature at either importer call site is an **error**.
