# Classic edit text through window messages: design

This design covers the skeleton item "Classic edit text through window messages" (`docs/roadmap/skeleton.md` 127; Dickson, 2026-12-06 and 2026-12-09). It ports NVDA's `EditTextInfo` for a classic `Edit` control: the caret, the selection as focus speech reads it, the line, and the words and characters a caret key reads. Every choice here is Claude's (2026-12-10) unless marked otherwise. The work is built as its own build, after live focus ([live focus](live-focus.md)) and after the replay over the recordings (`docs/roadmap/skeleton.md` 78).

NVDA is cited at its pinned commit `732d1ce2f`. A path with no prefix is under `nvda/source/`.

## Assessment

- **Which control this is for.** The slice reaches one classic edit: the harness's Windows Forms text box (`crates/mockapp/text_box_form.cs` 33 to 36). NVDA reads it as `Edit`: `WindowsForms10.EDIT.app...` normalizes to `EDIT` and then to `Edit` (`NVDAObjects/window/__init__.py` 25, 351 to 358, 445). Windows 11 Notepad is `RichEditD2DPT` read through UI Automation (`appModules/notepad.py` 60 to 63), and this build does not touch it.
- **What users hear.**
  - Today the rewrite answers every MSAA text step with `NoText` (`crates/verbatim-reader-rules-rewrite/src/execute/text.rs` 29 to 30). So in the text box, a caret key is sent and nothing is said, and the focus speech has no line.
  - After this build, both say what NVDA says (section 5).
- **Review.** The rewrite's Core has no review command yet; review is the product phase's (`docs/roadmap/product.md`, the `review_` rows from 410). Core's jobs use only `Caret`, `ReadText` and the caret wait. So the edit source's `Move` and `Select` are put off to the review commands' build (Claude, 2026-12-10). The roadmap item's "review in a text box reads it" is met by this source, which the review build uses; the words and characters review reads are the units the caret keys already read here (`crates/verbatim-core-rewrite/src/features/editable_text.rs` 55 and 63).
- **No protocol change.** The build needs no new batch step and no new kind of request, reply or queue hook (section 3.5). Nothing waits for Dickson but the differences in section 12, pending in the parity ledger; the caret pass's read is decided by a measurement (section 13).
- **Where the new work is.** It is below the steps:
  - an edit control's text source in the reader's logic crate;
  - three calls added to the reader's `Platform` and seven messages added to its integer allow-list, each split into a raw half and a parse as the recording design asks;
  - two arena variants, an edit point and an edit's held selection.
- **Cost.** A Down Arrow that moves costs 18 sends and 2 `accState` reads in 2 requests, against NVDA's 9 and 1. One that does not move, on the last line, costs about 112 sends and 14 `accState` reads against NVDA's about 21 and 1, because each pass of the ported caret wait reads the caret's line (section 4).
- **Size.** About 650 production lines against about 540 of NVDA's for the behaviour, about 1.2 times (section 10).

## 1. Rulings and plans this design follows

- **The roadmap item** (Dickson, 2026-12-06 and 2026-12-09). Formatting and rich edit stay in the product phase.
- **The text interface** (`docs/design/rewrite/text-interface.md`):
  - one source per object, chosen by the reader;
  - the operations table and its steps;
  - the endpoint model `TextPos { anchor, offset }`;
  - "Backends": "skeleton for an Edit control's caret, selection and line".
