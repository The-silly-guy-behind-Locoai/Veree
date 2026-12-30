# Veree

Veree is a systems language with Python-style syntax, Rust-style safety and built-in contracts and proofs, designed for AI to write. This package installs its compiler: the command `veree`. It holds no Python modules.

```sh
veree run hello.vr                 # check the program, then run it
veree prove hello.vr               # prove with Z3 that no runtime check can fail
veree build --target c hello.vr    # compile it to C and build it with cc
```

`veree prove` uses the Z3 that the `z3-solver` package installs beside `veree`. Building for C or native code needs a C compiler, running programs built for JavaScript or WebAssembly needs Node.js 20 or newer, and only `veree export --lean` uses Lean 4.

**Veree is experimental.** The language still changes; do not rely on it for anything that matters yet.
