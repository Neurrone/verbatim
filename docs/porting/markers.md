# Markers and the per-item record

Part of [the porting guide](readme.md). How a porter flags what it could not port with confidence, and what each finished item records so that the rewrite's measures can be taken.

## Markers

Flag rather than guess: a flagged gap is found and fixed, a guess becomes a bug with a citation. `cargo xtask ci` prints the count of each marker per crate, and fails on one not written as below: opening a line comment, in this case and spacing, with its reason after the colon. A mention in backticks is not a marker.

- `// TODO(port): <what is missing and why>` where a part cannot be ported with confidence: NVDA's logic is unclear, a step or extension import does not exist, an API the design has not decided, or a record shape the state plan does not give. Port everything around it.
- `// PERF(port): <NVDA's idiom> left plain; measure` where NVDA used a performance idiom (a cache, a time-bounded memo, a batched prefetch beyond one batch) and the port uses the plain form. A `PERF(port)` stays until a measurement either shows a budget missed, and the idiom is added as its idiom entry says, or shows it not needed, and the marker goes.
- `// PORT NOTE: <why>` where the model forces a reshape that a side-by-side reviewer would otherwise read as a mistake. It is not counted.

An item with a `TODO(port)` in its home is not checked off; the marker and its reason go in the item's report, and its open question goes in the phase file's questions. The porter goes on with its other items ([the design](../design/rewrite/design.md#how-the-port-is-run), "How the port is run").

The porter's report ends with one line naming what in its brief or this guide was missing or wrong.

## The per-item record

When an item of a phase's port list is checked off, its line in the phase file under `docs/roadmap/` gets one sentence with its measures, in this form (Claude, 2026-12-03):

"Ported 2026-12-05 09:10 to 13:40 UTC in a batch of 6; 142 lines against NVDA's 118 (1.2 times), tests 96; outside touches 1, spread 2 homes against NVDA's 2 files; 2 review rounds."

- Start and end: the batch's, in UTC, from when its porter began reading NVDA's source to when its last review finding was resolved, with its number of items, because an item's time is the batch's over its items (`CLAUDE.md`, "How work is done").
- Lines: Verbatim's product code lines in the item's homes, without blank lines, comments and doc comments, against NVDA's code lines for the behaviour in the ranges the code cites, counted the same way. Test lines are counted apart; recordings and snapshots are data and are not counted.
- Outside touches and spread, as [Where NVDA's code goes](map.md#measuring-a-change) defines them; the allowed touches are listed apart.
- Review rounds: the reviews until one returned no must-fix finding.

These feed the size goal of about two times NVDA's lines once the infrastructure exists, and the speed of the port. Progress is each phase file's checklist under `docs/roadmap/`. Its parity line under "## Progress" is written from the checklist by `cargo xtask parity --write` and checked by `cargo xtask docs`: an NVDA item is a checklist entry that cites a path under `nvda/`, and one whose text says "not applicable:" is outside the scope (Claude, 2026-12-07).
