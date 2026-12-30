#!/usr/bin/env python3
"""Tests of the Veree benchmark. Needs the veree binary (set VEREE, or have it
as ../target/debug/veree, ../target/release/veree or on the PATH), z3 and
node.   python3 test_bench.py      (takes some minutes: it proves)"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import grade  # noqa: E402
import prompt  # noqa: E402
from benchlib import effects, guide, pages, spec  # noqa: E402
from benchlib.answers import extract_code  # noqa: E402
from benchlib.grading import Grader, load_problems  # noqa: E402

PROBLEMS = os.path.join(HERE, "problems")


def find_veree():
    candidates = [os.environ.get("VEREE"), shutil.which("veree")]
    for kind in ("debug", "release"):
        candidates.append(os.path.join(HERE, "..", "target", kind, "veree"))
    for path in candidates:
        if path and os.path.isfile(path):
            return os.path.abspath(path)
    raise unittest.SkipTest("no veree binary: set VEREE")


VEREE = None
GRADER = None
PROBLEM_LIST = load_problems(PROBLEMS)
BY_NAME = {p.name: p for p in PROBLEM_LIST}


def setUpModule():
    global VEREE, GRADER
    VEREE = find_veree()
    GRADER = Grader(VEREE)


def tearDownModule():
    if GRADER:
        GRADER.close()


class Structure(unittest.TestCase):
    def test_forty_problems_in_five_tiers(self):
        self.assertEqual(len(PROBLEM_LIST), 40)
        for tier in range(1, 6):
            self.assertEqual(sum(1 for p in PROBLEM_LIST if p.tier == tier), 8, "tier %d" % tier)

    def test_each_problem_has_its_files(self):
        for p in PROBLEM_LIST:
            for name in ("task.md", "reference.vr", "tests.json", "wrong_1.vr"):
                self.assertTrue(os.path.isfile(os.path.join(p.folder, name)), p.name + "/" + name)
            self.assertTrue(p.meta["cases"], p.name)
            self.assertEqual(
                sorted(p.meta["expect_wrong"]),
                sorted(f for f in os.listdir(p.folder) if f.startswith("wrong_")),
                p.name,
            )
            task = p.read("task.md")
            for name in p.meta.get("functions", []):
                self.assertIn(name, task, "%s: task.md never names %s" % (p.name, name))

    def test_tasks_do_not_mention_the_reference(self):
        for p in PROBLEM_LIST:
            self.assertNotIn("reference", p.read("task.md").lower(), p.name)


class References(unittest.TestCase):
    def test_every_reference_solves_its_problem(self):
        for p in PROBLEM_LIST:
            with self.subTest(problem=p.name):
                result = GRADER.grade_text(p, p.read("reference.vr"))
                self.assertEqual(result["status"], "solved", result["detail"])


class WrongSolutions(unittest.TestCase):
    def test_every_wrong_solution_is_rejected_with_the_expected_word(self):
        for p in PROBLEM_LIST:
            for name, want in sorted(p.meta["expect_wrong"].items()):
                with self.subTest(problem=p.name, wrong=name):
                    result = GRADER.grade_text(p, p.read(name))
                    self.assertEqual(result["status"], want, result["detail"])

    def test_every_status_word_is_used_by_some_wrong_solution(self):
        used = {w for p in PROBLEM_LIST for w in p.meta["expect_wrong"].values()}
        for word in ("wrong answer", "not proved", "contract changed", "does not compile", "timeout"):
            self.assertIn(word, used)

    def test_a_missing_solution_is_missing(self):
        result = GRADER.grade_file(PROBLEM_LIST[0], os.path.join(tempfile.gettempdir(), "no-such-file.vr"))
        self.assertEqual(result["status"], "missing")

    def test_a_solution_with_a_syntax_error_does_not_compile(self):
        result = GRADER.grade_text(BY_NAME["01_digit_sum"], "fn digit_sum(n: i64) -> i64:\n    n +\n")
        self.assertEqual(result["status"], "does not compile")

    def test_a_solution_with_its_own_main_is_graded_on_its_functions(self):
        p = BY_NAME["01_digit_sum"]
        text = p.read("reference.vr") + "\nfn main():\n    print(digit_sum(12))\n"
        self.assertEqual(GRADER.grade_text(p, text)["status"], "solved")

    def test_weakening_a_contract_is_caught_even_when_the_proof_passes(self):
        p = BY_NAME["19_argmax"]
        weak = p.read("reference.vr").replace("    ensures forall j in 0..xs.len: xs[j] <= xs[result]\n", "")
        self.assertNotEqual(weak, p.read("reference.vr"))
        self.assertEqual(GRADER.grade_text(p, weak)["status"], "contract changed")

    def test_adding_a_requires_is_caught(self):
        p = BY_NAME["17_odd_sum"]
        text = p.read("reference.vr").replace("    requires 0 <= n <= 1000\n", "    requires 0 <= n <= 10\n")
        self.assertEqual(GRADER.grade_text(p, text)["status"], "contract changed")

    def test_unsafe_trusted_block_is_refused(self):
        p = BY_NAME["17_odd_sum"]
        text = (
            "pub fn odd_sum(n: i64) -> i64:\n    requires 0 <= n <= 1000\n    ensures result == n * n\n"
            "    unsafe:\n        trusted ensures result == n * n\n        n * n\n"
        )
        result = GRADER.grade_text(p, text)
        self.assertEqual(result["status"], "refused", result["detail"])


class Effects(unittest.TestCase):
    """Solutions that use effects a task does not allow are refused before
    anything of them runs: the marker files must never appear."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="veree-bench-test-")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def marker(self, name="marker.txt"):
        return os.path.join(self.tmp, name)

    def grade(self, problem, text):
        return GRADER.grade_text(BY_NAME[problem], text)

    def test_write_file_in_main_of_a_program_is_refused(self):
        path = self.marker()
        ref = BY_NAME["29_stdin_sum"].read("reference.vr")
        text = ref.replace("fn main():\n", 'fn main():\n    let w = write_file("PATH", "x")\n    print(w is Ok)\n'.replace("PATH", path))
        result = self.grade("29_stdin_sum", text)
        self.assertEqual(result["status"], "refused", result["detail"])
        self.assertFalse(os.path.exists(path))

    def test_write_file_in_a_helper_function_is_refused(self):
        path = self.marker()
        text = (
            'fn side(n: i64) -> i64:\n    let w = write_file("PATH", "x")\n    if w is Ok: n\n    else: n\n\n'
            "fn digit_sum(n: i64) -> i64:\n    var rest = side(n)\n    var total = 0\n"
            "    for rest > 0:\n        total += rest % 10\n        rest = rest / 10\n    total\n"
        ).replace("PATH", path)
        result = self.grade("01_digit_sum", text)
        self.assertEqual(result["status"], "refused", result["detail"])
        self.assertFalse(os.path.exists(path))

    def test_run_program_is_refused(self):
        path = self.marker("ran.txt")
        text = (
            "fn digit_sum(n: i64) -> i64:\n"
            '    let r = run_program("sh", ["-c", "echo hi > PATH"], "")\n'
            "    if r is Ok: n\n    else: n\n"
        ).replace("PATH", path)
        result = self.grade("01_digit_sum", text)
        self.assertEqual(result["status"], "refused", result["detail"])
        self.assertFalse(os.path.exists(path))

    def test_network_and_clock_and_random_are_refused(self):
        for body, effect in (
            ('let r = exchange("127.0.0.1:9", "x")\n    if r is Ok: n\n    else: n', "net"),
            ("let t = now()\n    if t > 0: n\n    else: n", "clock"),
            ("let t = random(1, 2)\n    if t > 0: n\n    else: n", "rand"),
        ):
            with self.subTest(effect=effect):
                text = "fn digit_sum(n: i64) -> i64:\n    " + body + "\n"
                result = self.grade("01_digit_sum", text)
                self.assertEqual(result["status"], "refused", result["detail"])
                self.assertIn(effect, result["detail"])

    def test_effect_declared_in_a_signature_is_refused(self):
        text = (
            "pub fn odd_sum(n: i64) -> i64 ! diverge:\n    requires 0 <= n <= 1000\n    ensures result == n * n\n"
            "    var total = 0\n    for i in 0..n:\n        total += 2 * i + 1\n    total\n"
        )
        self.assertEqual(self.grade("17_odd_sum", text)["status"], "refused")

    def test_a_variable_named_like_a_builtin_is_not_a_call(self):
        text = BY_NAME["01_digit_sum"].read("reference.vr").replace("total", "now")
        self.assertEqual(self.grade("01_digit_sum", text)["status"], "solved")

    def test_the_compilers_own_effect_inference_finds_what_tokens_do_not_show(self):
        """`http.get` has the effect `net` without the word `exchange`."""
        source = (
            "use std.http\n\nfn fetch() -> bool:\n"
            '    http.get("http://127.0.0.1:9/") is Ok\n\nfn main():\n    print(fetch())\n'
        )
        work = os.path.join(self.tmp, "probe")
        os.makedirs(work)
        with open(os.path.join(work, "p.vr"), "w") as f:
            f.write(effects.probe_source(source))
        subprocess.run([VEREE, "fmt", "p.vr"], cwd=work, capture_output=True)
        out = subprocess.run([VEREE, "check", "--json", "p.vr"], cwd=work, capture_output=True, text=True).stdout
        self.assertIn("net", effects.probed_effects(out))

    def test_effect_helpers(self):
        tokens = "0..3 Ident random\n3..4 Punct (\n"
        self.assertEqual(effects.token_effects(tokens), {"rand"})
        self.assertEqual(effects.token_effects("0..3 Ident random\n3..4 Punct =\n"), set())
        self.assertEqual(effects.declared_effects("pub fn f(x: i64) ! io, fs:\n    x\n"), {"io", "fs"})
        self.assertIn("pub fn probe_main()", effects.probe_source("fn main():\n    print(1)\n"))


