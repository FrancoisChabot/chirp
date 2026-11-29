# Expression constraints

Status — Rejected. The draft was removed in commit `42f6f35`. The design tradeoff below is based on current Chirp.

## Proposal

Add a `::` annotation such as `cond :: {pure=true} : bool`. The `:` constraint would still apply to the resulting Boolean. The `::` annotation would require the implementation to establish that evaluating the supplying expression is pure before it runs. This would let `_expect(condition)` reject an effectful condition before the effects occurred while keeping ordinary call syntax.

The draft applied the same mechanism to bindings, callable parameters and signatures, and struct slots, including arguments supplied by a record spread.

## Why the tradeoff still matters

The testing bootstrap takes a Boolean, so evaluation of an ordinary assertion argument can still perform effects before the test harness receives it. A general `::` rule would require the evaluator to know the selected callee's requirements before evaluating the argument. In current Chirp, trait dispatch selects the implementation using an already evaluated receiver, and a pipe evaluates its left operand before the callee. Applying a callee-specific check to either operand would require new evaluation rules. [Testing bootstrap](../../../lib/chirp/boot/05_testing.chirp), [Invocation](../../spec/02_exec_model.md#invocation), [Pipes](../../spec/03_core_language.md#pipe-operator), [Trait dispatch](../../spec/03_core_language.md#value-dispatched-trait-invocation)

Tests can put effects in setup and assert over the resulting values. A helper that requires purity can accept an explicit lambda and check the callable against `_pure_fn` before invoking it. This keeps the check within the existing argument and callable model. [Purity](../../spec/02_exec_model.md#side-effects-and-purity), [Fundamental bootstrap](../../../lib/chirp/boot/00_fundamental.chirp)

The original draft is available in Git.

```sh
git show ffa4696420d46eddc655b74a6a5da808f6f918b8:docs/proposals/expression_constraints.md
```
