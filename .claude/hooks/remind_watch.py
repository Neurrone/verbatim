"""PostToolUse hook for `Agent`: say to start `tools/watch-builds.py` where none runs.

The watch touches a file at each look, once a minute, so one not touched for three
minutes has ended.
"""

import json
import sys
import tempfile
import time
from pathlib import Path

HEARTBEAT = Path(tempfile.gettempdir()) / "verbatim-watch-builds"


def main():
    event = json.load(sys.stdin)
    if HEARTBEAT.exists() and time.time() - HEARTBEAT.stat().st_mtime < 180:
        return
    session = Path(event["transcript_path"]).with_suffix("")
    print(json.dumps({"hookSpecificOutput": {
        "hookEventName": "PostToolUse",
        "additionalContext": "No watch for stuck work runs. Start it now in the background: "
        f'python -I tools/watch-builds.py "{session.as_posix()}"',
    }}))


if __name__ == "__main__":
    main()