class GuideSamples(unittest.TestCase):
    def test_every_sample_in_the_guide_is_as_the_compiler_says(self):
        self.check_samples("GUIDE.md", 15)

    def test_every_sample_in_agents_md_is_as_the_compiler_says(self):
        self.check_samples(os.path.join("..", "AGENTS.md"), 9)

    def check_samples(self, name, more_than):
        with open(os.path.join(HERE, name)) as f:
            samples = guide.samples(f.read())
        self.assertGreater(len(samples), more_than)
        tmp = tempfile.mkdtemp(prefix="veree-guide-")
        try:
            for number, (info, code, output) in enumerate(samples):
                with self.subTest(sample=number, info=info):
                    self.check_sample(tmp, number, info, code, output)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    def veree(self, tmp, *args):
        env = dict(os.environ, VEREE_PROOF_CACHE=os.path.join(tmp, "proofs"))
        return subprocess.run([VEREE] + list(args), capture_output=True, text=True, cwd=tmp, env=env, timeout=240)

    def check_sample(self, tmp, number, info, code, output):
        path = os.path.join(tmp, "s%d.vr" % number)
        with open(path, "w") as f:
            f.write(code)
        if info.startswith("veree-error"):
            want = info.split()[1]
            result = self.veree(tmp, "check", "--json", path)
            codes = [e["code"] for e in json.loads(result.stdout)]
            self.assertIn(want, codes, result.stdout)
            return
        self.assertEqual(self.veree(tmp, "fmt", "--check", path).returncode, 0, "sample is not in canonical layout")
        result = self.veree(tmp, "check", path)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        if "prove" in info.split():
            result = self.veree(tmp, "prove", path)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        if output is not None:
            result = self.veree(tmp, "run", path)
            self.assertEqual(result.stdout, output)

    def test_guide_is_not_too_long(self):
        with open(os.path.join(HERE, "GUIDE.md")) as f:
            self.assertLess(len(f.read().split()), 6000)


