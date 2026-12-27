---
name: orchestrate
description: How the main session confirms a scope, orders and designs it, briefs subagents, has their work reviewed and lands it, in Verbatim. Use whenever the main session plans work, briefs or delegates to a subagent, reads its report, or has work reviewed.
---

# Planning and delegating work

This adds to `CLAUDE.md`'s "How work is done" what the main session does around it. Read [the brief template](references/brief.md) before writing a brief, and [the landing guide](references/main-session.md) before starting a builder.

## Who does what

The main session decides, writes briefs and reads reports. Subagents research NVDA, build, test, review and commit; the main session pushes and waits for GitHub. The main session runs no cargo builds, tests, Clippy or `cargo xtask ci`, reads no source at length, and does not re-run what a subagent reported, because that is where past sessions spent their tokens.

A subagent sees neither this conversation nor the memory. Reviewers run on Opus, and so does design and judgment work. Large mechanical changes (renames, moving facts between files, repointing citations) and a straight transcription of NVDA's source through the porting guide run on Sonnet (Dickson, 2026-12-19), as does making recordings again, with their comparison to main's; a difference the brief does not list goes to the reviewer (Dickson, 2026-12-27). Such an agent is started with `model: sonnet`, since the builder's own file names Opus.

Read a parity entry, or a section of `docs/nvda/` or `docs/design/`, with `python -I tools/entry.py <file> "<name>"`, because these files run to thousands of lines.

## Confirm the scope

- Before design, write down every item the request names (a phase's in its phase file's order), the behaviour at the end, the applications and backends covered, what will be heard or asserted that is not today, and what is out.
- Deliver that scope, neither widened nor narrowed. Where the request can be read two ways, state the reading taken and ask Dickson. Where it does not fit one session, propose the split.
- Work found along the way, such as a fault that was there before, is recorded where it belongs and started only once Dickson has seen its likely cost beside what a user would notice, because following one rare repeated title took a quarter of a session and left the repeat in place (2026-12-17).

## Order the work

- Split the scope into dependency-ordered steps, each making one behaviour real across the layers it needs, mapped far enough that an early step does not force a later reversal, and group them into a few builds.
- Each roadmap step gets a new session, since every turn re-reads the conversation before it. What the next session needs is in the phase file.
- After the first build, fix the rules it showed missing before trusting the rest of the plan.

## Design

- NVDA's behaviour is established first. A research subagent gets [the porting guide's tracing page](../../../docs/porting/research.md) and returns the causal path and its classification, not file contents. The work is placed by [the map](../../../docs/porting/map.md).
- Dickson's choices that shape a design are settled before it is written, because two asked for afterwards cost two redesigns and a second review (2026-12-17).
- A design costs each operation it adds or touches: which process makes each call into the application, which calls one UIA remote operation batches, what comes from the event's cache, what it adds to wake-ups and locks in the listener, the outpost and Core, and, for a new event, its registration and what every occurrence costs, spoken or not. A measurement worse than that costing is a defect to find the cause of.
- An expectation comes from NVDA's speech or source, or is marked as Verbatim's own with its ruling, never from Verbatim's current output. Speech a change alters is first heard from NVDA's own runs of the scenario (`cargo xtask scenario nvda <name>`); where those differ because the application varied, NVDA's source decides and the test says so.
- A judge that does not exist yet is built first, and shown to fail on a wrong case.
- Once settled, the contract, the design and the expected results are the grader: a parity entry, an expectation or a test is never weakened to make a build pass. If the build shows one is wrong, the work stops until it is amended.

## Close

A scope is closed when its judge passes, its items are ticked in their phase file, the documents it touches are current, every review finding is fixed or reported, and each difference from NVDA has a parity entry. One left unfinished records, in its phase file or design, the steps done and remaining, open questions and the next action, so a fresh session can go on.

## The final report

Open with the honest assessment and the decisions Dickson needs, each with a recommendation. Then: what was built and left out; the tests run, with results; measurements beside the costing where the event or speech path changed; review findings left open; and the next step. Claim only what the evidence established, because the next session builds on it.
