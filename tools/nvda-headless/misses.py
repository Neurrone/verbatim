"""Everything NVDA asked for that the run could not answer. A run with one has no result to compare."""

import logging
import traceback


class Miss(Exception):
	"""A call or an attribute the harness has no answer for."""


#: Each miss once: what missed, and the nearest NVDA code that asked.
misses: dict[str, str] = {}


def _asker() -> str:
	nvda = [frame for frame in traceback.extract_stack() if "\\nvda\\source\\" in frame.filename]
	if not nvda:
		return "the harness"
	return f"{nvda[-1].filename.partition('\\nvda\\source\\')[2]}:{nvda[-1].lineno}"


def miss(what: str) -> Miss:
	"""Records a miss, and gives the exception to raise for it."""
	misses.setdefault(what, _asker())
	return Miss(what)


class Errors(logging.Handler):
	"""Makes a miss of each error logged, since NVDA carries on after one, with less speech."""

	def emit(self, record):
		error = f": {record.exc_info[1]!r}" if record.exc_info else ""
		miss(f"logged: {record.getMessage()}{error}")