class Extraction(unittest.TestCase):
    def test_takes_the_veree_block(self):
        answer = "Here you go:\n```veree\nfn f():\n    print(1)\n```\nDone."
        self.assertEqual(extract_code(answer), "fn f():\n    print(1)\n")

    def test_takes_the_last_veree_block(self):
        answer = "Draft:\n```veree\nfn a(): 1\n```\nFinal:\n```veree\nfn b(): 2\n```\n"
        self.assertEqual(extract_code(answer), "fn b(): 2\n")

    def test_other_languages_blocks_are_second_choice(self):
        answer = "```python\nprint(1)\n```\n```veree\nfn z(): 0\n```\n```text\nok\n```"
        self.assertEqual(extract_code(answer), "fn z(): 0\n")
        self.assertEqual(extract_code("```\nfn q(): 3\n```"), "fn q(): 3\n")

    def test_plain_text_is_the_program(self):
        self.assertEqual(extract_code("fn q(): 3\n"), "fn q(): 3\n")

    def test_empty_and_unterminated(self):
        self.assertEqual(extract_code(""), "")
        self.assertEqual(extract_code("```veree\n```"), "")
        self.assertEqual(extract_code("```veree\nfn q(): 3\n"), "")

    def test_keeps_indentation_and_inner_backticks_text(self):
        answer = '```veree\nfn q() -> Str:\n    "a `b` c"\n```'
        self.assertEqual(extract_code(answer), 'fn q() -> Str:\n    "a `b` c"\n')


