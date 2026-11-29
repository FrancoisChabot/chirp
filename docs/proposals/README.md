# Chirp proposals

Each checkout shows the proposal targets at that point in the project. A draft's directory records its target, and its status and dependencies belong in the draft itself.

## v0.1

Drafts aiming for v0.1.

- [Nested record shapes in `has` sequences](v0.1/nested_has_shapes.md)

## After v0.1

Drafts deferred beyond v0.1 without a specific release target.

- [F-strings](post-v0.1/fstrings.md)
- [Unchecked unreachability](post-v0.1/unreachable_intrinsic.md)

## Rejected

Keep declined proposals here when their rationale still applies to current Chirp.

- [Expression constraints](rejected/expression_constraints.md)

## Moving a proposal

Move a draft when its target changes, and update affected links in the same change. Cite the spec for adopted rules. Use a commit-pinned link when citing a particular draft.

Delete a proposal once it is integrated. Record what shipped in the changelog. When cutting v0.1, move all remaining open proposals into `v0.2/` or `post-v0.2/` and tag the commit with the updated layout. Repeat at each release.
