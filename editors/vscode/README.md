# Veri for VS Code

Editor support for [Veri](../../README.md) (`.vr` files). Plain JavaScript, no
npm dependencies, no build step.

## What it does

- **Colouring**: comments (`#`, `##` doc comments), strings with `{...}`
  interpolation (the code inside is coloured as code), numbers, units such as
  `f64[m/s]`, keywords and contextual words, contracts, views and styles,
  types, function names, `@level proved` and other attributes, effects after `!`.
- **Language settings**: `#` comments, brackets, auto-closing pairs, indent
  after a line that ends in `:`, folding by indentation, 4 spaces.
- **Diagnostics**: `veri check --json` runs when a file is opened or saved.
  Errors and warnings show their code, message and hint at the right place
  (also for non-ASCII text).
- **Veri: Prove this file** (Command Palette): runs `veri prove --json`, shows
  what could not be proved as Problems with the counterexample hint, and
  reports "proved N of M checks". Needs [Z3](https://github.com/Z3Prover/z3)
  on `PATH`.
- **Format Document**: runs `veri fmt` on a temporary copy and replaces the
  text only when that succeeds, so your file is never rewritten in place and
  never lost.
- **Completion**: the local names in scope with their types, from
  `veri names`. It works only where the file parses, and is silent otherwise.

## Install from this folder

```
code --install-extension ./editors/vscode      # not supported by every VS Code build
```

or copy (or symlink) this folder to `~/.vscode/extensions/veri-lang.veri-0.1.0`
and restart VS Code. You can also open the folder in VS Code and press F5
(Extension Development Host). Nothing here is published to a marketplace.

## Settings

| Setting | Default | Meaning |
|---|---|---|
| `veri.path` | `veri` | The program: a name found on `PATH`, or an absolute path. Machine-scoped, so a workspace cannot set it. |
| `veri.check.enable` | `true` | Check on open and save. |
| `veri.completion.enable` | `true` | Offer local names. |

If `veri` is not found, a message says so and offers to open the setting. The
extension looks `veri` up on `PATH` itself and skips relative entries and
folders of the opened workspace: a `veri` that sits in a repository is never
run unless you put its absolute path in `veri.path`. VS Code started from a
dock or launcher may have a shorter `PATH` than your terminal; if `veri` or
`z3` is only found in the terminal, start VS Code from there or set `veri.path`.

## Untrusted workspaces

Support is limited: colouring and language settings work, but checking,
proving, formatting and completion are off until the workspace is trusted,
because they run `veri` (and Z3) on the file's code. Every call uses
`execFile` with an argument array, never a shell.

## Tests

```
cd editors/vscode && node --test
```

They need Node 20 or later. Tests that run the real `veri` use `VERI_BIN`,
else `target/debug/veri` or `$CARGO_TARGET_DIR/debug/veri`, and skip if there
is none. The extension itself has been run only against a small stand-in for
the `vscode` module, not in VS Code.

## Licence

MIT OR Apache-2.0, as the rest of the repository.
