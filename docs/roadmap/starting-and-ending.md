# Starting, restarting and ending

Verbatim speaks within a few seconds however it starts, is replaced, restarts or ends, and tells the user when it gives up. The items are in order of what a user gains.

Rules: [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), [containment](../../books/dev/src/explanation/design/containment.md), [the security model](../design/security-model.md) and [the parity entry](../parity/system.md), "Replacing a running instance".

Each item was found by reading the code, and none has been met by a user. The four runs under Verification come first, since they show what is so.

## The work

- [ ] The readers get one second to leave once Core is gone, at an exit, a restart and a replacement alike. Today one stuck in a call into a hung program holds the next Core, and the next start, for up to 23.5 seconds. Nobody waits for its answers then (`GenerationWait::after_exit`, `crates/verbatim-guardian/src/run/generations.rs`).
- [ ] The start does not wait for both spare outposts before it reads the focus: for one, or for two seconds, as NVDA's wait ends. One that is slow gives the start sound and then nothing until the focus moves (`crates/deterministic/verbatim-core/src/machinery/reducer/readiness.rs`).
- [ ] When the listener fails to start several times in a row, Core says by speech that it cannot tell what changes on the screen. Today it is tried for ever, up to 30 seconds apart, and only the log says so. NVDA has no such message.
- [ ] A control pipe that cannot be made, or whose wait fails, never stops or ends Core, which runs without it and says so in the log; the pipe is named for its session and user; and a client checks the server it reaches (C2 of the security model). Today a second signed-in user of Verbatim hears nothing. The end-to-end suite, which tells a failed start by that failure, gets another sign. Test: Verbatim starts and speaks while another session holds the old pipe name and while a Low-integrity process holds every pipe name it can create, and a client refuses a server that is not Verbatim.
- [ ] One sign-in session has one Verbatim, whichever account starts it, such as by another account's administrator password. It is built with the item above, which ends what prevents two today.
- [ ] Verbatim plays a sound and shows a box whenever it gives up: at the third crash or hang within 120 seconds, a Core that cannot be launched or fails its start, no synthesizer that starts, and an error of the guardian's own. The instance pipe is let go first, so that an open box holds up no start. NVDA shows nothing when its restarts stop.
- [ ] Windows ends Verbatim last at sign-out, without a retry box, as NVDA asks for itself (`nvda/source/nvda.pyw`). Each process asks for it, since a child does not inherit it. Today Verbatim can be gone before another program asks whether to save, and does not return if the sign-out is then cancelled.
- [ ] The guardian knows a launch by its open pipe and not by its process, so that a Verbatim started as administrator replaces an ordinary one. A program that is not Verbatim and holds the instance pipe's name is still ended at once: one that is only asked could hold up every start.
- [ ] Core's busy stamp is judged during a replacement too, until Core says that it is exiting, so that starting Verbatim again over a stuck Core takes about 4 seconds and not 15.
- [ ] A launch whose holder has exited before its image is read starts again, in place of a box and no Verbatim.
- [ ] A dump that cannot be written, as on a full disk, leaves no unfinished folder.
- [ ] Two rare ends by Windows settled: at sign-out, Core ended before the guardian is asked, which may start Core again for a moment; and Restart Manager closing Core alone, which Core answers and does not follow.
- [ ] The wait for a running Verbatim, in the parity entry five seconds and in the code 45 (`REPLACING_LIMIT`, `crates/verbatim-guardian/src/launch.rs`), is one figure, measured once the items above have shortened it.

## Verification

Live, before the build and again after it:

- A sign-out with unsaved text in two programs, one started after Verbatim, then cancelled: whether the question is spoken and whether Verbatim still runs. The same with NVDA.
- Verbatim started as administrator over an ordinary one.
- Verbatim started again beside a hung program, in front and behind, with the time to the first speech.
- Two signed-in users, each with Verbatim.

## Exit

- Every item checked or ruled, each difference from NVDA with its parity entry, and the four runs made.

## Progress

Out of scope: 0 rows.