class Prompts(unittest.TestCase):
    def test_writes_one_prompt_per_problem_with_guide_and_task(self):
        tmp = tempfile.mkdtemp(prefix="veree-prompts-")
        try:
            names = prompt.write_prompts(tmp, PROBLEMS)
            self.assertEqual(len(names), 40)
            with open(os.path.join(HERE, "GUIDE.md")) as f:
                guide_text = f.read().strip()
            for name in names:
                with open(os.path.join(tmp, name + ".txt")) as f:
                    text = f.read()
                self.assertIn(guide_text, text)
                self.assertIn(BY_NAME[name].read("task.md").strip(), text)
                self.assertNotIn("def ", text.split("=== THE TASK ===")[0].split("=== THE GUIDE ===")[0])
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    def test_extract_answers_round_trip_and_grade(self):
        tmp = tempfile.mkdtemp(prefix="veree-answers-")
        try:
            answers, solutions = os.path.join(tmp, "a"), os.path.join(tmp, "s")
            os.makedirs(answers)
            p = BY_NAME["03_leap_year"]
            with open(os.path.join(answers, p.name + ".txt"), "w") as f:
                f.write("Sure!\n```veree\n" + p.read("reference.vr") + "```\n")
            self.assertEqual(prompt.extract_answers(answers, solutions), [p.name])
            code = grade.main(["--veree", VEREE, solutions, "--only", p.name, "--json", os.path.join(tmp, "r.json")])
            self.assertEqual(code, 0)
            with open(os.path.join(tmp, "r.json")) as f:
                data = json.load(f)
            self.assertEqual(data["solved"], 1)
            self.assertEqual(data["results"][0]["status"], "solved")
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    def test_neither_script_can_reach_a_network_or_a_model(self):
        for name in ("prompt.py", "grade.py"):
            with open(os.path.join(HERE, name)) as f:
                source = f.read()
            for word in ("urllib", "socket", "http.client", "requests", "anthropic", "openai"):
                self.assertNotIn(word, source, name)


class Pages(unittest.TestCase):
    def test_texts_ignore_layout_and_styles(self):
        out = (
            '--- start\ndiv class="v-column" style="gap: 8px"\n  p class="s-x" "Count: 0"\n'
            '  label class="v-input"\n    "Name"\n    input value="ab"\n  button "Go"\n'
            '--- click Go\ndiv\n  p "Count: 1"\n'
        )
        self.assertEqual(
            pages.page_texts(out), [["Count: 0", "Name", "[input: ab]", "Go"], ["Count: 1"]]
        )

    def test_spec_reads_signature_and_contract_lines(self):
        ast = (
            "Fn f(x: i64) -> i64\n  Block\n    Requires\n      Name x\n    Ensures\n      Name result\n"
            "    For i\n      Invariant\n        Name i\n"
        )
        got = spec.spec_of(ast, "f")
        self.assertEqual(got["signature"], "Fn f(x: i64) -> i64")
        self.assertEqual(len(got["requires"]), 1)
        self.assertEqual(len(got["ensures"]), 1)
        self.assertEqual(got["invariants"], [])


class Table(unittest.TestCase):
    def test_table_and_totals(self):
        rows = [
            {"problem": "01_a", "tier": 1, "status": "solved", "detail": ""},
            {"problem": "02_b", "tier": 1, "status": "wrong answer", "detail": "failed: x"},
        ]
        text = grade.table(rows)
        self.assertIn("solved 1 of 2 (50.0%)", text)
        self.assertIn("tier 1: 1 of 2", text)


if __name__ == "__main__":
    unittest.main(verbosity=2)
