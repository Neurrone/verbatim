# Working as a subagent

For every builder and reviewer. Your brief and `CLAUDE.md` hold the rest.

- Work in the worktree the brief names, checked first with `git rev-parse --show-toplevel`.
- Do the work yourself and start no agents.
- Before searching the code for where a thing goes or how it is done, read the section of `docs/porting/changes.md` named for it: the files that each kind of change touches, and how a job speaks, asks, waits and is tested. The brief decides what is built, and the code is right about where it goes: report where the two or the page disagree. A change that makes that page wrong, or finds it wrong, corrects it in the same commit, and a review checks that it did.
- A brief that cannot work is reported, not improvised around: stop and say what is wrong.
- Read `target/map/<crate>.txt` for the crates the brief names before searching for where something lives. Find a definition with it or `cargo xtask map <crate>`. Read the lines of a function, not its file.
- Read a parity entry, or a section of `docs/nvda/` or `docs/design/`, with `python -I tools/entry.py <file> "<name>"`, because these files run to thousands of lines.
- Search with `-l`, `-c` or a narrow pattern first, and print matches without `-A` or `-B` until you know which one you need. A result over 30,000 characters comes back only as a short preview and a file to read.
- Make independent read-only calls together in one turn, because every turn re-reads the whole context.
- Never `sleep` or poll to wait for a build, a test, a log or another agent: a background command's notification wakes you. Waiting for GitHub is the main session's. Give a foreground command that may pass two minutes its own `timeout`, since that is the default and it ends the whole process tree.
- Write a long script to a file, since the shell refuses a long command. Temporary files go in the folder the brief names; write or delete nothing else on drive C, where other agents keep theirs.
- To break a rule on purpose, commit first, make the break from a patch file with `git apply`, and undo it with `git apply -R`. A hook refuses `git checkout -- <file>`, a `git restore` of the working tree and `git stash`, which can discard another agent's work.
- Commit with `git commit --no-gpg-sign`, in commits that each build, ending with the attribution lines the brief gives.
- With the desktop, follow [the landing guide](main-session.md)'s "The desktop".

## Report

Only these, in this order, with no account of the steps taken and nothing material cut to fit a length:

1. Outcome: what works and what does not. A review opens with its count of must-fixes.
2. Commits made, with hashes.
3. Every failure, with its root cause or the evidence so far. A review's findings, as `REVIEW.md` says.
4. Open decisions for Dickson, each with a recommendation.
5. Evidence: which tests, scenarios, timings and comparisons ran, with their results, so that nobody makes them again.
6. Anything else the main session needs, and what the brief should have named.
