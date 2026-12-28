# Design records

Each page here explains how one piece of the rewrite's code works today. Its decisions, with the options weighed and the limits accepted, are in [the decision records](../../reference/adr/readme.md), and its mechanism's details in each crate's root `//!` docs, which are kept current with the code. Pages that described the product before the rewrite are on the `legacy` branch, and an area's page is written again when the rewrite ports that area.

Records of work still being designed or built are kept in the repository and are published here once that work is finished.

- [Focus in Core](focus-in-core.md) — NVDA's focus rules ported into Core: acceptance, the last queued focus, the foreground and focus speech.
- [Core's pump, drain and waits](pump.md) — NVDA's event pump, its nested drains, timed waits and the caret wait, with their measurements.
- [The listener without connections](listener-without-connections.md) — why only an application's own outpost connects to it.
- [Key holding](key-holding.md) — holding caret keys as NVDA does.
- [Classic edit text](classic-edit.md) — how a classic edit control's text is read by window messages, with its decision in [ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md).
- [The ring, checkpoints and dumps](dumps.md) — each process's newest lines in memory, the states a replay may start from, what is saved of a process that crashed or hung, and how it replays.
- [Text read with its controls and formatting](text-with-formatting.md) — how a line is read with the controls it is in, as one flat list, and how the remote program that reads it goes on where it stopped.
- [Copying the ring to files](copying-the-ring.md) — how a recording gets from each process's memory into files without any thread waiting for it, and how one starts, stops and survives crashes while Verbatim runs.
- [Containment](containment.md) — what a panic or a crash ends in each process, how keys pass around a stuck Core, and how a reader ends without dying in the middle of an application's call.
- [Speech](speech.md) — how what Core says is queued, cut, synthesized in another process and played, what speech's thread decides, and the sequences it must not break.
- [The audio device](audio-device.md) — what happens to speech and sounds when the device goes, comes back, changes or cannot be opened, as NVDA has it.
- [The settings and their dialog](settings.md) — who owns each setting, how a change is applied, saved and answered, and how a setting, a control or a page is added.
- [Recording and replay](recording.md) — how Verbatim records every value that reaches it from outside and replays its own code over the recording, with its decisions in [ADR 0009](../../reference/adr/0009-recording-and-replay.md).
- [How a recording is replayed](replay.md) — the code that the live run and the replay share, how a thread's log is read line by line, what a new call, message or thread needs, and what stays unprotected.
- [The end-to-end suite](e2e.md) — how scenarios run against real applications, how a step ends, the files a scenario keeps and the real-API matrix.
