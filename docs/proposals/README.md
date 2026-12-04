# Chirp proposals

Each checkout shows the proposal targets at that point in the project. A draft's directory records its target, and its status and dependencies belong in the draft itself.

## Moving a proposal

Move a draft when its target changes, and update affected links in the same change. Cite the spec for adopted rules. Use a commit-pinned link when citing a particular draft.

Delete a proposal once it is integrated. Record what shipped in the changelog. When cutting v0.1, move all remaining open proposals into `v0.2/` or `post-v0.2/` and tag the commit with the updated layout. Repeat at each release.

## Experimental proposals

`experimental/` contains larger-scale proposals that need empirical testing before deciding if/when/how to integrate them. They typically have a dedicated branch.
