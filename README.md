# Veri

Veri is a systems language with Python-style syntax, Rust-style safety, and built-in contracts. It is designed for AI to write: short syntax, exactly one way to write each thing, one canonical format, and errors as structured data.

This repository holds the phase 1 compiler, written in Rust. Phase 1 covers a small core: functions, structs, sum types, arrays, strings with interpolation, distinct types, contracts checked at runtime, a tree-walking interpreter, and a C backend.

The full language design is in [docs/SPEC.md](docs/SPEC.md). What phase 1 covers is in [docs/PHASE1.md](docs/PHASE1.md).

## Build

You need Rust (stable, 1.85 or newer for the 2024 edition) and a C compiler available as `cc`.

```sh
cargo build --release
# the binary is target/release/veri
```

## Commands

Every command takes one `.vr` file.

| Command | What it does |
| --- | --- |
| `veri tokens file.vr` | Print the token stream, including INDENT and DEDENT |
| `veri ast file.vr` | Print the parsed syntax tree |
| `veri fmt file.vr` | Rewrite the file into its canonical layout |
| `veri check file.vr` | Check syntax, formatting, names and types. Add `--json` for machine-readable errors |
| `veri run file.vr` | Check, then run with the interpreter |
| `veri build --target c file.vr` | Check, then write `file.c` and compile it with `cc` to `file` |

## Tests

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

## Docs

- [docs/SPEC.md](docs/SPEC.md): full language specification
- [docs/PHASE1.md](docs/PHASE1.md): the subset built in phase 1
- [docs/PLAN.md](docs/PLAN.md): milestones and long-term plan
- [docs/DECISIONS.md](docs/DECISIONS.md): design decisions and their reasons
- [docs/ITERATING.md](docs/ITERATING.md): checklist for changing a language feature
