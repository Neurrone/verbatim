---
name: orchestrate
description: How the main session confirms a scope, orders and designs it, briefs subagents, has their work reviewed and lands it, in Verbatim. Use whenever the main session plans work, briefs or delegates to a subagent, reads its report, or has work reviewed.
---

# Planning and delegating work

What the main session does around `CLAUDE.md`'s "How work is done". Read [the brief template](references/brief.md) before writing a brief, and [the landing guide](references/main-session.md) before starting a builder.

## Who does what

The main session decides, writes briefs, reads reports, lands the work and waits for GitHub. Subagents research NVDA, build and test where the piece is large enough to repay an agent's start-up reading, and review. What takes a handful of tool calls, such as a search or a few edits to documents or settings, the main session does and commits itself. The main session runs no cargo build or test except the landing's `cargo xtask check`, reads no source at length, and does not re-run what a subagent reported, because each of its turns pays for the whole conversation again.

- `builder` builds, studies and designs; `reviewer` reviews. Both run on Opus.
- Started with `model: sonnet` instead (Dickson, 2026-12-19 and 2026-12-27): large mechanical changes (renames, moving facts between files, repointing citations), a straight transcription of NVDA's source through the porting guide, and making recordings again with their comparison to main's, where a difference the brief does not list goes to the reviewer.

Read a parity entry, or a section of `docs/nvda/` or `docs/design/`, with `python -I tools/entry.py <file> "<name>"`: these files run to thousands of lines.

## Confirm the scope

- Before design, write down every item the request names (a phase's in its phase file's order), the behaviour at the end, the applications and backends covered, what will be heard or asserted that is not today, and what is out.
- Deliver that scope, neither widened nor narrowed. Where the request reads two ways, state the reading taken and ask Dickson. Where it does not fit one session, propose the split.
- Work found along the way, such as an older fault, is recorded where it belongs and started only once Dickson has seen its likely cost beside what a user would notice.

## Order the work

- Split the scope into dependency-ordered steps, each making one behaviour real across the layers it needs, mapped far enough that an early step forces no later reversal, and group them into a few builds.
- Each roadmap step gets a new session, since every turn re-reads the conversation. What the next session needs is in the phase file.
- After the first build, fix the rules it showed missing before trusting the rest of the plan.

## Design

- First ask whether the thing is needed, with evidence such as a search for what would use it. "Not needed yet" is a complete result, and the design stops there; for an item Dickson named, it goes to him.
- NVDA's behaviour is established next. A research subagent gets [the porting guide's tracing page](../../../docs/porting/research.md) and returns the causal path and its classification, not file contents. The work is placed by [the map](../../../docs/porting/map.md).
- Dickson's choices that shape a design are settled before it is written, since one settled later means a redesign.
- A design costs each operation it adds or touches: which process makes each call into the application, which calls one UIA remote operation batches, what comes from the event's cache, what it adds to wake-ups and locks in the listener, the outpost and Core, and, for a new event, its registration and what every occurrence costs, spoken or not. A measurement worse than that costing is a defect to find the cause of.
- An expectation comes from NVDA's speech or source, or is marked as Verbatim's own with its ruling, never from Verbatim's current output. Speech a change alters is first heard from NVDA's own runs of the scenario (`cargo xtask scenario nvda <name>`); where those differ because the application varied, NVDA's source decides and the test says so.
- A judge that does not exist yet is built first, and shown to fail on a wrong case.
- Once settled, the contract, the design and the expected results are the grader: a parity entry, an expectation or a test is never weakened to make a build pass. If the build shows one is wrong, the work stops until it is amended.

## Close

A scope is closed when its judge passes, its items are ticked in their phase file, the documents it touches are current, every review finding is fixed or reported, and each difference from NVDA has a parity entry. One left unfinished records, in its phase file or design, the steps done and remaining, open questions and the next action.

## The final report

Open with the honest assessment and the decisions Dickson needs, each with a recommendation. Then: what was built and left out; the tests run, with results; measurements beside the costing where the event or speech path changed; review findings left open; and the next step. Claim only what the evidence established, because the next session builds on it.
