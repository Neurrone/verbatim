"""SessionStart hook for `compact`: put one file of working rules back in context.

A compaction's summary carries the rules only loosely. The hook runs for a
subagent's compaction too, whose event has an `agent_id`, so the first argument
says whose rules the file holds, `main` or `agent`, and the other prints nothing.

Claude Code replaces a hook's output over 10,000 characters with a short
preview, so `settings.json` runs this once per file, and a file over the limit
is named to be read instead.
"""

import json
import os
import sys
from pathlib import Path

LIMIT = 10_000


def main():
    reader, name = sys.argv[1:]
    event = json.load(sys.stdin)
    if reader != ("agent" if event.get("agent_id") else "main"):
        return
    path = Path(os.environ["CLAUDE_PROJECT_DIR"]) / name
    text = f"Working rules, loaded again after the compaction, from {name}:\n\n"
    if reader == "agent":
        text = "Before your next action, read your brief's file again, if you were given one.\n\n" + text
    text += path.read_text(encoding="utf-8")
    if len(text) >= LIMIT:
        text = f"Before your next action, read your brief's file again, if you were given one, and {path}: it holds working rules the compaction dropped.\n"
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stdout.write(text)


if __name__ == "__main__":
    main()
