# Veri

Veri is a systems language with Python-style syntax, Rust-style safety and built-in contracts and proofs, designed for AI to write. This package installs its compiler: the command `veri`. It holds no Python modules.

```sh
veri run hello.vr                 # check the program, then run it
veri prove hello.vr               # prove with Z3 that no runtime check can fail
veri build --target c hello.vr    # compile it to C and build it with cc
```

`veri prove` uses the Z3 that the `z3-solver` package installs beside `veri`. Building for C or native code needs a C compiler, running programs built for JavaScript or WebAssembly needs Node.js 20 or newer, and only `veri export --lean` uses Lean 4.

**Veri is experimental.** The language still changes; do not rely on it for anything that matters yet.
