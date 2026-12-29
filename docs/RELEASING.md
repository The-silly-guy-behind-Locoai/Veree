# Making a release

[INSTALL.md](INSTALL.md) is for users; this is for whoever releases Veri. The workflow [release.yml](../.github/workflows/release.yml) has never run: rehearse it first.

## Where things are set

| What | Where |
| --- | --- |
| Version | `version` in the first lines of `Cargo.toml`; the wheel, the tag and the formula follow it |
| Name on PyPI | `name` in `pyproject.toml`. The documents that show the command (`docs/INSTALL.md`) repeat it |
| Name in Homebrew | the file name `veri.rb` and its class `Veri`: they must match (`veri-lang.rb` has the class `VeriLang`) |
| Repository's address | `OWNER` in `packaging/homebrew/` and `docs/INSTALL.md` |
| Command | `[[bin]]` in `crates/veri-cli/Cargo.toml` |

## Once, before the first release

- [ ] Decide the licence and add the missing text. `Cargo.toml` and `pyproject.toml` say `MIT OR Apache-2.0`, but the repository holds only the Apache text, as `LICENSE`. Files named `LICENSE*` at the top go into the wheel and the source distribution by themselves.
- [ ] Decide how to pass on the licences of the crates inside the program (`cargo tree -p veri-cli -e normal --format '{p} {l}'`): `ariadne` and `zmij` are MIT only, which asks for their notice with every copy. A file `LICENSE-THIRD-PARTY` at the top would go into the wheel.
- [ ] Choose the name on PyPI. `veri` was not in use when this was written, but PyPI refuses names that look like an existing one (it reads `l`, `i` and `1` as the same), and `verl` exists.
- [ ] Replace `OWNER` in the files named above.
- [ ] Make the repository public. Homebrew downloads from it without an account.
- [ ] On PyPI, make an account with two-factor login, and under Publishing add a *pending publisher*: the project's name, the repository's owner and name, workflow `release.yml`, environment `pypi`. No token is made or stored. This does not reserve the name until the first upload.
- [ ] In the repository's settings, make an environment called `pypi`, with yourself as required reviewer and only tags `v*` allowed.
- [ ] Make the tap (below).

## Each release

1. Set `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and commit both.
2. Rehearse: start the workflow *release* by hand on `main`. It builds the four wheels and the source distribution, installs each in a clean environment and runs `packaging/smoke-test.sh`; it releases nothing.
3. `git tag v0.1.0 && git push origin v0.1.0`. The workflow does the same again and attaches the files to a draft release.
4. Read the draft, try one of its wheels, and publish it.
5. For PyPI, start the workflow by hand once more: choose the tag, not a branch, and tick `publish_to_pypi`. It uploads the files of the published release, the same bytes. A version on PyPI cannot be replaced, only yanked.
6. Update the formula in the tap (below).
7. Install from both places on a machine that has never seen Veri, and run `packaging/smoke-test.sh`.

Only upload files that the workflow built. A program holds the paths of the folder it was built in, so one built on your machine shows your user name.

## By hand

```sh
python3 -m venv /tmp/tools && /tmp/tools/bin/pip install maturin
/tmp/tools/bin/maturin build --release --out dist    # a wheel for this machine
/tmp/tools/bin/maturin sdist --out dist              # the source distribution
python3 -m venv /tmp/clean && /tmp/clean/bin/pip install dist/*.whl
packaging/smoke-test.sh /tmp/clean/bin/veri
```

## The Homebrew tap

A tap is a repository named `homebrew-SOMETHING`; `OWNER/veri` in a `brew` command means `github.com/OWNER/homebrew-veri`. `packaging/homebrew/` holds what goes into it. To make it: create that repository, empty and public, copy the contents of `packaging/homebrew/` into it, commit and push.

The formula has no `url` until there is something to download: only `brew install --HEAD OWNER/veri/veri` works. At the first release:

1. Get the checksum of the archive that GitHub makes of the tag:
   `curl -fsSL https://github.com/OWNER/Veri/archive/refs/tags/v0.1.0.tar.gz | shasum -a 256`
2. In `Formula/veri.rb`, put these lines in the place of the comment above `license`:
   ```ruby
   url "https://github.com/OWNER/Veri/archive/refs/tags/v0.1.0.tar.gz"
   sha256 "the 64 digits of step 1"
   ```
   Homebrew reads the version from the address. Later releases change the same two lines.
3. Check it in the tap: `brew style OWNER/veri/veri`, `brew audit --strict --online OWNER/veri/veri`, `brew install --build-from-source OWNER/veri/veri`, `brew test OWNER/veri/veri`.
4. Copy the changed formula back into `packaging/homebrew/`, commit and push the tap.

Everybody compiles Veri on their own machine this way, which takes a few minutes. The main collection, homebrew-core, wants projects that are well known; a tap has no such rule.
