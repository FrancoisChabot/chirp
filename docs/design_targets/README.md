# Design targets

Design targets are draft Chirp programs that show how we want real code to read and work.

Each design target file should begin with a preamble describing the gap between the program and Chirp as it exists in the same checkout. Name the syntax, runtime behavior, or standard-library APIs the program relies on that are missing or differ from what Chirp currently provides. Update the preamble as those gaps change.

Graduated design targets:
- [07_lexer.chirp](../../examples/07_lexer.chirp) (runnable CLI example in [examples/](../../examples/README.md))
- [test_conformance.chirp](../../scripts/test_conformance.chirp) (runnable conformance test runner in [scripts/](../../scripts/README.md))
