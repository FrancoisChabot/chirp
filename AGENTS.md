# AGENTS.md

## Required Context

Before making changes or answering questions about the Chirp specification, design, or bootstrap:

1. **Always read [docs/spec/00_introduction.md](docs/spec/00_introduction.md)** first. It establishes the layered specification structure (Dynamic Chirp vs. Static Chirp), normativity rules, and core terminology (**error**, **panic**, **obligation**).
2. **Read [docs/guide/quick_intro.md](docs/guide/quick_intro.md)** for high-level context and language intuition ("sets all the way down", syntax, and idioms). Keep in mind that `quick_intro.md` is an informal guide and may be slightly behind the normative spec files in `docs/spec/`.
3. When working on bootstrap or protocol semantics, check [lib/chirp/boot/00_fundamental.chirp](lib/chirp/boot/00_fundamental.chirp).

## Core Terminology & Principles

- **Never use the word "type"**: Chirp intentionally splits the traditional notion of types into two distinct concepts:
  - **Nature**: The single, immutable intrinsic kind of a value (what a value *is*).
  - **Constraint**: A set of values restricting what a binding can hold or what an expression/computation can yield.
- **Belonging, not membership**: Use *belongs to* (`∈`) for sets rather than "member", reserving *member* / *field* / *slot* for records and structs.
- **Normativity & Precision**:
  - In `docs/spec/`, all text outside `[!Note]` blocks and code blocks is normative unless stated otherwise.
  - *Italicized* terms operate under their spec-defined meaning.
  - **Bold** terms are reserved for bad program states and enforcement conditions (**error**, **panic**, **obligation**).
  - Whenever the spec states that something `MUST` or `MUST NOT` happen, the alternative is implicitly an **error** (runtime trap in Dynamic Chirp; compilation failure in Static Chirp).
  - Use **obligation** for conditions an implementation is responsible for upholding (traps on observed contradiction in Dynamic Chirp; assumed to hold in Static Chirp, with undefined behavior on violation).
  - Preserve `N.B.` author annotations unless explicitly asked to resolve or remove them.
- **Layer Separation**:
  - Keep conceptual data/computation model definitions (`01_data_model.md`) independent of surface syntax where possible (e.g., computations belong to the data model; lambda syntax belongs to the core language).
