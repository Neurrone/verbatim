"""The synthesizer stand-in, and what NVDA says and plays.

The synthesizer is NVDA's eSpeak NG driver, which its live captures were recorded with, over the installed
library. So its voices, languages and settings are the real ones, and only the saying is simulated: each utterance
lasts as long as the recorded one with its words took (`world.lengths`), and one the recording has no length for is
a miss, with no rate to guess one by (Dickson, 2026-12-06).
"""

import threading
import types

import clock
import gate
import world
from misses import miss

# What eSpeak NG knows and is set to, which depends on its installed data alone.
gate.allow(
	"espeak",
	"espeak_Info espeak_Initialize espeak_SetSynthCallback espeak_ListVoices espeak_GetCurrentVoice"
	" espeak_SetVoiceByName espeak_SetVoiceByProperties espeak_SetParameter espeak_GetParameter espeak_Terminate",
)

#: Everything heard or asked for, in order: each with its time and kind.
said: list[dict] = []
#: Whether a thread of its own reports each mark as it is reached. Without one, the caller calls `report`.
threaded = True
#: The synthesizer NVDA made, once it has.
synthesizer = None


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
	if not threaded:
		# eSpeak NG's own thread only ever says what `speak` gives it, which is simulated.
		_espeak.BgThread = lambda: types.SimpleNamespace(start=lambda: None)

	class Synthesizer(espeak.SynthDriver):
		def __init__(self):
			super().__init__()
			#: When each mark of the utterances being said is reached, `None` for an utterance's end. A time of
			#: `None` is never reached: the recording does not say when.
			self.marks: list[tuple[int | None, int | None]] = []
			#: The words of each utterance being said whose end the recording does not tell.
			self.untimed: list[str] = []
			self.paused: int | None = None
			clock.dues.append(self.due)
			global synthesizer
			synthesizer = self
			if threaded:
				threading.Thread(target=self._report, name="synthesizer", daemon=True).start()

		def speak(self, speechSequence):
			now = clock.now if self.paused is None else self.paused
			before = [at for at, _ in self.marks]
			# It is said once what came before it has been.
			start = None if None in before else max([now, *before])
			# The next recorded utterance with its words, in the recording's order.
			words = world.words("".join(item for item in speechSequence if isinstance(item, str)))
			recorded = world.lengths.get(words)
			if not recorded:
				miss(f"speech: the recording has no utterance {words!r} left")
				length = None
			else:
				length = recorded.pop(0)
				if length is None:
					self.untimed.append(words)
			end = None if start is None or length is None else start + length
			said = [at for at, item in enumerate(speechSequence) if isinstance(item, str) and item.strip()]
			for at, item in enumerate(speechSequence):
				if not isinstance(item, commands.IndexCommand):
					continue
				# The recording tells when an utterance began and ended, and nothing of the words between.
				if not said or at > said[-1]:
					self.marks.append((end, item.index))
				elif at < said[0]:
					self.marks.append((start, item.index))
				else:
					miss(f"speech: an index inside {speechSequence!r}, whose time the recording does not tell")
					self.marks.append((None, item.index))
			self.marks.append((end, None))

		def cancel(self):
			_note("cancel")
			self.marks.clear()
			self.untimed.clear()
			self.paused = None

		def pause(self, switch):
			if switch and self.paused is None:
				self.paused = clock.now
			elif not switch and self.paused is not None:
				later = clock.now - self.paused
				self.marks = [(None if at is None else at + later, index) for at, index in self.marks]
				self.paused = None

		def unended(self) -> None:
			"""Makes a miss of each utterance still being said whose end the recording does not tell."""
			for said in self.untimed:
				miss(f"speech: {said!r} goes on past where the recording cut it off")

		def due(self) -> int | None:
			return self.marks[0][0] if self.marks and self.paused is None else None

		def reached(self) -> bool:
			due = self.due()
			return due is not None and due <= clock.now

		def _report(self):
			while True:
				clock.wait(self.reached)
				# Another thread may have run since, and cancelled, spoken or paused.
				if self.reached():
					self.report()

		def report(self):
			"""Says that the next mark, which is due, was reached."""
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
