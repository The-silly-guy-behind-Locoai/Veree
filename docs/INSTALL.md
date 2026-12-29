# Installing Veri

There is no release yet: until the first one, install [from source](#from-source) or with Homebrew's `--HEAD`. The command is `veri` however you install it.

## pip

macOS 13 or newer, and Linux with glibc 2.28 or newer (on Arm64: 2.38 or newer, see below).

```sh
python3 -m venv ~/.veri
~/.veri/bin/pip install veri-lang
~/.veri/bin/veri run hello.vr
```

The environment does not have to be activated. `pipx install veri-lang` and `uv tool install veri-lang` make such an environment and put `veri` on the PATH by themselves. The package brings its own Z3, so `veri prove` works at once.

On Arm64 Linux with glibc 2.34 to 2.37 (Debian 12, Ubuntu 22.04), the newest `z3-solver` has no wheel, and pip starts to compile Z3, which takes very long. Add `--only-binary z3-solver` to get an older version that has one.

## Homebrew

```sh
brew install --HEAD OWNER/veri/veri    # from the main branch, compiled on your machine
```

Z3 comes with it. The full name `OWNER/veri/veri` (account, tap, formula) tells Homebrew that you trust this formula, which it asks for outside its own collection. After the first release, leave `--HEAD` out to get that.

## From source

You need Rust 1.88 or newer and a C compiler. In the repository's folder:

```sh
cargo install --locked --path crates/veri-cli    # puts veri into ~/.cargo/bin
pip install .                                    # or: as a Python package, with Z3
```

## What each command needs

`veri` itself needs nothing: the standard library and the runtimes are inside it.

| To use | You need |
| --- | --- |
| `check`, `fmt`, `run`, `test`, `explain` and the other commands | nothing more |
| `prove`, `check --strength`, `build --proved`, `diff`, `publish`, code at `@level proved` | Z3, 4.15.4 or newer (comes with pip and Homebrew); older ones are much slower and find fewer counterexamples |
| `build --target c`, `--target native`, `run` of a program that uses HTTPS | a C compiler: `cc`, or the one `$CC` names. On macOS `xcode-select --install`, on Debian and Ubuntu `apt install build-essential` |
| `build --target llvm` | `clang`, or the one `$CLANG` names |
| running what `--target js` and `--target wasm` build | Node.js 20 or newer |
| running what `--target wasi` builds | a WASI runtime such as `wasmtime` |
| opening what `--target web` builds | a browser |
| checking the proofs that `export --lean` writes, code at `@level certified` | Lean 4 (`lean` on the PATH or in `~/.elan/bin`, or `$VERI_LEAN`) |

`veri` runs the Z3 that `$VERI_Z3` names; else the `z3` in its own folder, which is where pip puts it; else the `z3` on the PATH.

`VERI_DRIVER=veri` (the compiler written in Veri) also needs the folder `selfhost/` of the repository, which the packages leave out: set `VERI_SELFHOST` to it.

## Uninstalling

| Installed with | Remove with |
| --- | --- |
| pip, in `~/.veri` | `rm -r ~/.veri` |
| pip, elsewhere | `pip uninstall veri-lang z3-solver` |
| pipx, uv | `pipx uninstall veri-lang`, `uv tool uninstall veri-lang` |
| Homebrew | `brew uninstall veri`, then `brew autoremove` and `brew untap OWNER/veri` |
| cargo | `cargo uninstall veri-cli` |

Veri keeps Z3's answers in `~/.cache/veri` (or `$XDG_CACHE_HOME/veri`, or `$VERI_CACHE`). Delete that folder too.
