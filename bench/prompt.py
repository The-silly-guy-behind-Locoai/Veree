#!/usr/bin/env python3
"""Write the prompts of the Veree benchmark and read answers back.

    prompt.py write PROMPTS_DIR [--problems DIR]
        writes PROMPTS_DIR/NN_name.txt: the exact text to send to a model
        (the guide, then the task, then the answer format).
    prompt.py extract ANSWERS_DIR SOLUTIONS_DIR
        for each ANSWERS_DIR/NN_name.(.txt, .md or .answer) turns the
        model's answer into SOLUTIONS_DIR/NN_name.vr for grade.py.

This script never calls a model or any network service: you send the
prompts yourself and put each answer in a file named after its problem.
"""

import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from benchlib.answers import extract_code  # noqa: E402

HEADER = (
    "You will write a program in Veree, a programming language you may not "
    "know. Read the guide completely, then solve the task. The program is "
    "checked, run on hidden tests and, when the task says so, proved by "
    "the real Veree compiler."
)
FOOTER = (
    "Reply with the complete program in a single ```veree code block, and "
    "nothing else that matters: only the last ```veree block is used."
)


def build_prompt(guide, task):
    return "\n\n".join(
        [
            HEADER,
            "=== THE GUIDE ===",
            guide.strip(),
            "=== THE TASK ===",
            task.strip(),
            "=== HOW TO ANSWER ===",
            FOOTER,
        ]
    ) + "\n"


def problem_folders(root):
    return sorted(
        d for d in os.listdir(root) if os.path.isfile(os.path.join(root, d, "task.md"))
    )


def write_prompts(out_dir, problems_dir):
    with open(os.path.join(HERE, "GUIDE.md")) as f:
        guide = f.read()
    os.makedirs(out_dir, exist_ok=True)
    names = problem_folders(problems_dir)
    for name in names:
        with open(os.path.join(problems_dir, name, "task.md")) as f:
            task = f.read()
        with open(os.path.join(out_dir, name + ".txt"), "w") as out:
            out.write(build_prompt(guide, task))
    return names


def extract_answers(answers_dir, solutions_dir):
    os.makedirs(solutions_dir, exist_ok=True)
    done = []
    for file in sorted(os.listdir(answers_dir)):
        stem, ext = os.path.splitext(file)
        if ext not in (".txt", ".md", ".answer"):
            continue
        with open(os.path.join(answers_dir, file), errors="replace") as f:
            code = extract_code(f.read())
        if not code:
            continue
        with open(os.path.join(solutions_dir, stem + ".vr"), "w") as out:
            out.write(code)
        done.append(stem)
    return done


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    w = sub.add_parser("write")
    w.add_argument("out")
    w.add_argument("--problems", default=os.path.join(HERE, "problems"))
    e = sub.add_parser("extract")
    e.add_argument("answers")
    e.add_argument("solutions")
    args = parser.parse_args(argv)
    if args.command == "write":
        names = write_prompts(args.out, args.problems)
        print("wrote %d prompts to %s" % (len(names), args.out))
    else:
        done = extract_answers(args.answers, args.solutions)
        print("extracted %d solutions to %s" % (len(done), args.solutions))
    return 0


if __name__ == "__main__":
    sys.exit(main())
