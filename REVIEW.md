# Code review in this repository

A review checks a finished change, or a design, against the code, NVDA's pinned source and Dickson's rulings. It finds defects. It does not add requirements, ask for more evidence than this page does, or propose features. `CLAUDE.md`, "How work is done", says when a review happens.

The reviewer gets the diff, the item it implements, its design if it has one, and the builder's evidence (its `cargo xtask selfcheck` answers, tests, timings and comparisons), but not the author's reasoning. It reads any file it needs.

## What a review looks for

**Scope and claims**

- A change the item does not call for, an addition to shared machinery (a kind of request or reply, a queue hook, a copied fact) among them.
- A claim about NVDA that its pinned source or a capture contradicts, or a spoken expectation with no capture or cited source line behind it.
- A document that describes removed code, or a decision attributed to Dickson that he did not take.
- A removal that something still depends on.
- A self-check answer that does not hold when its prompt is run over the diff again.

**Facts and states**

- A fact the change writes, copies or judges whose other writers and readers are not accounted for. The reviewer lists them with a grep, inside the diff and outside it, and gives one sequence through each. A holder of the same fact that the change does not update is a must-fix, because most such defects lie outside the diff.
- A rule that decides a fact another function already decides. The change calls that function or replaces both.
- A state its design's table does not list, a flag or optional field that stands in for a state, or an invalid value a new type can hold.
- A defect log, catch-all arm, comment or run-time check that a type could replace: a per-state enum, a token with a private constructor, consuming `self` or a `!Send` marker. An ordering rule (before, exactly once, never after) is held to the same. A run-time check stays only for a value from another process, the system or a file.
- A catch-all Clippy's `wildcard_enum_match_arm` cannot see, checked by hand: a tuple scrutinee's `_` (`match (a, b) { .., _ => }`), `matches!`, and a wildcard nested inside a variant.
- A default (`unwrap_or`, `unwrap_or_default`, 0, the first index, an empty string) on a value that can be missing for a reason outside Verbatim's code.
- A change that edits more files only to pass something on, repeat a declaration or repair a test of something else than files that hold it is sent back: the value it adds belongs in a record that already travels, a row, or a test's builder, which lands first.

**Endings, threads and failures**

- An ending nobody planned for. For each process, wait, watch, held key or file the change starts, the reviewer names what ends it on success, on failure, at its time limit, when its owner exits and when the user leaves; a missing one is a must-fix.
- A resource used, blocked on or dropped on a thread its rule forbids (a COM object, a handle, a lock, a window, a buffer in flight, or a call that may block), or one whose owner, or the moment it ends, is not one value: a writer dropped with a write in flight, a handle with two closers.
- A race hidden by a retry, a sleep or a bound added for one failure.
- A failure from Windows or another process turned into no input, or logged at debug level.
- A log line at the wrong level for [what its call is for](crates/deterministic/verbatim-log/src/lib.rs), or one written at `info` that holds text the user typed, read or heard, or that is written per key, event or utterance, because the compiler checks only that a line goes through `verbatim-log` and names a category.

**Cost**

- A wake-up, call into another process, lock or timer on the event or speech path that the change or its design's costing does not account for, or a call into the application made from another process than the one named.
- UIA calls in sequence that one remote operation could make in one round trip, a property fetched that the event's cache request already held, or a cached read the request did not fill.
- Work done, or a thread woken, on every occurrence of an event when it is only needed when the event is spoken, or per-event work that grows with the application (a document, a history, a tree) and could be done once.

**Tests**

- A test that accepts two outcomes, waits on time rather than evidence, runs a copy of Verbatim's own code, or passes when the behaviour it names is removed (`books/dev/src/reference/testing.md`). A check or tool is held to the same: it has been seen failing on the fault it is for.
- An expectation or a test weakened during the build, or a call-count test left unchanged by a change to the calls it counts.
- A test that a right change must edit. The reviewer names the next planned item that would fail it. An expected number, list or message edited in a diff that changes no behaviour is the sign of one, and is a finding even when the test is older than the change.
- A test tool that can produce a sequence no recording shows, or cannot produce one that real use makes.
- A replay that no longer compares something the replayed code decides, or that fails on what other code did, which is kept for debugging only.

**A port of NVDA behaviour** is treated as subtly wrong despite its passing tests, and the reviewer also looks for:

