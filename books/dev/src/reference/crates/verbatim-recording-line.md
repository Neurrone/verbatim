# verbatim-recording-line

A recording's line format, beneath
[verbatim-protocol](verbatim-protocol.md) so that a message change does not
rebuild the recording and the window wrappers above it (Claude, 2026-12-12).
It is in the vocabulary tier and depends only on
[verbatim-windows-calls](verbatim-windows-calls.md), whose calls and values
a line frames. [verbatim-recording](verbatim-recording.md) re-exports both
modules.

- `line`: a recording's lines, each line's `Kind` and its fields, and their
  JSON form (`books/dev/src/explanation/design/recording.md`, "The format").
- `ids`: the ids a recording names its processes, threads, pipes and logs
  by, with the object and thread numbers of
  [verbatim-windows-calls](verbatim-windows-calls.md)'s `object`.

The readers' deciding layer and Core, on a reducer's path, name these
types, and the recorder reaches files and threads, which the determinism
rule forbids on that path; so they live in a crate of their own, not in the
recording crate.
