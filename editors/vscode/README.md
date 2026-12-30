# Veree for VS Code

Editor support for [Veree](../../README.md) (`.vr` files). Plain JavaScript, no
npm dependencies, no build step.

## What it does

- **Colouring**: comments (`#`, `##` doc comments), strings with `{...}`
  interpolation (the code inside is coloured as code), numbers, units such as
  `f64[m/s]`, keywords and contextual words, contracts, views and styles,
  types, function names, `@level proved` and other attributes, effects after `!`.
- **Language settings**: `#` comments, brackets, auto-closing pairs, indent
  after a line that ends in `:`, folding by indentation, 4 spaces.
- **Diagnostics**: `veree check --json` runs when a file is opened or saved.
  Errors and warnings show their code, message and hint at the right place
  (also for non-ASCII text).
- **Veree: Prove this file** (Command Palette): runs `veree prove --json`, shows
  what could not be proved as Problems with the counterexample hint, and
  reports "proved N of M checks". Needs [Z3](https://github.com/Z3Prover/z3)
  on `PATH`.
- **Format Document**: runs `veree fmt` on a temporary copy and replaces the
  text only when that succeeds, so your file is never rewritten in place and
  never lost.
- **Completion**: the local names in scope with their types, from
  `veree names`. It works only where the file parses, and is silent otherwise.

## Install from this folder

```
code --install-extension ./editors/vscode      # not supported by every VS Code build
```

or copy (or symlink) this folder to `~/.vscode/extensions/veree-lang.veree-0.1.0`
and restart VS Code. You can also open the folder in VS Code and press F5
(Extension Development Host). Nothing here is published to a marketplace.

## Settings

| Setting | Default | Meaning |
|---|---|---|
| `veree.path` | `veree` | The program: a name found on `PATH`, or an absolute path. Machine-scoped, so a workspace cannot set it. |
| `veree.check.enable` | `true` | Check on open and save. |
| `veree.completion.enable` | `true` | Offer local names. |

If `veree` is not found, a message says so and offers to open the setting. The
extension looks `veree` up on `PATH` itself and skips relative entries and
folders of the opened workspace: a `veree` that sits in a repository is never
run unless you put its absolute path in `veree.path`. VS Code started from a
dock or launcher may have a shorter `PATH` than your terminal; if `veree` or
`z3` is only found in the terminal, start VS Code from there or set `veree.path`.

## Untrusted workspaces

Support is limited: colouring and language settings work, but checking,
proving, formatting and completion are off until the workspace is trusted,
because they run `veree` (and Z3) on the file's code. Every call uses
`execFile` with an argument array, never a shell.

## Tests

```
cd editors/vscode && node --test
```

They need Node 20 or later. Tests that run the real `veree` use `VEREE_BIN`,
else `target/debug/veree` or `$CARGO_TARGET_DIR/debug/veree`, and skip if there
is none. The extension itself has been run only against a small stand-in for
the `vscode` module, not in VS Code.

## Licence

Apache-2.0, as the rest of the repository.
