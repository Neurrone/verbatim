# Code review in this repository

A review checks a finished change, or a design, against the code, NVDA's pinned source and Dickson's rulings. It finds defects. It does not add requirements, ask for more evidence than the change needs, or propose features. `CLAUDE.md`, "How work is done", says when a review happens.

The reviewer gets the diff and the item it implements, not the author's reasoning, and reads any file it needs.

## What a review looks for

- Work outside the item's scope: a change the item does not call for.
- A claim about NVDA that its pinned source or a capture contradicts.
- A spoken expectation with no capture or cited source line behind it.
- A test that accepts two outcomes, waits on time rather than evidence, runs a copy of Verbatim's own code, or passes when the behaviour it names is removed (`books/dev/src/reference/testing.md`). A check, simulator rule or tool is held to the same: it has been seen failing on the fault it is for.
- A race hidden by a retry, a sleep or a bound added for one failure.
- A wake-up, call into another process, lock or timer added on the event or speech path that the change does not account for.
- State in the code that its design's state table does not list, or a flag or optional field that stands in for a state.
- An addition to shared machinery (a kind of request or reply, a queue hook, a copied fact) that the change does not need.
- A document that describes removed code, or a decision attributed to Dickson that he did not take.
- A removal that something still depends on.
- An ending nobody planned for. For each process, wait, watch, held key or file the change starts, the reviewer names what ends it on success, on failure, at its time limit, when its owner exits and when the user leaves; a missing one is a must-fix.
- A fact the change writes, copies or judges whose other writers and readers are not accounted for. The reviewer lists them with a grep, inside the diff and outside it, and gives one sequence through each. A holder of the same fact that the change does not update is a must-fix, because 15 of 18 recent defects in the 2026-11-27 audit came from a reader or writer outside the diff.
- A default (`unwrap_or`, `unwrap_or_default`, 0, the first index, an empty string) on a value that can be missing for a reason outside Verbatim's code: another process, the system, a file or the user.
- A rule that decides a fact another function already decides. The change calls that function or replaces both.
- An invalid value a new type can hold, or a defect log, catch-all arm or run-time check that a plain type could remove: a per-state enum, a token with a private constructor, consuming `self` or a `!Send` marker. A run-time check stays only for a value from another process, the system or a file.
- A catch-all Clippy's `wildcard_enum_match_arm` cannot see, checked by hand: a tuple scrutinee's `_` (`match (a, b) { .., _ => }`), `matches!`, and a wildcard nested inside a variant, because the command scopes' catch-alls hid a planned variant.
- An ordering rule (before, exactly once, never after) kept by a comment where a type or a consumed token could keep it.
- A resource used, blocked on or dropped on a thread its rule forbids: a COM object, a handle, a lock, a window, a buffer in flight, or a call that may block.
- A resource whose owner, or the moment it ends, is not one value: a writer dropped with a write in flight, a handle with two closers.
- A failure from Windows or another process turned into no input, or logged at debug level.
- A log line at the wrong level for [what its call is for](books/dev/src/reference/crates/verbatim-log.md), or one written at `info` that holds text the user typed, read or heard, or that is written per key, event or utterance, because the compiler checks only that a line goes through `verbatim-log` and names a category.
- A test tool that can produce a sequence no recording shows, or cannot produce one that real use makes.
- The builder's `cargo xtask selfcheck` answers: the reviewer reads each prompt's answer and runs it over the diff again.

In a port of NVDA behaviour, the reviewer treats the change as subtly wrong despite its passing tests, and also looks for:

- A stage of NVDA's causal path ([the porting guide](docs/porting/research.md)) left out, an NVDA behaviour treated as an implementation detail, or an implementation detail treated as required behaviour.
- A deliberate difference from NVDA with no parity entry.
- Events stale, out of order, delivered twice or wrongly coalesced, and focus or foreground state read at the wrong time.
- Cancellation or supersession that comes too late.
- Identity confused across processes, a call made from a process that may not make it, or a blocking call on the wrong thread.
- Failure isolation weakened, or a restart that loses state the behaviour needs.
- A different choice of accessibility API than NVDA makes for the same window.
- An expectation or a test weakened during implementation.
- A call into the application that the design's costing did not predict, or made from a process other than the one it names.
- UIA calls in sequence that one remote operation could make in one round trip, a property fetched that the event's cache request already held, or a cached read the request did not fill.
- Work done, or a thread woken, on every occurrence of an event when it is only needed when the event is spoken, or per-event work that grows with the application (a document, a history, a tree) and could be done once.
- A call-count test left unchanged by a change to the calls it counts.

