"""Starts NVDA's own code headless, over the world that is open, in the order `core.main` starts it."""

import inspect
import logging
import os
import platform
import socket
import sys
import tempfile
import traceback
import types
from pathlib import Path

INSTALLED = Path(r"C:\Program Files\NVDA")
#: The pinned source. A worktree's submodule may be empty, and the variable then names another's.
NVDA = Path(os.environ.get("NVDA_SOURCE", Path(__file__).parents[2] / "nvda" / "source"))
#: The run's configuration folder.
folder = tempfile.TemporaryDirectory()


def prepare() -> None:
	"""What must come before anything of NVDA's, or comtypes, is imported."""
	sys.pycache_prefix = str(Path(__file__).parents[2] / "target" / "nvda-headless")
	# Python's own function, which NVDA calls as many modules load to learn its caller. It reads every frame's source,
	# which took most of a start, and NVDA needs only the frame.
	inspect.stack = lambda: [types.SimpleNamespace(frame=frame) for frame, _ in traceback.walk_stack(sys._getframe(1))]
	# NVDA's own modules come from its pinned source, everything else from the installed NVDA of that commit.
	sys.path.insert(0, str(NVDA))
	sys.path.append(str(INSTALLED / "library.zip"))
	# As in the installed NVDA, whose data it then reads.
	sys.frozen, sys.prefix, sys.executable = "windows_exe", str(INSTALLED), str(INSTALLED / "nvda.exe")
	os.add_dll_directory(str(INSTALLED))
	# py2exe's own change, for a file it moves out of the library.
	sys.modules["certifi"] = types.SimpleNamespace(where=lambda: str(INSTALLED / "cacert.pem"))
	# Both would ask this machine: NVDA for its processor, and urllib3 whether it has the protocol.
	platform.machine = lambda: "AMD64"
	socket.has_ipv6 = False
	import gate
	import leaks

	leaks.install([NVDA, INSTALLED, Path(folder.name), Path(sys.pycache_prefix)])
	gate.install()
	import clock

	clock.install()
	import globalVars

	globalVars.appDir = str(INSTALLED)
	# No process of a world has it.
	globalVars.appPid = 2**32 - 4
	import comInterfaces

	# Generated as NVDA is built, so the installed one's.
	comInterfaces.__path__.insert(0, str(INSTALLED / "library.zip" / "comInterfaces"))
	import monkeyPatches

	monkeyPatches.applyMonkeyPatches()


def start() -> None:
	import mainloop
	import windows

	mainloop.install()
	windows.install()
	import events
	import globalVars
	import msaa  # noqa: F401
	import text  # noqa: F401
	import NVDAState
	from argsParsing import getParser

	globalVars.appArgs = getParser().parse_args(["--disable-addons", "--config-path", folder.name])
	NVDAState._initializeStartTime()
	import config
	import core
	import logHandler
	from misses import Errors

	logHandler.log.addHandler(Errors(logging.ERROR))
	config.initialize()
	config.conf["speech"]["synth"] = "espeak"
	config.conf["braille"]["display"] = "noBraille"
	import languageHandler

	languageHandler.setLanguage("en")
	import appModuleHandler

	appModuleHandler.initialize()
	import speechDictHandler

	speechDictHandler.initialize()
	import characterProcessing

	characterProcessing.initialize()
	import speaker

	speaker.install()
	import speech

	speech.initialize()
	import brailleTables

	brailleTables.initialize()
	import braille.input

	braille.input.initialize()
	braille.initialize()
	import vision

	vision.initialize()
	import displayModel

	displayModel.initialize()
	core._initializeObjectCaches()
	import UIAHandler

	UIAHandler.initialize()
	import IAccessibleHandler

	IAccessibleHandler.initialize()
	import inputCore

	inputCore.initialize()
	import keyboardHandler
	import watchdog

	keyboardHandler.initialize(watchdog.WatchdogObserver())
	import globalPluginHandler

	globalPluginHandler.initialize()
	import queueHandler
	import textUtils._wordSeg

	textUtils._wordSeg.initialize()
	queueHandler.queueFunction(queueHandler.eventQueue, core._setInitialFocus)
	core._pump = pump(core)()
	core.requestPump()
	from winAPI import sessionTracking

	sessionTracking.initialize()
	NVDAState._TrackNVDAInitialization.markInitializationComplete()
	queueHandler.queueFunction(queueHandler.eventQueue, core.postNvdaStartup.notify)
	events.start()


def pump(core) -> type:
	"""`CorePump`, which `core.main` defines inside itself, from its source as it stands."""
	import ast

	import baseObject
	import braille
	import IAccessibleHandler
	import JABHandler
	import mouseHandler
	import queueHandler
	import touchHandler
	import vision
	import watchdog
	import wx
	from winAPI import sessionTracking

	tree = ast.parse(Path(core.__file__).read_text(encoding="utf-8"))
	found = [node for node in ast.walk(tree) if isinstance(node, ast.ClassDef) and node.name == "CorePump"]
	scope = vars(core) | locals()
	exec(compile(ast.Module(found, []), core.__file__, "exec"), scope)
	return scope["CorePump"]
