# verbatim-core-shell-logic

Core's shell's platform-neutral half, so that the replay
(`verbatim-scenario-replay`) runs the same rules over a recording's answers
that Core's shell runs over Windows' (`docs/design/recording.md`, section
3.1). It is in the logic tier: it depends on no Windows crate.

## What it holds

- `Windows`, the reads Core's thread makes of windows inline, at the moment
  the reducer asks: whether a request's window is hung, what is in use, the
  facts acceptance judges a window by, the window NVDA's `objectWithFocus`
  starts from, and the foreground window. Every read is a local call that
  sends no application a message.
- `Composing<A>`, those reads composed, by `verbatim-reader-rules-rewrite`'s
  `answers::windows`, over the raw calls of the `WindowsApi` and
  `ProcessApi` traits: Core's shell gives it `Recorded<verbatim_live::System>`,
  which makes and records each call; the replay gives it `Replayed`, which
  answers each from the recording. A ghost window is judged as the hung
  window it stands for.
- `work`, which does a `Work` inline as a check's reads are, each kind named
  so that a new kind fails to compile until the shell answers it; a kind not
  built yet is answered so, after its `unbuilt` callback is told.
- `check`, the answer to `Effect::Check`: which asked windows are hung, and
  what is in use.
- `start`: what Core's shell starts from, shared with the replay: the
  settings file's read as it is recorded (`read_raw`) and read back
  (`read_of`), the settings parsed from it (`settings_of`), and the
  keyboard hook's start from the settings (`KeysStart`).
- `RunOpened`, what opening a run for its outpost came to, which
  `Windows::open_run` gives over the recorded process calls by the one rule
  for "ended" (`run_state`, in `verbatim-reader-rules-rewrite`'s
  `answers::windows`), live and in the replay alike, and the input it gives
  the reducer (`input`).

## Tests

It has no tests of its own: the composition's rules are tested in
`verbatim-reader-rules-rewrite`'s `answers::windows`, and the whole of it by
the replay over the committed recordings.
