# NVDA parity ledger

This ledger records Verbatim's deliberate differences from NVDA in what users hear and do, and nothing else. Where Verbatim matches NVDA there is no entry; what is built, and what is still to port, lives only in the roadmap's checklists ([the roadmap](../roadmap.md) and its phase files). Matching NVDA needs no decision; a difference is built, recorded here, and waits for Dickson until he approves or reverses it (`CLAUDE.md`, "Who decides").

An entry describes the product as it runs today, on the Core that `verbatim-app` links, unless it names the rewrite's Core (`verbatim-core-rewrite`).

## What an entry holds

Each entry is a `###` heading in one of the files below, and gives:

- **NVDA:** what NVDA says or does, citing its pinned source under `nvda/source/` by file and line, or a capture already made.
- **Verbatim:** what Verbatim says or does instead, with the reason, and the sequence a user hears where the two differ in speech.
- **Its status**, in bold, for the entry or for each case in it:
  - **Approved** (Dickson, date): Dickson chose or approved the difference.
  - **Pending**: the difference is built, or chosen by Claude, and waits for Dickson to approve or reverse it. The entry says who chose it and when, "(Claude, date)", or that no decision is recorded.

A difference no one decided is pending, never approved. When Dickson rules, the status changes to his ruling with its date; when he reverses a difference, the code is changed to match NVDA and the entry is deleted.

Differences in how Verbatim is built rather than in what users hear, such as one process per application, the focus listener, sandboxed extensions and a late display model, are decisions of record in [Architecture](../../books/dev/src/explanation/architecture.md), not entries here.

## Citing an entry

Cite an entry as `docs/parity/<file>.md`, "<entry heading>", quoting the heading exactly, so a search for the heading finds the entry and every place that relies on it. Cite this file only for the ledger as a whole or for its statuses.

A deliberate difference an end-to-end scenario exercises is declared at the step that shows it, with `Scenario::deviates_from_nvda("docs/parity/<file>.md", "<entry heading>")` called after the step's input, beside the comment that cites the entry. A replay scenario's step that differs from NVDA's recorded speech names its entry with a `differs docs/parity/<file>.md#<anchor>` line. A unit test checks that every entry a declaration names is a heading of the file it names, so renaming an entry means renaming its declarations.

## The files

- [Focus announcement](focus-announcement.md): what a focus announcement contains and in what order.
- [Focus context](focus-context.md): the ancestry spoken with a focus, a dialog's text, and the window announced on switching applications.
- [Focus events](focus-events.md): how focus events are accepted and deduplicated, slow and hung applications, and when speech is cut off.
- [Changes and selection](changes-and-selection.md): what is spoken when something changes on or near the focus.
- [Alerts](alerts.md): speech that arrives without a focus change.
- [Windows and processes](windows-and-processes.md): windows whose parts live in different processes.
- [Object navigation and review](review.md): object navigation, the review cursor, and the commands that report and review objects.
- [Backends](backends.md): how the MSAA and UIA backends are read and their events taken in.
- [Speech and audio](speech-audio.md): say-all, synthesizer settings, sounds and formatting.
- [Input](input.md): the Verbatim modifier, key layouts and typed-character echo.
- [Text and documents](text.md): caret and selection reporting.
- [Terminals](terminals.md): how a terminal is read.
- [System integration](system.md): starting and stopping, profiles, the settings dialog, and other Windows integration.
