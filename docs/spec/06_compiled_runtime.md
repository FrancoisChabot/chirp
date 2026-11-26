# Chirp: Compiled runtime

## Value representation and layout

Describe how proven constraints inform storage choices, including fixed-width representations for bounded integers, while preserving intrinsic nature and sameness.

## Calls, captures, and construction

Describe how compiled calls supply parameters, access captured values, and construct structs while preserving completion behavior.

## Branches and iteration

Cover runtime sameness and membership tests for ordered match arms, iteration over enumerable values, and the effect of established facts on emitted checks.

## Promises and panics

Specify the observable behavior of a retained promise check and the termination of a compiled program on panic.

## Address ranges and dereferencing

Outline the runtime interpretation of memory spans and the relationship between pointers, iterators, and the proposed `_Dereferenceable` trait.
