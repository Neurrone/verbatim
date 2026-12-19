# Design records

Each page here explains how one piece of finished work works today, with no alternatives or history. Its decisions, with the problem, the options weighed and why each was taken or rejected, and the limits accepted, are a numbered record in [the decision records](../../reference/adr/readme.md), and its mechanism's details are in each crate's root `//!` docs, which are kept current with the code. The other pages still keep their alternatives and reasons beside the explanation, and each is split the same way when its work next changes.

Each page describes the product as it runs on today's crates. The rewrite ([ADR 0007](../../reference/adr/0007-the-rewrite.md)) rewrites a page when it ports that area, as [the skeleton phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/skeleton.md), "Replaced and removed", lists, and keeps the decisions the pages and their records hold except where ADR 0007 amends them.

Records of work still being designed or built are kept in the repository and are published here once that work is finished.

- [Ownership](ownership.md) — one owner for every fact: who owns what and how each rule is held, with its decisions in [ADR 0006](../../reference/adr/0006-one-owner-per-fact.md).
- [How focus works](focus.md) — how a focus change travels from an application to speech, with its decisions in [ADR 0001](../../reference/adr/0001-focus.md).
- [Focus in Core](focus-in-core.md) — NVDA's focus rules ported into Core: acceptance, the last queued focus, the foreground and focus speech.
- [Core's pump, drain and waits](pump.md) — NVDA's event pump, its nested drains, timed waits and the caret wait, with their measurements.
- [Focus validity](focus-validity.md) — how every focus candidate, MSAA and UI Automation, is judged by one definition in Core, at its turn and while a caret key waits, with its decisions in [ADR 0004](../../reference/adr/0004-focus-validity.md).
- [The listener without connections](listener-without-connections.md) — why only an application's own outpost connects to it.
- [UIA shapes](uia-shapes.md) — every cached UIA read declared with its request.
- [Wake-ups](wake-ups.md) — the sources of Verbatim's wake-ups and the reason for each fix.
- [The terminal model](terminal-model.md) — how terminal screens change, and the rules Verbatim reads them by.
- [Key holding](key-holding.md) — holding caret keys as NVDA does.
- [Classic edit text](classic-edit.md) — how a classic edit control's text is read by window messages, with its decision in [ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md).
- [Recording and replay](recording.md) — how Verbatim records every value that reaches it from outside and replays its own code over the recording, with its decisions in [ADR 0009](../../reference/adr/0009-recording-and-replay.md).
- [The end-to-end suite](e2e.md) — how scenarios run against real applications, how a step ends, the files a scenario keeps and the real-API matrix.
