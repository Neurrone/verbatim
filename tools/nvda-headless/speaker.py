"""The synthesizer stand-in, and what NVDA says and plays.

The synthesizer has the facts of eSpeak NG, which NVDA's live captures were recorded with.
"""

import sys
import threading
import types

import clock

#: How long a character takes to say, in microseconds (Claude, 2026-12-04).
CHARACTER = 60_000

#: Everything heard or asked for, in order: each with its time and kind.
said: list[dict] = []


def _note(kind: str, **what) -> None:
	said.append({"t": clock.now, "kind": kind, **what})


def _text(sequence) -> list[str]:
	return [item if isinstance(item, str) else repr(item) for item in sequence]


# NVDA's extension points hold a handler only while something else does, as this module holds these.


def _requested(speechSequence, symbolLevel=None, priority=None, **_):
	_note("requested", speech=_text(speechSequence), priority=getattr(priority, "name", None))


def _queued(speechSequence, **_):
	"""What the live captures recorded: speech as NVDA's speech manager took it."""
	_note("queued", text="".join(item for item in speechSequence if isinstance(item, str)).strip())


def _delivered(speechSequence):
	_note("delivered", speech=_text(speechSequence))


def _beep(hz, length, left=50, right=50, **_):
	_note("beep", hz=hz, length=length)
	return False


def _wave(fileName, **_):
	_note("wave", file=fileName)
	return False


def install() -> None:
	"""Puts the stand-in where NVDA looks for eSpeak NG."""
	from speech import commands
	from synthDriverHandler import SynthDriver, VoiceInfo, synthDoneSpeaking, synthIndexReached

	class Synthesizer(SynthDriver):
		name, description = "espeak", "eSpeak NG"
		supportedSettings = (SynthDriver.RateSetting(), SynthDriver.PitchSetting(), SynthDriver.VolumeSetting())
		supportedCommands = {
			commands.IndexCommand,
			commands.CharacterModeCommand,
			commands.LangChangeCommand,
			commands.BreakCommand,
			commands.PitchCommand,
			commands.RateCommand,
			commands.VolumeCommand,
			commands.PhonemeCommand,
		}
		supportedNotifications = {synthIndexReached, synthDoneSpeaking}
		voice = "en"
		language = "en"
		availableVoices = {"en": VoiceInfo("en", "English", "en")}
		rate, pitch, volume = 30, 40, 100

		def __init__(self):
			super().__init__()
			#: When each mark of the utterance being said is reached, `None` for its end.
			self.marks: list[tuple[int, int | None]] = []
			threading.Thread(target=self._report, name="synthesizer", daemon=True).start()

		def speak(self, speechSequence):
			at = max([clock.now, *(at for at, _ in self.marks)])
			for item in speechSequence:
				if isinstance(item, str):
					at += len(item) * CHARACTER
				elif isinstance(item, commands.IndexCommand):
					self.marks.append((at, item.index))
			self.marks.append((at, None))

		def cancel(self):
			_note("cancel")
			self.marks.clear()

		def _report(self):
			while True:
				clock.wait(lambda: bool(self.marks) and self.marks[0][0] <= clock.now)
				_, index = self.marks.pop(0)
				if index is None:
					synthDoneSpeaking.notify(synth=self)
				else:
					_note("index", index=index)
					synthIndexReached.notify(synth=self, index=index)

	def due():
		import synthDriverHandler

		synthesizer = synthDriverHandler.getSynth()
		return synthesizer.marks[0][0] if synthesizer and synthesizer.marks else None

	clock.dues.append(due)
	module = types.ModuleType("synthDrivers.espeak")
	module.SynthDriver = Synthesizer
	sys.modules[module.__name__] = module

	import nvwave
	import speech.extensions
	import synthDriverHandler
	import tones

	speech.extensions.pre_speech.register(_requested)
	speech.extensions.pre_speechQueued.register(_queued)
	synthDriverHandler.pre_synthSpeak.register(_delivered)
	tones.decide_beep.register(_beep)
	nvwave.decide_playWaveFile.register(_wave)
