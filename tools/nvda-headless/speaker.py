"""The synthesizer stand-in, and what NVDA says and plays.

The synthesizer is NVDA's eSpeak NG driver, which its live captures were recorded with, over the installed
library. So its voices, languages and settings are the real ones, and only the saying is simulated.
"""

import threading
import types

import clock
import gate

# What eSpeak NG knows and is set to, which depends on its installed data alone.
gate.allow(
	"espeak",
	"espeak_Info espeak_Initialize espeak_SetSynthCallback espeak_ListVoices espeak_GetCurrentVoice"
	" espeak_SetVoiceByName espeak_SetVoiceByProperties espeak_SetParameter espeak_GetParameter espeak_Terminate",
)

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
	"""Has NVDA's eSpeak NG driver say its speech here."""
	from speech import commands
	from synthDriverHandler import synthDoneSpeaking, synthIndexReached
	from synthDrivers import _espeak, espeak

	# No audio device is opened.
	player = types.SimpleNamespace(stop=lambda: None, close=lambda: None)
	_espeak.nvwave = types.SimpleNamespace(WavePlayer=lambda **_: player)

	class Synthesizer(espeak.SynthDriver):
		def __init__(self):
			super().__init__()
			#: When each mark of the utterance being said is reached, `None` for its end.
			self.marks: list[tuple[int, int | None]] = []
			self.paused: int | None = None
			clock.dues.append(self.due)
			threading.Thread(target=self._report, name="synthesizer", daemon=True).start()

		def speak(self, speechSequence):
			now = clock.now if self.paused is None else self.paused
			at = max([now, *(at for at, _ in self.marks)])
			for item in speechSequence:
				if isinstance(item, str):
					at += len(item) * CHARACTER
				elif isinstance(item, commands.IndexCommand):
					self.marks.append((at, item.index))
			self.marks.append((at, None))

		def cancel(self):
			_note("cancel")
			self.marks.clear()
			self.paused = None

		def pause(self, switch):
			if switch and self.paused is None:
				self.paused = clock.now
			elif not switch and self.paused is not None:
				self.marks = [(at + clock.now - self.paused, index) for at, index in self.marks]
				self.paused = None

		def due(self) -> int | None:
			return self.marks[0][0] if self.marks and self.paused is None else None

		def reached(self) -> bool:
			due = self.due()
			return due is not None and due <= clock.now

		def _report(self):
			while True:
				clock.wait(self.reached)
				# Another thread may have run since, and cancelled, spoken or paused.
				if not self.reached():
					continue
				_, index = self.marks.pop(0)
				if index is None:
					synthDoneSpeaking.notify(synth=self)
				else:
					_note("index", index=index)
					synthIndexReached.notify(synth=self, index=index)

	espeak.SynthDriver = Synthesizer

	import nvwave
	import speech.extensions
	import synthDriverHandler
	import tones

	speech.extensions.pre_speech.register(_requested)
	speech.extensions.pre_speechQueued.register(_queued)
	synthDriverHandler.pre_synthSpeak.register(_delivered)
	tones.decide_beep.register(_beep)
	nvwave.decide_playWaveFile.register(_wave)
