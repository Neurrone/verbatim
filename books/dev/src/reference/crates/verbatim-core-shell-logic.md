# verbatim-core-shell-logic

Core's shell's platform-neutral half, so that the replay
(`verbatim-scenario-replay`) runs the same rules over a recording's answers
that Core's shell runs over Windows' (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"). It is in the logic tier: it depends on no Windows crate.

## What it holds

- `inbox`, Core's inbox items as their hand-off lines write them: one
  `Item`, `Control` and `Read`, generic over `Parts`, the parts a line does
  not hold whole. Core's shell fills them with its live parts (a launch's
  ticket and resources, a reply token) and the replay with what a line
  holds of them (a generation, a `LaunchedChild`, no reply), so the form
  Core writes and the form the replay reads are one type.
- `serve`, Core's loop: `begin`, which steps `Input::Time` at the start,
  then for each wait (`Waits::wait`) a `turn`, which steps `Input::Time`
  when the reducer's due has passed, telling the shell (`Shell::due`, the
  recording's `due` line), then what the wait brought, taken just before it
  is stepped (`Shell::take`), and `steps`, which after each step hands the
  reducer's view for the keyboard hook (`Steps::hook_view`) to the shell
  (`Shell::publish`), then applies the step's effects in order, so a key
  sent or released by an effect is decided by the view of the step that
  made it, and steps an effect's inline result after its whole list. The
  replay's `publish` does nothing, since its key records carry the view
  each key was decided by. The
  time is read through the shell's clock (`Shell::now`). An exit ends the
  loop through `Shell::Exited`: never in the live shell, whose exit ends the
  process, and at the end of Core's run in the replay, which steps a turn at
  a time as the recording woke Core's thread and so implements `Shell`
  without `Waits`.
- `Windows`, the reads Core's thread makes of windows inline, at the moment
  the reducer asks: whether a request's window is hung, what is in use, the
  facts acceptance judges a window by, the window NVDA's `objectWithFocus`
  starts from, and the foreground window. Every read is a local call that
  sends no application a message. Each read's error is the trait's `Miss`:
  `Infallible` for the live shell, which `CoreShell` requires
  (`Windows<Miss = Infallible>`) and `live` unwraps, and the replay's
  `Missed`, which stops the replayed Core there.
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
  settings parsed from the settings file's read that Core's `Start` holds
  (`settings_of`), the keyboard hook's start from the settings
  (`KeysStart`), and the processes to ignore: `ignored_pids`, the one
  parse of `VERBATIM_IGNORE_PIDS` from `Start`, and `Ignored::hold`, which
  holds each through `ProcessApi`'s recorded `open` and `has_exited`, leaving out
  one that cannot be opened or has exited, so the replay holds exactly
  what live held; `Ignored::open_run` opens a program unless it is
  ignored.
- `RunOpened`, what opening a run for its outpost came to, which
  `Windows::open_run` gives over the recorded process calls by the one rule
  for "ended" (`run_state`, in `verbatim-reader-rules-rewrite`'s
  `answers::windows`), live and in the replay alike, and the input it gives
  the reducer (`input`); a replay's miss is the read's error, never a
  `RunOpened`.
- `ExitRead`, what reading a closing child's exit code came to, which
  `Windows::exit_code` gives over the same recorded process calls, the
  child opened by its id, its creation time read, which with the id keys
  the code in the recording, and its code read, live and in the replay alike,
  and the child's end it says (`end`); a replay's miss is the read's error,
  never an `ExitRead`.

## Tests

`serve`'s tests run the loop over stand-in shells: the listener's launch
applied before the first wait, an inline result stepped after its list,
`Time` stepped first when due, and a failed wait's end straying no live
child. The composition's rules are tested in
`verbatim-reader-rules-rewrite`'s `answers::windows`, and the whole of it by
the replay over the committed recordings.
