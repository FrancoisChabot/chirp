# Design targets

Design targets are draft Chirp programs that show how we want real code to read and work.

Each design target file should begin with a preamble describing the gap between the program and Chirp as it exists in the same checkout. Name the syntax, runtime behavior, or standard-library APIs the program relies on that are missing or differ from what Chirp currently provides. Update the preamble as those gaps change.

- [Conformance runner](test_conformance.chirp) explores the standard-library APIs needed for a future replacement for the Python runner.

Graduated design targets now live in [examples/](../../examples/README.md) (including [07_lexer.chirp](../../examples/07_lexer.chirp)).