- **Live focus** ([live focus](live-focus.md), section 6.8 and the facts table's "A caret key's starting read and baseline"; [jobs and pump](jobs-and-pump.md), "The caret wait, ported", steps 5 and 6, and decision 11). The caret job runs `_hasCaretMoved` in Core. Each pass is one request: a `Caret` read, a `ComparePoints` against the baseline the outpost holds from the starting read, and, for keys other than Backspace and Delete, a read of the caret's line, the kept neighbouring-character evidence (Dickson, 2026-12-09). A round trip per pass is approved (Dickson, 2026-12-09).
- **Failed calls** (`docs/design/failed-calls.md`, section 3).
  - A call's failure is `AppFailure { TimedOut, Unreadable, Code(FailureCode) }`, made only by `AppFailure::of_code`.
  - Inside the reader, `CallError { Gone, Failed(AppFailure), Refused, Defect }`. `Refused` never crosses the pipe: `CallError::sendable` turns it into `Abandoned`, and the worker's run ends as `Unanswered::Abandoned`.
  - On the wire, `NoAnswer { Gone, Failed(AppFailure), Defect }`, and the step's `Failure { Call(AppFailure), PastDue, NoUnit, Defect }`.
  - A failed window message is `verbatim_ia2::Unanswered::Failed(HRESULT)`, the thread's last error read just after `SendMessageTimeoutW` fails and before `IsWindow`; the platform's arm gives `Failed(AppFailure::of_code(code))`, and `Gone` is decided by `IsWindow`.
- **The recording design** (`docs/design/recording.md`, 167 to 176 and 308). Each `Platform` method is split into a raw half, whose answer is recorded, and a shared parse. The replay platform answers the raw half.
- **Time limits** (`books/dev/src/reference/crates/verbatim-model.md`, "Time limits"; `crates/verbatim-ia2/src/window.rs` 1 to 13 and 62 to 125):
  - a window message is sent with no time limit of its own (`NO_TIME_LIMIT`, `SMTO_BLOCK | SMTO_ERRORONEXIT`);
  - it is counted by the call gate, which refuses it on an abandoned worker;
  - `HANDLING_DEADLINE` (11 s) bounds the request;
  - Core judges a hang.
- **The AsOf item** (`docs/roadmap/skeleton.md` 76) and **the porting guide's reshape rule** (`docs/porting/map.md` 64; `docs/porting/dont-translate.md` 3). Section 9 checks the design against both.
- **CLAUDE.md**:
  - no fallback that could only be a logic bug;
  - a miss parsed at the boundary into a type that names it;
  - GPL logic crates depend on no Windows crate;
  - port behaviour, not mechanism;
  - an exact port may cross to the outpost per retry ("Per-retry crossing is fine").

## 2. NVDA's behaviour

### 2.1 Which objects use `EditTextInfo`

- `Edit` is in `badUIAWindowClassNames` (`UIAHandler/__init__.py` 109 to 132, checked at 1234), so its window is read through MSAA.
- The window-level class choice runs only for the client object (`OBJID_CLIENT`, child 0) and only when the object is not IAccessible2 (`NVDAObjects/IAccessible/__init__.py` 760 to 767).
- The normalized class `Edit` gives `edit.Edit` (`NVDAObjects/window/__init__.py` 128 to 129). `Edit` (`edit.py` 1037) has `editAPIVersion = 0` (1038), and its `TextInfo` is `EditTextInfo` (1041 to 1045).
- The rewrite already makes this class choice in Core (`crates/verbatim-core-rewrite/src/features/behaviours.rs` 260 to 281).

### 2.2 What `EditTextInfo` sends for version 0

Every send goes through `watchdog.cancellableSendMessage` (`watchdog.py` 429 to 445), which uses `SendMessageTimeoutW` with `SMTO_ABORTIFHUNG` (`nvdaHelper/local/nvdaHelperLocal.cpp` 61 to 114). Its result is a `DWORD_PTR`, which starts at 0 and is returned whether or not the send succeeded: a failed or timed-out send reads as 0, and a -1 answer reads as the largest unsigned value (`watchdog.py` 435 to 445).

Offsets are UTF-16 code units (`textInfos/offsets.py` 273 to 274). A version 0 control uses no memory in the target process. The two pointers NVDA passes point into its own process, and Windows marshals them, since "the system only does marshalling for system messages (those in the range 0 to (WM_USER-1))" (Microsoft, SendMessage, Remarks):

- `EM_GETSEL`'s two `DWORD`s (`edit.py` 424 to 432);
- `WM_GETTEXT`'s buffer (`NVDAObjects/window/__init__.py` 234 to 238).

NVDA caches an object's properties for one pass of its core loop (`NVDAObjects/__init__.py` 235, `cachePropertiesByDefault`; `core.py` 1035, `invalidateCaches`). So `windowText`, the whole text, and `states` are read at most once per pass, however many offsets a script or a speech function asks for. The offsets functions themselves are not cached: each `_getStoryLength` sends `WM_GETTEXTLENGTH`.

| Operation | NVDA function | Messages |
|---|---|---|
| Caret and selection | `_getSelectionOffsets` (`edit.py` 400 to 432); `_getCaretOffset` is its start (463 to 464) | `EM_GETSEL` with two `DWORD` pointers, which carry the full 32-bit offsets; its 16-bit return value is not used |
| Set the caret or selection | `_setSelectionOffsets` (434 to 461) | `EM_SETSEL(start, end)`, then `EM_SCROLLCARET` |
| Length | `_getStoryLength` (474 to 511) | `WM_GETTEXTLENGTH` |
| Text of any range | `_getTextRange` (516 to 585) falls back for version 0 to `OffsetsTextInfo._getTextRange` (`textInfos/offsets.py` 400 to 419) over `_getStoryText` (`edit.py` 469 to 472), sliced with offsets clamped to the text (`textUtils/__init__.py` 204 to 205) | `windowText`: `WM_GETTEXTLENGTH`, then `WM_GETTEXT` of the whole text, once per core pass. A protected object reads as `*` times `_getStoryLength`, which sends only `WM_GETTEXTLENGTH` (470 to 471). |
| Line | `_getLineOffsets` (623 to 644) | the line rule below |
| Paragraph | `_getParagraphOffsets` (646 to 647) | the line's |
| Word | `_getWordOffsets` (587 to 614) | A lone `\r` or `\n` is a word of its own (610 to 612, a text read). Otherwise `OffsetsTextInfo._getWordOffsets` (`textInfos/offsets.py` 502 to 532): the line rule, the line's text, and Uniscribe's word stops over the line, with NUL and no-break space read as spaces. When Uniscribe fails, it falls back to `findStartOfWord` and `findEndOfWord`. |
| Character | `OffsetsTextInfo._getCharacterOffsets` (480 to 500), with Uniscribe forced (`edit.py` 166 to 172) | the line rule, the line's text, and Uniscribe's character stops |
| Document | `_getUnitOffsets`, `UNIT_STORY` (`textInfos/offsets.py` 689 to 690) | `WM_GETTEXTLENGTH` |

**The line rule** (`edit.py` 623 to 644):

1. `line = EM_LINEFROMCHAR(offset)`; `start = EM_LINEINDEX(line)`; `end = start + EM_LINELENGTH(offset)`. `EM_LINELENGTH` takes a character offset, not a line number.
2. If `start`, `end` and `line` are all 0 or less, `EM_GETLINECOUNT` (`_getLineCount`, 513 to 514) is 0 or less and the length is positive, the line is found from the whole text instead (628 to 636; `textInfos/offsets.py` 89 to 140, 537 to 553).
3. If `end <= offset`, `end` becomes `offset + 1` (637 to 639).
4. Then, `while EM_LINEFROMCHAR(end) == line and end < WM_GETTEXTLENGTH: end += 1` (640 to 643). The length is read once, before the loop. `EM_LINEFROMCHAR` is evaluated before the length test, so the last line costs one walking send and a line ending in `\r\n` costs three: the `\r`, the `\n`, and the next line's start.

So a line costs 5 sends on the last line and 7 on a line ending in `\r\n`.

**The operations over offsets** (`OffsetsTextInfo`, `textInfos/offsets.py`):

- Construction (622 to 660): `POSITION_CARET` is the caret offset, collapsed; `POSITION_SELECTION` is the selection's offsets; `POSITION_FIRST` is 0, read with no message.
- `expand` (714 to 722) is `_getUnitOffsets` (665 to 694).
- `move` (825 to 891) walks from unit to unit; its upper limit is the length plus 1 (803 to 815).
- `compareEndPoints`, `collapse`, `copy` and `isCollapsed` are offset arithmetic with no message (702 to 760). `bookmark` is `Offsets(start, end)` (919 to 920).
- `getTextWithFields` (762 to 786): `detectFormattingAfterCursorMaybeSlow` is true (209) and `detectFormatAfterCursor` is off by default, so it makes one format field and reads `self.text`. For version 0, `EditTextInfo._getFormatFieldAndOffsets` defers to the base (`edit.py` 321 to 329), which adds only the line number, and only when `reportLineNumber` is on (`textInfos/offsets.py` 421 to 434).

### 2.3 The sequences the slice runs

- **Focus speech** (`speech/speech.py` 905 to 921) reads `POSITION_SELECTION`. If the selection is not empty it speaks the selected text. Otherwise it expands to the line, asks `_isTextEmpty` for the placeholder (`_getPlaceholderSpeechIfTextEmpty`, 834 to 848; `NVDAObjects/__init__.py` 1465 to 1471, a `move` of one character from `POSITION_FIRST`), and speaks the line with reason `CARET`.
- **A caret key** (`editableText.py` 267 for lines, with the word and character scripts beside it; 181 to 192, 70 to 163, 165 to 179). It reads the caret, sends the key, and polls the caret's bookmark. A `caret` or `textChange` event within 60 ms counts as evidence, since `caretMovementDetectionUsesEvents` defaults to true (195 to 207). It then expands to the key's unit and speaks it.

## 3. The design

### 3.1 The source: which object it answers

The reader answers an MSAA node's text with the edit source when the node meets two conditions:

- it is its window's client object (`OBJID_CLIENT`, child 0); and
- its window's class, normalized by `verbatim_model::class::normalize` (NVDA's `normalizeWindowClassName` and `windowClassMap`), is `Edit`.

Any other MSAA node keeps today's answer, `StepRefusal::NoText`. That includes the rich edit classes `RichEdit`, `RichEdit20`, `REComboBox20W` and `RICHEDIT50W`, which are product phase work.

The class is the one the node holds as `Still::Class` (`crates/verbatim-reader-rules-rewrite/src/arena.rs` 84 to 100), read when the node was minted. A window's class never changes during the window's life, and the node's window check already guards a handle that has been reused. So the choice adds no call, and the source is chosen once per step from the node, as `text_of` chooses it today (`execute/text.rs` 23 to 31).