- A stage of NVDA's causal path ([the porting guide](docs/porting/research.md)) left out, an NVDA behaviour treated as an implementation detail, or an implementation detail treated as required behaviour.
- A deliberate difference from NVDA with no parity entry.
- Events stale, out of order, delivered twice or wrongly coalesced, focus or foreground state read at the wrong time, or cancellation that comes too late.
- Identity confused across processes, or a call made from a process that may not make it.
- Failure isolation weakened, or a restart that loses state the behaviour needs.
- A different choice of accessibility API than NVDA makes for the same window.

## Reviewing a design

A design is written for a new lifecycle or complex work beyond NVDA (`CLAUDE.md`, "How work is done"), of that part only, just before its build. Everything else goes in the brief as a paragraph: new types and enums, fields on existing messages, menu items, log fields, and straight ports. A new error type and the tray menu with its sounds needed no design; the logging writer's thread and a classic edit's selection held between reads did.

A design states:

- the speech in each sequence it changes;
- what the replaced code did and said, and what other code relied on it for, each mapped to new code, a test or a ruling;
- its size against NVDA's lines for the behaviour, a figure to report, not a gate;
- where it claims to make changes cheaper, the files that one real roadmap item takes, counted by adding that item first, because a count made by reading alone can be far off.

It also carries these tables, with only the rows it adds or changes, and one without them is returned unreviewed:

- **Facts:** every fact, in every process, with its one owner, its writers and its readers.
- **Decisions:** every decision made outside Core's running job, with each fact it depends on and whether the deciding process sees that fact, in order.
- **Mechanisms:** everything added to save calls, round trips, wake-ups or time, with the measurement that justifies it.
- **States:** the states added and what each rule does in each, and the invalid values each new type can hold, with why a type cannot remove them.
- **Order:** each rule of the form before, exactly once or never after, and what keeps it: a typestate, a consumed token, or a run-time check with its reason.
- **Threads:** for each resource, the threads that may use it, block on it and drop it.
- **Lifetimes:** who owns each resource, and until when.
- **Failures:** each failure from Windows or another process, and the input or variant it becomes.
- **Test tools:** the sequences each test tool can produce that reality cannot, and the real ones it cannot produce.

The last six catch faults inside one process, which a type could rule out. A claim that no fact is held twice, or that a process sees what it decides on, is made only from the tables, never from memory.

The reviewer checks each row by grep against the design and the code, then looks for:

- A fact with two owners or two writers, or a decision made by a process that does not see a fact it depends on, in order. Each is a must-fix whatever sequences pass, because named sequences do not cover every order.
- A mechanism added for speed with no measurement showing the simpler design misses a budget. The fix is its removal.
- Old behaviour the design does not map. The reviewer follows the old behaviour from its entry points through every caller and callee in every crate, and its old tests and scenarios, independently of the design's list. Each thing the design neither maps nor rules out is a must-fix.
- A second way of doing a job the code already has a mechanism for, without a reason. The reviewer names the existing one. This is a must-fix.
- A cross-process split justified by resemblance to NVDA's code: NVDA does on one thread what the split puts in two processes, so the resemblance is no evidence.

A design gets one review. Its findings are fixed once and the build starts; a point the designer and reviewer cannot settle in one more exchange goes in the report.

Each finding names its mechanism and is classed:

- **A gap:** detail missing or wrong.
- **A machinery defect:** a mechanism beyond one queue whose jobs change state in turn fails or invites a class of defect. More than two in one review remove that machinery rather than fix it.
- **A model contradiction:** the core model cannot give NVDA's behaviour or a ruled one, shown by a concrete sequence. It stops the work for Dickson.

The review carries each mechanism's count of fixes from earlier designs and builds. What a second and a third fix mean is in the main session's guide, "When a build stops" (`.claude/skills/orchestrate/references/main-session.md`).

## What a finding carries

Each finding gives the file and line, the defect in one sentence, and a concrete counterexample: a sequence, a failing test, a source line, or an invalid value that compiles. Anything without one is left out, and so are remarks on style.

Each is tagged **must-fix**, meaning wrong behaviour, a wrong claim, a test that proves nothing, or a new or changed type that can hold an invalid value, unless the builder shows why no type can rule it out, or **nit**, a real defect that is none of these. The report opens with the count of must-fixes.

## The loop

1. The fixing agent reproduces each must-fix before fixing it. A significant bug in a change that needed a design first stops the work, as the main session's guide says.
2. The fixes go in, `cargo xtask check` passes, and the loop ends. A large fix gets one look at its own diff.
3. Nits are fixed only where the fix already touches the lines.
4. A must-fix that contradicts one of Dickson's rulings goes in the report instead of being fixed.
