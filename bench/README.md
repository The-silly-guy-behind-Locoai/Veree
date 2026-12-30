# Veree benchmark

A benchmark of how well an AI model writes Veree, a language made for AI to write (see the repository's README). It holds 40 problems in 5 tiers of 8, a guide that goes into each prompt, a grader that uses the real compiler, and a script that writes the prompts.

**There are no results yet.** Nobody has sent these prompts to a model. The reference solutions in `problems/*/reference.vr` were written by the AI that wrote the benchmark, and are checked by the tests only to show that the grader accepts correct answers and rejects wrong ones. Do not read them as model scores.

## What is here

```
GUIDE.md          the language guide (about 4,000 words); every sample in it is checked by test_bench.py
prompt.py         writes the prompts, and turns model answers into .vr files
grade.py          grades a folder of solutions with the real `veree`
test_bench.py     unittest: references, wrong solutions, guide samples, extraction, refusals
page_driver.mjs   a copy of the compiler's page test driver (a stand-in DOM for Node.js)
benchlib/         the helpers of the scripts (python 3 standard library only)
problems/NN_name/
    task.md         the statement a model gets (with signatures, examples, fixed contracts)
    reference.vr    a correct solution
    tests.json      tier, kind, required items, hidden tests, effects, expected result of each wrong solution
    wrong_N.vr      plausible wrong solutions the grader must reject
```

The tiers: (1) plain functions on numbers, text and floats; (2) data types, `match`, `Option`/`Result`, methods, ownership of arrays, generics and function values; (3) loops with contracts that `veree prove` must prove, the contract fixed by the task; (4) the standard library, text parsing, untrusted input from `read_line()`, `Html.escape`; (5) larger programs (a ledger, a generic queue, matrices, traits) and four pages (`view`s with `invariant`s that must be proved).

## How to use it

You need the `veree` binary (`cargo build` in the repository gives `target/debug/veree`), `z3` (for proofs), `node` (for pages), and Python 3. Nothing else is installed or downloaded, and none of the scripts calls a model or any network service.

1. Write the prompts: `python3 prompt.py write prompts/`. Each `prompts/NN_name.txt` is the complete text to send: a short header, the whole guide, the task, and the answer format.
2. Send each prompt to the model you want to test, **one attempt each**, by any means you like. Save each answer as `answers/NN_name.txt` (the file name is the problem's folder name).
3. Extract the programs: `python3 prompt.py extract answers/ solutions/`. The code is the last fenced block tagged `veree` (else the last block, else the whole text).
4. Grade: `python3 grade.py --veree /path/to/veree solutions/ --json results.json`. It prints a table and writes the JSON. `--only 17_odd_sum 18_bounded_total` grades some problems. A missing file is `missing`.

Check the benchmark itself with `VEREE=/path/to/veree python3 test_bench.py` (a few minutes: it proves).

## What the grader does with a solution

For each problem, in a temporary folder with time limits:

1. `veree fmt` rewrites the layout (layout is not measured). A syntax error is `does not compile`.
2. **Effects are checked before anything runs.** The token stream is scanned for calls of `read_file`, `write_file`, `run_program`, `exchange`, `open_port`, `random`, `now`, `exit`, `program_args` and for `use std.http`; the effects written in signatures are read; and the compiler's own effect inference is used on a copy where every function is `pub` (the checker then reports each effect a function has but does not list, `V0130`, even for private helpers). A problem allows `io` and `diverge` (only `io` where a proof is required); a solution with any other effect, or with an `unsafe:` block (which would trust instead of prove), is `refused` and is never run. A variable that merely has the name of a built-in is fine: only calls count.
3. For problems that ask for functions: the solution's own `fn main` is cut out and the grader's is appended. The required signatures must be unchanged and, where the task fixes a contract, the `requires` lines must be identical and every `ensures` line of the reference must be present (the `invariant` lines of a view too). Otherwise `contract changed`. This compares the syntax trees printed by `veree ast`, so spacing does not matter.
4. `veree check` must pass (`does not compile`).
5. Hidden tests (`tests.json`): functions are called by a generated `main` that prints `true` for each case; programs get an input and must print exactly the expected output; pages are built with `veree build --target web`, driven with clicks and typing, and compared on their visible texts (texts, button and link labels, field values, in order; layout and styles are not compared). A failed test or a runtime error is `wrong answer`; running over the time limit is `timeout`.
6. Where a proof is required, `veree prove` must report no error: otherwise `not proved`.

The first failing step decides. `solved` needs every step.

## The score

The score is the **percentage of problems `solved`** with one attempt each (also shown per tier). Nothing else is counted; partial credit does not exist. `refused` counts as not solved.

## Limits you should know

- The problems and the reference solutions were written by an AI (and checked with the compiler, not by an independent human). Some statements may be ambiguous in ways the tests did not reveal, and the hidden tests may reject a reasonable reading.
- One run is noisy: a model's answer varies from run to run, and 40 problems is a small sample. Run several attempts, and compare models only when the gap is large.
- The problems become public once this folder is shared, and may enter training data. Treat old scores with suspicion and write new problems for new comparisons.
- The tests cannot prove an answer correct. They compare results on a few dozen inputs, and a solution can pass them and still be wrong elsewhere. Proof tasks fix the contract so that a model cannot weaken it, but the contract itself says only part of what the task asks (tests cover the rest).
- Pages are tested in a stand-in DOM, not in a browser.
- The effect refusal is static (tokens, signatures and the compiler's inference), and a solution runs unsandboxed as the grading user, inside a temporary folder with time, CPU and file-size limits. Do not run untrusted answers on a machine you care about without a container.
- The interpreter is the only runner: the grader does not build native code.

## Adding a problem

Make `problems/NN_name/` with the files above. `tests.json` keys: `tier`; `kind` (`functions`, `program` or `page`); `functions` (the items whose signature must be unchanged: functions or views); `contract` (compare `requires`/`ensures`/`invariant` too); `prove`; `effects` (allowed effects, default `["io", "diverge"]`); `cases` (Veree boolean expressions for `functions`, `{stdin, stdout}` for `program`, `{actions, expect}` for `page`); `prelude` (Veree helpers the cases use, for example to call a function with `&mut`); `timeout`; `expect_wrong` (the status word each `wrong_N.vr` must get). Run `test_bench.py`.