**The IAccessible2 condition** (`NVDAObjects/IAccessible/__init__.py` 763). NVDA applies the window classes only to an object that is not IAccessible2. The rewrite does not read IAccessible2 yet, so every MSAA object counts as not IAccessible2 (`behaviours.rs` 264 to 266). That TODO stays.

### 3.2 The source: what each operation sends

The source lives in a new module, edit.rs in `verbatim-reader-rules-rewrite` (GPL logic tier, no Windows crate). It is written line for line against NVDA's functions, each with its NVDA lines cited in its doc comment. The step code in `execute/text.rs` matches on the source, `Source::Uia(Text)` or `Source::Edit(EditText)`, with one arm per step for each. The two sources share the arithmetic on chunks and points (`text.rs` `small` and `range_text`). An edit control's steps always run by calls and are never put in a remote program, since window messages are not UI Automation operations.

Every slice of the text clamps its offsets to the text, as NVDA's `WideStringOffsetConverter` clamps them (`textUtils/__init__.py` 204 to 205), so an offset past the text gives a shorter or empty slice, never a failure.

| Step | What the edit source does | Sends |
|---|---|---|
| `Caret` | `_getSelectionOffsets`. The caret is the selection's start. The answer's `held` names the selection pair held as the next baseline (section 3.3). Its `offsets` stays `None` until the `NVDAObject.event_caret` row's check is built (section 8); Core holds only the reference. Its `char_offset`, asked by no step this build makes, is the caret's UTF-16 offset, the text interface's rule for an offset source. | `EM_GETSEL` |
| `ReadText` of a line or paragraph | the line rule, exactly as NVDA writes it (section 2.2), then the text | 5 or 7 for the line, plus the text: `WM_GETTEXTLENGTH` and `WM_GETTEXT`, or `WM_GETTEXTLENGTH` alone when protected; one more, `EM_GETLINECOUNT`, when the line's start, end and number are all 0, which happens only for an empty first line |
| `ReadText` of a word or character | the line rule, the text, then Uniscribe's stops over the line as `Platform::breaks`, with NVDA's fallbacks; a lone `\r` or `\n` is a word | as a line |
| `ReadText` of the document | 0 to the length | `WM_GETTEXTLENGTH`, then the text |
| `ReadText` of a sentence or page | refused `StepRefusal::Unsupported`. NVDA's sentence (`textInfos/offsets.py` 555 onward) is the product phase's; NVDA's offsets have no page unit (`_getUnitOffsets` 665 to 694). | none |
| `ReadRange` | `_getTextRange` | the text |
| `ComparePoints` | the two points' offsets compared, including a point against the held selection (section 3.3) | none |
| `Move`, `Select` | refused `Unsupported`, put off to the review commands' build, the first job that asks them | none |
| `Locate`, `Visible`, `FindText`, `ReadColours`, `MoveBySentence`, `CompareSelection` | refused `Unsupported`; the product phase's | none |
| The focus read's `TextSummary` (`values.rs` 744 to 745) | `summary` as the UI Automation source answers it (`text.rs` 359 onward), over the edit source | `EM_GETSEL`, then a line's sends and the text, or the text alone when there is a selection |

Every step that reads text also reads the object's states once, as below.

**Protected text.** NVDA's `_getStoryText` reads `*` times `_getStoryLength` when the object has `State.PROTECTED`, read from MSAA's states (`edit.py` 469 to 472). The source reads the states with the existing `Platform::field(object, Field::State)` (`platform.rs` 365) and the focus read's parse, `states_of_msaa` (`values.rs` 949), once per step that reads text. When the set holds `State::Protected`, the text is stars of the length, and `WM_GETTEXT` is never sent. A state answer that is not a number fails the step `Failure::Call(AppFailure::Unreadable)`.

**The text is read once per step.** NVDA reads `windowText` once per core pass, by its property cache. The step reads it once, at the first point NVDA's code reads it, and every later slice in the step uses that read. This is the same read count for a step that stands for one NVDA script or speech call; across the caret wait's passes, each pass reads again, as NVDA's polls read only the caret.

### 3.3 Anchors: an edit point and an edit's held selection

The worker's arena (`arena.rs` 159 to 171) gains two variants:

- `Held::EditPoint { at: u32, text: String }`: the UTF-16 offset where a chunk starts, and that chunk's text, as `Held::Point { at, text }` holds a UI Automation range and its text.
- `Held::EditSelection(EditSelection)`: the selection pair a `Caret` read, as the model's existing `EditSelection { start: u32, end: u32 }` (`crates/verbatim-model/src/text.rs` 707 to 715). It is what `CaretAt.held: IdRef<Baseline>` names (`crates/verbatim-model/src/peer/batch.rs` 724) for an edit, as `Held::Selection(P::Range)` is for UI Automation (`execute/text.rs` 373).

Core's `TextPos { anchor, offset }` is unchanged: an anchor, and a byte offset into the anchor's chunk. The reader resolves a point by adding the UTF-16 length of the chunk's text before that byte offset to `at`.

**The baseline's comparison.** Wherever a step takes the baseline, today the caret wait's `Held::Selection(start)` (`execute/look.rs` 26) and after live focus each pass's `ComparePoints` against the held baseline ([jobs and pump](jobs-and-pump.md) 462 and 492; [live focus](live-focus.md), the facts table's caret key row), the edit source matches `Held::EditSelection` and compares integers: the caret, the pass's selection start, against the baseline's start, and the selection's far end against the baseline's end, for the kept selection evidence. No send is made.

Options weighed for points:

- **One anchor for each read, holding its absolute offset (chosen).**
  - Comparisons: two positions on one anchor are compared in Core with no step; any other two by a `ComparePoints` step in the same request, answered by comparing two integers in the reader with no window message.
  - One copy of each offset: the reader holds the absolute offset, Core holds only the reference and its own byte offset. That is the text interface's model for every source.
  - Staleness: an absolute offset goes stale after an edit above it, and NVDA's `Offsets` bookmark does the same (`textInfos/offsets.py` 919 to 920).
- **Absolute UTF-16 offsets in Core (rejected).** Core would need each chunk's UTF-16 length to locate a byte offset, a second representation of the reader's offsets, and a second endpoint type beside `TextPos` for one source.
- **One anchor for each node's text (rejected).** Core would have to hold UTF-16 offsets across the whole text, which it has not read.

### 3.4 The `Platform` calls

The calls added to `crates/verbatim-reader-rules-rewrite/src/platform.rs` replace its TODO at 223 to 225 for the window messages with buffers and Uniscribe. Each is split into a raw half and a parse, as the recording design requires: the raw answer is what is recorded, and the parse is shared by the Windows platform and the replay platform.

