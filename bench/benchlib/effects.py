"""Refuse solutions that use effects a problem does not allow, before any
of their code runs. Two layers:

1. the token stream: every name of a built-in that reaches outside the
   program (files, programs, the network, the clock, random numbers);
2. the compiler's own effect inference: in a copy where every function is
   `pub`, the checker reports each effect a function has but does not list
   (V0130), which names effects that private helpers only infer.
"""

import json
import re

# The built-ins that reach outside the program, and the effect each has.
OUTSIDE = {
    "read_file": "fs",
    "write_file": "fs",
    "run_program": "proc",
    "exchange": "net",
    "exchange_tls": "net",
    "open_port": "net",
    "open_port_tls": "net",
    "program_args": "io",
    "random": "rand",
    "now": "clock",
    "exit": "io",
}
DEFAULT_ALLOWED = ("io", "diverge")
BANNED_MODULES = ("std.http",)


def token_effects(tokens_text):
    """Effects of the outside built-ins called in `veree tokens` output: an
    identifier followed by `(`, also inside string interpolations. A
    variable that merely has the name of a built-in is not a call."""
    found = set()
    lines = [l.strip() for l in tokens_text.split("\n")]
    for i, line in enumerate(lines[:-1]):
        m = re.match(r"^\d+\.\.\d+ Ident (\w+)$", line)
        if m and m.group(1) in OUTSIDE and re.match(r"^\d+\.\.\d+ Punct \($", lines[i + 1]):
            found.add(OUTSIDE[m.group(1)])
        m = re.match(r"^\d+\.\.\d+ Keyword use$", line)
        if m:
            path = []
            for tok in lines[i + 1 : i + 8]:
                t = re.match(r"^\d+\.\.\d+ (?:Ident|Keyword) (\w+)$", tok)
                if re.match(r"^\d+\.\.\d+ Punct \.$", tok):
                    continue
                if not t:
                    break
                path.append(t.group(1))
            if ".".join(path[:2]) in BANNED_MODULES:
                found.add("net")
    return found


def declared_effects(source):
    """Effects written after `!` in function headers."""
    found = set()
    for m in re.finditer(r"^\s*(?:pub\s+)?fn\b[^\n]*\)[^\n]*?!\s*([a-z, ]+):", source, re.M):
        found.update(w.strip() for w in m.group(1).split(",") if w.strip())
    return found


def probe_source(source):
    """The source with every function public, so effects must be listed."""
    out = []
    for line in source.split("\n"):
        if re.match(r"^\s*fn main\(\)", line):
            line = line.replace("fn main()", "pub fn probe_main()", 1)
        m = re.match(r"^(\s*)fn\b", line)
        if m:
            line = m.group(1) + "pub " + line[len(m.group(1)) :]
        out.append(line)
    return "\n".join(out)


def probed_effects(check_json_text):
    """Effects named in the V0130 errors of a `veree check --json` run."""
    try:
        errors = json.loads(check_json_text)
    except ValueError:
        return set()
    found = set()
    for error in errors:
        if error.get("code") == "V0130":
            m = re.search(r"has the effect `(\w+)`", error.get("message", ""))
            if m:
                found.add(m.group(1))
    return found
