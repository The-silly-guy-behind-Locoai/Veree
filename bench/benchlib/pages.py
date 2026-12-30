"""Drive a built page with a stand-in DOM and read the visible texts."""

import re

QUOTED = re.compile(r'"((?:[^"\\]|\\.)*)"')


def sections(driver_output):
    """Split the driver's output at its `--- title` lines."""
    parts = []
    for line in driver_output.split("\n"):
        if line.startswith("--- "):
            parts.append((line[4:], []))
        elif parts:
            parts[-1][1].append(line)
    return parts


def texts_of(lines):
    """Every quoted string of a drawn page, in order: texts, button and
    link labels, field labels and field values. Layout and styles are
    left out, so a page may arrange its elements as it likes."""
    found = []
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("div ") or stripped == "div":
            continue
        for m in QUOTED.finditer(re.sub(r'\b[a-z-]+="[^"]*"', "", stripped)):
            found.append(_unquote(m.group(1)))
        m = re.search(r'value="((?:[^"\\]|\\.)*)"', stripped)
        if m and stripped.startswith("input"):
            found.append("[input: %s]" % _unquote(m.group(1)))
    return found


def _unquote(text):
    return text.replace('\\"', '"').replace("\\\\", "\\").replace("\\n", "\n")


def page_texts(driver_output):
    return [texts_of(lines) for _, lines in sections(driver_output)]
