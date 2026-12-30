"""Find the code samples of GUIDE.md so that tests can run them."""

import re

FENCE = re.compile(r"^```([^\n]*)\n(.*?)^```[ \t]*$", re.M | re.S)


def samples(markdown):
    """List of (info, code, output): every ```veree block; `output` is the
    text of an ```output block that follows it directly, else None."""
    blocks = [(m.group(1).strip(), m.group(2), m.start(), m.end()) for m in FENCE.finditer(markdown)]
    found = []
    for index, (info, code, start, end) in enumerate(blocks):
        if not info.startswith("veree"):
            continue
        output = None
        if index + 1 < len(blocks):
            nxt = blocks[index + 1]
            if nxt[0] == "output" and markdown[end:nxt[2]].strip() == "":
                output = nxt[1]
        found.append((info, code, output))
    return found
