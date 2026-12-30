# Contributing to Veree

Veree is experimental: the language still changes, and a change may be turned down because it does not fit the design in [docs/SPEC.md](docs/SPEC.md). For anything larger than a fix, open an issue first.

## Set up

You need Rust 1.88 or newer and a C compiler. Some tests need more, and skip themselves without it:

| Tool | Needed for |
| --- | --- |
| Z3 (`z3`), a recent version (4.8 is too old; `pip install z3-solver` gets one) | everything about proofs |
| Node.js (`node`) | the JavaScript, WebAssembly and web page targets |
| `clang` | the LLVM target |
| Lean 4 (`lean`) | `veree export --lean` and `@level certified` |

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

All three must pass. The whole test suite takes a long time, so while working run one part, such as `cargo test -p veree-cli --test golden`.

A change to the C the compiler writes, or to its runtime, needs the tests on Linux too: GCC and Clang can disagree about C whose meaning the standard leaves open. With Docker, from the repository's folder:

```sh
docker run --rm -v "$PWD":/in:ro rust:1-trixie bash -c '
  apt-get update -qq && apt-get install -y -qq nodejs clang python3-venv &&
  python3 -m venv /v && /v/bin/pip -q install z3-solver && export PATH=/v/bin:$PATH &&
  mkdir /work && cd /in && tar --exclude=./target -cf - . | tar -xf - -C /work && cd /work &&
  cargo test -p veree-cli --test differential --test memory'
```

## Two compilers

The compiler exists twice: in Rust (`crates/`) and in Veree (`selfhost/`). Tests require the same output from both, down to the text of each error, so a change to the language is made in both. [docs/ITERATING.md](docs/ITERATING.md) lists the steps, and [CLAUDE.md](CLAUDE.md) says where each part is.

## What a change needs

- A golden test in `tests/golden/`, and for a feature an example in `examples/`. Accept new outputs with `cargo insta review`, and read each one.
- An entry in [docs/DECISIONS.md](docs/DECISIONS.md) for every design decision, with its reason.
- After a change to the prover: `VEREE_GUESSES=0..200 cargo test -p veree-cli --test guesses`, which looks for checks called proved that fail.
- Small commits whose message says what changed and why.

## Mistakes in the prover

The worst bug Veree can have is a check called proved that fails when the program runs. If you find one, report it even if you cannot explain it: the program, the command, and what happened.
