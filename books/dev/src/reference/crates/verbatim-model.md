# verbatim-model

The normalized accessibility vocabulary, the one
language every other crate speaks. No I/O; serde derives exist so the same
types travel over the Core-outpost pipe, the control plane, and the flight
recorder unchanged. What Core does with each type is in
[verbatim-core-rewrite](verbatim-core-rewrite.md), and, for the types
only today's Core uses, [verbatim-core](verbatim-core.md). Its API is in its rustdoc (`cargo doc
-p verbatim-model --no-deps --open`); this guide holds the rules the types
carry.

## Identity, nodes and the reducer's contract

- `TraceId`: correlates one observed OS event or keypress with everything
  it causes, through outpost, reducer, speech queue, synth, and audio.
  `mint()` allocates process-unique increasing ids; `namespace(pid)`,
  called once at every process's startup, seeds the counter with the
  process id in the high 32 bits, so ids minted in Core and in each
  outpost never collide in the latency ledger. Only the processes that
  observe events mint; a reducer takes every trace id with the input that
  caused the work. `from_raw(u64)` gives a fixed id, for tests and samples.
- `OutpostId`, `NodeId`, `Issuer`, `Pid`: small identity types. An
  `OutpostId` names one outpost process generation and is never reused
  (`Instance::outpost_id` gives a request's instance's). A
  `NodeId` is its issuer plus a number that issuer gave: the issuer is an
  outpost generation (`Issuer::Outpost`) or Core's plain reader
  (`Issuer::Plain`, by the generation of the plain window it holds), so a
  plain node never compares equal to an outpost's. Outposts mint ids with
  `NodeId::new(number)`, leaving the outpost `UNASSIGNED`, and Core stamps
  the real generation on everything arriving on that outpost's pipe
  (`assign_outpost` on answers and tells), so an id from a replaced
  outpost never names a node in its successor. `NodeId::outpost` is
  `None` for a plain node, and the stamp `with_outpost` keeps a plain id
  plain; in a message an outpost's id is `{"outpost": n, "number": m}`
  and a plain one `{"plain": n, "number": m}`, written and read by hand
  with no buffering.
- `WindowHandle` and `WindowFacts`: a native window handle as an opaque
  number, and the facts about an event's window its outpost reads with
  local calls: top-level window, root owner, whether it is topmost,
  whether a `Windows.UI.Core` window is under the input thread's active
  window, whether it is in the system's foreground window, that foreground
  window itself, from the same read, by which Core's title rule decides
  whether a focus entered the window in front, whether that window is
  Program Manager's or the taskbar's (`foreground_is_shell`), which say
  no title, and its class;
  on a focus change also the application's name as NVDA names an
  application module (`explorer`) and whether Alt was held (`alt_held`).
  The reducer classifies events with these
  (decision D14; ADR 0003, "Acceptance judged in Core").
- `window`: `ServingProcess`, the process that serves a window as
  Windows' reads name it, an unread console host a variant of its own, and
  `Same`, whether two such reads name the same, `Unknown` when either is a
  miss; the window wrappers read them without the messages that carry
  them.
- `HookForeground`: what Core decides for the keyboard hook from the
  listener's foreground report (`QueueInput::Foreground`, below), with
  its desktop part (`desktop_switches`, the switches away from the user's input desktop Core has handled): whether
  keys may be held back for that window, what text its focus has
  (`FocusTextKind`: none, a field's, whose Enter is held too, or a
  terminal's), and which thread's keyboard layout translates its keys
  (`books/dev/src/explanation/architecture.md`, "Standing rules without a number").
- `class`: NVDA's window class lists and its class name normalization,
  written from NVDA's `UIAHandler/__init__.py` 96 to 143 and `NVDAObjects/window/__init__.py` 338 to 362 for Core and both readers. `normalize(class)`
  replaces a name found in the class map (`CLASS_MAP`) by its target;
  otherwise a Windows Forms name (`WindowsForms`, any digits, a dot, the
  inner name up to the last `.app.`) or an `ATL:` name is reduced to its
  inner name and looked up in the map; otherwise the name is kept.
  `by_class(class, root_class)` is the verdict the lists give: a
  normalized class in `GOOD` is UI Automation, then a window under one of
  `SHELL_ROOTS` other than the Start button, then a normalized class in
  `BAD` is MSAA, otherwise none.
- `Role`, `State`, `StateSet`: the role vocabulary, with a counterpart for
  every role both backends' NVDA tables map that Verbatim speaks
  (`Role::ALL` lists them; `Role::Terminal` is NVDA's terminal role), the
  states (no "default", which NVDA does not have; `Invisible`, an MSAA
  object's or a destroyed ghost's plain window's, spoken only for a query,
  makes an ancestor unpresentable), and a bitmask
  state set
  with `contains`, `insert`, `remove`, `with`, and ordered `iter`. Both
  enums are ordered.
- `NodeSnapshot`, `NodeDetails`, `Rect`: everything needed to announce one
  node: id, backend, role, optional name and value, states, and a
  `NodeDetails` group of optional properties: description, keyboard
  shortcut, position in set, set size, level, bounding `Rect`,
  `top_level_client` (the MSAA client area of a top-level window with a
  system menu, presented as that window), `class_name` (on a UIA focus's
  snapshot, for Core's rules for an application's elements, and on each
  UIA ancestor, for the slider that focuses its thumb) and
  `parent_automation_id` (only on a UIA focus's snapshot), `row` and
  `column` (a grid item's,
  read only for a node read alone), and `window` (the `WindowHandle` of
  the window the node is, carried only by a plain window, a UI Automation
  element that is its window's own, and an MSAA window or client object,
  never a nearest window, and left out of the message when absent), and
  `uia_layout` (a UI Automation ancestor that UI Automation does not
  count both a control and content, which Core does not present as focus
  context; carried to Core on `FocusAncestor::uia_layout`) and
  `described` (such an ancestor has a description whatever the theme,
  which Core's layout judgment reads; on `FocusAncestor::described`).
  Everything in `NodeDetails` defaults
  to "not reported", and a detail not reported is left out of the
  message.
- `Percent`: a progress bar's percentage, parsed at the boundary so
  nothing receiving one checks it again: held between 0 and 100 in
  hundredths, made only from a UI Automation bar's range or a bar's text.
  A UI Automation bar's tell carries it (`tell::Payload::Progress`); Core
  parses a classic bar's from the value its read answers.
- `KeySeq`: the number of a user input, ordered by press, which fences
  speech (`books/dev/src/explanation/design/ownership.md`). Only the keyboard hook's
  thread mints one (`KeySeq::after`), a review rule since the type is in
  this vocabulary crate; tests construct them with `KeySeq::new`.
  Every press carries it as `key_seq`.
  `KeySeq::NONE_YET` (zero) is the hook's start.
- The old reducer's inputs and effects (`Input`, `Effect`, `Arrival`,
  `Observed`) are [verbatim-model-old](verbatim-model-old.md)'s.
- `Utterance`, `UtteranceSegment`, `SegmentContent`, `UtteranceSource`,
  `SpeechPriority`, `SpeechMark`, `Message`, `Phrase`, `SelectionText`,
  `TextFormat`: structured speech per decision D12. Segments are semantic
  spans: literal text, `Label`, `Value`, `Description`, role and state
  tokens (`NegatedState` for "not checked"), `SpelledCapital`, `Position`
  ("2 of 5"), `Level`, `Row` and `Column`, `Phrase::TableCounts` (a table's
  row and column counts, Report Current Object's), `Message` (a fixed reader
  message), `Character` (one character spoken on its own),
  `CharacterDescription` ("Alfa"), `Mark` (a `SpeechMark` reported back
  when playback reaches it), `Phrase` (a reader message with values in
  it, such as "hello selected", "skipped 30 lines", or "52 items"), and
  `Format` (a `TextFormat`, a formatting change). The reducer never
  touches localization; spans become words at the speech pipeline's
  presentation stage ([verbatim-speech](verbatim-speech.md)). An
  utterance optionally carries an `UtteranceSource`, the described node's
  role and screen rectangle, for presentation themes; focus speech carries
  a `validity`; `say_all` marks an utterance say-all reads.
- `FocusValidity` and `FocusNow`: what focus speech is about, for dropping
  it once the focus has moved on (`docs/parity/focus-events.md`, "When
  speech is cut off, and cancellation of expired focus speech").
  A `FocusValidity` names the node the speech announces and the window
  that node is when it is one; speech for a node that never had the focus
  carries none. A `FocusNow` names the focus, its ancestors, and the
  foreground object when known, each an `ObjectKey`.
  `FocusValidity::holds(now)` is true when the node is the same object as
  the focus, an ancestor of it, or the
  foreground object.
- `ObjectKey`: an object's identity as Core and the speech manager compare
  it, a node id and the window the node is when it is one, a
  `WindowIdentity` (`ObjectKey::of` a snapshot): the window's handle, the
  backend of the object, and whether it is a stand-in, a window above the
  process boundary described from Windows' state
  (`NodeDetails::above_boundary`). `is_same_object` is the one identity
  rule (NVDA's `NVDAObject.__eq__`, `NVDAObjects/__init__.py` 388 to 406): the
  same node, or both windows with one handle and either one backend, as
  NVDA never equals objects of two types (`NVDAObject.__eq__`), or one a
  stand-in, which is whatever object its own application's API gives
  (`WindowIdentity::is_same_window`).
- `ReaderSettings`, `TypingEcho`, `SayAllUnit`, `DEFAULT_TERMINAL_LINES`,
  `MAX_TERMINAL_LINES`: the settings the reducer reads, with NVDA's
  defaults: typed character echo (only in edit controls) and word echo
  (off); the review cursor following the caret (on); say-all by sentence,
  paragraph, or line (sentence); keeping the display on during say-all
  (on); speaking terminal passwords (off); reporting new terminal output
  (on); and the flood policy's "Lines spoken in full" and "Last lines to
  speak" (30 each), each a `TerminalLines`, brought between 1 and
  `MAX_TERMINAL_LINES` as it is made or read from a file, so no reader
  clamps it, and read as counts through `full_lines` and `last_lines`.
  `TypingEcho::next` is the toggle key's cycle. [verbatim-config](verbatim-config.md) stores them.
- `GestureId` and `GestureParseError`: normalized gesture identifiers,
  NVDA's scheme. `GestureId::parse` splits `source:parts`, lowercases
  everything, and sorts the plus-separated parts (`docs/nvda/input.md`,
  "Gestures and mapping"), so `kb:Verbatim+V` and `kb:v+verbatim` are one
  gesture; deserialization re-parses, so an identifier from config or the
  wire is always normalized.

## Tells, requests and the tables

The types of [ADR 0003](../adr/0003-readers-tell-core-asks.md), "Readers
tell, Core asks", which the protocol below carries.

- `property`: the property table. `PropertyId` names each property once,
  and `PropertyId::entry` gives its `PropertyEntry`: its name, its value
  type (`ValueKind`), how UI Automation reads it (`UiaRead`: the property
  ids cached and their `UiaConversion`), how MSAA reads it (`MsaaRead`: a call on the object, or
  `OfWindow`, a `WindowRead` of its window that needs no object),
  how `IAccessible2` reads it (`Ia2Read`, empty until the browse phase), and its `Cost`
  for the bulk-read gate. `PropertyId::named` finds an entry by name, for
  extensions. A read names a set fixed at compile time: the
  `property_set!` macro declares a struct with one field per property,
  typed by the property's marker in `props`, and its `PropertySet`
  implementation, whose `parse` turns an answer's `PropertyValues` into
  the struct once, at the boundary, refusing (`SetMismatch`) a missing,
  repeated, unasked or mistyped property.
- `event_kind`: the event-kind table. `EventKind::entry` gives each kind's
  `EventKindEntry`: its name, its `Teller` (the listener's hook, focus
  handler or global group; an outpost's `Follow` group or its followed
  terminal; the console host; or whichever reader hears the window's
  event), its `Source` (the `WinEvent` constant, the UI Automation event
  id, or for a progress bar's range value change, `UiaProgress`, the one
  property's id), the properties its tell carries from the event's cache,
  and what a newer event of the kind replaces (`Merge`), for the old
  crates; the rewrite's kinds and table are the protocol's
  (`verbatim_protocol::peer::EventKind`), which reuse `Teller`, `Source`
  and `Merge`.
- The old product's tells, batches, matcher and requests (`tell`,
  `batch`, `matcher`, `request` and `hung`) are
  [verbatim-model-old](verbatim-model-old.md)'s. The terms a batch's
  steps share with the rewrite's peer batch stay here, in `steps`: a
  batch's bounds (`MAX_STEPS` and the other `MAX_*`), `Relation`, `View`,
  `Check`, `EffectTest`, and the results and refusals of reads of text
  (`RangeText`, `FoundText`, `Located` with its `TextOffset`, and
  `StepRefusal`).
- The text types a batch's text operations carry (`text`): a step names
  its `TextDetails`, the format attributes to read (a `FormatSet` of
  `FormatAttribute`s, one per attribute the theme switches), spelling
  and grammar errors, and links, which the outpost reads exactly; a read
  that names none fetches nothing beyond the text. A `WaitForCaret`
  carries the starting texts and the effect test's two parts
  (`batch::EffectTest`), which `had_effect` judges against what a check
  found (`Compared`). `SentenceMoved` is `MoveBySentence`'s result,
  `SelectionDifference` `CompareSelection`'s, and `EditSelection` an edit
  control's selection offsets.

## Time limits

The limits a slow application is waited for by, in one place for the
outposts, their logic crate, the focus listener and Core, which all
depend on this crate under the tier rules: a slow application is waited
for, as NVDA's watchdog waits (`docs/nvda/main-loop-and-watchdog.md`),
rather than cut off. Each limit is longer than everything inside it plus a
margin of a second, and a compile-time assertion states each nesting.

- `UIA_TRANSACTION_TIMEOUT`, 10 seconds: one UIA request, set once per
  process (re-exported by `verbatim-uia`).
- `HANDLING_DEADLINE`, 11 seconds: one task, an outpost's program, the
  request and the margin. It bounds MSAA calls and window messages too,
  which have no limit of their own: a window found hung while one waits is
  told of and waited for, never abandoned for its hang, so the deadline is
  their only bound. A task of several slow calls can still pass it; only
  one request is promised to end by its own timeout.
- `FOCUS_READ_DEADLINE`, 13 seconds: `HANDLING_DEADLINE` and two seconds
  for the checks around the walk, the deadline of a focus read: an
  outpost's focus read (a batch's `FocusRead`), its report of a listener
  read, and the listener's read from its start. Past it the read's thread
  is abandoned and the focus lost; no read has a time budget or bound of
  Verbatim's own within it.

Core and its guardian share three more from `peer::end`:
`SHUTDOWN_LIMIT`, 21 seconds, how long an ending reader has to exit
after its pipe to Core is closed, Core's for a child it closes and the
guardian's for a dead Core's generation; `TERMINATED_BOUND`, 2 seconds,
how long an ended process has to exit before it is dropped; and Core's
exit codes: `CoreEnd`, each deliberate end with its fixed code,
`ENDED_BY_GUARDIAN`, and `CoreExit`, an exit code parsed once into
Core's own end, the guardian's, a crash's `NTSTATUS`, or an unknown or
unread code.

## One answer per request

`responder`:

- `Responder<T>` answers one in-process request once: `answer` consumes
  it, and its `Drop` answers `None`, "gone", so a request lost anywhere is
  still answered. Across processes a killed child runs no `Drop`, so there
  Core's request table answers.

## The text protocol

How an outpost sends text to Core, and how Core asks an outpost to read
text, wait for the caret, select, or move the caret, by the request
list's text operations (`batch`). The types are in
`text.rs` and `terminal.rs`; this section is the contract the Windows side
implements. What each answer says is in `docs/parity/text.md`,
"TextInfo-equivalent layer".

### Positions

- Core never does arithmetic on provider positions. A `TextAnchor` is an
  opaque number an outpost mints for a position in one node's text. A
  `TextPosition` is an anchor plus `offset`, a byte offset into the UTF-8
  text of the chunk that started at that anchor, always on a character
  boundary; the outpost resolves it by reading forward from the anchor.
- A `TextPoint` is where a request starts: `Caret`, `SelectionStart`,
  `SelectionEnd` (just past the last selected character), `Start`, `End`
  (after the last character), or `At(TextPosition)`. A node with text but
  no caret answers `Caret` from its start; with nothing selected, both
  selection points are the caret.
- Anchors are kept by the outpost. `HeldAnchors` is the anchors Core
  holds, by outpost, which the shell sends with the held nodes; the
  outpost frees any other once Core has acknowledged the message that
  carried it. A step naming a forgotten anchor is answered
  `NotThere(Missing::Anchor)`. Anchors die with the outpost generation.

### Chunks

- A `TextChunk` is one unit of text: `unit`, `text` (UTF-8, line breaks
  as the provider gives them), `start` (an anchor at its start), `offset`
  (the point the request was about), `languages` (`LanguageRun`s, byte
  ranges with a BCP 47 tag), `first` and `last` (known to be the
  document's first or last unit of its kind; false when not or when not
  cheap to tell), `truncated`, and `formats`. A chunk decodes only when
  its offset and every language and formatting range are character
  boundaries of its text, so Core takes them with no clamp (Claude,
  2026-11-21).
- `formats` are `FormatRun`s, byte ranges with their `TextAttributes`:
  spelling and grammar errors, font name, size, color, and background
  color as spoken, bold, italic, underline, the kind of underline and of
  strikethrough (`LineStyle`), a list item's bullet (`BulletStyle`), and
  whether it is a link, each `None` or false when the provider does not
  expose it or its indication is off. The outpost sends formatting only
  with a caret report after a focus and with a caret key's answer, at
  most 64 runs per chunk.
- A chunk's text is at most `MAX_CHUNK_BYTES` (64 KB), cut between
  grapheme clusters, so one unit can never grow Core's state without
  bound.
- `TextUnit` is `Character` (a grapheme cluster), `Word` (the provider's),
  `Line` (the provider's, soft-wrapped lines included; Core never splits
  text on line breaks to find lines), `Sentence`, `Paragraph`, `Page`, and
  `Document` (only for moving to the ends). In a terminal, line is the
  largest unit read.

### Text events Core takes

These are `NormalizedEvent`'s, which `Effect::Observed` carries to the
control plane's event stream; no reader sends them.

- `FocusChanged`'s `text`, a `FocusText`, read while the outpost handled
  with the focus (`FocusCaret`) so the caret's line comes with it:
  `Caret { caret, selected_text }`, `NoText` (Core speaks the value), or
  `NotRead` (Core speaks neither).
- `CaretMoved { node_id, caret, selection_changes }`: the caret or selection moved in a node with text. A
  `CaretReport` is the line at the caret, with its `offset` at the caret,
  the `CaretSelection` (`None` when nothing is selected), whose start is
  the caret, in that line. Core takes it in arrival order and gives it
  for each caret tell's read it takes; `selection_changes` is how the
  selection changed from Core's selection baseline, by the rule below. A
  key's own caret event is taken by its watch.
- `TextChanged { node_id }`: an edit control's text changed; Core says
  nothing of it.
- `TerminalSnapshot { node_id, snapshot }`: one full read of a focused
  terminal, the control plane's protocol version 5 event the test harness
  waits on ([verbatim-core](verbatim-core.md), "Core's terminal model"),
  which Core gives as `Effect::Observed` for each read it takes; no
  outpost sends it. A `TerminalSnapshot` is whole by itself: its `text` from the read's start to the document's end, the
  `screen`, the document's `first_row` and the `caret_line`, each a
  `TerminalText`; the flags `from_start`, `shrank`, `at_document_start`
  and `alternate`; `caret_rows_to_end`, `caret_column`, and `above`;
  `rows_above`, for a count read whose start was refused, the rows above
  it (`TerminalScope::Count`, the read Core owes after such a lost read);
  `started_ms` and `ended_ms` on the shared clock (`ended_ms` 0 when not
  known); `waited`; the screen's `colours` when taken, rows of `TerminalColourRun`; and the
  `caret`. A `TerminalText` is text without the spaces that pad its lines
  and each line's padded length as runs (`lengths`): `unpadded` makes one
  and `padded` gives the text back exactly. The screen is sent beside the
  text, read as the provider's first visible range in a call of its own,
  so it is where the user scrolled the view.

### Requests and replies

A text request is a batch of the request list's text operations,
which Core's event queue sends to the node's outpost
(`QueueEffect::Send`); its answer reaches Core as `QueueInput::Answer`
carrying one outcome per step. A terminal's reads, history reads and
command search are batches too. The
operations:

- Selection changes: each `SelectionChange` is `selected` or not, its
  `text` cut to `MAX_SELECTION_TEXT_BYTES` (4 KB), and its full count of
  `characters`. When the old and new selections neither overlap nor
  touch, or either is empty, the old text is unselected then the new
  selected, each whole; otherwise the start side is compared, then the
  end side. A change whose text is empty, its text deleted, is listed
  too, as NVDA lists it. The list's order is where each part lies, not
  the order of speech: Core says every selected part first, then every
  unselected one, as NVDA does. A `SelectionDifference` carries both the
  changes and the whole new selection's text (`new_selection`), so Core
  speaks the change in general terms when the node's text changed since
  the compared selection was read.
- Every other read or move of text is a batch's text operation
  (`verbatim_model_old::batch`): `ReadText` reads units from a point after a
  movement, landing on the unit's start and answering how far it really
  went, a unit the provider lacks refused, never approximated (for
  `Sentence`, a provider with no sentence unit, UI Automation, refuses;
  the offset-based edit controls answer the paragraph, which Core
  splits), several units at once up to `MAX_READ_AHEAD` and
  `MAX_READ_AHEAD_TEXT` for say-all; `ReadRange` the text between two
  points whichever comes first, through the character at the later when
  the points past both are given, cut to `MAX_RANGE_BYTES`; `Select`
  selects, two equal points moving the caret, and a `Caret` after it holds
  the next baseline; `Locate` a point's place on the screen, with its
  offset and the text's length in text measured by character offsets.
- The generic text operations added for a terminal, which Core's
  terminal reader reads and searches one by: `Visible`, the first visible range,
  its ends held, whether it starts at the text's start, and its text
  trimmed; `Move`, a point moved by units from the point itself, its
  start and landing held, refused (`StepRefusal::OutsideText`) for a held
  point past the text's end or one the provider will not compare; a
  whole `ReadText`, units read as one span from the point, up to
  `MAX_WHOLE_UNITS`; `trim` on `ReadText` and `ReadRange`, each line
  without its padding and the padded lengths answered (`padded`), a
  trimmed `ReadRange` read whole with no cut, bounded only by its
  message's frame (Claude, 2026-11-26); a `Caret`'s `reported`, false
  when the provider gave no selection at all and the caret stands in at
  the text's start (Claude, 2026-11-26);
  `FindText`, a needle sought from a point to the text's end or back to
  its start, at most `MAX_FIND_MATCHES` matches over at most
  `MAX_FIND_CALLS` calls, each with its units to the text's end and its
  text (`FoundText`), which Core's reader reads into a `TerminalMatch`
  for each, in rows above the start; and `ReadColours`, the one operation for terminals
  alone, each row's colour runs (`TerminalColourRun`) from a point, for
  the rows of the screen a `Visible` step read, as wide as the line at its top, since the terminals answer
  a stretch whose last cell differs as one colour (Dickson, 2026-11-22).
A batch's text step answers its refusals and failures as its own
outcome (`StepOutcome`). The three `TextFailure`s, `NoText` (no text
interface), `Gone` (the node no longer exists) and `Unanswered` (no
answer in time, or the read failed), say why a node's text could not be
opened, which the outpost and the MSAA text arms turn into a step's
outcome, and are what Core's terminal reader answers for a read or
search whose steps did not all run.

### Inputs from the shell

- A caret key is a `CaretKey`: a `CaretMotion` (character, word, line,
  paragraph, sentence, or page; the line's start or end; top or bottom;
  Backspace and Delete, alone or with Control; Control+A; Enter in a text
  field, `NewLine`; or `Other`, any other key that types no text) and
  whether Shift extends the selection; `CaretMotion::unit` is the unit
  spoken after it. [verbatim-input](verbatim-input.md)'s `caret_bindings`
  maps gestures to these.


## Themes

One model for verbosity, speech, and sounds: a theme says, for every kind
of thing Verbatim can report, whether it is reported and how. The reducer
puts every fact into the utterance as a typed span and consults the theme
only to skip fetching what is off; the presentation stage turns each span
into words, a sound, both, or nothing. The types are in `theme.rs`; files
and settings are [verbatim-config](verbatim-config.md)'s, and presenting
is [verbatim-speech](verbatim-speech.md)'s.

- `Indication`: one entry of the catalogue of everything Verbatim can
  report, with a stable id (`id`, `from_id`) that theme files use, and a
  `category` (`IndicationCategory`: roles, states, properties, text
  formatting, structure, events). `Indication::catalogue()` lists them all
  in display order: every role of `Role::ALL` (`role-link`), the spoken
  states (`state-checked`) and those spoken by their absence
  (`state-not-checked`), the properties (`description`, `shortcut`,
  `position`, `level`, `cell-coordinates`), text formatting
  (`spelling-error`, `grammar-error`, `font-name`, `font-size`, `color`,
  `background-color`, `font-attributes`, `strikethrough`,
  `underline-style`, `bullet-style`, `link`, `capital`), structure
  (`blank`, `skipped-lines`), and events (`app-not-responding`, `start`,
  `exit`, `error`, `browse-mode`, `focus-mode`, `suggestions-opened`,
  `suggestions-closed`, `progress`). A role's or state's id is its variant
  name in kebab case, so variants are never renamed. `of_segment` finds
  the indication a span reports, `None` for content, which is always
  spoken; `of_earcon` finds an event's.
- `Presentation`: `Off`, `Speech`, `Sound`, or `SpeechAndSound`; `speaks`
  and `sounds` read it.
- `IndicationSetting`: `report`, `sound` (a `SoundSource`, a WAV file name
  or a generated `Tone` of a frequency and duration), `gain` in percent
  (`DEFAULT_GAIN` 100, up to `MAX_GAIN` 400), replacement `words`, and a
  `voice` style's name.
- `VoiceStyle`: a named change of relative pitch, rate, and volume; only
  the pitch is applied.
- `Theme`: id, name, author, description, version, overall gain, voice
  styles, and the indications where it differs from the default.
  `builtin_default()` is the built-in default theme, id `default`, each
  indication with `Indication::default_setting`; `setting(indication)`
  falls back to the default for anything not mentioned (no chains);
  `differs` says whether an indication is changed; `problems` finds what
  is wrong without reading files; `reported` gives the details it reports
  (`ReportedDetails`).
- The default theme matches NVDA's defaults: everything spoken as NVDA
  speaks it; sounds where NVDA plays them by default (NVDA's files in the
  top-level `sounds` directory); Verbatim's own cues as tones (an
  application not responding, skipped terminal lines, and progress bars
  rising three octaves from 220 Hz, the pitch `verbatim-speech` computes);
  font name, size, color, background color, font attributes, and
  strikethrough off;
  links in text spoken; the kind of underline and bullet style off; and a
  capital raised in pitch.
- `ThemeProblem` and `is_plain_file_name`: what loading a theme found
  wrong (an unknown indication id, sound alone with no sound, a sound
  missing or unreadable, a sound file name that is not a plain name, an
  unknown voice style, a gain too high); a theme with problems still
  loads.
- `ThemeOptions`: the settings that go with a theme: sound volume (a
  `SoundVolume`, 0 to 100 relative to speech, 100 when read past it),
  sounds during say-all, and speaking indications that play a sound.
  `sound_gain(theme, setting, options)` is the gain a sound plays at: the
  theme's, the indication's and the sound volume together, for speech and
  the Theme page alike.
- `ReportedDetails`: the details the theme reports, each unless its
  indication is off: the node details (a `NodeDetailSet` of description,
  keyboard shortcut, position, level and a cell's row and column) and the
  text details (`TextDetails`). Core keeps it and chooses each request's
  details from it; no reader holds a copy. The property table names the
  setting that switches each property (`PropertyEntry::detail`), so a
  property set names its details (`NodeDetailSet::named_by`) and the
  settings choose a set (`NodeDetailSet::choose`).
