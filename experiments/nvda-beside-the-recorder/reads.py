"""Counts the element reads the recorder made in each body step of each recorded run.

Usage: python -I reads.py <runs folder>

The runs folder is laid out as `compare.py` reads it, with each recorded run's
whole world (`world.jsonl`), as `cargo xtask scenario nvda` wrote it. A world's
`element` line is one read of a UI Automation element
(`crates/verbatim-world/src/format.rs`). The worlds, about 8 MB each in File
Explorer, are not kept here; `reads.txt` is this script's output over them.
"""

import json
import sys
from pathlib import Path


def main(folder: Path) -> None:
	for world in sorted(folder.glob("*/*/world.jsonl")):
		counts, step = [], None
		for text in world.read_text(encoding="utf-8").splitlines():
			if not text.strip():
				continue
			((kind, value),) = json.loads(text).items()
			if kind == "step":
				step = value if value.get("part") == "body" else None
				if step:
					counts.append([f'{step["action"]} {step["target"]}', 0])
			elif kind == "element" and step:
				counts[-1][1] += 1
		steps = "; ".join(f"{name} {count}" for name, count in counts)
		print(f"{world.parent.parent.name} {world.parent.name}: {steps}")


if __name__ == "__main__":
	main(Path(sys.argv[1]))