| Call | Raw half (Windows, in `crates/verbatim-ia2/src/window.rs`) | Parsed answer |
|---|---|---|
| `message(window, IntegerMessage, w, l)`, existing, with `IntegerMessage` gaining `EM_LINEFROMCHAR`, `EM_LINEINDEX`, `EM_LINELENGTH`, `EM_GETLINECOUNT` and `WM_GETTEXTLENGTH` | `send_message` with integers (window.rs 116 to 126) | the `LRESULT`, read by each caller as below |
| `edit_selection(window)` | `EM_GETSEL` with two `DWORD`s of the worker's stack, which Windows marshals | `EditSelection` |
| `window_text(window, length)` | `WM_GETTEXT` into a buffer of `length + 2` UTF-16 units, as NVDA sizes it | the units up to the count answered, at most `length + 1` |
| `breaks(text, unit, at)` | Uniscribe's `ScriptBreak` over the line, as today's `crates/verbatim-ia2/src/uniscribe.rs`; it makes no call into the application | `Option<(u32, u32)>`, where `None` is NVDA's failed segmentation, which takes its fallback |

The states are read with the existing `field` call (section 3.2). `EM_SETSEL` and `EM_SCROLLCARET` join the allow-list with `Select`, in the review commands' build.

How each answer is parsed, once, at the boundary:

- **`EM_LINEFROMCHAR` and `EM_GETLINECOUNT`.** The low 32 bits of the answer, read as signed (old `int_answer`, `crates/verbatim-ia2/src/edit.rs` 490 to 500). A negative line fails the step `Failure::NoUnit`.
- **`EM_LINEINDEX`.** The answer parses into `LineStart { At(u32), NoSuchLine }`, where -1 is `NoSuchLine`. In the line rule, `NoSuchLine` fails the step `Failure::NoUnit`; this is a difference, listed in section 12.
- **`EM_LINELENGTH` and `WM_GETTEXTLENGTH`.** The answer must fit a `u32`. One that does not is the application's answer the reader cannot use, so the step fails `Failure::Call(AppFailure::Unreadable)`. There is no `unwrap_or(0)`.
- **Uniscribe.** `breaks` is recorded like any other call, so replay does not depend on the host's Uniscribe.

### 3.5 Mapping NVDA's calls to steps

| NVDA | Step | New step? |
|---|---|---|
| `makeTextInfo(POSITION_CARET)`, `POSITION_SELECTION` | `Caret` | no |
| `expand(unit)` | `ReadText`, one unit | no |
| `compareEndPoints`, the bookmark compare in `_hasCaretMoved` | none, or `ComparePoints` | no |
| `.text`, `getTextWithFields` with no formatting | a cut of a chunk, or `ReadRange` | no |
| `_isTextEmpty`'s one-character move from the start | answered from the text the focus read holds | no |
| `move`, `updateCaret` | `Move`, `Select`: the review commands' build | not in this build |
| `pointAtStart`, `updateSelection`, the selection's detection, `EM_CHARFROMPOS` | product or later phases | not in this build |

### 3.6 Sends, failures and time

- **Where sends run.** Every send is made on the outpost worker's thread, through the call gate:
  - `count(CallKind::WindowMessage)` refuses a send on an abandoned worker as `Unanswered::Abandoned` (window.rs 99), and the worker's run ends with no answer, as every refused call ends it (`failed-calls.md` section 3).
  - There is no time limit per send. `HANDLING_DEADLINE` bounds the request, Core judges a hung window, and a foreground stop abandons the worker (`crates/verbatim-reader-rules-rewrite/src/crew.rs` 199 to 245).
  - The send returns only once it is answered, or once the window's thread has ended. So `EM_GETSEL`'s two `DWORD`s and `WM_GETTEXT`'s buffer, which are in the worker's own memory, outlive the send (window.rs 62 to 71).
- **Failures.** A failed send is never read as NVDA's 0. It becomes:
  - `CallError::Gone`, from `Unanswered::Gone`, when `IsWindow` is false;
  - `CallError::Failed(AppFailure::of_code(code))`, from `Unanswered::Failed(code)`, the last error read as an `HRESULT` just after `SendMessageTimeoutW` fails and before `IsWindow` (`failed-calls.md` section 3, "The one decode");
  - `CallError::Refused`, from `Unanswered::Abandoned`.

  The step answers `NotThere` for gone and `Failed(Failure::Call(failure))` for a failure; a refusal sends nothing and ends the worker's run. Within one step, the first failed send fails the step, and no later send is made.
- **An NVDA behaviour not kept.** NVDA's `SMTO_ABORTIFHUNG` and its watchdog give up on a hung window. Verbatim waits under its own deadlines, as it does for every window message today. The difference in what users hear on a hung window is the time-limits ruling's, not this design's.

### 3.7 Recording and replay

The live raw halves write the line the old capture writes for a message with a buffer (`crates/verbatim-capture/src/desktop.rs` 148 to 170): the window, message, `wparam`, `lparam`, the answer, and the buffer's bytes, `EM_GETSEL`'s two little-endian `u32`s and `WM_GETTEXT`'s UTF-16 units up to the count copied and its terminator. The world reads that line by its key (`crates/verbatim-world/src/reads.rs` 1094 to 1115) and answers `MessageAnswer { answer, buffer }`, so no format changes.

- The rewrite's world platform passes `None` as the sent buffer and drops the answer's buffer today (`crates/verbatim-reader-rules-rewrite/src/world.rs` 580 to 583). `edit_selection` and `window_text` read the same `server.message` and parse its `buffer`, the selection from its 8 bytes and the text from its units; a missing or short buffer is a replay miss, not a default.
- The world's stale rule stays as it is: an `EM_GETSEL` read after its window's text-selection event is stale from that event on, since the control can close before its moved selection is read again (reads.rs 1106 to 1110; test `crates/verbatim-world/tests/rules.rs` 385 to 410). A caret pass after such an event is a miss in replay, as it is for the old capture.
- The replay platform answers in exact mode, and a step that sends a message the recording lacks is a miss.

## 4. Costs

Counts are from NVDA's source and this design. A request is one crossing between Core and the outpost. A send is one window message into the text box's GUI thread; `accState` reads are counted apart. The `switching_windows` text box holds "First", `\r\n`, and a second line (section 6.2, "Line ends"); NVDA's object cache is counted as in section 2.2.

| Sequence | Verbatim | NVDA |
|---|---|---|
| The text box's focus speech | inside the focus read's one request: `EM_GETSEL` (1), the first line (7), the text (2): 10 sends and 1 `accState`. The placeholder test is answered from the text the read holds. | `EM_GETSEL` (1); the line (7); `_isTextEmpty`'s move: `WM_GETTEXTLENGTH` (1), the line (7), `windowText` (2); the line's speech from the cached text (0): 18 sends and 1 `accState` |
| Down Arrow from "First" to the last line, moved at the first pass | the starting request: `Caret` (1), the caret's line and text (9), 1 `accState`. The first pass: `Caret` (1), `ComparePoints` (0), the caret's line and text (7), 1 `accState`; it carries the line, so no further request. 18 sends and 2 `accState` in 2 requests. | before the key 1; one poll 1; the line 5 and the text 2: 9 sends and 1 `accState` |
| Down Arrow on the last line, which does not move (the worst case) | the starting request: 8 sends and 1 `accState`. About 13 passes to the 100 ms bound ([jobs and pump](jobs-and-pump.md), "Costs against exactness"), each 8 sends and 1 `accState`: about 112 sends and 14 `accState` in 14 requests | before the key 1; about 13 polls, 13; the line 5 and the text 2: about 21 sends and 1 `accState` |
| Control+Right Arrow or Right Arrow, moved at the first pass | as Down Arrow, the pass's read being the word or character with its line: 18 sends in 2 requests | 9 sends |

