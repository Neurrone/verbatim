# Subagent briefs and reports

Every brief to a research, build or review subagent has the parts below, each as a heading. The subagent starts with nothing but the brief and the `CLAUDE.md` it loads, so the brief repeats nothing `CLAUDE.md` says and carries everything else it needs.

## The task and its end condition

What the task delivers, as things the code must do, each one the code at the start can meet, checked by the brief's writer. Name the neighbouring behaviour the change must keep or report, because builders treated a list naming one key effect as the whole task and dropped another. Never ask for a sentence to copy into a document or protect text the task may need to change.

## Done so far and what remains

What earlier steps finished, with commit hashes, and what this subagent does. Every build brief also says:

- The worktree to work in, checked first with `git rev-parse --show-toplevel`.
- Do the work yourself and start no agents.
- Read a file whole once, make one file's changes in one edit, and change a type across many files by changing it and working through the compiler's errors in one pass.
- Find a definition with the language-server tool or `cargo xtask map <crate>`. Keep output short: a command's result over 30,000 characters is not shown.
- Make independent read-only calls together in one turn, because every turn re-reads the whole context.
- Write a long script to a file rather than into a command, which the shell refuses past its length limit.
- Run a quick Clippy of the crates touched before `cargo xtask check`.

## What to read

The exact documents and named sections: a parity entry by its name, a heading, a numbered section. Never "read the roadmap", because an open-ended list fills the context. Parity entries and NVDA or design sections are read with `python -I tools/entry.py <file> "<name>"`.

## Steps 1 to 4

`CLAUDE.md`'s steps for this task, each answered in a line or two, or "does not apply" with its reason. A message that gives an agent new work answers them again.

1. The rulings, ADRs and parity entries that apply, by name. Where the work replaces old code, the old entry points to follow (gesture, command or event), so the subagent lists the old behaviour and its tests across every crate; a review brief asks the reviewer to follow them independently.
2. For NVDA behaviour, the functions under `nvda/` it is ported from, in both layers: those that decide the output, and the NVDAObject class methods that compute each value it reads ([the tracing page](../../../../docs/porting/research.md)). A review brief names the same two.
3. The reviewed design, where the step calls for one.
4. The kinds of test it gets.

## Standing rulings

Every standing ruling of Dickson's the work can reach, quoted. At least:

- The terminal reading rules are closed to changes: a terminal failure becomes a recorded limit, or a question for Dickson with its evidence, never an edit to the rules.
- No existing feature is removed without Dickson's yes; a study or a design that would drop one asks.

## Build and test policy

Where it builds; which end-to-end scenarios it runs, if any, and whether it holds the desktop, under [the landing guide](main-session.md)'s "The desktop"; and which of these it runs when the change is complete: `cargo xtask check` and `cargo xtask selfcheck` for every build, `cargo xtask ownership --update-baseline`, with a `# reason` line for a new handle, when it adds or removes shared state. The builder answers the checklist `cargo xtask selfcheck` prints at its end (`CHECKLIST` in `xtask/src/selfcheck.rs`) in its report's evidence. It runs `cargo xtask ci` and pushes only when the brief says so.

## Commits and cleanup

Commit in the worktree with `git commit --no-gpg-sign`, in commits that each build, ending with the two attribution lines, given here. Never use a bare `git stash`. Name anything to leave in place, such as a worktree or a process. A review brief lets the reviewer commit its fixes of text-only findings, as [the landing guide](main-session.md)'s "Review and land" says.

## Report

Quote this list in the brief. Report only these, in this order, with no account of the steps taken and nothing material cut to fit a length:

1. Outcome: what works and what does not.
2. Commits made, with hashes.
3. Every failure, with its root cause or the evidence so far.
4. Open decisions for Dickson, each with a recommendation.
5. Evidence: which tests and scenarios ran, with their results.
6. Anything else the main session needs.
