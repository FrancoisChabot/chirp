# Unreachability in v0.1

Proposed disposition for the deferred intrinsic. v0.1 provides no binding for `_unreachable`. A reference in ordinary source is an unresolved name, and the reserved-name rule prevents an ordinary module from introducing it. There is consequently no trap category, signature, or unchecked reachability assumption associated with that spelling.

Use `_panic("unexpected state")` for an unconditional terminal path. It has empty value-range, traps in Dynamic Chirp and terminates the program abnormally in Static Chirp, including when the call is provably reachable. Use `_promise(condition)` to establish a fact on the continuing path. A reachable provably false promise is a Static Chirp **error**. Otherwise a false result raises a **panic** when evaluated. A compiler can omit a promise check when evaluation is established to finish normally with true and omission preserves observable behavior. [Checked promises](../../spec/02_exec_model.md#checked-promises)

An analyzer may eliminate a path proved unreachable using established facts. Merely writing a terminal call on that path supplies no proof that entry is impossible. Reconsider a separate unchecked intrinsic after a concrete compiled-runtime or foreign-interface use case identifies a required guarantee that neither existing operation expresses.
