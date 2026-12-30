# Installing Veree

There is no release yet: until the first one, install [from source](#from-source) or with Homebrew's `--HEAD`. The command is `veree` however you install it.

## pip

macOS 13 or newer, and Linux with glibc 2.28 or newer (on Arm64: 2.38 or newer, see below).

```sh
python3 -m venv ~/.veree
~/.veree/bin/pip install veree-lang
~/.veree/bin/veree run hello.vr
```

The environment does not have to be activated. `pipx install veree-lang` and `uv tool install veree-lang` make such an environment and put `veree` on the PATH by themselves. The package brings its own Z3, so `veree prove` works at once.

On Arm64 Linux with glibc 2.34 to 2.37 (Debian 12, Ubuntu 22.04), the newest `z3-solver` has no wheel, and pip starts to compile Z3, which takes very long. Add `--only-binary z3-solver` to get an older version that has one.

## Homebrew

```sh
brew install --HEAD OWNER/veree/veree    # from the main branch, compiled on your machine
```

Z3 comes with it. The full name `OWNER/veree/veree` (account, tap, formula) tells Homebrew that you trust this formula, which it asks for outside its own collection. After the first release, leave `--HEAD` out to get that.

## From source

You need Rust 1.88 or newer and a C compiler. In the repository's folder:

```sh
cargo install --locked --path crates/veree-cli    # puts veree into ~/.cargo/bin
pip install .                                    # or: as a Python package, with Z3
```

## What each command needs

`veree` itself needs nothing: the standard library and the runtimes are inside it.

| To use | You need |
| --- | --- |
| `check`, `fmt`, `run`, `test`, `explain` and the other commands | nothing more |
| `prove`, `check --strength`, `build --proved`, `diff`, `publish`, code at `@level proved` | Z3, 4.15.4 or newer (comes with pip and Homebrew); older ones are much slower and find fewer counterexamples |
| `build --target c`, `--target native`, `run` of a program that uses HTTPS | a C compiler: `cc`, or the one `$CC` names. On macOS `xcode-select --install`, on Debian and Ubuntu `apt install build-essential` |
| `build --target llvm` | `clang`, or the one `$CLANG` names |
| running what `--target js` and `--target wasm` build | Node.js 20 or newer |
| running what `--target wasi` builds | a WASI runtime such as `wasmtime` |
| opening what `--target web` builds | a browser |
| checking the proofs that `export --lean` writes, code at `@level certified` | Lean 4 (`lean` on the PATH or in `~/.elan/bin`, or `$VEREE_LEAN`) |

`veree` runs the Z3 that `$VEREE_Z3` names; else the `z3` in its own folder, which is where pip puts it; else the `z3` on the PATH.

`VEREE_DRIVER=veree` (the compiler written in Veree) also needs the folder `selfhost/` of the repository, which the packages leave out: set `VEREE_SELFHOST` to it.

## Uninstalling

| Installed with | Remove with |
| --- | --- |
| pip, in `~/.veree` | `rm -r ~/.veree` |
| pip, elsewhere | `pip uninstall veree-lang z3-solver` |
| pipx, uv | `pipx uninstall veree-lang`, `uv tool uninstall veree-lang` |
| Homebrew | `brew uninstall veree`, then `brew autoremove` and `brew untap OWNER/veree` |
| cargo | `cargo uninstall veree-cli` |

Veree keeps Z3's answers in `~/.cache/veree` (or `$XDG_CACHE_HOME/veree`, or `$VEREE_CACHE`). Delete that folder too.