- **What the per-pass line read buys.** It is the kept neighbouring-character evidence (Dickson, 2026-12-09): a key that changes only the characters beside the caret is said at the change, not at the bound; and when the caret moves, the pass already holds the line, saving the request that would read it.
- **A cheaper read for the edit.** The characters beside the caret are in the whole text, which `WM_GETTEXTLENGTH` and `WM_GETTEXT` give in 2 sends with no line rule; the selection is in `EM_GETSEL`. A pass of `EM_GETSEL` and the text would cost 3 sends, the worst case about 8 + 13 × 3 + 7, about 54, and the move's line would be read once at the end in a third request. That departs from jobs-and-pump's rule that each pass reads the caret's line ([jobs and pump](jobs-and-pump.md) 537 and 822), so this design keeps the rule until the measurement decides (section 13).
- **Measurement.** The build measures, with `cargo xtask trace scenario` at most 20 runs each, beside the old app's `measure_keys_text_box`: a Down Arrow's press to first speech in the text box over `switching_windows`; and the worst case, a Down Arrow on the text box's last line, its sends, `accState` reads, requests, wakes and processor time to the bound. The figures go in their tests, which `books/dev/src/reference/performance.md` names. No mechanism is added for speed, so no figure gates the design.

## 5. Speech, by sequence

Each row is derived from NVDA's source as section 2 cites it. Live NVDA's reference run of `switching_windows` (`docs/roadmap/skeleton.md` 78) checks its rows; the word and character rows are checked by the unit tests' scripted answers, taken from the matrix.

| Sequence | NVDA | Verbatim before | Verbatim after |
|---|---|---|---|
| `switching_windows`: the text box takes the focus | its title, then "Text edit multi line" (role `EDITABLETEXT`, state `MULTILINE` from `ES_MULTILINE`, `edit.py` 1027 to 1034), then the caret's line, "First" (`speech.py` 913 to 921) | the title and "Text edit multi line", with no line | as NVDA |
| `switching_windows`: Down Arrow in the text box, then the box closes | the second line, "This line goes on for long enough to be playing when another window comes forward", cut when File Explorer comes forward | nothing: the caret read is refused `NoText`, and the key is sent as the job ends (`crates/verbatim-core-rewrite/src/features/editable_text.rs`, "A caret that cannot be read") | as NVDA |
| Control+Right Arrow in "alpha beta" at its start (unit test) | "beta", the word Uniscribe gives at the new caret | nothing | as NVDA |
| Right Arrow in "alpha beta" at its start (unit test) | "l", the character at the new caret | nothing | as NVDA |

## 6. Tests

These follow the rewrite's three kinds of test (`docs/design/rewrite/design.md`, "Three kinds of test"). Each is shown failing once with its rule broken, as named.

### 6.1 Unit tests (`crates/verbatim-reader-rules-rewrite`, over the scripted platform)

Each scripted answer is taken from an API matrix test's answers on the real text box, or, where marked, from the case NVDA's code states.

- **The line rule.**
  - A middle line ending in `\r\n` includes its break, with three walking sends. Shown failing with the walk removed.
  - The last line ends at the text's length after one walking send. Shown failing with the length test made first.
  - `EM_LINELENGTH` short of the offset widens the end to `offset + 1`. NVDA's comment states the case (`edit.py` 637 to 639). Shown failing with the widening removed.
  - Line info that is invalid falls back to the whole text. NVDA's case (628 to 636). Shown failing with the fallback removed.
  - `EM_LINEINDEX` answering -1 fails the step `NoUnit`. Shown failing with -1 read as an offset.
  - A length past a `u32` fails the step `Call(Unreadable)`.
- **Words and characters**, as the caret keys read them through `caret_job` (`editable_text.rs` 55 and 63):
  - Uniscribe's stops are used over the line.
  - A lone `\r` or `\n` is a word.
  - NUL and no-break space read as spaces.
  - A failed segmentation takes NVDA's fallback.
  - A word at the text's end is empty.

  These carry the cases of today's `a_plain_edit_word_is_uniscribes`, `a_plain_edit_word_is_its_characters_and_the_white_space_after` and `runs_of_one_mark_are_words` over the new source.
- **Slices.** An offset past the text gives a clamped slice. Shown failing with an unclamped slice.
- **Points and the baseline.**
  - A byte offset in a chunk resolves to the right UTF-16 offset across a surrogate pair. Shown failing with bytes counted as units.
  - `ComparePoints` of two edit points answers their order with no send.
  - A `Caret` read holds `Held::EditSelection`, and a later comparison against it answers the caret's and the far end's change with no send. Shown failing with the far end not compared.
- **Protected text.** A protected object's text reads as stars of `WM_GETTEXTLENGTH`, and `WM_GETTEXT` is not sent. Shown failing with the text read first.
- **Failures.**
  - A gone window answers `NotThere`.
  - A failed send answers `Failed(Call(AppFailure::Code(code)))` with the code the send's last error gave.
  - A refused send answers nothing and ends the worker's run.
  - No send is made after the first failure in a step.
  - Each is shown failing with the failure read as 0.
- **Source choice.** Only an `Edit` window's client object is answered by the edit source; the rich edit classes and other objects stay `NoText`. `Move` and `Select` on the edit source are refused `Unsupported`.

### 6.2 The real-API matrix (`crates/verbatim-api-matrix`)

These rows of `crates/verbatim-model/matrix.txt` change:

- In the messages column, `Caret`, `ReadText` and `ReadRange` become `supported messages::step_*`; `Move` and `Select` stay unsupported until the review commands' build.
- `ComparePoints` becomes "not applicable, compared from offsets the reader holds, no call".
- `read TextSummary` in the msaa column becomes `supported msaa::read_text_summary`.

The tests run against mockapp's edit control (`crates/mockapp/src/edit.rs`) and against the real text box (`text_box_form.exe`):

- **Steps.** `value`, `gone`, and `hang`. The hang uses mockapp's `hold-message EM_GETSEL` (`crates/mockapp/src/held_message.rs`), ending in the request's timeout outcome.
- **Single-message tests on the real text box**, one each:
  - `EM_LINEFROMCHAR` at the `\r` and at the `\n` of a line break;
  - `EM_LINEINDEX` past the last line answering -1;
  - `EM_LINELENGTH` taking an offset;
  - `EM_GETSEL`'s `DWORD`s past 65,535;
  - `WM_GETTEXT` of a text that grew after its length was read.
