"""Times `dialog_in_notepad`'s step 1, Ctrl+O, in each run: from Ctrl reaching NVDA's keyboard hook to the Open
dialog's foreground event, and to NVDA's first request to speak, from the helper's log (`log.txt`, 100 ns).

Usage: python -I first.py <run folder>...  (`compare.py` stops on this scenario's speech, which it cannot parse.)
"""

import re
import sys
from pathlib import Path

for run in map(Path, sys.argv[1:]):
    text = run.joinpath("log.txt").read_text(encoding="utf-8")
    rows = [(int(at), " ".join(did.split())) for at, did in re.findall(r"Entry \{\s*at: (\d+),\s*did: (.*?)\n    \},", text, re.S)]
    # Ctrl down, then O down within the next three entries.
    key = next(
        at
        for place, (at, did) in enumerate(rows)
        if did.startswith("Key( 162, 0, 16") and any(row[1].startswith("Key( 79, 0, 16") for row in rows[place + 1 : place + 4])
    )
    front = next(at for at, did in rows if at > key and did.startswith('Event( "foreground", Some( "Open"'))
    say = next(at for at, did in rows if at > key and did.startswith("Say("))
    print(
        f"{run.name}: key to foreground {(front - key) / 1e4:.0f} ms, foreground to speech {(say - front) / 1e4:.0f} ms, "
        f"first speech {(say - key) / 1e4:.1f} ms"
    )
