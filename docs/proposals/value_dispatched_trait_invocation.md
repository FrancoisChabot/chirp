# Value-dispatched trait invocation

Proposed extension to [trait lookup](../spec/01_data_model.md#traits) and [positional calls and pipes](../spec/03_core_language.md#explicit-positional-arguments-and-pipes).

## Projection and invocation

For a trait value T, projecting a field named op yields an opaque dispatcher. It stores T and the field label. Two dispatchers are the same exactly when both components are the same. Projection is pure and terminating. It succeeds even before any nature implements T, since T's interface factory can supply different fields for different natures. Ordinary field lookup on records and struct-values and the meaning of indexing a trait by a nature are unchanged by this rule.

Evaluate the callee and supplied argument expressions once in ordinary call order. For a pipe, evaluate its left operand first and prepend its value by the existing pipe rule. A dispatcher requires at least one positional argument. A named-only call, an empty call, or a spread call is an **error**. Let v be the first positional value. Look up the registered implementation T[N] for N equal to the intrinsic nature of v in the registry state after argument evaluation. A nature passed as v dispatches on the nature of natures.

Select op from the implementation. It MUST exist and belong to the callable trait. Its positional order MUST have a first parameter. Reserve named arguments and place positional arguments by the ordinary call rules, with the additional requirement that v fills that first parameter. Naming that same parameter explicitly is therefore an **error**. Complete defaults, check the parameter space and invoke the selected operation once. Its result, completion without a value, divergence, effects and failures propagate directly. For data fields use explicit implementation lookup.

For example, `a |> _Orderable.le(b)` forwards the two evaluated values to the implementation selected by a. The selected operation still requires b to have the same nature. `_Orderable.le(left=a, right=b)` fails the positional receiver requirement. Named-only invocation remains available on `_Orderable[_nature_of(a)].le`.

## First-class use and analysis

The dispatcher nature has intrinsic call syntax and is excluded from the callable trait in v0.1. The protocol describes a single argument shape, named defaults and positional order for a value. A dispatcher can select incompatible shapes and labels. A dispatcher can be stored, passed through an unconstrained binding, and invoked through that binding. It does not belong to any signature. A lambda with an explicit receiver and parameters supplies a signature-constrained callback when needed.

`_is_pure` and `_is_terminating` return false for dispatcher values in every registry state. The analysis of an individual call expression uses the reachable targets for that call.

Static Chirp MUST establish successful lookup, field selection, placement, argument admission and any required value production for every reachable argument combination in the frozen environment. It may use correlations such as equality of operand natures. Independent belonging of two operands to the ordering trait alone does not establish that equality. Combine the selected operations' sound result ranges over their respective admitted arguments. A procedure branch can finish without a value only in a statement context. Purity and guaranteed termination require the respective property on every reachable target and on argument evaluation. Positive facts about a registered pair persist during staging. An exhaustive inference based on absence of additional implementations requires sealing or freezing, or independent evidence restricting the possible receivers.
