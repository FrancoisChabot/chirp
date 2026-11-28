STATUS: Draft

# Proposal: Expression Constraints

## Motivation

`_expect(1 != 2)` reads naturally as a test assertion. `_expect` currently receives a Boolean after the caller has evaluated the argument. An effectful call inside the condition can therefore change the program before the test harness sees the Boolean. Taking an explicit pure callable would let the harness check purity first, at the cost of writing `_expect(fn() => 1 != 2)` for every assertion.

An expression constraint lets `_expect` require a pure argument while retaining the ordinary call syntax. Effects can happen in test setup, and the assertion can inspect the resulting value.

```chirp
_expect(1 != 2);              // valid
_expect(impure_foo() != 0);   // error before evaluating the condition

let v = impure_foo();
_expect(v != 0);              // valid: evaluating the condition reads v

_expect(do {
    let w = impure_foo();
    w != 0
});                           // error: the initializer is inside the condition
```

## Annotation syntax and shape

`name :: requirements : C` constrains the expression supplying `name` and requires its resulting value to belong to `C`. Either annotation can be omitted. `::` is a single token. It is available on binding declarations, including destructuring items, callable parameters, struct slots, and parameters in `sig(...)`.

```chirp
let v :: {pure=true} : int = foo();

let Data = struct {
    fieldname :: {pure=true} : bool,
};

let pure_input = {pure=true};
let increment(x :: pure_input : int) => x + 1;
let increment_call = sig(x :: pure_input : int -> int);
```

The expression after `::` can yield any ordinary record that completes against the built-in shape of recognized flags. Evaluate the annotation once when the binding, callable, struct-definition, or signature is formed, in the surrounding scope used for the corresponding value constraint. Use ordinary record completion against `shape { pure: bool }` with defaults `{pure=false}`. An omitted annotation supplies the empty record. Unknown fields and values outside the corresponding field constraint are an **error**. [Shapes](../spec/01_data_model.md#shapes) · [Record completion](../spec/02_exec_model.md#record-completion)

Each flag set to `true` imposes its requirement. A `false` flag leaves that property unrestricted. This draft defines `pure`. A later property can extend the shape with another defaulted field, for example `no_diverge: bool` with default `false`. The spelling `::{no_diverge=true}` would then work through the same record completion rule.

## Checking a supplying expression

Before evaluating an expression that supplies a binding, parameter, or slot, the implementation MUST establish every expression requirement that applies to that evaluation. In Dynamic Chirp, the check happens when execution reaches the expression. Static Chirp MUST establish the requirements for every reachable evaluation. If a requirement cannot be established, that is an **error**. Once admitted, the expression is evaluated once under the ordinary evaluation rules, including the existing checks on its result. [Establishing facts](../spec/02_exec_model.md#establishing-facts)

For `pure`, apply the existing purity criteria to the evaluation, taking the values read from enclosing bindings and the entry trait registry as inputs. The analysis covers evaluation inside the expression, including initializers, called operations, and implicit protocol dispatch. Reassigning an enclosing binding counts as an effect. Reassigning a local binding introduced within the expression follows the existing rule for computation-local mutation. Reading a binding uses its current value. Purity alone places no requirement on termination or normal completion. [Expression model](../spec/01_data_model.md#computations) · [Side effects and purity](../spec/02_exec_model.md#side-effects-and-purity)

The minimum proof floor for purity includes literals, reads of resolved bindings, and direct `==` or `!=` comparisons of expressions already established pure. Calls and operators that dispatch to a protocol require a sound proof for the operations the expression can reach. [Sameness](../spec/01_data_model.md#sameness)

| Context | Expression checked |
| --- | --- |
| Binding initialization or reassignment | The initializer or right-hand side. |
| Destructuring declaration | The shared source expression must meet the requirements on all annotated items. |
| Path assignment | The expression that computes the replacement, including reconstruction for each constrained enclosing slot or root binding it supplies. For compound assignment the check includes the operation that computes the updated value. |
| Named or single-argument call, including struct construction | The argument expression supplying the resolved parameter or slot. |
| Parameter or slot default | The default expression when it is evaluated during formation. Omission at a call uses the stored default value. |

For a spread call, check each explicit override against its target's requirements. Before evaluating the spread operand, establish the requirements of each constrained parameter or slot that the spread may supply after overrides. If the implementation can establish that the spread cannot supply a field, that field imposes no requirement on the operand. Thus `Data(...make_fields())` checks `make_fields()` if it may supply `fieldname`, and `Data(...fields)` checks a read of `fields`. [Call-site spread](../spec/02_exec_model.md#invocation)

## Callables and signatures

Expression requirements belong to the callable's call contract. Store the completed requirements on computations and struct-definitions separately from their value shapes, and include them in definition sameness. A `_Callable` implementation exposes its requirements by parameter name through a pure query. An absent entry imposes no requirements. The call evaluator resolves the requirements from the runtime callee before evaluating the supplied arguments and uses them throughout that call. Evaluate arguments in their ordinary source order. Invocation on an already evaluated argument record continues to use value admission. [Callable trait](../spec/01_data_model.md#callable) · [Invocation](../spec/02_exec_model.md#invocation)

A signature carries the same completed requirements as part of the calls it admits. For each parameter supplied by the signature, every expression that meets the signature's requirements must meet the callable's requirements. With independent Boolean flags, each flag required by the callable must also be required by the signature. A callable accepting any expression can therefore satisfy `sig(cond :: {pure=true} : bool)`. A callable requiring purity cannot satisfy `sig(cond: bool)`. The existing input-shape, default, and result checks also apply. Include the completed requirements in signature sameness. [Signatures](../spec/01_data_model.md#signatures)

## `_expect` under this proposal

The bootstrapped `_expect` has the call contract `sig(cond :: {pure=true} : bool)`. It uses ordinary argument evaluation after establishing purity. In test mode, `false` fails the test. Outside test mode, the condition is still checked and evaluated, following the existing argument evaluation of test directives. In both modes, the condition is allowed to diverge, and `_expect` yields no value on normal completion. [Testing bootstrap](../../lib/chirp/boot/05_testing.chirp)
