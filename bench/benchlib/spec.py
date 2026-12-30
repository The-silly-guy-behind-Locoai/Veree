"""Read the signature and contract lines of a function or view from the
syntax tree text that `veree ast` prints. Layout never matters there."""

import re

CONTRACTS = ("Requires", "Ensures", "Invariant")


def _indent(line):
    return len(line) - len(line.lstrip(" "))


def find_items(ast_text, name):
    """Yield (kind, header, body_lines) for each Fn or View called `name`."""
    lines = ast_text.split("\n")
    pattern = re.compile(r"^(\s*)(Fn|View) (%s)\b(.*)$" % re.escape(name))
    for i, line in enumerate(lines):
        m = pattern.match(line)
        if not m:
            continue
        depth = len(m.group(1))
        j = i + 1
        while j < len(lines) and (not lines[j].strip() or _indent(lines[j]) > depth):
            j += 1
        yield m.group(2), line.strip(), lines[i + 1 : j]


def _subtrees(lines, depth, wanted):
    """The subtrees headed by `wanted` words at exactly `depth`."""
    found = []
    i = 0
    while i < len(lines):
        line = lines[i]
        if _indent(line) == depth:
            j = i + 1
            while j < len(lines) and _indent(lines[j]) > depth:
                j += 1
            if line.strip() in wanted:
                found.append("\n".join(l[depth:] for l in lines[i:j]))
            i = j
        else:
            i += 1
    return found


def spec_of(ast_text, name):
    """(signature, requires, ensures, invariants) or None when absent."""
    for kind, header, body in find_items(ast_text, name):
        inner = [l for l in body if l.strip()]
        if kind == "Fn" and inner and inner[0].strip() == "Block":
            inner = inner[1:]  # the function body: its children are one level in
        depth = _indent(inner[0]) if inner else 0
        return {
            "signature": header,
            "requires": _subtrees(inner, depth, ("Requires",)),
            "ensures": _subtrees(inner, depth, ("Ensures",)),
            "invariants": _subtrees(inner, depth, ("Invariant",)),
        }
    return None


def compare(reference, solution, must_prove_contract):
    """None when the solution keeps the reference's spec, else a reason."""
    if solution is None:
        return "required item is missing"
    if reference["signature"] != solution["signature"]:
        return "signature changed: %s" % solution["signature"]
    if not must_prove_contract:
        return None
    if reference["requires"] != solution["requires"]:
        return "the `requires` lines of %s changed" % reference["signature"]
    for lines in reference["ensures"]:
        if lines not in solution["ensures"]:
            return "an `ensures` line of %s is missing or changed" % reference["signature"]
    if reference["invariants"] != solution["invariants"]:
        return "the `invariant` lines of %s changed" % reference["signature"]
    return None
