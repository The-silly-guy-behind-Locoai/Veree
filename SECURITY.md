# Security

Veree is experimental and has had no outside security review. Do not use it to protect anything that matters.

Please report these privately, with "Report a vulnerability" on the repository's Security tab, and not in a public issue:

- a program the compiler accepts that reads or writes memory it should not;
- text from outside (`Untrusted`) that reaches SQL, HTML, a shell or a file path without being checked, or a `Secret` that can be printed;
- a flaw in the TLS or HTTP code in `crates/veree-codegen-c` or `std.http`.

A check that `veree prove` calls proved and that fails is a bug in the prover. Report it as an ordinary issue.
