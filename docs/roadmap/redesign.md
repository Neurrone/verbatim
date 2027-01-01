# The redesign of Core and the crates around it

Core's types, owners and layers made sound before the phases that build on them, and the crates around Core with it. It comes before the rest of [events and objects](events-objects.md) (Dickson, 2027-01-01).

## The cause

- The focus is the only owner of what Core knows of a control. Review, say-all, terminals and browse mode each need a control, its text, or what was last said of it without the focus.
- Many types allow states that cannot be right, and code elsewhere checks for each.
- Most of Core's modules use each other in loops, so that no part can be understood or searched alone.
- Each kind of focus took back by hand, on giving up, that it was the last one told. A kind that forgot would have had the same focus refused when told again.

## Decided

Each by Dickson on 2027-01-01.

- A healthy codebase matters more than a count of tokens or a date. No date binds the redesign.
- Core may be rewritten whole, and crates renamed, merged and split. It is replaced part by part where it stands, with no second Core beside it. A part whose design changes is written new, and replaces the old in one change.
- States that cannot be right are made impossible to write: the main test of each step.
- Core's source is in three folders and its machinery in six, with no compiler check of their order ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "How the source is organized"). A crate is judged by its boundary and its size, never by the files a change touches; the crates below are approved by that test. Facts about a control leave the focus.
- Events and objects, focus and announcements, text, and review wait until the table of controls is built. The GUI, synthesizers and rule files may go on beside it.
- When Core stops waiting for a program that does not answer, nothing is said of the focus until [the recovery from hung programs](resilience.md#hung-and-flooding-applications) is built.
- Every fault found on the way is mended in the redesign, in the step that changes the code it is in, and none before it.
- The synthesizers' interface is not changed, since the synthesizers become extensions.
- The tests are part of it: fewer, or easier to write, with no weaker coverage.
- How speech renders Core's words and sounds stays a folder in `verbatim-speech` until the synthesizers are extensions, since the compiler cannot guard what rendering hands over before.

## Waiting for Dickson

- Each change to the messages between processes, one message at a time.

## The work

The steps in outline, each split into items as it is designed.

- [ ] Guards: what the replay compares has pinned names; tests compare values rather than the debug text of internal types. The replay checks for facts carried over a wait already, in `cargo xtask check` and on GitHub's Windows jobs.
- [x] Core's source in three folders, and its machinery in six, that say what they hold, each file moved whole.
- [x] `verbatim-jobs`: which piece of Core's work runs next, a crate that names nothing of Core.
- [x] `requests` (questions waiting for an answer, each answered once) and `processes` (a child process's life) apart from each other and from the reducer.
- [x] A reload of the rules no longer decides to read the focus, and a setting is handed the focus's programs instead of reaching for them.
- [x] Exact types for a request's time limit, which its owner holds, and for a reader's life, whose state only `Links` changes (`crates/deterministic/verbatim-core/src/machinery/processes/links.rs`), by a step that must say what comes next. A type for each kind of reader is for [the extension host phase](extension-host.md). A job's wait and the kinds of reply stay as they are, since other types would move their checks and not end them (Claude, 2027-01-02).
- [x] One proposal of a focus with one named ending.
- [x] A fact that is lacking, failed or not asked is told apart where Core keeps it, and what is said of a control always has a role, the unknown one where it could not be read (Claude, 2027-01-02).
- [ ] Exact types for who told an event. That of where a control came from comes with [the first second source](extension-scope.md#nonstandard-sources-of-accessibility-trees), and a follow belongs to who asked for it from [the second follower](events-objects.md) on (Dickson, 2027-01-02).
- [x] The table of controls, with a navigator as its second user.
- [ ] Announcements, commands and settings, with typed messages for the settings dialog.
- [x] The crates around Core, in this order, each landing alone:
  - [x] `verbatim-window-facts`, what Windows says of a window; the tables of properties and events go below `verbatim-uia`, which lets go of the readers.
  - [x] `verbatim-core-live` and `verbatim-reader-live`, the doors through which Core's shell and the readers each reach Windows.
  - [x] `verbatim-reading`, how a control is read, and `verbatim-reader-process`, how a reader's process lives.
  - [x] `verbatim-reader-shell`, what runs a reader's process over Windows, out of `verbatim-reader-live`.
  - [x] `verbatim-pipes` out of `verbatim-process`, whose safe forms of single Windows calls go to `verbatim-win32`, and the reading of the children's pipes to Core's shell, its one user.
  - [x] `verbatim-process-record` out of `verbatim-process`, and the guardian's own calls to `verbatim-guardian-live`.
  - [x] `verbatim-speech-shell` out of Core's shell, `verbatim-themes` out of `verbatim-config`, and the rest of that crate to its users.
  - [x] The keyboard hook lets go of speech and the guardian's page; pressing keys leaves `verbatim-control`.
- [ ] The protocol and the rules; and the folders of `verbatim-recording` and the protocol.
- [ ] One window for every change of the recordings' format, after which each scenario is recorded again. The `deadline` of a request not yet sent (`Unsent`, `machinery/requests/out.rs`) goes then, since its timer already gives the time. `heard` (`crates/deterministic/verbatim-core/src/machinery/focus/reading.rs`) then returns a commit alone: the points that its walk stops at are held until the commit is over only for the recordings made before.

### Faults to mend on the way

Found by reading the code, and not reproduced (Claude, 2027-01-01).

- [x] A focus whose walk of its ancestors failed by a fault of Verbatim's own was dropped with nothing said. It is said without them.
- [ ] An MSAA edit field whose parent is missing or cannot be read loses its name: `in_named_combo_box` (`crates/deterministic/verbatim-reading/src/facts/name.rs`) gives up, where NVDA's `accParent` takes it as no parent and reads the field's own name.

## Exit

Each step's states that could not be right are impossible to write, every scenario replays, and nothing is heard that was not decided. Real changes of the next phase are then measured against the same kinds of change before it.
