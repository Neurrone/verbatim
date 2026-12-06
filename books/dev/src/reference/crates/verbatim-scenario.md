# verbatim-scenario

A scenario is one file that drives a run of an application: what is open, then key presses and other actions, each with the application's evidence that it happened. This crate reads those files and the speech files beside them, and checks both. It builds on every host and touches no desktop; [verbatim-e2e](verbatim-e2e.md) runs the scenarios. The format is in [the scenario design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md).

A scenario file is `<feature>/scenarios/<name>.scenario`, under Core's features (`crates/verbatim-core-rewrite/src/features`) or the built-in extensions. Its recordings and speech files are in the folder `<name>` beside it.

- `scenario`: `Scenario::parse` gives a scenario or the line that makes it none. A `Scenario` can hold only what is valid, so every step has its evidence, and `front` names a fixture the scenario has. A `Step` does one `Action`, `then` others, each once the reader speaks. `Step::marker` gives a step as a recording holds it, and `headings` names the steps as the speech files do.
- `speech`: the lines a reader says (`Line`), and the files that hold them per step, `nvda.txt` (`Both` runs) and `snapshot.txt` (`Expected`).
- `accept`: the snapshot made from what Verbatim said, and what a reviewer reads of it.
- `files`: `walk` finds every scenario, and `check`, a step of `cargo xtask ci`, holds each to the design's "Checks on the files", such as a difference from NVDA's speech citing its parity entry. `expected` gives what Verbatim is to say where NVDA said some lines: the same, but for the lines in `NOT_BUILT`, which each need a piece of Verbatim that is not built yet.
- `mockapp`: a `mockapp mode=<mode>` fixture's mode (`Mode`), parsed so that it names a file of mockapp's fixtures and nothing outside them, and its file read into a `Tree` with a focused element, which `files::check` requires. `Tree::titled` gives the JSON for one run's window title and the focused element's name after the title has renamed the root, which is that element where the root is focused; `titled` is the renaming every scenario that opens mockapp uses.
