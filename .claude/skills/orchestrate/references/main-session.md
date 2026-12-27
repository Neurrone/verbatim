# From a build to main

## Builders

- A design with several steps is built one step per builder, which commits its step and stops; the next step gets a new builder, given a file holding only its part with its choices settled. One builder given a whole design ran out of context six times and read the same files three times (2026-12-17).
- A short fix round or a retry is resumed in the subagent that did the work, at any pause while its context is under about 150,000 tokens, because resuming an expired agent pays for all of its context once more: eleven such resumptions, of 127,000 to 347,000 tokens, were 5% of a session (2026-12-27). Over that, once five minutes have passed, or for long fix work, it goes to a new agent, given the findings, the diff and the design's part, because carrying a large context through many turns is what makes a builder costly.
- A subagent whose brief cannot work stops and reports rather than improvising. The main session rules on every gap a builder reports before accepting its step, because gaps passed over came back in two later reviews.
- Builders reuse one build worktree, fast-forwarded onto main before each build and kept locked (`git worktree lock`), so its `target` stays warm. Small single-crate work may run beside the one whole build `CLAUDE.md` allows. Keep the C: and F: drives above 15 GB free.

## Review and land

A batch is the changes that land together, such as one extension's commands or a design's steps. An item's time is the batch's over its items.

1. The builder commits in the build worktree without pushing, having run Clippy and the tests its change can reach, as [the brief](brief.md) says under "Build and test policy", and `cargo xtask selfcheck`, each self-check hit fixed or answered in its report.
2. A separate agent reviews the batch once, whole, as one diff against the commit it started from, as `REVIEW.md` says. A later round of the same review goes back to that reviewer. A finding only in text (a document claiming more than the code does, a comment on the wrong item, a stale guide line) the reviewer fixes and commits as part of its review, still changing no code or test; code and test findings go to the builder while it is fresh, or else to a new fix agent. The main session reads the findings before the builder does.
3. A significant bug is one a user could notice, or a fact that is out of date, held twice, or decided by a process that cannot see it. In a change that needed a design it stops the work: find in the builder's transcript what led to it, and make the change to the code, its types, its tests or this process that prevents its kind before fixing it.
4. The other findings are fixed and the whole change is swept for each bug's class.
5. The agent that made the last fixes rebases onto `origin/main`, runs `cargo xtask check`, and reports once it passes. The main session pushes with `git push origin HEAD:main`; there are no pull requests unless asked. GitHub's run is the one whole check of the batch; `check` runs `cargo xtask ci` by itself for a change of build settings or third-party dependencies.
6. The main session waits for GitHub's run, never a subagent: a run takes about seven minutes, a subagent's context is cached for five, and briefs that had the reviewer wait paid for its whole context again at nearly every landing (2026-12-27). It reads the finished run before the next push. The next build may start while that run goes on, once the local `cargo xtask check` has passed. A failure is matched to `docs/flaky-tests.md` and its artifacts read, naming the process or code responsible, before it is rerun or called environmental. A scenario with a known outside cause is fixed, deleted, or listed with the phase that removes it; local-only is the last resort.
7. The main session runs `cargo xtask clean-targets` once, at the session's end, or earlier when a drive has under 15 GB free: run between two pieces of work, it made a change of one line build everything again (2026-12-24). When a scenario was added, removed or changed length, `cargo xtask e2e-durations` is run on the finished GitHub run and its table committed.

## Local end-to-end runs

- They are made only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions: one to three scenarios, three times each, before the push. Other changes rely on replays and GitHub's run, which runs the suite on every push, so a family or the suite is never run locally.
- A fix or a change's direction is judged in at most 5 runs of a scenario. The full 20 are kept for a figure recorded against a budget or a decision of Dickson's, and are rare. The first run is timed and its waits explained before the rest start, because 20 runs of NVDA spent 80 of each 112 seconds idle (2026-12-17) and one measurement of a text box took 64 minutes at about 95 seconds a run (2026-12-19). A brief states the desktop time its runs will take.
- Only this machine runs NVDA, so a batch's NVDA runs come first, one after another with no other screen reader running, and work that needs no desktop runs alongside.

## When a build stops

A fix is a change to a mechanism's rules or states made because a review or a test found them wrong, counted once per finding across review rounds and builds; a fix to tooling or tests does not count. At a mechanism's second fix the question is whether it should exist, not how to patch it: it is removed or made simpler unless the design shows why it must stay. A build stops and reports when its mechanism needs a third fix, when a review's must-fix contradicts one of Dickson's rulings, or when one of his decisions (`CLAUDE.md`, "Who decides") comes up. It never stops for a budget, a missing capture or a count of review rounds.

## At a phase's end

A separate agent reviews the architecture of the whole rewrite, not one diff: its layers, every process's boundaries and inputs, and rules or mechanisms written twice across crates, because the recording's per-call design was found only by such an audit. Performance is measured then too.

## The desktop

An agent given the desktop follows these rules, and its brief points here.

- The main session hands the desktop to one agent at a time, named in its brief, until it reports. The agent that writes a desktop script runs it.
- Send input only to a window you have verified by its title, never press Alt+F4, and never touch the terminal running the session or stop a `WindowsTerminal.exe` process, which hosts every terminal window. Close a window you opened by its own handle with `WM_CLOSE`.
- End the processes you started and release held keys.
- How to run scenarios is in `books/dev/src/how-to/e2e.md`, and recurring traps are in `books/dev/src/how-to/troubleshooting.md`.
- `cargo xtask park` disconnects any connected Remote Desktop client, so it is run only when Dickson is away or has agreed.
