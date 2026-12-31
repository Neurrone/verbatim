# From a build to main

## Builders

- A design with several steps is built one step per builder, which commits its step and stops; the next builder gets a file holding only its part, with its choices settled, so that it does not run out of context.
- A short fix round or a retry is resumed in the subagent that did the work, at any pause while its context is under about 150,000 tokens, because resuming an expired agent pays for all of its context again. Over that, once five minutes have passed, or for long fix work, a new agent gets the findings, the diff and the design's part.
- The main session rules on every gap a builder reports before accepting its step.
- Builders reuse one build worktree, fast-forwarded onto main before each build and kept locked (`git worktree lock`), so its `target` stays warm. Small single-crate work may run beside the one whole build `CLAUDE.md` allows. Keep the C: and F: drives above 15 GB free.

## While subagents work

Run `python -I tools/watch-builds.py <session folder>` in the background from the first subagent's start, and again each time it ends, until the last has reported; a hook gives the command where none runs. When it wakes the session, or a subagent says that it waits, look first at the build's age and processor time and the subagent's last step. Time alone is no proof, since a long build uses the processor. A command that is stuck is ended by its own process id once its cause is known, and the subagent told; one that is well is passed over with `--ignore`.

## Review and land

A batch is the changes that land together, such as one extension's commands or a design's steps: two or three related steps, not one, because the closing checks, the review and GitHub's run cost about the same for a batch as for a step (Dickson, 2026-12-30). The main session names each batch's steps before its first build. A step lands alone when nothing related follows it, or when the next step cannot be trusted until it is on main. An item's time is the batch's over its items.

1. Each step's builder commits in the build worktree with the tests of the crates it touched passing. The builder of the batch's last step also runs the closing checks, over the whole batch: `builder.md`'s list, `cargo xtask check` included, and the real-API matrix whole where the batch touches a reader or a rule. So failures come before the review and not at the landing, and nothing lands without them.
2. A `reviewer` reviews the batch once, whole, as one diff against the commit it started from. A later round goes back to that reviewer. It fixes findings only in text; code and test findings go to the builder while it is fresh, or else to a new fix agent. The main session reads the findings before the builder does.
3. A significant bug is one a user could notice, or a fact that is out of date, held twice, or decided by a process that cannot see it. In a change that needed a design it stops the work: find in the builder's transcript what led to it, and make the change to the code, its types, its tests or this process that prevents its kind before fixing it.
4. The other findings are fixed and the whole change is swept for each bug's class.
5. The main session lands: in the build worktree it rebases onto `origin/main`, runs `cargo xtask check` in the background, and pushes with `git push origin HEAD:main`; there are no pull requests unless asked. A conflict or a failure goes to a fix agent, never to the agent with the largest context. The next builder starts in that worktree once the push is made.
6. GitHub's run is the one whole check of the batch. The main session waits for it, never a subagent, whose context expires first, and reads it before the next push. The next build may start meanwhile. A failure is matched to `docs/flaky-tests.md` and its artifacts read, naming the process or code responsible, before it is rerun or called environmental. A scenario with a known outside cause is fixed, deleted, or listed with the phase that removes it; local-only is the last resort.
7. The main session runs `cargo xtask clean-targets` once, at the session's end, or earlier when a drive has under 15 GB free: run between two pieces of work, it makes the next change build everything again. When a scenario was added, removed or changed length, `cargo xtask e2e-durations` is run on the finished GitHub run and its table committed.

## Local end-to-end runs

- They are made only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions: one to three scenarios, three times each, before the push. Other changes rely on replays and GitHub's run, so a family or the suite is never run locally.
- A fix or a change's direction is judged in at most 5 runs of a scenario. The full 20 are kept for a figure recorded against a budget or a decision of Dickson's, and are rare. The first run is timed and its waits explained before the rest start.
- Only this machine runs NVDA, so a batch's NVDA runs come first, one after another with no other screen reader running, and work that needs no desktop runs alongside.

## When a build stops

A fix is a change to a mechanism's rules or states made because a review or a test found them wrong, counted once per finding across review rounds and builds; a fix to tooling or tests does not count. At a mechanism's second fix the question is whether it should exist, not how to patch it: it is removed or made simpler unless the design shows why it must stay. A build stops and reports when its mechanism needs a third fix, when a review's must-fix contradicts one of Dickson's rulings, or when one of his decisions (`CLAUDE.md`, "Who decides") comes up. It never stops for a budget, a missing capture or a count of review rounds.

## At a phase's end

A separate agent reviews the architecture of the whole rewrite, not one diff: its layers, every process's boundaries and inputs, and rules or mechanisms written twice across crates, which no review of a diff can see. Performance is measured then too.

## The desktop

- The main session hands the desktop to one agent at a time, named in its brief, until it reports. The agent that writes a desktop script runs it.
- Send input only to a window you have verified by its title, never press Alt+F4, and never touch the terminal running the session or stop a `WindowsTerminal.exe` process, which hosts every terminal window. Close a window you opened by its own handle with `WM_CLOSE`.
- End the processes you started and release held keys.
- How to run scenarios is in `books/dev/src/how-to/e2e.md`, and recurring traps are in `books/dev/src/how-to/troubleshooting.md`.
- `cargo xtask park` disconnects any connected Remote Desktop client, so it is run only when Dickson is away or has agreed.
