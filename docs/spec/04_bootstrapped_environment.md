# Chirp: Bootstrapped environment

## Bootstrap scope and registration

Trace startup from the privileged `__chirp_boot` import format through protocol registration. Cover reserved definitions, private bootstrap bindings, and public globals.

## Values, natures, and traits

Cover sameness, nature queries, finite nature creation, and the primitives for creating traits, registering implementations, and retrieving them.

## Membership and set queries

Describe how registering `_Set` connects belonging tests to `belongs` and `belongs_range`. Cover `_any`, the empty set, and natures and traits as sets. The initial environment provides no implicit `_Set` implementation for integers, characters, strings, booleans, or enum values.

## Enumeration, order, and comparison

Cover possible-nature queries, enumerability, finite enumeration, iteration order, and coextensiveness.

## Callables and constructors

Describe `_Callable` through its parameter space, parameter defaults, result space, and invocation operation. Trace the implementations for lambdas and explicit calls to nature constructors.

## Predefined constraints and predicates

Identify the scalar natures, signed and unsigned integer ranges, and callable purity and termination queries exposed by the bootstrap.
