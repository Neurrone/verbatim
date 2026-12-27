# Subagent briefs and reports

Every brief to a research, build or review subagent has the parts below, each as a heading. The subagent starts with nothing but the brief and the `CLAUDE.md` it loads, so the brief repeats nothing `CLAUDE.md` says and carries everything else it needs.

## The task and its end condition

What the task delivers, as things the code must do, each one the code at the start can meet, checked by the brief's writer. Name the neighbouring behaviour the change must keep or report, because builders treated a list naming one key effect as the whole task and dropped another. Never ask for a sentence to copy into a document or protect text the task may need to change.

## Done so far and what remains

What earlier steps finished, with commit hashes, and what this subagent does. Every build brief also says:

- The worktree to work in, checked first with `git rev-parse --show-toplevel`.
- Do the work yourself and start no agents.
- Make one file's changes in one edit, and change a type across many files by changing it and working through the compiler's errors in one pass.
- Find a definition with the language-server tool or `cargo xtask map <crate>`. Keep output short: a command's result over 30,000 characters is not shown.
- Make independent read-only calls together in one turn, because every turn re-reads the whole context.
- Start a command that may take over a minute with `run_in_background` and end the turn; its notification wakes you. Never `sleep` to wait for a build, a test, a log, CI or another agent: CI is the main session's to wait for. A session's 235 sleep polls each re-read a full context while the command they waited on would have woken them (2026-12-19).
- Write a long script to a file rather than into a command, which the shell refuses past its length limit.
- Split a command that would take over four minutes into parts that each take less, run together where the machine allows: an agent's context is cached for five minutes, and writing it again after longer waits was 15% of a session's token cost (2026-12-24). A limit on a command ends its whole process tree, not only its shell.

## What to read

The exact documents and named sections: a parity entry by its name, a heading, a numbered section. Never "read the roadmap", because an open-ended list fills the context. Parity entries and NVDA or design sections are read with `python -I tools/entry.py <file> "<name>"`. The brief holds the part of a design its step builds, a page or two, and never points at the whole document; and it names the functions to read first, with their files and lines, so the agent reads them as parallel calls in its first turn. A new agent starts its work with under 50,000 tokens of context (Dickson, 2026-12-24). Its system prompt and `CLAUDE.md` take about 22,000, so the brief and all it names to read first come to at most 28,000, about 110,000 characters (`wc -c` over the ranges); a step that needs more is split. A brief holds items that change the same few functions, about three, and any others go to another agent: one given ten items read for all of them, 197,000 tokens, before its first edit (2026-12-24). A brief that names whole documents fails the same way: the median builder of a session made its first edit at 150,000 tokens, carried by every later request (2026-12-27). The brief's writer does the search for what matters: it names the callers, the tests that pin the behaviour, and the rules and sequences the change could break, since an agent told to read little cannot know what it was not told. The agent works item by item, and reads the rest as the work reaches it, a file whole only when its step changes most of it: in one session the median agent held 217,000 tokens by its tenth request, 37 of 41 opened one design of 13,000 words, and three quarters of all the context paid for was above 200,000 (2026-12-24).

A build step reaches at most about four crates or 40 files; a wider change is split into steps. A builder whose context nears 220,000 tokens commits what builds, writes what remains in its report, and stops, because the ten largest contexts of a session read 38 to 98 files across 5 to 12 crates and a quarter of all context cost came above 150,000 (2026-12-19).

## Steps 1 to 4

`CLAUDE.md`'s steps for this task, each answered in a line or two, or "does not apply" with its reason. A message that gives an agent new work answers them again.

1. The rulings, ADRs and parity entries that apply, by name. Where the work replaces old code, the old entry points to follow (gesture, command or event), so the subagent lists the old behaviour and its tests across every crate; a review brief asks the reviewer to follow them independently.
2. For NVDA behaviour, the functions under `nvda/` it is ported from, in both layers: those that decide the output, and the NVDAObject class methods that compute each value it reads ([the tracing page](../../../../docs/porting/research.md)). A review brief names the same two.
3. The reviewed design, where the step calls for one. A step that starts a thread or holds a resource quotes the design's Threads and Lifetimes rows for it, and asks for a test of how each such thread ends when its process exits, and for any departure from those rows to be reported as a gap, because a dump thread built against its row was killed mid-write at Core's quit and the departure went unreported (2026-12-21). A step adding work run at every turn or wake asks for a test that its failure path does not run again at the next turn, because a checkpoint that failed was retried at every turn, each failure's error sound waking the next (2026-12-21).
4. The kinds of test it gets.

## Standing rulings

Every standing ruling of Dickson's the work can reach, quoted. At least:

- The terminal reading rules are closed to changes: a terminal failure becomes a recorded limit, or a question for Dickson with its evidence, never an edit to the rules.
- No existing feature is removed without Dickson's yes; a study or a design that would drop one asks.
- An expectation, assertion or filter is never loosened to make a test pass: an unexplained miss or departure is reported with its evidence, because a replay test once filtered two departures that a one-line fix removed (2026-12-21).

## Build and test policy

Where it builds; which end-to-end scenarios it runs, if any, and whether it holds the desktop, under [the landing guide](main-session.md)'s "The desktop"; and which of these it runs when the change is complete. Every build: Clippy (`-p`, never the workspace) and the tests of the crates it touched, the tests elsewhere that its change can reach, named in the brief, the scenario replay where it touches what is recorded or replayed, and `cargo xtask selfcheck`. A test command with `-p` also gets `-p verbatim-test-features`, which holds no tests and lets it share the whole workspace's build: with nothing edited, Core's tests then built in 0.3 s instead of 41 (2026-12-27). The whole check is not the builder's: GitHub's run after the landing's push makes it (Dickson, 2026-12-24). And `cargo xtask ownership`, when it adds, moves or removes shared state, and commits the list it rewrites; a new handle is added with `--update-baseline` and a `# reason` line. The builder answers the checklist `cargo xtask selfcheck` prints at its end (`CHECKLIST` in `xtask/src/selfcheck.rs`) in its report's evidence. It runs `cargo xtask check` and pushes only when the brief says so.

A brief for a change that starts to use an event, a read or an act asks for its cell of the real-API matrix to be supported, with its tests, at the same landing, under [the testing standard](../../../../books/dev/src/reference/testing.md#three-kinds-of-test)'s rule, because an audit of 2026-12-26 found 27 cells in use and still planned.

A brief for a live check of what a reader says names the command to use, from `CLAUDE.md`'s "How work is done", and the minutes expected, and points to no leftover script.

## Commits and cleanup

Commit in the worktree with `git commit --no-gpg-sign`, in commits that each build, ending with the two attribution lines, given here. Never use a bare `git stash`. Name anything to leave in place, such as a worktree or a process. Name a new folder in the session's scratchpad for the subagent's temporary files, and say that nothing else on drive C is written or deleted, because two agents overwrote files there under names such as `p.py` without looking (2026-12-27). A review brief lets the reviewer commit its fixes of text-only findings, as [the landing guide](main-session.md)'s "Review and land" says.

## Report

Quote this list in the brief. Report only these, in this order, with no account of the steps taken and nothing material cut to fit a length:

1. Outcome: what works and what does not.
2. Commits made, with hashes.
3. Every failure, with its root cause or the evidence so far.
4. Open decisions for Dickson, each with a recommendation.
5. Evidence: which tests and scenarios ran, with their results.
6. Anything else the main session needs.
