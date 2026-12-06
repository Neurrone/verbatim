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

`CLAUDE.md`'s "How work is done" is the process; this adds what the main session does around it.

## Who does what

The main session reads the sections it needs, decides (leaving Dickson only what "Who decides" reserves), writes briefs, reads reports and has the work reviewed. Subagents research NVDA, build, test and review, and commit as their brief says. The main session does not run cargo builds, tests, Clippy or `cargo xtask ci`, read source at length, or re-run what a subagent reported, because that, not the hand-offs, is where past sessions spent their tokens.

Write every brief from `references/brief.md`; a subagent sees neither this conversation nor the memory.

Read a parity entry, or a section of `docs/nvda/` or `docs/design/`, with `python -I tools/entry.py <file> "<name>"` rather than reading or grepping the whole file, because these files run to thousands of lines.

## Confirm the scope

Deliver the scope as Dickson set it: do not widen a narrow one or narrow one that names several items, because sessions ran for days when a scope grew on its own. Before design, write down every item it names (a phase's items in its phase file's order), the behaviour at the end, the applications and backends it covers, what will be heard or asserted that is not today, and what is out. Where the request leaves a reading open, state the one taken and ask Dickson; if the scope cannot be delivered coherently in one session, propose the split rather than choosing one.

## Order the work

Split a scope with several behaviours into dependency-ordered steps, each making one behaviour real across the layers it needs, with its prerequisites, crates and the evidence that will prove it, mapped far enough that an early step does not force a reversal later. Group the steps into a few builds. After the first build, note which rules the design, the porting guide or this skill lacked before trusting the rest of the plan, because past migrations found their critical gaps on a small first trial, not in planning.

## Port NVDA behaviour

- Establish what NVDA does before designing: research subagents get [the porting guide's tracing page](../../../docs/porting/research.md) and return the causal path and its classification, not file contents.
- Place the work by [the map](../../../docs/porting/map.md); a design across a boundary answers the tracing page's boundary list.
- A design costs each operation it adds or touches: which process makes each call into the application, which calls one UIA remote operation batches, what is read from the event's cache rather than fetched, and what it adds to wake-ups and locks in the listener, the outpost and Core. For new event support that includes the registration and what every occurrence costs, spoken or not.
- An expectation never comes from Verbatim's current output, because it would record Verbatim's old rule rather than NVDA's behaviour. A judge that does not exist yet is built first, and shown to fail on a wrong case.

## Freeze the contract

Once the contract, the design and the expected results are settled, they are the grader: never weaken a parity entry, an expectation or a test to make the build pass. If the build shows the specification is wrong, stop, return to research or design, amend the specification explicitly, and resume against the amendment.

## Review and close

Review a scope once its build is complete and its judge passes, as one diff against the commit it started from, not slice by slice, with `REVIEW.md` given to the reviewer. When a review finds a bug, sweep the whole change for its class before closing. A measurement worse than the design's costing is a defect to find the cause of, not a figure to record.

A scope is closed when its confirmed behaviour is built and its judge passes, its items are ticked in their phase file, the documents it touches are current, every review finding is fixed or reported, and each difference from NVDA it adds has a pending parity entry. A scope left unfinished leaves the repository coherent and records, in its phase file or design, the confirmed scope, the steps done and remaining, open questions and the next action, so a fresh session can resume without this conversation.

## The final report

Open with the decisions Dickson needs, each with a recommendation. Then: the confirmed scope; the preserve, replace and omit decisions; the steps done; the tests and judges run, with results; the costing beside its measurements where the event or speech path changed; documents changed; review findings and what became of each; and the next step if work remains. Report what the evidence established, never more, because the next session builds on the claim.
