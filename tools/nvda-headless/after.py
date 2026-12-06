"""Removes a folder once a process has ended, however it ended.

Usage: python after.py <process id> <folder>
"""

import _winapi
import shutil
import sys

try:
	process = _winapi.OpenProcess(_winapi.SYNCHRONIZE, False, int(sys.argv[1]))
except OSError:
	pass  # It has ended.
else:
	_winapi.WaitForSingleObject(process, _winapi.INFINITE)
shutil.rmtree(sys.argv[2])
