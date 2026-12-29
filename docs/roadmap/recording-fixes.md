# Recording fixes

What an audit of the recording and its replay found missing (2026-12-27): decisions a replay re-runs and does not compare, and things Verbatim does that leave no trace for debugging.

A recording has two uses: a quick end-to-end test, and finding the cause of a rare bug. So each item below is one of two kinds:

- **Compared.** The code that decides it runs in the replay, so another decision fails the replay.
- **Kept for debugging.** The code does not run in the replay, so its line tells what happened in the recorded run and never fails a replay. It is tested where it runs, by a live run or a unit test.

Rules: [Recording and replay](../../books/dev/src/explanation/design/recording.md); [ADR 0009](../../books/dev/src/reference/adr/0009-recording-and-replay.md); [the testing standard](../../books/dev/src/reference/testing.md).

## Order of the work

What changes the content of an ordinary recording comes first, then every scenario is recorded again, once. The rest follows, and needs no new recording (Dickson, 2026-12-27). The keyboard hook's table, from [the commands' keys and saved settings](command-keys-settings.md), changes the recording's format too, so it lands with the first part.

## The work

### First: what changes the recordings

Compared:

- [x] Core closing a reader's pipe, and Core ceasing to watch a program, each with a line of its own, as a launch and an end of a child have. Today an application's reader closed too early, with no later message to it, passes.
- [x] A reader abandoning a worker stuck in a hung application. Today losing it passes, and the old worker goes on using the application.

Kept for debugging:

- [x] The keyboard hook telling speech to cut or pause. Today only the key's decision shows it.
- [x] Core telling the guardian that it is quitting. Without it, a Verbatim that starts again after Exit cannot be explained.
- [x] Whether a reader was launched to write crash dumps, beside the settings its first line already holds.
- [x] How loud each audio pass was, which today is known only by a hash of its sound. Its cost on the audio thread is measured.

The guardian, whose lines are kept for debugging; its judging is not re-run in the replay (Dickson, 2026-12-27):

- [x] Why it ended, restarted or gave up on a Core, and why it left, recorded with the facts it judged by: how the Core ended, whether a stop was asked, whether the session was ending, how many abnormal ends came close together, and each repeated read of a turn that did not end. An ordinary run gains one line.
- [x] A Core that has said it is quitting is never restarted, also when its last turn runs past the limit for a hang. Found by reading: the path that ends a stuck Core does not look at whether it is quitting (`end_core`, `crates/verbatim-guardian/src/run/generations.rs`). Its limit: if another launch asks to replace Verbatim in the same moment as Exit, and that launch then dies, Core is started again; the recording shows it.

Then:

- [x] Every scenario with a recording recorded again, once, with the speech of each held to the recording before it. A difference is explained before the new recording is kept.

### Then: the rest

Compared:

- [x] A key the hook reports as not decided is judged from the message its line holds.
- [x] A key the hook decided for Core, which the replayed Core never took, is listed, but for those still waiting as the recorded Core ended.
- [x] A defect a replayed reader reports of itself is a miss, as one of Core's shell's is.
- [x] A defect Core's reducer finds in itself is a miss, as those are.
- [x] A message that its receiver never took is listed, as a note that fails nothing: an ordinary run leaves some as a reader or Core ends.

Kept for debugging:

- [x] A synthesizer's audio that speech's thread drops because it cannot find or convert it.
- [x] A key the hook passes on because it is still handling another, or has no state.
- [x] The answer the hook gives Windows after a panic of its own.
- [x] A reader or a synthesizer's host that Windows would not end.
- [x] A request to start or stop a recording, with its level and folder, for the trace a dump holds.
- [x] `cargo xtask recording open` lists what already has a line and nobody is shown: sounds not played, the audio device running dry with sound waiting, keys Windows took only some of, hosts started and ended, and Core's exit code. None of them fails a replay.

The documents and the code's own account:

- [x] `recording.md` says the rule above, and names what is not re-run in one place.
- [x] The reasons `Why` gives in `crates/deterministic/verbatim-core-shell-logic/src/outside.rs` say, for each, what a replay does not notice.

## Not in this phase

Each comes with the feature that needs it: what Verbatim's own windows show and the theme files they write, with [Verbatim's own windows](own-windows.md); the active profiles, with [configuration profiles](profiles.md).

## Verification

- Each compared item has a check shown failing once on a change made on purpose, which passes before the item is built.
- Each line kept for debugging has a test, where its code runs, that the line is written with its content; and a replay of a recording that holds it passes.

## Exit

- Every item is checked or ruled, and every committed scenario replays from a recording in the new format.

## Progress

Out of scope: 0 rows.
