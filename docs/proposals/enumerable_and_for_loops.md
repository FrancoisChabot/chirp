# Enumeration and for loops

Proposed rules for the [bootstrapped environment](../spec/04_bootstrapped_environment.md#enumeration-order-and-comparison) and [core iteration syntax](../spec/03_core_language.md#conditional-evaluation-and-iteration).

## Protocol

Expose two nature-level traits, _Enumerable for sources and _Cursor for cursor values. Every method below is pure, uses a positional receiver named self of the implementing nature, respects sameness, and yields a value on normal completion.

| Trait | Operation | Domain and result |
| --- | --- | --- |
| _Enumerable | can_enumerate(self) | Every receiver. A terminating Boolean decision about this source. |
| _Enumerable | is_finite(self) | Every receiver. A terminating Boolean certificate that this enumeration reaches its end. |
| _Enumerable | start(self) | Every receiver for which can_enumerate is true. Yields a cursor implementing both _Cursor and _Dereferenceable. |
| _Cursor | next(self) | Every dereferenceable cursor for which can_deref is true. Yields a cursor of the same nature. |

The initial cursor represents the first position, including the end for an empty source. An end cursor has can_deref false. For a live cursor deref yields its current element and next yields the following position. Cursors are immutable values. Reading the same cursor twice in the same registry state yields the same element whenever both reads return normally.

The public queries `_is_enumerable(pos v)` and `_is_finite(pos v)` accept any value. The first tests trait implementation, then can_enumerate. The second requires the first query to succeed and then consults is_finite. A missing implementation or false guard yields false. A true finiteness certificate is an **obligation** that uninterrupted traversal, including start, tests, reads and advances, finishes normally after finitely many elements. False permits either infinite traversal or an uncertified finite traversal. The loop never needs this certificate. Positive enumerability and finiteness decisions have to survive permitted registry extensions when used as persistent facts. An absence-based negative decision follows the ordinary sealing and exclusion rules.

For a set source, the implementation has the **obligation** that yielded elements belong to the source, that no two yielded elements are the same, and that a traversal reaching its end covers the whole set in a fixed registry state. An infinite enumeration in a fixed state that keeps making progress must eventually visit each element. These requirements permit divergence in an uncertified filter test. Non-set collections may repeat elements. A traversal in an open environment may retain only facts valid across intervening registry effects. Each yielded set element must belong at the time it is bound. No set coverage claim spans a change to the source's extension.

## Built-in sources

| Source | Enumeration |
| --- | --- |
| Sequence or string value | Finite, in increasing index order, including duplicates. Strings yield characters. |
| Enumerated set | Each distinct entry once. For a common nature with _Orderable, use ascending order. Otherwise the order is unspecified. |
| bool, enum-definition, minted finite nature | All values once. For bool use false then true. Enum and minted order is unspecified. |
| char and character ranges | Ascending code point order, including exactly the admitted code points. |
| int | 0, 1, −1, 2, −2, and so on. |
| Integer range | From the least admitted integer upward when lower-bounded. With only an upper bound, start at the greatest admitted integer and descend. A two-bound range is finite, possibly empty. |
| Other ordered ranges | No built-in enumeration. An ordering alone supplies no successor. |
| Empty sequence shape or homogeneous sequence set over the literal empty set | A single element, the empty sequence. |

For the finite traversals in the table, the built-in implementation MUST certify finiteness. Sorting relies on the orderable implementation’s existing **obligation** to complete normally and supply a total order consistent with sameness. An observed contradiction traps in Dynamic Chirp. For int and one-sided integer ranges the query returns false.

A predicate set over an enumerable domain filters that domain in its traversal order. An intersection takes the first certified finite enumerable operand in left-to-right order and filters it against the other. It is unavailable if neither operand qualifies. Difference uses its existing intersection-with-complement expansion. A complement on its own has no built-in enumeration. A union requires two enumerable operands. Alternate pulling one element from each, starting on the left, omit already yielded values by sameness, and drain the surviving stream once the other ends. This avoids starving the right operand when the left stream is infinite and productive. Filters certify finiteness only with a finite traversal and a guaranteed normally completing test over the driving domain. Unions certify it when both operands do. Other built-in sources have no enumeration unless explicitly specified. User collections participate by registering the protocols under the proposed [module authority rules](modules_and_declaration_modifiers.md#registry-authority).

## Evaluation

Reserve the complete word `in` for the uniform collection form. The set form additionally requires the source to belong to the set trait. The existing ASCII spelling `_in` remains equivalent to the belonging symbol, including in a loop head.

```bnf
<loop-head> ::= "while" "(" <expression> ")"
              | "for" "(" IDENT "in" <expression> ")"
              | "for" "(" IDENT "∈" <expression> ")"
```

1. Evaluate the source expression exactly once. For the set form check its set requirement first. Require a successful enumerability test and call start once. Failure of either requirement is an **error**.
2. Check can_deref on the current cursor. False ends the loop without yielding a value. Otherwise invoke deref once, using that successful guard. For the set form, test whether the result belongs to the original source in the current registry state before binding. False is an observed contradiction of the enumeration **obligation**. Divergence, **panic**, or **error** from that test propagates. The finiteness certificate covers protocol traversal and does not certify this extra test. Bind the result to a fresh immutable local for this iteration. The loop body sees this binding under the normal lexical shadowing rules.
3. Evaluate the body in statement context. Fallthrough and a continue targeting this loop advance the current cursor exactly once with next, then resume at step 2. A break targeting this loop exits without advancing. A return, outer transfer, divergence, **panic**, or **error** propagates without an extra advance.

The built-in enumerable and cursor implementations are fixed. Select the enumerated-set order when starting traversal and retain it for that cursor, including if the body later registers an ordering. A live cursor's protocol domain must persist across permitted registry extensions between its test and advance. This is an **obligation** of the cursor implementation. Each binding can use the selected deref operation's sound result range for the current receiver record. The set form also establishes belonging to the source for as long as the fact is stable. The collection form performs only the protocol traversal, even when its source is a set. A fresh binding may always use a stable wider constraint. Before persisting a narrower result, apply the [registry stability rules](../spec/02_exec_model.md#registry-stability-of-constraints). Static Chirp establishes method admission and source requirements over all reachable paths in its frozen environment. It may assume the protocol **obligations**. Any optimization of the set test must preserve its observable outcome, including divergence and **panic**.

For example, `for (x in [2, 2])` visits 2 twice. Using the set form on that ordinary sequence is an **error**. Both forms over `{3, 1, 2}` visit 1, 2, 3. Breaking on the first value of `for (x ∈ >=5)` visits only 5 and requires no advance.

If a loop body registers `T` for `int` while traversing `{1, 2} ∩ ~T`, any subsequent integer yielded by the cursor violates the enumeration **obligation**. The set form traps before entering the next iteration.
