"""Grade one solution of one problem, in a temporary folder, with limits."""

import json
import os
import re
import shutil
import tempfile

from . import effects, pages, spec
from .runner import run

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DRIVER = os.path.join(HERE, "page_driver.mjs")


class Problem:
    def __init__(self, folder):
        self.folder = folder
        self.name = os.path.basename(folder)
        with open(os.path.join(folder, "tests.json")) as f:
            self.meta = json.load(f)
        self.tier = self.meta["tier"]
        self.kind = self.meta.get("kind", "functions")

    def read(self, name):
        with open(os.path.join(self.folder, name)) as f:
            return f.read()


def load_problems(root, only=None):
    problems = []
    for name in sorted(os.listdir(root)):
        folder = os.path.join(root, name)
        if os.path.isfile(os.path.join(folder, "tests.json")):
            if not only or name in only:
                problems.append(Problem(folder))
    return problems


class Outcome(Exception):
    """A verdict reached before the end of the pipeline."""

    def __init__(self, status, detail=""):
        super().__init__(status)
        self.status = status
        self.detail = detail


def first_lines(text, count=4):
    return " | ".join(l.strip() for l in text.strip().split("\n")[:count] if l.strip())


class Grader:
    def __init__(self, veree):
        self.veree = veree
        self.tmp = tempfile.mkdtemp(prefix="veree-bench-")
        self.cache = os.path.join(self.tmp, "cache")
        os.makedirs(self.cache)
        self.counter = 0
        self.reference_asts = {}

    def close(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    # -- running the compiler -------------------------------------------

    def veree_run(self, args, cwd, stdin="", timeout=30.0):
        env = {
            "VEREE_CACHE": self.cache,
            "VEREE_PROOF_CACHE": os.path.join(self.cache, "proofs"),
            "HOME": cwd,
        }
        result = run([self.veree] + list(args), cwd, stdin, timeout, env)
        if result.timed_out:
            raise Outcome("timeout", "veree %s took over %ds" % (" ".join(args[:1]), timeout))
        return result

    def ast_text(self, name, cwd):
        result = self.veree_run(["ast", name], cwd)
        return result.out if result.code == 0 else ""

    # -- the pipeline ---------------------------------------------------

    def grade_file(self, problem, path):
        if not os.path.isfile(path):
            return self.report(problem, "missing", "no file %s" % os.path.basename(path))
        with open(path, errors="replace") as f:
            return self.grade_text(problem, f.read())

    def report(self, problem, status, detail=""):
        return {
            "problem": problem.name,
            "tier": problem.tier,
            "status": status,
            "detail": detail,
        }

    def grade_text(self, problem, text):
        self.counter += 1
        work = os.path.join(self.tmp, "w%d" % self.counter)
        os.makedirs(work)
        try:
            self.pipeline(problem, text, work)
            return self.report(problem, "solved")
        except Outcome as outcome:
            return self.report(problem, outcome.status, outcome.detail)
        finally:
            shutil.rmtree(work, ignore_errors=True)

    def pipeline(self, problem, text, work):
        sol = os.path.join(work, "sol.vr")
        with open(sol, "w") as f:
            f.write(text)
        # 1. layout is not measured: rewrite the file in canonical form
        fmt = self.veree_run(["fmt", "sol.vr"], work)
        if fmt.code != 0:
            raise Outcome("does not compile", first_lines(fmt.err + fmt.out))
        # 2. refuse before anything runs: forbidden effects by token
        default = ("io",) if problem.meta.get("prove") else effects.DEFAULT_ALLOWED
        allowed = set(problem.meta.get("effects", default))
        tokens = self.veree_run(["tokens", "sol.vr"], work)
        self.refuse_extra(effects.token_effects(tokens.out), allowed)
        # 3. functions: leave out the solution's own main, we add ours
        if problem.kind == "functions":
            self.strip_main(work)
        with open(sol) as f:
            self.refuse_extra(effects.declared_effects(f.read()), allowed)
        # 7. the required items and their contracts are unchanged
        self.check_items(problem, work)
        # 4. compile (a harness for functions, the file for the rest)
        target = self.harness(problem, work) if problem.kind == "functions" else "sol.vr"
        check = self.veree_run(["check", "--json", target], work)
        if check.code != 0:
            raise Outcome("does not compile", self.compile_error(check.out))
        # 5. effects the compiler infers for every function, even private
        self.probe_effects(target, work, allowed)
        # 6. trusted blocks would let a solution skip its proofs
        trust = self.veree_run(["trust", "--json", target], work)
        try:
            blocks = json.loads(trust.out)["unsafe"]
        except (ValueError, KeyError, TypeError):
            raise Outcome("refused", "cannot tell whether it uses `unsafe:`")
        if blocks:
            raise Outcome("refused", "uses an `unsafe:` block")
        # 8. behaviour on hidden tests
        getattr(self, "test_" + problem.kind)(problem, work, target)
        # 9. proofs
        if problem.meta.get("prove"):
            self.prove(problem, work, target)

    def refuse_extra(self, found, allowed):
        extra = sorted(found - allowed)
        if extra:
            raise Outcome("refused", "uses the effect(s) %s; allowed: %s" % (", ".join(extra), ", ".join(sorted(allowed)) or "none"))

    def compile_error(self, check_json):
        try:
            first = json.loads(check_json)[0]
            return "%s %s (%s)" % (first["code"], first["message"], first["at"])
        except (ValueError, IndexError, KeyError):
            return first_lines(check_json)

    def strip_main(self, work):
        """Cut the solution's `main` out of sol.vr (by its span)."""
        sol = os.path.join(work, "sol.vr")
        spans = self.veree_run(["ast", "--spans", "sol.vr"], work).out
        m = re.search(r"^Fn main\(.*@(\d+)\.\.(\d+)$", spans, re.M)
        if m:
            with open(sol, "rb") as f:
                raw = f.read()
            start, end = int(m.group(1)), int(m.group(2))
            with open(sol, "wb") as f:
                f.write(raw[:start] + raw[end:])
            self.veree_run(["fmt", "sol.vr"], work)

    def harness(self, problem, work):
        lines = []
        if problem.meta.get("prelude"):
            lines += ["", problem.meta["prelude"]]
        lines += ["", "fn main():"]
        for case in problem.meta["cases"]:
            lines.append("    print(%s)" % case)
        with open(os.path.join(work, "sol.vr")) as f:
            body = f.read().rstrip("\n")
        with open(os.path.join(work, "harness.vr"), "w") as f:
            f.write(body + "\n" + "\n".join(lines) + "\n")
        self.veree_run(["fmt", "harness.vr"], work)
        return "harness.vr"

    def probe_effects(self, target, work, allowed):
        with open(os.path.join(work, target)) as f:
            probe = effects.probe_source(f.read())
        with open(os.path.join(work, "probe.vr"), "w") as f:
            f.write(probe)
        result = self.veree_run(["check", "--json", "probe.vr"], work)
        self.refuse_extra(effects.probed_effects(result.out), allowed)

    def check_items(self, problem, work):
        names = problem.meta.get("functions", [])
        if not names:
            return
        if problem.name not in self.reference_asts:
            ref = os.path.join(work, "reference.vr")
            with open(ref, "w") as f:
                f.write(problem.read("reference.vr"))
            self.veree_run(["fmt", "reference.vr"], work)
            self.reference_asts[problem.name] = self.ast_text("reference.vr", work)
        mine = self.ast_text("sol.vr", work)
        strict = bool(problem.meta.get("contract"))
        for name in names:
            problem_spec = spec.spec_of(self.reference_asts[problem.name], name)
            reason = spec.compare(problem_spec, spec.spec_of(mine, name), strict)
            if reason:
                raise Outcome("contract changed", reason)

    # -- tests by kind --------------------------------------------------

    def test_functions(self, problem, work, target):
        timeout = problem.meta.get("timeout", 20)
        result = self.veree_run(["run", target], work, timeout=timeout)
        lines = [l.strip() for l in result.out.split("\n") if l.strip()]
        cases = problem.meta["cases"]
        if result.code != 0:
            raise Outcome("wrong answer", first_lines(result.err or result.out))
        for case, line in zip(cases, lines):
            if line != "true":
                raise Outcome("wrong answer", "failed: %s" % case)
        if len(lines) != len(cases):
            raise Outcome("wrong answer", "printed %d lines for %d tests" % (len(lines), len(cases)))

    def test_program(self, problem, work, target):
        timeout = problem.meta.get("timeout", 20)
        for case in problem.meta["cases"]:
            result = self.veree_run(["run", target], work, case.get("stdin", ""), timeout)
            want = case["stdout"]
            if result.code != 0 or result.out.rstrip() != want.rstrip():
                shown = first_lines(result.out or result.err, 2)
                raise Outcome("wrong answer", "input %r: got %s" % (case.get("stdin", "")[:30], shown))

    def test_page(self, problem, work, target):
        build = self.veree_run(["build", "--target", "web", target], work)
        if build.code != 0:
            raise Outcome("does not compile", first_lines(build.err + build.out))
        for number, case in enumerate(problem.meta["cases"]):
            actions = os.path.join(work, "actions%d.txt" % number)
            with open(actions, "w") as f:
                f.write("\n".join(case["actions"]) + "\n")
            result = run(["node", DRIVER, os.path.join(work, "sol.html"), actions], work, "", 30)
            if result.timed_out:
                raise Outcome("timeout", "the page did not finish")
            got = pages.page_texts(result.out)
            if result.code != 0 or got != case["expect"]:
                raise Outcome("wrong answer", self.page_difference(case, got, result))

    def page_difference(self, case, got, result):
        if result.code != 0:
            crash = [l.strip() for l in result.out.split("\n") if "runtime error" in l]
            return crash[0] if crash else first_lines(result.out[-300:] + result.err)
        for index, want in enumerate(case["expect"]):
            if index < len(got) and any("runtime error" in t for t in got[index]):
                return "the page stopped: %s" % [t for t in got[index] if "runtime error" in t][0]
            if index >= len(got) or got[index] != want:
                step = "start" if index == 0 else case["actions"][index - 1]
                return "after %s the page shows %s, wanted %s" % (
                    step,
                    json.dumps(got[index] if index < len(got) else None),
                    json.dumps(want),
                )
        return "the page shows extra steps"

    def prove(self, problem, work, target):
        proved = target
        if problem.kind == "functions":
            proved = "prove.vr"
            with open(os.path.join(work, "sol.vr")) as f:
                body = f.read().rstrip("\n")
            with open(os.path.join(work, proved), "w") as f:
                f.write(body + "\n\nfn main():\n    print(0)\n")
            self.veree_run(["fmt", proved], work)
        result = self.veree_run(["prove", "--json", proved], work, timeout=problem.meta.get("prove_timeout", 240))
        if result.code != 0:
            raise Outcome("not proved", self.compile_error(result.out) or first_lines(result.err))
        try:
            errors = json.loads(result.out)
        except ValueError:
            raise Outcome("not proved", first_lines(result.out + result.err))
        if errors:
            raise Outcome("not proved", self.compile_error(result.out))
