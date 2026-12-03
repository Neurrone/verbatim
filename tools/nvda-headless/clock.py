"""One simulated clock, in microseconds, and the order NVDA's threads run in.

`install` runs before NVDA is imported, so that the `time`, `threading` and `queue` every NVDA module binds are
these. Threads stay real ones, which COM needs, but one runs at a time: it holds the baton until it waits
(a sleep, an event, a queue, an idle main loop). With nothing able to run, the clock jumps to the next due time.
The order among threads able to run is by how long they have been able to, or drawn from a seed.
"""

import datetime
import queue
import random
import threading
import time
from collections.abc import Callable

from misses import miss

#: `time.time()` at simulated zero.
EPOCH = 1_795_000_000
#: A thread that reads the clock this often without waiting would never end.
SPIN = 1_000_000

_real_sleep = time.sleep
_real_start = threading.Thread.start
_real_join = threading.Thread.join
_real_wait = threading.Event.wait
_real_condition_wait = threading.Condition.wait
_Queue = queue.Queue


class _Turn:
	"""A thread's place in the order."""

	def __init__(self, name: str):
		self.name = name
		self.go = threading.Semaphore(0)
		self.ready: Callable[[], bool] | None = None
		self.deadline: int | None = None
		self.since = 0
		self.waiting = False
		self.over = False


now = 0
_reads = 0
_count = 0
_turns: list[_Turn] = []
_by_thread: dict[int, _Turn] = {}
_seeded: random.Random | None = None
#: Gives the next time something outside the threads is due.
dues: list[Callable[[], int | None]] = []
#: What ended a thread.
failures: list[BaseException] = []


def seed(value: int) -> None:
	"""Draws the order of threads that could run at once from a seed."""
	global _seeded
	_seeded = random.Random(value)


def mine() -> _Turn | None:
	return _by_thread.get(threading.get_ident())


class borrowed:
	"""Runs a native thread's call into Python as the turn of the thread that waits for it."""

	def __init__(self, turn: _Turn):
		self.turn = turn

	def __enter__(self):
		_by_thread[threading.get_ident()] = self.turn

	def __exit__(self, *_):
		del _by_thread[threading.get_ident()]


def advance(to: int) -> None:
	"""Time passing while a thread works, as a slow read does."""
	global now, _reads
	if to > now:
		now, _reads = to, 0


def _next() -> _Turn:
	global _count
	while True:
		able = []
		for turn in _turns:
			if turn.waiting:
				due = turn.deadline is not None and turn.deadline <= now
				if due or (turn.ready is not None and turn.ready()):
					_count += 1
					turn.waiting, turn.since = False, _count
			if not turn.waiting and not turn.over:
				able.append(turn)
		if able:
			return _seeded.choice(able) if _seeded else min(able, key=lambda turn: turn.since)
		later = [turn.deadline for turn in _turns if turn.waiting] + [due() for due in dues]
		later = [due for due in later if due is not None and due > now]
		if not later:
			raise miss("every thread waits for something that never comes")
		advance(min(later))


def _switch(me: _Turn) -> None:
	turn = _next()
	if turn is not me:
		turn.go.release()
		if not me.over:
			me.go.acquire()


def wait(ready: Callable[[], bool] | None = None, until: int | None = None) -> None:
	"""Lets other threads run until `ready()`, or until a time."""
	me = mine()
	me.ready, me.deadline, me.waiting = ready, until, True
	_switch(me)


def _microseconds(seconds: float | None) -> int | None:
	return None if seconds is None else now + max(0, round(seconds * 1_000_000))


def _sleep(seconds: float) -> None:
	if mine() is None:
		return _real_sleep(seconds)
	wait(until=_microseconds(seconds))


def _read() -> int:
	global _reads
	_reads += 1
	if _reads > SPIN:
		raise miss("a loop reads the clock without waiting")
	return now


class _Event(threading.Event):
	def wait(self, timeout=None):
		if mine() is None or self.is_set():
			return _real_wait(self, timeout)
		wait(self.is_set, _microseconds(timeout))
		return self.is_set()


class _SimulatedQueue(_Queue):
	def get(self, block=True, timeout=None):
		if block and mine() is not None and self.empty():
			wait(lambda: not self.empty(), _microseconds(timeout))
			block = False
		return super().get(block, None)


def _condition_wait(self, timeout=None):
	if timeout is not None and mine() is not None:
		raise miss("a lock is waited for in real time")
	return _real_condition_wait(self, timeout)


def _start(thread: threading.Thread) -> None:
	global _count
	turn = _Turn(thread.name)
	_count += 1
	turn.since = _count
	run = thread.run

	def managed():
		_by_thread[threading.get_ident()] = turn
		turn.go.acquire()
		try:
			run()
		except BaseException as error:
			failures.append(error)
			raise
		finally:
			turn.over = True
			_switch(turn)

	thread.run, thread.turn = managed, turn
	# `Thread.start` waits in real time for the new thread, which needs no baton to say it runs.
	me = _by_thread.pop(threading.get_ident())
	try:
		_real_start(thread)
	finally:
		_by_thread[threading.get_ident()] = me
	_turns.append(turn)


def _join(thread: threading.Thread, timeout=None):
	if mine() is None:
		return _real_join(thread, timeout)
	wait(lambda: thread.turn.over, _microseconds(timeout))


class _DateTime(datetime.datetime):
	@classmethod
	def now(cls, tz=None):
		raise miss("datetime.now: not on the simulated clock")

	today = utcnow = now


def install() -> None:
	main = _Turn("main")
	_turns.append(main)
	_by_thread[threading.get_ident()] = main
	# A log record's time must not count as a read: what NVDA logs would change when it speaks.
	import logging

	real_time = type(time)("time")
	real_time.__dict__.update(vars(time))
	real_time.time = lambda: EPOCH + now / 1_000_000
	real_time.time_ns = lambda: EPOCH * 1_000_000_000 + now * 1000
	logging.time = real_time

	time.time = lambda: EPOCH + _read() / 1_000_000
	time.time_ns = lambda: EPOCH * 1_000_000_000 + _read() * 1000
	for name in ("perf_counter", "monotonic", "process_time", "thread_time"):
		setattr(time, name, lambda: _read() / 1_000_000)
		setattr(time, f"{name}_ns", lambda: _read() * 1000)
	time.sleep = _sleep
	threading.Event = _Event
	threading.Thread.start = _start
	threading.Thread.join = _join
	threading.Condition.wait = _condition_wait
	queue.Queue = _SimulatedQueue
	datetime.datetime = _DateTime
