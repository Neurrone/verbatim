# verbatim-input-windows

The low-level keyboard hook thread (`books/dev/src/explanation/architecture.md`, "Standing rules without a number"): the thin,
never-blocking imperative shell around [verbatim-input](verbatim-input.md)'s
pure `DecisionMachine`. It is a separate crate so that the machine, the key
names, and the gesture tables carry no Windows dependency.

Public API: `InputHook::start(config, map, ports, foreground)`,
which installs `WH_KEYBOARD_LL` on a dedicated thread; drop
uninstalls. `ports` is a `KeyPorts`, made with `KeyPorts::new(tables,
commands, speech, last_key)` over the reducer's port (a `Poster` of any
command type that converts from `KeyCommand`), the speech queue's port
(a `Poster<QueueItem>`, so no inbox whose post takes a lock can be given,
which a `compile_fail` doctest holds), and the `LastKey` the latency
line reads; or, for the rewrite's Core, with `KeyPorts::to_core(core,
speech, last_key)` over Core's ring (a `RingPoster<FromHook>`), the speech
queue's port and the `LastKey` Core's latency ledger reads
([Core's ports](#cores-ports)). The hook
thread takes nothing from another thread but the `WM_QUIT` that stops
it: every input it numbers is a key. It hooks nothing else and sends
nowhere but its ports (`books/dev/src/explanation/architecture.md`, "Standing rules without a number"): what it
needs to know of the window in front, `foreground`, is Core's.

The code split follows who calls it (`books/dev/src/explanation/design/ownership.md`): the `hook` module holds everything
that runs on the hook thread (`HookState`, the hook procedure, `decide`,
`permit`, `report_passed` and the message loop), `ports` what the hook
hands each key to, also on the hook thread, and `lib.rs` what other
threads call: `InputHook` and its drop, the thread's start-up, and
`ForegroundView`. `cargo xtask ci` checks `hook`,
`typed` and `ports` by the hook rule
(`xtask/src/ownership.rs`): they may name no lock, wait, log, I/O,
`SendMessageW`, private message (`WM_APP`, `WM_USER`), message loop
of their own (`PeekMessage`, `DispatchMessage`, `GetMessageA`) or wait
(`MsgWaitForMultipleObjects`, `WaitForSingleObject`), and `use` only an
allow-list. The start-up's own body, `hook_thread`, is checked by the
same list but may report readiness on a channel and log once before the
loop, and may not call `GetMessageW`, since the one loop is `hook`'s.

## Key numbers

The hook thread is the one minter of key numbers
(`verbatim_model::KeySeq`). `HookState::last_key` is the last one given
out: a key press takes the next and a release the last, in the order the
thread handles them. Every report of a press carries its number. The
control plane injects no gestures: a harness presses a gesture's keys
(`books/dev/src/explanation/design/ownership.md`). Speech is fenced by key order: the
key's cancel names its number (`QueueItem::cancel_through`), Core
stamps the speech each input causes with its number, and the speech
queue drops speech of an earlier number that arrives after a later
cancel. Only numbers one thread minted in its own handling order agree
with the order the inputs reach Core.

## The ports

The hook is given one concrete type, `KeyPorts`, never a callback, so no
code that blocks can be handed to the hook thread. It carries out each
key press's effect on speech, given the press's number, before anything
the press caused is reported, so speech the press causes is never the
speech it cancels, and then takes everything a key caused, as the
crate's own `KeyReport`s, in the order decided:

- `Alt { down }`, first, when the key changes whether either Alt key is
  down, as the decision machine's modifiers say (`alt_down`), so a tell
  Core takes after it reads Alt's state.
- `Observed`, the observed gesture the key completed (a caret key,
  `Act::Reaches`'s `observed`), its number and `pressed_at_us`, the Unix time in
  microseconds when the hook procedure ran, on the clock outposts stamp
  observations with (the latency log starts a caret key's line there).
  The application gets the key only once the hook returns, so an
  outpost's read that finished before that time came before the key. The
  key event's own `time` is not used: it counts from startup at the
  system timer's resolution of about 16 milliseconds, and converted to
  Unix time it could fall after the application handled the key.
- `Held` and `Deferred`, below.
- `Typed`, the text the key types, with a trace id minted when it was
  observed and its number (the source of a typed key's press,
  `PressAction::Typed`).
- `Passed`, any other key-down passed to the application that types no
  text and is neither observed, a modifier, a lock key, nor a key Windows
  gives a meaning outside the text (Pause, Print Screen, Sleep, and the
  browser, volume, media and launch keys, which never edit and would only
  leave a caret watch open until its bound), with its trace id, number
  and `pressed_at_us` (the source of a caret key judged by where the
  caret landed, `CaretMotion::Other`).
- `Gesture`, a bound gesture that fired, or a lock
  key's gesture (`ToggleKey::gesture`, repeat 0) when a Caps Lock, Num
  Lock or Scroll Lock press passes to the operating system, so its new
  state can be announced (not for the Verbatim key passed in share mode,
  `Act::Shared`, whose fate the screen reader behind
  Verbatim decides), with its number.
- `Handled(n)`, when the last key event of an end-to-end harness's
  numbered key stroke (`verbatim_input::harness`, read from
  `dwExtraInfo`) has been decided, so everything the stroke caused was
  reported before it. The control plane's idle waiters are ordered by
  this mark: they go straight to the reducer's port and wait there for
  the number they name.

The speech effect posts `QueueItem::cancel_through` with the key's
number to the speech queue's port and `QueueInput::SpeechCut` with the
same number to the reducer's, or posts `QueueItem::toggle_pause`. Each report notes the key in `LastKey` (one atomic store of a
time and a flag) and is turned into its `KeyCommand`s by lookups in the
gesture table made when the hook starts (`verbatim_input::Tables`), on
the hook thread, as NVDA translates a key on its hook's thread, and
posted to the reducer's port in the order the hook decided them; a
script action maps to its reducer command with
`ScriptAction::review_command`. Both post through `Posts`, over the
reducer's completion port and the speech queue's, neither of which takes
a lock or waits: a post a port refuses while its taker is still there,
which only a system out of memory does, is kept on the hook thread in
that port's own queue, and every later post first posts both queues from
their fronts, the speech queue's first, until a port refuses again. So
no post overtakes a refused one to the same port, a key's cancel never
waits behind an item for Core, and an item for Core waits while any
cancel is kept, so that a key's `SpeechCut` never goes before its
cancel. One whose port has closed is dropped. While posts succeed this
adds one check of each empty queue, and no timer, lock or message. A
kept post waits for the hook's next post, at the next key: the hook
thread takes no work from another thread (the hook rule), so nothing
tells it a port has room again. Each post is given its `Place` as it is
made, its key's number and its number among that key's posts, a report
of no key taking the last key's, and crosses stamped by it, since the
hook writes no line (`docs/design/recording.md`, section 3.3). Unit tests refuse a post through the `KeyPostRefused` fault
point ([verbatim-faults](verbatim-faults.md)). The one piece of the
shell's code the hook thread runs is its command type's `From<KeyCommand>`
conversion, a variant wrap, in a module of its own that the hook rule
checks (`xtask/src/ownership.rs`), which finds every such conversion in
the workspace and fails one outside the modules it checks.

Each key
becomes a press of Core's event queue (`QueueInput::Press`), with its
number: an observed caret key a `PressAction::CaretKey`, a held one with
its stroke and the caret key its report carries; a clearing key
`PressAction::Clearing`, then, unless it is Escape, a caret key with
`CaretMotion::Other`; an editing chord `PressAction::EditingChord`, after
`PressAction::Clearing` for Escape; a key passed that types no text a
caret key with `CaretMotion::Other`; typed text `PressAction::Typed`, and a
control character `PressAction::Control`; the menu's gesture `PressAction::Script`
with `Script::ShowMenu`; the time and tray-list bindings
`PressAction::Script` with `Script::ReportTime` and `Script::ShellList`;
a review or object-navigation binding `PressAction::Command`. A lock
key's gesture is `Input::ToggleKeyPressed`; an unbound gesture nothing; and `Handled` `KeyCommand::Handled`.
`OWN_INPUT_TAG` is the `dwExtraInfo` Verbatim gives keys it injects for
its own purposes (the GUI's Control tap that unlocks the foreground): the
hook gives them to the machine as `KeySource::Own`, which still decides
them but holds and defers none, and gives no speech effect, observed
gesture or typing to report, as NVDA ignores the keys it injects itself.

## Core's ports

`KeyPorts::to_core` is the rewrite's form, which Core's shell installs
([verbatim-core-shell](verbatim-core-shell.md)). Each key's report notes
it in `LastKey`, as the old form does; `LastKey::read` parses it into a
`SeenKey`, `NoneYet` or `Pressed { at, typed }`, since no key's time on
the run's clock is zero. Each key's effect on
speech is posted to the speech queue's port as above, then the key's
decision is handed to the ports (`Outlet::decided`, after the effect and
the `Alt` report, before the other reports), which put it in Core's ring
as `FromHook::Key(HookedKey)` when Core takes something from it
(`HookedKey::for_core`, [verbatim-input](verbatim-input.md)): a press that
does something to speech or is not the Verbatim modifier swallowed alone,
a transition deferred behind a held key, or a gesture with a mask. An
ordinary release is put nowhere, so it wakes no thread. The only report
Core is told is `Handled(n)`, as `FromHook::Handled(n)`, behind
everything the stroke caused; Core makes its own commands from each key,
resolving it on its thread as it takes it, so no gesture table is looked
up and no `KeyCommand` made on the hook thread, and no speech cut is
posted to Core beside the speech queue's: the press carries its
`KeySpeech`.

Core's ring is `verbatim_process::link`'s: a bounded single-writer ring
whose push is wait-free (the `rtrb` crate's), each push followed by a
wake with no pointer on Core's completion port, under a key of the ring's
own. Its posts go through the same `Posts` as the speech queue's: an
item a ring full because Core's thread has not drained it gives back is
kept on the hook thread, as a refused port post is, and posted with the
hook's next post; a key waits while its cancel is kept, and no cancel
waits behind a kept key. A wake Windows refuses, which only a system out
of memory does, leaves its item in the ring, where the next item's wake
brings it, since every drain takes all the ring holds
([verbatim-process](verbatim-process.md)); the ports then put
`FromHook::WakeRefused` behind the item, once, and Core's shell logs it
as a defect when it takes it, since the hook thread may not log. Until a
later wake comes, Core does not see the key. The old app's form,
`KeyPorts::new`, ignores the decision; the rewrite's ignores every report
but `Handled`, and the hook translates no key for it
(`Outlet::takes_typing`), since Core is told no typed text.

## Key records

`InputHook::start_recorded` installs the hook as `InputHook::start` does
and, while the process records, gives `KeyRecords`: the hook pushes each
key event's raw fields, its arrival, its number and its decision, with
what the decision read (Core's view of the window in front, the window
the permit read, Num Lock), into a ring of its own with no wake
(`records.rs`), before it posts anything of the key. Core's shell drains
it into `key` lines each time it has taken its hook ring and before it
writes that ring's `take` lines, so a key's line comes before the `take`
of each of its posts, and once more after the hook stops. A record that finds
the ring full is counted as lines lost (`Recorder::lost`), which the
`gap` line before the log's next line counts; the hook's thread gives its
end of the ring back as it ends, so that the records dropped after the
last that fitted are counted too (`InputHook::stop_recorded`). A
transition no machine decided is written with a `null` key number.

## The message loop

The hook thread's `GetMessageW` loop (`hook::pump_messages`) runs until
`WM_QUIT`, and handles no other message. Windows calls the hook
procedure from within that loop's waits, so keys are handled one at a
time, in the one order the thread takes them. The thread runs no other
loop while the hook is installed.

## Implementation notes

The hook thread runs at the highest priority (`HOOK_PRIORITY`, by the
policy in `verbatim_process::scheduling`). It keeps its state in a thread-local (the hook procedure is a
bare callback with no user pointer, and only ever runs on the thread that
installed it), gathers each key's inputs for the machine (`KeyInput`: the
time, Num Lock from the keyboard's own toggle state, a local read, the
key's source from `dwExtraInfo`, the permit, below, and `may_mask`,
the view's `holds_keys` with no window read), hands the ports
the decision's speech effect, then its reports, and carries out the verdict:
`CallNextHookEx` for `Pass`, and 1 for `Swallow`, `Hold` and `Defer`.
The machine decides each key whole; the hook rewrites no decision. The
never-block constraint is load-bearing: Windows silently removes
low-level hooks whose procedure exceeds the system timeout, and the
reader would go deaf to the keyboard with no error. So is the never-drop
rule: a key pressed while Verbatim is backed up must still act once the
reducer reaches it. Both hold because the reports go to completion
ports, whose post never waits and whose backlog waits in memory in front
of the reducer. Each post allocates a box, so the allocator's own
synchronisation stays on the hook thread; the hook takes no lock of
Verbatim's. A re-entered hook procedure, should a post ever dispatch
sent messages, passes its key untouched rather than panicking on the
state's borrow.

`decide` handles each key, which the hook procedure calls with the
thread's state; unit tests drive it directly: a burst of a thousand
Verbatim+V strokes, every gesture and every stroke's handled mark
reported in order, and each verdict carried out, its return value and its
reports. The `hook_echo` example installs the real hook with
two bound gestures and prints what each key reports, on its own thread;
it needs an interactive desktop and is never run in CI.

## Holding caret keys

The machine decides which keys are held and deferred
(`books/dev/src/explanation/design/key-holding.md`; the rules are in
[verbatim-input](verbatim-input.md)); the hook gathers the permit and
carries out the verdicts. The held keys are the gesture map's, built by
`verbatim_input::Tables` (`GestureMap::with_held`, the caret table
without the selection keys, and `GestureMap::with_held_only`, Enter and
the numpad's Enter, observed only when held). An `Act::Held` is
swallowed and reported as `KeyReport::Held`, with the caret key the map
gives it, its press time and the stroke it came from (the model's
`Stroke`: virtual key, scan code, extended flag, place), after its
effect on speech as before. A `Defer(place)` is swallowed and
reported as `KeyReport::Deferred` (its stroke and whether it is a press),
after the reports it makes as before (a typed character is still
reported `Typed`, translated with the deferred modifiers ahead of it,
read from the machine's line, taken as made), so the app sends it on
after the held key, in the order pressed. The clearing keys, typed
characters and any other key are never held for a read. Enter is held
only in a text field other than a terminal, as NVDA's new-line script is
bound only there (Dickson, 2026-11-19), and not when an input method's
layout or a keyboard text service composes in the window in front
(`Typing::composes`, the test that also stops translation), as NVDA's
focus is then the composition: with the focus in a terminal, or a
composition possible, its permit is `Defer`, so it passes, or waits behind a held key, as typed
text, the carriage return its translation gives.

A gesture's mask (the menu guard, NVDA's `KeyboardInputGesture.executeScript`, `keyboardHandler.py` 754 to 772) is reported after the gesture as two
`KeyReport::Deferred`, `VK_MASK` with no scan code, pressed then
released, each with its place, and the app sends them on like any
deferred transition. `may_mask` is decided from the view alone, with no
`GetForegroundWindow` read: every transition behind the mask reads the
window in front for its own permit, since the line is then not empty.
A mask decided for a window no longer in front reaches the new one or
is dropped by Windows, and its places are cleared by the next key passed
on.

A key held or deferred comes back carrying its place: `dwExtraInfo` holds
`PASSED_ON_TAG` in its high half and the place in its low half
(`passed_on_info`), 0 on the modifiers and releases sent around a held
key. The hook decodes it before reading anything and gives the place to
the machine's `passed_on`, which clears it and every place before it, so
a key Windows dropped is waited for only until a later one arrives. A key
carrying the tag passes straight through, decided by nothing, numbered
by nothing and reported to nobody, as NVDA ignores the keys its scripts
send; a key the end-to-end harness injects carries its stroke number
instead and is held like a typed one.

The permit: the app publishes Core's view after every input in
`foreground`, a `ForegroundView` (a lock-free `ArcSwapOption` of
`verbatim_model::HookForeground`), which says whether keys may be held
for the window in front (`holds_keys`) and what text the focus has
(`focus_text`, a `FocusTextKind`: `None`,
or `Field` or `Terminal` while the focus has text or may have, as for
the caret keys whose evidence is watched).
The hook makes one load of it per key, so it never waits. It hands the
view's desktop part (`desktop_switches`) to the machine before each key
(`DecisionMachine::desktop`), which keeps the count it last took: at
another, a switch away from the user's input desktop came between, whose
releases never reach the hook, and the machine forgets every key down and
its line, all but each Alt key the asynchronous key state has down
(`GetAsyncKeyState` of Left and Right Alt, local reads, made only then),
which it keeps down. With no view, no switch is taken. It reads the
window in front (`GetForegroundWindow`, a local read) only when the view
lets keys be held and either the focus has text or a key waits in the
machine's line, and the permit is `HoldAndDefer` (the focus has text,
and for Enter is a field's) or `Defer` only while that window is the one
the view names; otherwise it is `None`, with no call. The same read
serves the translation of typed text.

Elevated windows: while the foreground window's process has higher
integrity than Verbatim's, or its integrity cannot be read, the permit is
`None`, so nothing is held or deferred, since Windows drops input
Verbatim sends to it; a held key's release is still swallowed, and a
release whose press is deferred still follows it. The hook does not work
this out. The focus listener reports each window that comes to the front
with its process's integrity level, and Core decides whether keys may be
held there and publishes the view (`verbatim_model::HookForeground`). Until Core has caught up with a
foreground change, or before Core has any view, nothing is held, a key
judged without its caret costing less than a key lost. It is a temporary
guard until uiAccess (the installation phase). Unit tests drive `decide`
with each tag, with Core's view forbidding holding, with the focus
without text, and with a view of another window or none; the tests fix
the window in front (`HookState::front`), so nothing depends on the
desktop they run on.

## Typed text (the `typed` module)

A typed key's text (`KeyReport::Typed`) comes from the hook's translation of each key,
not from the application's own text changes, because
that is the source that is correct for dead keys and never wrong for input
methods, and the one the reducer's password rule for terminals needs
(characters arrive before the terminal shows them, and are held until it
does):

- Each key-down the hook passes to the application, with no modifier but
  Shift, or with AltGr (Control and Alt together), is translated with
  `ToUnicodeEx`, using the keyboard layout of the thread that owns the
  foreground window (each thread has its own layout) and the modifier and
  Caps Lock state read locally. A console host window is the exception:
  Windows answers which thread owns it with the first process attached to
  the console (a shell), not the console host's own thread, whose layout
  the console translates keys with. A `WinEvent` always names the real
  thread, as NVDA uses for its issue 10113: the focus listener reports
  the thread a console window's foreground event names, Core publishes
  it as the window's keyboard thread in the hook's `ForegroundView`, and
  the translation uses it while that window is in front. When a
  console is in front, the focus listener reports the thread its
  foreground event names. A console window
  whose thread is not known yet, or a view Core has not brought up to
  date, falls back to the answer Windows gives. With no thread to read a
  layout from (no window in front, or Windows naming none), the key types
  nothing and no input method is taken to compose, rather than reading
  the hook thread's own layout. The hook's unit tests name their own
  thread as the keyboard thread of the window in front, so they translate
  with its layout. Alt alone, or the Windows key,
  make a shortcut, which types nothing. The result counts when it is text
  other than control characters, a tab and the carriage return of Enter
  excepted, reported `KeyReport::Typed`.
- Control characters. A key that types control characters alone, none of
  them Backspace's U+0008, Control+Backspace's U+007F or Escape's U+001B
  (Escape never ends the word, Dickson, 2026-11-19), is reported
  `KeyReport::Control`, after the key's other reports, a key completing
  no observed gesture being also reported `Passed`: under Control without
  Alt or the Windows key, where a key types nothing else, Control+C's
  U+0003, Control+Enter's line feed, Control+M's
  carriage return. Core ends the word being typed on it, as NVDA's
  typed-character rule does (`docs/parity/input.md`, "Typed-character
  echo"). Backspace's character is not reported: Core drops the word's
  last character at the held Backspace's end.
- Dead keys. Windows keeps a pending dead key (the accent of a
  US-International key, waiting for the letter it modifies) in state every
  translation with that layout shares: one process
  translating a dead key leaves it for another process's translation of a
  letter, which comes back accented. Translating keys in a hook the
  classic way consumes the application's dead key and breaks its typing,
  the well-known fault of keyboard hooks. The hook therefore
  translates with `ToUnicodeEx`'s flag that leaves the keyboard state
  unchanged (Windows 10 version 1607 and later): the dead key itself
  translates to nothing and is not echoed, and the letter after it reads
  the pending state the application's own translation of the dead key set,
  so it is echoed composed ("é"), without disturbing the application. A
  letter typed faster than the application handles the dead key before it
  reads uncomposed; nothing else is lost.
- Input methods. Chinese, Japanese, and Korean input compose several keys
  into text the hook cannot know, so with such a layout active (by the
  layout's language, or an older input method's layout handle, whose high
  word starts with hexadecimal E) nothing is translated, rather than
  echoing the romanized keys. `ImmIsIME` cannot tell: with text services
  it answers true for every layout, the US one included. The committed text is not echoed; NVDA hears it from inside
  the application (its `ime` and `tsf` hooks), which Verbatim's injection
  helper (decision D2, the browse phase) can do, and announcing compositions is
  the configurability phase's (`docs/roadmap/configurability.md`, "Input composition").
- Keyboard text services. Outside Chinese, Japanese, and Korean, Windows'
  text-service keyboards (Vietnamese Telex and VNI, the Indic Phonetic
  keyboards) also compose characters from several keys, but under the
  language's ordinary layout, so the layout handle cannot tell them
  apart. The hook thread enters a single-threaded COM apartment and asks
  the text services' profile manager (`ITfInputProcessorProfileMgr`), an
  apartment-model object that is therefore made on the hook thread and
  called directly, never through another thread, for the active
  keyboard profile; when it is a text service
  (`TF_PROFILETYPE_INPUTPROCESSOR`) for the foreground layout's language,
  nothing is translated, so Verbatim stays silent rather than echoing the
  raw keys. A profile manager that cannot be made leaves that check
  out: `Typing::with_text_services` returns the error for the thread's
  start-up to log, since nothing on the hook thread logs. Windows
  switches input methods for every
  application together unless the user chose otherwise, which is why the
  hook thread's active profile stands for the foreground application's.
  Echoing the composed text needs the injection helper and is the
  browse phase's.
- A key typed as a Unicode packet (`VK_PACKET`, from an on-screen keyboard
  or `SendInput` with `KEYEVENTF_UNICODE`) carries its UTF-16 unit, a
  surrogate pair as two keys, which are joined.
