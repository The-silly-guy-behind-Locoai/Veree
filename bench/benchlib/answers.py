"""Pull the program out of a model's answer."""

import re

BLOCK = re.compile(r"```[ \t]*([A-Za-z0-9_+-]*)[ \t]*\n(.*?)\n?```", re.S)


def extract_code(answer):
    """The code of a model's answer.

    Uses the last fenced block tagged `veree` (a model often shows a draft
    first); else the last block whatever its tag, else, when the answer
    has no fence at all, the whole text. Returns the code with a final
    line feed, or "" when the answer is empty."""
    blocks = BLOCK.findall(answer)
    tagged = [code for tag, code in blocks if tag.lower() in ("veree", "vr")]
    if tagged:
        code = tagged[-1]
    elif blocks:
        code = blocks[-1][1]
    elif "```" in answer:
        code = ""
    else:
        code = answer
    code = code.strip("\n")
    return code + "\n" if code.strip() else ""