- **Line ends.** The text box given "First\nThis" with a bare LF: `EM_GETLINECOUNT` and `EM_LINEFROMCHAR` at the LF and after it. The classic edit control breaks lines only at `\r\n`, which this row pins for the Windows Forms box. The scenario does not depend on it: `long-line.txt` is stored with LF (`.gitattributes`, `eol=lf`), and the text box fixture turns each LF into `\r\n` before the box reads the file (`crates/verbatim-e2e/src/scenario_file.rs` 136), as the old suite writes `\r\n` (`crates/verbatim-e2e/src/scenarios/caret_keys.rs` 60). So the box holds "First\r\nThis line…", has two lines, and Down Arrow says the second.

These are the facts the unit tests' scripted answers rest on. Every test ends with its arena empty.

### 6.3 Replay and end to end

- **Recording.** `switching_windows` is recorded by a live run beside live NVDA's reference run, and replayed (`cargo xtask scenario replay switching_windows`). Its snapshot is the speech in section 5.
- **Measurement.** The live runs are the measurements in section 4.
- **The old suite.** The old end-to-end scenarios on the text box (section 11) stay on the old app until the deletion build. `review_word` waits for the review commands' build.

## 7. The REVIEW.md tables

### 7.1 Facts added or changed

| Fact | Process | Owner | Writers | Readers |
|---|---|---|---|---|
| An edit point's absolute offset and its chunk's text, `Held::EditPoint` | the outpost | the worker's arena | the step that answers a read | later steps that name the anchor; the reader's `ComparePoints` |
| An edit's selection pair as a caret key's baseline, `Held::EditSelection` | the outpost | the worker's arena, under the caret job's requests | the starting read's `Caret` | each pass's comparison against the baseline |
| Which source answers a node | the outpost | none: derived per step from the node's `Still::Class` | none | the step's `text_of` |
| The focus read's `TextSummary` for an `Edit` client object | the outpost, then Core | the focus read's answer | the read | the focus job, as a value used within one step |

No record of Core's changes: Core holds only the baseline's reference, as it does for UI Automation.

### 7.2 Decisions made outside Core's running job

| Decision | Process | Facts it depends on | Seen in order |
|---|---|---|---|
| Which source answers a step | the outpost's worker | the node's window class, fixed for the window's life | yes, from the node it holds |
| The order of two edit points, or a point against the baseline | the outpost's worker | the offsets in its arena | yes, its own |
| Resolving a point to an offset | the outpost's worker | the anchor's offset and text, and Core's byte offset carried in the step | yes |

None of these judges a fact Core owns.

### 7.3 Mechanisms added for speed

None. Reading the text once per step is the step's one answer, as NVDA's property cache reads it once per pass.

### 7.4 States

| Type | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `EditSelection { start, end }`, in `Held::EditSelection` and as `edit_selection`'s answer | `end < start` | The application answers it. NVDA uses the pair as it comes, and so does the source: the caret is `start`. |
| `Held::EditPoint { at, text }` | `at` past the text's current length, after an edit | The application's text changes under it. NVDA's offsets do the same, and slices clamp as NVDA's do. |
| `LineStart { At(u32), NoSuchLine }` | none | The -1 answer is a variant. |

### 7.5 Order

| Rule | What keeps it |
|---|---|
| The line rule's length is read once, before the walk | one function's sequence, as NVDA's |
| The states before the text, so a protected text never sends `WM_GETTEXT` | one function's sequence, as NVDA's `_getStoryText` |
| No send after a step's first failure | `?` on each send's parsed result |
| An edit point or held selection is resolved only by the worker that minted it | the arena is the worker's (`arena.rs` 199 to 206) |

### 7.6 Threads

| Resource | May use | May block on | Drops |
|---|---|---|---|
| A window message send | the outpost worker's thread, which holds `MayBlock` | the same thread | not applicable |
| `EM_GETSEL`'s two `DWORD`s and `WM_GETTEXT`'s buffer | the sending thread, on its stack or heap | the send | the sending thread, after the send returns |
| `accState` on the edit's object | the worker's thread, as every MSAA read | the same | the worker's thread, as today |
| Uniscribe's break | the worker's thread | no application | not applicable |

### 7.7 Lifetimes

| Resource | Owner | Until |
|---|---|---|
| `Held::EditPoint` | the worker's arena | released by held views, as every anchor (text-interface.md, "How a job holds anchors") |
| `Held::EditSelection` | the worker's arena, under the caret job's requests | the job's end, a cancel, or the outpost's generation's end, as every caret baseline ([live focus](live-focus.md), the lifetimes table's caret key row) |
| The send's buffers | the call that sends | the send returns, which with `NO_TIME_LIMIT` and `SMTO_ERRORONEXIT` is after the application has answered or its thread has ended |

### 7.8 Failures

| Failure | Becomes |
|---|---|
| The window is gone (`IsWindow` false after the send fails) | `CallError::Gone`, and the step answers `NotThere` |
| The send fails on a live window | `Unanswered::Failed(code)`, then `CallError::Failed(AppFailure::of_code(code))`, and the step answers `Failure::Call(failure)` |
| An abandoned worker's send | `Unanswered::Abandoned`, then `CallError::Refused`: no answer, and the worker's run ends |
| A hung window | no failure: the request's deadline, then Core's give-up (`GaveUp`) |
| `EM_LINEINDEX` answers -1, or `EM_LINEFROMCHAR` answers a negative line | `Failure::NoUnit` |
| `EM_LINELENGTH` or `WM_GETTEXTLENGTH` past a `u32` | `Failure::Call(AppFailure::Unreadable)` |
| Uniscribe fails | `None`, then NVDA's fallback (`textInfos/offsets.py` 520 to 532 and 495 to 500) |
| `accState` fails, or answers no number | the step fails `Failure::Call(failure)`, where NVDA reads states of 0 and shows the text; listed in section 12 |

### 7.9 Test tools

| Tool | Can produce what reality cannot | Cannot produce what reality can |
|---|---|---|
| The scripted platform (unit tests) | answers that disagree across messages, such as a line length past the text, and the two NVDA branches for controls that misreport; each scripted set is taken from a matrix answer or from NVDA's stated case | timing, hangs, and text changing between two sends unless scripted |
| mockapp's edit control (matrix) | a message held without end (`hold-message`) | the Windows Forms text box's own behaviour; the real text box covers that |
| The replay | nothing beyond its recording: a send the recording lacks is a miss | an application's answers the live run never asked for |

## 8. Decisions made by this design

