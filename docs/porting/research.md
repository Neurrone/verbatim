# Tracing NVDA and crossing a boundary

Part of [the porting guide](readme.md). What research into an NVDA behaviour establishes before its port or design, and what a design states for work that crosses a process or thread boundary. Where each part of the work lives is [the map](map.md)'s.

## NVDA's causal path

Start from the NVDA functions that produce the behaviour in its pinned source under `nvda/` (the ground rules), then trace the whole path that produces it, searching callers and consumers rather than stopping at the handler whose name sounds right, because a plausible name is no proof the path is understood. As each applies, establish:

- where the raw input or platform event starts, and the registrations, hooks, callbacks, RPC or injected sources it passes through;
- early filtering and event acceptance;
- ordering, limiting, deduplication and coalescing;
- the thread and process each stage assumes, and its synchronous cross-process calls;
- object construction or lookup;
- state changed when an event is queued, and when it runs;
- the focus, navigator, foreground or document state affected;
- handler dispatch and overrides, and the downstream consumers;
- speech, braille, sound or other output;
- the value of every property and relation the output reads, from the NVDAObject class that serves the object and its overlay classes (`IAccessible._get_name`, `_get_parent`, `positionInfo`, `UIA`'s counterparts, a behaviour's `getDialogText`), never from the speech function or the API alone, because a speech port read only the speech functions and missed `_get_parent`'s simple-child rule and `_get_name`'s combo box rule (2026-12-10);
- cancellation, supersession and stale events;
- failure and timeout behaviour;
- application-specific exceptions and the configuration that changes the path;
- the reason for surprising behaviour, where the source or a capture shows it.

Research returns the path as prose, each step citing NVDA's file and function, and classes each material behaviour or mechanism, without file contents:

- **Preserve**: behaviour Verbatim matches.
- **Replace**: the requirement stays, met by Verbatim's own architecture.
- **Omit or defer**: not built now, with the reason.
- **Unresolved**: still needs evidence or a decision of Dickson's.

An NVDA implementation detail is not a requirement, and a different architecture is no licence to change what is heard. Nontrivial behaviour the research establishes that `docs/nvda/` lacks is written there with its citations.

## Work across a process or thread boundary

A port makes no new split (the ground rules). A design whose work crosses a process or thread boundary states, in the design, so every builder reads the same answers:

- which process receives the original information;
- which process may make each call that can block;
- which thread owns each piece of mutable state;
- what crosses the boundary, and what must not;
- how identity is represented across it;
- the ordering it guarantees;
- its cancellation and staleness rules;
- its timeout behaviour;
- what happens when a process fails or restarts.
