#!/usr/bin/env python3
"""Grade solutions of the Veree benchmark.

    grade.py --veree PATH_TO_VEREE SOLUTIONS_DIR [--problems DIR] [--json OUT]
             [--only NAME ...] [--keep]

SOLUTIONS_DIR holds NN_name.vr for each problem NN_name of bench/problems.
Each solution gets one of: solved, does not compile, wrong answer,
not proved, contract changed, missing, timeout, or refused (it uses an
effect its problem does not allow; nothing of it was run).
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from benchlib.grading import Grader, load_problems  # noqa: E402

STATUSES = (
    "solved",
    "does not compile",
    "wrong answer",
    "not proved",
    "contract changed",
    "missing",
    "timeout",
    "refused",
)


def table(results):
    width = max([len(r["problem"]) for r in results] + [7])
    lines = ["%-*s  %-16s  %s" % (width, "problem", "result", "detail")]
    for r in results:
        detail = (r.get("detail") or "").replace("\n", " ")[:90]
        lines.append("%-*s  %-16s  %s" % (width, r["problem"], r["status"], detail))
    solved = sum(1 for r in results if r["status"] == "solved")
    total = len(results)
    percent = 100.0 * solved / total if total else 0.0
    lines.append("")
    lines.append("solved %d of %d (%.1f%%)" % (solved, total, percent))
    for tier in sorted({r["tier"] for r in results}):
        rows = [r for r in results if r["tier"] == tier]
        done = sum(1 for r in rows if r["status"] == "solved")
        lines.append("  tier %d: %d of %d" % (tier, done, len(rows)))
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--veree", required=True, help="path to the veree binary")
    parser.add_argument("solutions", help="folder with NN_name.vr files")
    parser.add_argument("--problems", default=os.path.join(HERE, "problems"))
    parser.add_argument("--json", help="write the results here as JSON")
    parser.add_argument("--only", nargs="*", help="grade only these problems")
    args = parser.parse_args(argv)

    problems = load_problems(args.problems, args.only)
    if not problems:
        print("no problems found in %s" % args.problems, file=sys.stderr)
        return 2
    grader = Grader(os.path.abspath(args.veree))
    results = []
    for problem in problems:
        path = os.path.join(args.solutions, problem.name + ".vr")
        result = grader.grade_file(problem, path)
        results.append(result)
        print("%-28s %s" % (problem.name, result["status"]), file=sys.stderr)
    grader.close()
    print(table(results))
    if args.json:
        solved = sum(1 for r in results if r["status"] == "solved")
        with open(args.json, "w") as out:
            json.dump(
                {
                    "solved": solved,
                    "total": len(results),
                    "percent": round(100.0 * solved / len(results), 1),
                    "tiers": {
                        str(t): {
                            "solved": sum(1 for r in results if r["tier"] == t and r["status"] == "solved"),
                            "total": sum(1 for r in results if r["tier"] == t),
                        }
                        for t in sorted({r["tier"] for r in results})
                    },
                    "results": results,
                },
                out,
                indent=2,
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