| Decision | Reason |
|---|---|
| `Move` and `Select` on the edit source are put off to the review commands' build (Claude, 2026-12-10) | No job of the rewrite's Core asks them yet; review is the product phase's. Built now, they would be code no live sequence reaches. |
| The slice's selection is only `POSITION_SELECTION` for focus speech and its selected text, and the caret wait's baseline. `detectPossibleSelectionChange`, `CompareSelection` and `update_selection` stay in the product phase, as the text interface says (Claude, 2026-12-10). | The scenario exercises no selection change. The product phase's selection detection needs a held selection fact of Core's, which is a design of its own. |
| `Edit.event_caret`'s check, which drops a caret event whose selection equals the last caret event's (`selOffsetsAtLastCaretEvent`, `edit.py` 33 and 1068 to 1081), is built with the caret event's handler, not in this build; `CaretAt.offsets` stays `None` until then (Claude, 2026-12-10). | It needs none of the selection detection's state: NVDA's fact is a module global of its own, not `_lastSelectionPos`. But it guards `NVDAObject.event_caret`, which moves the review position to the caret (`NVDAObjects/__init__.py` 1424 to 1429), and the rewrite has no such handler: a caret event runs only the extension rules (`crates/verbatim-core-rewrite/src/features/events.rs` 136 to 142), and `NVDAObject.event_caret` is its own unbuilt row (`docs/roadmap/skeleton.md` 328). Built now, the check would guard nothing, and no user can hear its absence. Its cost there: the edit source fills `CaretAt.offsets` from the `EM_GETSEL` it already sends; one Core fact, the last caret event's `Option<EditSelection>`, owned by the caret event's handler; the comparison; about 25 production lines and two unit tests. |
| NVDA's exact line walk (`edit.py` 623 to 644), not the old one-message shortcut (Claude, 2026-12-10) | This is behaviour, not mechanism. The shortcut is equivalent only while the text does not change between sends, which nothing tests. The cost is at most 2 sends more per line (section 4). |
| One anchor for each read, holding its absolute offset in the reader; the caret baseline held as the selection pair (Claude, 2026-12-10) | Comparisons stay local, in Core or in the reader with no send, and there is no second copy of offsets in Core (section 3.3). |
| Sends keep the call gate and Verbatim's deadlines. A failed send is `Gone` or `Failed(AppFailure)` by `failed-calls.md`'s one decode, never 0; a refused one ends the worker's run (Claude, 2026-12-10). | The time-limits ruling; `failed-calls.md`; CLAUDE.md's no-default rule |
| The whole text is read once per step (Claude, 2026-12-10) | One answer per step, as NVDA's cache gives one read per pass. |
| Protected text is read from MSAA states each step through `Platform::field`, sends only `WM_GETTEXTLENGTH`, and a failed state read fails the step (Claude, 2026-12-10) | NVDA's source of the fact and its sends. No default stands for the miss. |
| `EM_LINEINDEX`'s -1 fails the read `NoUnit`; a length past a `u32` fails it `Call(Unreadable)` (Claude, 2026-12-10) | Each is a miss from the application, parsed at the boundary. |
| Rich edit classes stay `NoText` (Claude, 2026-12-10) | The roadmap item |
| No new batch step | Section 3.5 |

## 9. Checks against the rules