## Reviewing a design

A design is written for a new lifecycle or complex work beyond NVDA (`CLAUDE.md`, "How work is done"), of that part only, just before its build; everything else goes in the brief as a paragraph: new types and enums, fields on existing messages, menu items, log fields, and straight ports. A new error type and the tray menu with its sounds needed no design; the logging writer's thread, `AsOf`'s rule on who keeps the focus, the pump's waits, and a classic edit's selection held between reads did.

Beside its tables, a design states the speech in each sequence it changes; a table of the states it adds and what each rule does in each; what the replaced code did and said, and what other code relied on it for, each mapped to new code, a test or a ruling; and its size against NVDA's lines for the behaviour, a figure to report, not a gate. A claim that no fact is held twice, or that a process sees what it decides on, is made only from the tables, never from memory, because such a claim made without them let the caret key sent by an outpost through.

A design carries these tables, and a design without them is returned unreviewed: every fact it adds or changes, in every process, with its one owner, its writers and its readers; every decision made outside Core's running job, with each fact it depends on and whether the deciding process sees that fact, in order; every mechanism added to save calls, round trips, wake-ups or time, with the measurement that justifies it; and six tables of what its types must hold:

- **States:** the invalid values each new type can hold, and why a type cannot remove each.
- **Order:** each rule of the form before, exactly once or never after, and what keeps it: a typestate, a consumed token, or a run-time check with its reason.
- **Threads:** for each resource (a COM object, a handle, a lock, a window, a buffer in flight, a call that may block), the threads that may use it, block on it and drop it.
- **Lifetimes:** who owns each resource, and until when.
- **Failures:** each failure from Windows or another process, and the input or variant it becomes.
- **Test tools:** the sequences each test tool can produce that reality cannot, and the real ones it cannot produce.

The six tables exist because every bug after the protocol's design was inside a process where a type allowed it.

The tables carry only rows the design adds or changes. The reviewer checks each row by grep against the design and the code, then looks for:

- A fact with two owners or two writers, or a decision made by a process that does not see a fact it depends on, in order. Each is a must-fix whatever sequences pass, because the caret key sent by an outpost passed its named sequences while Core and the outpost each decided the order of keys, and failed three review rounds (2026-12-04).
- A mechanism added for speed with no measurement showing the simpler design misses a budget. The fix is its removal.
- Old behaviour the design does not map. Where the design replaces old code, the reviewer follows the old behaviour from its entry points through every caller and callee in every crate, and its old tests and scenarios, independently of the design's list, and each thing the old code does that the design neither maps nor rules out is a must-fix, because the objects design missed the old navigator's cross-process routing.
- A second way of doing a job the code already has a mechanism or pattern for: the reviewer names the existing one (such as the window facts' raw interface under neutral composition), and a design that adds another without a reason is a must-fix, because the recording writers were bolted onto the readers' cooked interface call by call while that pattern stood beside them.
- A cross-process split justified by resemblance to NVDA's code: NVDA does on one thread what the split puts in two processes, so the resemblance is no evidence.

A design gets one review, which checks it against the code, NVDA's pinned source and the rulings and adds no requirements. Its findings are fixed once and the build starts; a point the designer and reviewer cannot settle in one more exchange goes in the report.

Each finding names its mechanism and is classed: a gap (detail missing or wrong), a machinery defect (a mechanism beyond one queue whose jobs change state in turn fails or invites a defect class), or a model contradiction (the core model cannot give NVDA's behaviour or a ruled one, by a concrete sequence). The review carries each mechanism's fix count from earlier rounds. At a mechanism's second fix, the finding asks whether it should exist, and the fix is its removal or a simpler mechanism unless the design shows why it must stay. A model contradiction stops the work for Dickson; more than two machinery defects in one round remove that machinery rather than fix it.

## What a finding carries

Each finding gives:

- the file and line;
- the defect in one sentence;
- a concrete counterexample: a sequence, a failing test, or a source line.

Anything without one is left out. Each finding is tagged **must-fix**, meaning wrong behaviour, a wrong claim, or a test that proves nothing, or **nit**. Style remarks are left out. The report opens with the count of must-fixes.

## The loop

1. A significant bug in a change that needed a design stops the work, as the main session's guide says (`.claude/skills/orchestrate/references/main-session.md`). Otherwise the fixing agent reproduces each must-fix before fixing it.
2. The fixes go in, `cargo xtask ci` passes, and the loop ends. A large fix gets one look at its own diff.
3. Nits are fixed only where the fix already touches the lines.
4. A must-fix that contradicts one of Dickson's rulings goes in the report instead of being fixed.
