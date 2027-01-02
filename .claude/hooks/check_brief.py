"""PreToolUse hook for `Agent`: refuse a builder whose brief does not say what to read.

Without the functions, callers and tests by name, a builder finds them by reading
whole files. The form is in `.claude/skills/orchestrate/references/brief.md`, "What
to read". A brief with a line `Kind: study` is let through, and so is any agent but
`builder`. The hook sees that each name exists, not that the list is the right one.
Exit code 2 refuses the call and shows the message on stderr to the main session.
"""

import json
import re
import sys
from pathlib import Path

KINDS = ("guide", "change", "caller", "test")
DEFINES = r"\b(?:fn|struct|enum|union|trait|mod|const|static|type|macro_rules!|def|class)\s+"


def briefs(prompt, root):
    """The prompt, with the text of each `.md` file it names outside the repository."""
    texts = [prompt.replace("\r\n", "\n")]
    # Looked for from each drive letter, since a path may hold spaces.
    for path in dict.fromkeys(re.findall(r"(?=\b([A-Za-z]:[\\/][^\n`\"'<>|*?]+?\.md)\b)", prompt)):
        file = Path(path)
        if file.is_file() and root not in file.resolve().parents:
            texts.append(file.read_text(encoding="utf-8", errors="replace"))
    return texts


def section(text):
    """The lines under `## Read`, or None."""
    found = re.search(r"^## Read[ \t]*\n(.*?)(?=^#{1,2} |\Z)", text, re.M | re.S)
    return found and found[1].splitlines()


def fault(kind, value, root):
    """What is wrong with one line, or None."""
    if re.match(r"none, because \S", value):
        return None
    path, _, names = value.partition(",")
    file = root / path.strip().strip("`")
    names = [name.strip().strip("`\"") for name in ([names] if kind == "guide" else names.split(",")) if name.strip()]
    if not file.is_file():
        return f"no file {path.strip()}"
    if not names:
        return f"{path.strip()}: name what to read in it"
    text = file.read_text(encoding="utf-8", errors="replace")
    for name in names:
        last = re.escape(re.split(r"::|\.", name)[-1])
        if kind == "guide":
            there = re.search(rf"^#+ {re.escape(name)}\s*$", text, re.M)
        elif file.suffix in (".rs", ".py"):
            # A field or a variant opens its line.
            there = re.search(rf"{DEFINES}{last}\b|^\s*(?:pub(?:\([^)]*\))? )?{last}\s*[,:({{=]", text, re.M)
        else:
            there = name in text
        if not there:
            return f"{path.strip()} has no {'section' if kind == 'guide' else 'definition of'} {name}"
    return None


def faults(texts, root):
    lines = next((found for found in map(section, texts) if found is not None), None)
    if lines is None:
        return ["it has no section `## Read`"]
    wrong, seen = [], set()
    for line in lines:
        entry = re.match(r"- (worktree|guide|change|caller|test|also): (.+)", line.strip())
        if not entry:
            if line.strip():
                wrong.append(f"not an entry: {line.strip()[:80]}")
            continue
        kind, value = entry[1], entry[2].strip()
        if kind == "worktree":
            root = Path(value)
            continue
        seen.add(kind)
        found = fault(kind, value, root)
        if found:
            wrong.append(f"{kind}: {found}")
    return wrong + [f"no `{kind}` line" for kind in KINDS if kind not in seen]


def main():
    event = json.load(sys.stdin)
    asked = event.get("tool_input") or {}
    if asked.get("subagent_type") != "builder":
        return 0
    root = Path(__file__).resolve().parents[2]
    texts = briefs(asked.get("prompt") or "", root)
    if any(re.search(r"^Kind: study\s*$", text, re.M) for text in texts):
        return 0
    wrong = faults(texts, root)
    if wrong:
        print(
            "The builder was not started: its brief does not say what to read. "
            + "; ".join(wrong)
            + ". The form: .claude/skills/orchestrate/references/brief.md, \"What to read\".",
            file=sys.stderr,
        )
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
