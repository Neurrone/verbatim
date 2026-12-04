# verbatim-scenario

A scenario is one file that drives a run of an application: what is open, then key presses and other actions, each with the application's evidence that it happened. This crate reads those files and the speech files beside them, and checks both. It builds on every host and touches no desktop; [verbatim-e2e](verbatim-e2e.md) runs the scenarios. The format is in [the scenario design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md).

A scenario file is `<feature>/scenarios/<name>.scenario`, under Core's features (`crates/verbatim-core-rewrite/src/features`) or the built-in extensions. Its recordings and speech files are in the folder `<name>` beside it.

- `scenario`: `Scenario::parse` gives a scenario or the line that makes it none. A `Scenario` can hold only what is valid: every body step has its evidence, and a step that ends with the next one is inside that one's `Unit`. `markers` gives each step as a recording holds it, and `headings` as the speech files name it.
- `speech`: the lines a reader says (`Line`), and the files that hold them per body step, `nvda.txt` (`Both` runs) and `snapshot.txt` (`Expected`).
- `live`: `live.txt`'s spans, and `judge`, which says whether what a live run has said so far is a snapshot's speech, can still become it, or differs.
- `accept`: the snapshot made from what Verbatim said, and what a reviewer reads of it.
- `files`: `walk` finds every scenario, and `check`, a step of `cargo xtask ci`, holds each to the design's "Checks on the files", such as a difference from NVDA's speech citing its parity entry.
