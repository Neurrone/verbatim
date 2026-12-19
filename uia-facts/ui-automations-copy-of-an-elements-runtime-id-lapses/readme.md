# UI Automation's copy of an element's runtime id lapses

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

A client holds an element for longer than UI Automation keeps its copy of the element's runtime id, then makes a call that needs the runtime id, such as `AddEventHandlerGroup` on the element or a `GetRuntimeId` read.

### Symptoms

The call fetches the runtime id from the provider again before doing its own work. On mockapp's button `First`, a cold `AddEventHandlerGroup` cost 9 provider calls where a warm one cost 3: `FragmentRoot`, `HostRawElementProvider`, `GetRuntimeId`, `FragmentRoot`, `HostRawElementProvider` and `ProviderOptions`, which is exactly what a `GetRuntimeId` read alone costs when the copy has lapsed, then the warm call's `FragmentRoot`, `HostRawElementProvider` and `FragmentRoot`. Moving a registration to the element it already follows, which costs nothing warm, cost `GetRuntimeId` 1, `ProviderOptions` 1, `HostRawElementProvider` 2 and `FragmentRoot` 2 when the copy had lapsed. The answers are the same; only the cost differs.

A `GetRuntimeId` read with no pause made no provider call, and one after a pause of 1 second made provider calls (uia-facts' provider program, 2026-11-05). The lapse is not a fixed lifetime: with pauses of 250 to 400 ms taken in turn, a move after a longer pause found the copy warm where one after a shorter pause had found it lapsed, so no pause below about a second can be relied on to stay warm, which is why the workaround below reads the runtime id just before the call. The copy is kept per element: reading the name of `First`, of another button or of the window, or registering on another button, leaves `First` cold.

An element built with a cache request, as every event's sender is, holds its runtime id itself: after a pause of 1 second `GetRuntimeId` made no provider call on the sender of any of 11 kinds of event raised on an object with a runtime id, where the same node found with nothing cached cost 6. Its cached property 30000 (`UIA_RuntimeIdPropertyId`) gave the same id with no provider call, in the callback and after the pause, for all 12 kinds tried, whether or not the event's request asked for it, and asking for it changed no event's provider calls. The exception is a simple MSAA child whose parent cannot be read, which has no runtime id: the cached property is not supported, and `GetRuntimeId` gives an empty array, in 1 provider call after the pause (uia-facts' provider program, 2026-12-16).

The same experiments found no provider call made after a registration, a removal or a read had returned: every call came before it returned, except `AdviseEventRemoved`, which comes late. So a test that counts provider calls right after one of them returns, as legacy:crates/mockapp/tests/call_counts.rs does, counts every call but a removal's `AdviseEventRemoved`.

### Not affected

The answers of the calls; only their provider calls change.

### Workarounds that worked

- Reading the cached property 30000 in place of `GetRuntimeId`, on an element built with a cache request: no provider call at any time. Verbatim's UI Automation handlers read their sender's runtime id so.
- Reading the element's runtime id (`GetRuntimeId`) just before the call renews the copy: with it, the registration cost the warm provider calls, and the move to the element already followed cost nothing, after a pause of 1 second, past the lapse (uia-facts' provider program, 2026-11-06). The read itself costs the 6 provider calls when the copy has lapsed, so it moves the cost rather than removing it.

### Workarounds that didn't work

- Reading another property of the element, such as its name, or touching another element of the same provider: neither renews the copy.

### NVDA

Not examined; the fault changes only what a call costs, not what it answers.

### Reproduction test

No test reproduces the lapse, because reaching it needs a pause, which `books/dev/src/reference/testing.md` forbids in a test; the fact binary in [`uia-facts/uia-answers-some-calls-in-the-client/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/uia-answers-some-calls-in-the-client/readme.md) reproduces it. `call_counts::uia_event_registrations_cost_exactly` (legacy:crates/mockapp/tests/call_counts.rs) reads the runtime id before each of its two measured registration steps, so it pins the warm costs; it passed 50 of 50 runs alone and 5 of 5 with its binary. With a 1.5 s pause before each step, it passed 10 of 10 with the read and failed 5 of 5 without it, with the cold costs above.

### Evidence

Experiments of 2026-11-03 that traced mockapp's provider hits in order between marker messages, whose code was not kept, for the call lists and the workaround; [`uia-facts/uia-answers-some-calls-in-the-client/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/uia-answers-some-calls-in-the-client/readme.md) for the moves and the pauses, the workaround again, and an event's sender.
