# Design targets

Design targets are draft Chirp programs that show how we want real code to read and work. Use them as reference points when designing the language and standard library. A target can rely on capabilities that are still under design.

Each design target file should begin with a preamble describing the gap between the program and Chirp as it exists in the same checkout. Name the syntax, runtime behavior, or standard-library APIs the program relies on that are missing or differ from what Chirp currently provides. Update the preamble as those gaps change.

- [Lexer](lexer.chirp) exercises string iteration, token collection, and Unicode identifier handling.
- [Conformance runner](test_conformance.chirp) explores the standard-library APIs needed for a future replacement for the Python runner.
