---
name: orchestrate
description: >
  How the main session plans, delegates and reviews work in Verbatim: confirming
  a scope, ordering it, porting NVDA behaviour, writing subagent briefs, freezing
  the contract, reviewing and closing a scope, and the final report. Use whenever
  the main session plans work, briefs or delegates to a subagent, reads a
  subagent's report, or has work reviewed.
---

# Planning and delegating work

`CLAUDE.md`'s "How work is done" is the process, and its steps 1 to 4 are the ones named here; this adds what the main session does around it. [The landing guide](references/main-session.md) takes a build from its review to GitHub, and [the brief template](references/brief.md) is what every brief is written from.

## Who does what

The main session decides (leaving Dickson only what "Who decides" reserves), writes briefs, reads the sections and reports that needs, and has the work reviewed. Subagents research NVDA, build, test, review, commit, and push when told. The main session runs no cargo builds, tests, Clippy or `cargo xtask ci`, reads no source at length, and does not re-run what a subagent reported, because that is where past sessions spent their tokens.

A subagent sees neither this conversation nor the memory. Reviewers run on Opus, and so does all other work but a straight transcription of NVDA's source through the porting guide, which may run on Sonnet.

Read a parity entry, or a section of `docs/nvda/` or `docs/design/`, with `python -I tools/entry.py <file> "<name>"`, because these files run to thousands of lines.

## Confirm the scope

- Before design, write down every item the request names (a phase's in its phase file's order), the behaviour at the end, the applications and backends covered, what will be heard or asserted that is not today, and what is out.
- Deliver that scope, neither widened nor narrowed. Where the request can be read two ways, state the reading taken and ask Dickson. Where it does not fit one session, propose the split.
- Work found along the way, such as a fault that was there before, is recorded where it belongs and started only once Dickson has seen its likely cost beside what a user would notice, because following one rare repeated title took a quarter of a session and left the repeat in place (2026-12-17).

## Order the work

- Split the scope into dependency-ordered steps, each making one behaviour real across the layers it needs, and map them far enough that an early step does not force a later reversal. Group the steps into a few builds.
- Each roadmap step gets a new session, since every turn re-reads the conversation before it. What the next session needs is in the phase file.
- After the first build, note which rules the design, the porting guide or this skill lacked before trusting the rest of the plan.

## Design

- NVDA's behaviour is established first. A research subagent gets [the porting guide's tracing page](../../../docs/porting/research.md) and returns the causal path and its classification, not file contents. The work is placed by [the map](../../../docs/porting/map.md).
- Dickson's choices that shape a design are settled before it is written, because two asked for afterwards cost two redesigns and a second review (2026-12-17).
- A design costs each operation it adds or touches: which process makes each call into the application, which calls one UIA remote operation batches, what comes from the event's cache, what it adds to wake-ups and locks in the listener, the outpost and Core, and, for a new event, its registration and what every occurrence costs, spoken or not. A measurement worse than that costing is a defect to find the cause of.
- An expectation comes from NVDA's speech or source, or is marked as Verbatim's own with its ruling, never from Verbatim's current output. Speech a change alters is first heard from NVDA's own runs of the scenario (`cargo xtask scenario nvda <name>`); where those differ because the application varied, NVDA's source decides and the test says so.
- A judge that does not exist yet is built first, and shown to fail on a wrong case.
- Once settled, the contract, the design and the expected results are the grader: a parity entry, an expectation or a test is never weakened to make a build pass. If the build shows one is wrong, the work stops, the specification is amended explicitly, and the build goes on against the amendment.

## Close

A scope is closed when its behaviour is built and its judge passes, its items are ticked in their phase file, the documents it touches are current, every review finding is fixed or reported, and each difference from NVDA it adds has a pending parity entry. A scope left unfinished leaves the repository coherent and records, in its phase file or design, the confirmed scope, the steps done and remaining, open questions and the next action, so a fresh session can go on without this conversation.

## The final report

Open with the honest assessment and the decisions Dickson needs, each with a recommendation. Then: the confirmed scope; the preserve, replace and omit decisions; the steps done; the tests and judges run, with results; the costing beside its measurements where the event or speech path changed; documents changed; review findings and what became of each; and the next step. Report what the evidence established, never more, because the next session builds on the claim.