- **AsOf** (`docs/roadmap/skeleton.md` 76). The design keeps no fact of an owner in another record. The anchors' offsets and the baseline are the reader's own facts in its arena, named by an `IdRef`; Core holds only references. Nothing here adds a kept fact that needs `AsOf`.
- **Reshapes in doc comments** (`docs/porting/map.md` 64; `docs/porting/dont-translate.md` 3). Each reshape's doc comment cites NVDA's lines and says what differs and why:
  - the whole text read once per step, where NVDA's property cache reads it once per core pass (`EditText::text`);
  - the states read once per step through `accState`, where NVDA caches `states` per core pass (`EditText::protected`);
  - `NoSuchLine` failing the read (`EditText::line`);
  - the failed send not read as 0 (`window.rs` sends, and the source's doc comment);
  - the protected read failing the step.

  There are no `PORT NOTE` markers.
- **Tiers.** The source and the parses are in `verbatim-reader-rules-rewrite` (GPL logic, no Windows crate). The raw sends and Uniscribe are in `verbatim-ia2` and `verbatim-reader-windows`. `verbatim-ia2`'s doc rule "only messages whose parameters are plain integers are offered" (window.rs 15 to 18) gains the two typed marshalled sends. Each is a function of its own whose buffer is its own local, so no caller passes a pointer.
- **Who decides.** There is no new kind of request or reply, no change to the protocol's types, and no change to which process or thread does the work: the outpost's worker already makes MSAA calls and window messages.

## 10. Size against NVDA

| Part | Verbatim, estimated | NVDA |
|---|---|---|
| The edit source: the line rule, units, points, the baseline's comparison, protected text, the summary | 330 | `edit.py`'s version 0 paths, about 90 (166 to 172, 400 to 432, 463 to 464, 469 to 514, 587 to 647, 1037 to 1045); `OffsetsTextInfo`'s offsets, units and line-finding helpers, about 400 (`textInfos/offsets.py` 89 to 190, 400 to 553, 622 to 694, 702 to 760) |
| The executor's dispatch, `Held::EditPoint` and `Held::EditSelection` | 90 | counted above |
| `Platform` calls: the neutral trait, the Windows raw halves, parses, the world platform's two reads | 200 | `windowText`, `windowTextLineCount` (`NVDAObjects/window/__init__.py` 234 to 241); Uniscribe's glue (`nvdaHelper/local/textUtils.cpp`, about 50) |
| The `TextSummary` arm | 30 | `speech.py` 905 to 921, counted with focus speech |
| Total | about 650 | about 540 |

That is about 1.2 times NVDA's. Tests are about 550 lines more.

## 11. Replaced code, and what relies on it

The old crates stay until the deletion build. This build deletes nothing and maps each old behaviour so that deletion can go. Each row was found by following the behaviour from its callers (`grep -rn "EditControl\|edit_version\|EditText\b\|EditMessages" crates`).

| Old behaviour | Where | Mapped to |
|---|---|---|
| The edit API version from the class | `crates/verbatim-ia2/src/edit.rs` 93 to 102; `text.rs` 61 to 70 | the source choice (3.1) for `Edit`; rich edit in the product phase |
| `EM_GETSEL` with pointers | `edit.rs` 191 to 206 | `Platform::edit_selection` |
| `EM_SETSEL` and `EM_SCROLLCARET` | `edit.rs` 214 to 228 | `Select`, the review commands' build |
| `EM_LINEFROMCHAR`, `EM_LINEINDEX`, `EM_LINELENGTH`, `EM_GETLINECOUNT`, `WM_GETTEXTLENGTH` | `edit.rs` 236 to 298 | `IntegerMessage` additions; the defaults `unwrap_or(0)` and `unwrap_or(1)` (262, 271, 297) become named failures |
| `EM_GETLINE` for a line's text, with the break added back | `edit.rs` 306 to 320; `text.rs` 462 to 484 | not ported: NVDA slices `WM_GETTEXT`, and the source does too |
| `WM_GETTEXT` of the whole text, sliced | `edit.rs` 329 to 350 | `Platform::window_text` |
| Rich edit's remote memory (`TargetProcess`, `RemoteBuffer`), `EM_EXGETSEL`, `EM_EXSETSEL`, `EM_EXLINEFROMCHAR`, `EM_GETTEXTRANGE`, `EM_FINDWORDBREAK`, `EM_GETTEXTLENGTHEX` | `edit.rs` 185 to 410, 589 to 773 | the product phase's rich edit, by the roadmap item |
| `EM_POSFROMCHAR` | `edit.rs` 417 to 448 | `Locate`, the product phase |
| The line, with the walk shortened | `text.rs` 397 to 450 | the exact line rule (section 8, the line walk) |
| Words: `EM_FINDWORDBREAK`, or Uniscribe's `plain_word`; characters by Uniscribe | `text.rs` 486 to 524, 581 to 595; `uniscribe.rs` | the source's word and character units through `Platform::breaks` |
| A password's stars from `ES_PASSWORD` | `edit.rs` 137 to 145, 450 to 457 | protected text from MSAA states, as NVDA reads it |
| The text arms: `Move`, `Visible`, `FindText` and `ReadColours` refused | `crates/verbatim-outpost/src/outpost/batch.rs` 1211 to 1217 | refused as before; `Move` with the review commands' build |
| The edit anchors (`edit_call`, `put_edit`, `EditFacts`) | `crates/verbatim-outpost/src/outpost/text_reads.rs` 141 to 210, 466 onward | `Held::EditPoint` and `Held::EditSelection` in the arena |
| Which focus may have text, for MSAA an edit's client object | `text_reads.rs` 429 to 441 | the source choice, and the focus read's `TextSummary` |
| `summary` and `focus_caret` | `crates/verbatim-ia2/src/text.rs` 201 to 216, 238 to 252 | `TextSummary` over the edit source |
| `check`, the outpost watch's evidence | `crates/verbatim-ia2/src/text.rs` 217 to 236 | the caret job's passes over `Held::EditSelection` ([live focus](live-focus.md) step 5) |
| `CompareSelection` and `MoveBySentence` on an edit | `crates/verbatim-ia2/src/text.rs` `TextStep::Compare` and `TextStep::Sentence` | the product phase (section 8, the selection) |
| `TextProvider::EditMessages`: sentences, and the caret tell's value-change counting | `crates/verbatim-model/src/text.rs` 521 to 534; `crates/verbatim-core/src/caret_tell.rs` 227 and 340; `text_facts.rs` 28 to 33 | the product phase's sentences and selection detection; the rewrite's `value_change` TODO (`crates/verbatim-core-rewrite/src/features/editable_text.rs`) |
| Review moves sent as `ReadText` with a movement, since the edit source had no `Move` | `crates/verbatim-core/src/review_text.rs` | `Move`, the review commands' build |
| The capture of edit messages, and the capture's sends with buffers | `crates/verbatim-capture/src/controls.rs` 72 to 106; `crates/verbatim-capture/src/desktop.rs` 148 to 170 | the recording of each `Platform` call's raw half, which writes the same message line (section 3.7); the capture is deleted by the recording design |
| The world's message read with its buffer, and its stale `EM_GETSEL` rule | `crates/verbatim-world/src/reads.rs` 1094 to 1115; `crates/verbatim-world/tests/rules.rs` 385 to 410 | kept, read by the world platform's `edit_selection` and `window_text` (section 3.7) |
| The world platform's `message`, which passes no buffer | `crates/verbatim-reader-rules-rewrite/src/world.rs` 580 to 583 | kept for integer messages; the two buffer reads beside it |
| Tests: `verbatim-ia2` `edit.rs` 776 to 876 and `text.rs` 757 to 902; mockapp `tests/text.rs` `edit_notes` (107), 1119 to 1253 (`edit_control_text` through `runs_of_one_mark_are_words`) and `a_location_is_answered_from_where_the_provider_places_the_text` (1605); `tests/call_counts.rs` `edit_control_select_and_location_cost_exactly` (3911); `tests/window_messages.rs` 140 to 290 (`a_slow_edit_control_answers_its_selection` through `the_target_process_ending_during_a_message_is_gone`); `verbatim-capture` `controls.rs` `an_edit_controls_text_lines_and_selection_replay` (143); `verbatim-core` `review_text_tests.rs` 437, `caret_tell_tests.rs`, `keys/caret_key_tests.rs`, `tests/text.rs`; `verbatim-outpost-logic` `tests/caret_watch/seam.rs` 233 | as listed | the line, word and character cases become section 6.1's unit tests. Message behaviour becomes section 6.2's matrix tests. The held `EM_GETSEL` becomes the matrix's `hang`. Review, selection, sentence and caret tell cases go with their behaviour to the review commands' build and the product phase. The call counts become the costs in section 4, measured. |
| End-to-end: `text_box_editing`, `text_box_selection_keys`, `text_box_caret_keys`, `text_box_document_keys`, `text_box_page_keys`, `text_box_paragraph_keys`, `text_box_select_all_count`, `text_box_password`, `text_box_review_cursor`, `text_box_typed_words`, `text_box_review_words`, `text_box_say_all`, and the measures `measure_focus_text_box`, `measure_keys_text_box`, `measure_stale_caret_text_box`, `measure_held_repeat_text_box` | `crates/verbatim-e2e/src/registry.rs` 480 to 522, 581 to 597 | stay on the old app. Their behaviour beyond the slice moves to the rewrite with the product phase. `switching_windows` covers the slice. |

## 12. Speech differences from NVDA, for the parity ledger (pending)

| Case | NVDA | Verbatim |
|---|---|---|
| `EM_LINEINDEX` answers -1 while text changes under the read | reads it unsigned (`watchdog.py` 435 to 445), so the line starts past the text; the slice clamps to empty (`textUtils/__init__.py` 204 to 205), and it most likely says "blank" | the read fails, and the key says nothing |
| `accState` fails on the edit | states read as 0 (`NVDAObjects/IAccessible/__init__.py` 1081 to 1086), so a protected field's text is read | the read fails, and nothing is said |
| A failed or timed-out send | reads as 0: line 0, a caret at 0 or an empty text | the step fails, and nothing is said |

## 13. Decisions for Dickson

Nothing blocks the build. The rows of section 12 are pending in `docs/parity/text.md` until he approves or reverses them.

The caret wait's per-pass read for a classic edit is decided by the live focus build's measurement of the worst case (Dickson, 2026-12-10). The caret wait's per-pass read of the caret's line ([jobs and pump](jobs-and-pump.md) 537 and 822) costs a classic edit about 8 sends a pass, about 112 sends for a key that does not move. An edit could take the neighbouring-character evidence from `EM_GETSEL` and the whole text, about 3 sends a pass and about 54 in the worst case, reading the line once at the end in a third request when the caret moves (section 4). That needs the rule to let a source read the characters beside the caret without its line. The measurement in section 4, a Down Arrow on the text box's last line, decides whether the edit keeps the line read or takes the cheaper one.

## Limits

- **Rich edit is not covered.** It stays `NoText` until the product phase. In the rewrite, every application whose text is a rich edit read through MSAA says nothing for its text.
- **A long text is read whole per step**, as NVDA reads it per core pass. Across a caret wait's passes this is one whole read per pass where NVDA reads none; the worst-case measurement in section 4 covers it.
- **ANSI windows.** Offsets in an ANSI edit holding double-byte text are counted in bytes by the control and read as UTF-16 units, as NVDA reads them (`textInfos/offsets.py` 273 to 274), so its words can be cut wrongly. This is NVDA's behaviour, kept.
