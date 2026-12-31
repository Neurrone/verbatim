# Contributing to Verbatim

Contributions are welcome, under Verbatim's licence, GPL version 3 or
later (`LICENSE`). Two things to read before the first one:

- The "NVDA provenance and tiers" section of `CLAUDE.md`: code ported from NVDA
  keeps NVDA's copyright and licence notice and names its source, and
  some crates may not depend on Windows.
- The Development guide, `books/dev/`, starting with
  `books/dev/src/explanation/architecture.md` for the decisions of record.

After cloning, fetch eSpeak NG's source, which Verbatim builds as its
default synthesizer, with
`git submodule update --init third_party/espeak-ng`. Building it needs
CMake; the `nvda` submodule is optional reference material.
`books/dev/src/how-to/setup.md` has the full first-time setup.

The files that each kind of change touches, such as a new property,
command, setting or word of a rule, are listed in order in
`docs/porting/changes.md`.

Before opening a pull request, run `cargo xtask ci`. It is exactly what
continuous integration runs, and it includes the check that the
vocabulary and logic crates pull in no Windows bindings.

All documentation, comments, and commit messages must read well with a
screen reader in both rendered and source form: no ASCII-art diagrams, box
drawings, or arrow chains, and prose and lists in preference to pipe
tables. `CLAUDE.md` has the rest of the writing and coding conventions.
