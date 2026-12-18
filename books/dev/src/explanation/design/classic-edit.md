# Classic edit text

How Verbatim reads the text of a classic `Edit` control, such as a Windows Forms text box, by window messages, as NVDA's `EditTextInfo` reads a version 0 control (`nvda/source/NVDAObjects/window/edit.py` 1037 to 1045). Its decision is in [ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "Properties, event kinds and requests"; the mechanism is in [the reader's crate guide](../../reference/crates/verbatim-reader-rules-rewrite.md); the differences from NVDA are in [the text parity entries](https://github.com/Neurrone/verbatim/blob/main/docs/parity/text.md), "A classic edit control's failed reads".

## The model

- **Which object.** The outpost's worker answers a text step with the edit source when the node is a plain MSAA object that is not `IAccessible2`, its window's client object at child 0, in a window whose class normalizes to `Edit`, as NVDA chooses `edit.Edit` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 760 to 768). The class is the one the node was read with, so the choice makes no call. Rich edit classes answer `NoText`.
- **Offsets.** Offsets are UTF-16 code units, as NVDA's are. A read's chunk is held in the worker's arena as an edit point, its absolute offset and its text; a caret read holds the selection pair as the caret wait's baseline. Core holds only references and its byte offsets into a chunk, as for every text source, so two points are compared by integers in the reader, with no message.
- **What each step sends.** Every send is made on the outpost worker's thread through the call gate, with no time limit of its own; the request's deadline bounds it.
  - `Caret`: `EM_GETSEL`; the caret is the selection's start.
  - `ReadText` of a line or paragraph: NVDA's line rule (`edit.py` 623 to 644) exactly, `EM_LINEFROMCHAR`, `EM_LINEINDEX` and `EM_LINELENGTH`, then `EM_LINEFROMCHAR` past the reported end while it stays on the line, below the length from `WM_GETTEXTLENGTH`: 5 sends on the last line and 7 on a line ending in a line break. The line's text is a slice of the whole text.
  - `ReadText` of a word or character: the line, then Uniscribe's breaks over it, with NVDA's fallbacks when it fails (`textInfos/offsets.py` 480 to 532); a lone `\r` or `\n` is a word.
  - `ReadText` of the document: the length, then the text. `ReadRange`: a slice of the text. `ComparePoints`: no send.
  - Sentence and page, `Move`, `Select`, `Locate`, `Visible`, `FindText`, `ReadColours`, `MoveBySentence` and `CompareSelection` are refused `Unsupported`.
- **The text and the states, once per segment.** NVDA's property cache reads `windowText` and `states` once per core pass. The steps of one segment, which ends before any step that acts, read `accState` once and the whole text once (`WM_GETTEXTLENGTH` and `WM_GETTEXT` into `length + 2` units, cut at the first NUL), at the first point NVDA's code reads it, and every later slice uses that read (`EditText::story`, `EditRead`). A protected control's text is stars of the length, and `WM_GETTEXT` is never sent.
- **A focus's text.** The text a focus says is three steps on the focus's object in its read: `Caret`, the selection's text by `ReadRange`, and the caret's line by `ReadText`. They share one read, so the text box's focus costs 10 sends and one `accState`, where NVDA's costs 18 and one.
- **A caret key.** The caret wait ([jobs and pump](https://github.com/Neurrone/verbatim/blob/main/docs/design/jobs-and-pump.md), "The caret wait, ported") makes one request a pass: `Caret`, `ComparePoints` against the baseline, and the caret's line, which is the approved neighbouring-character evidence. So each pass reads the whole text once. NVDA's polls send only `EM_GETSEL` (`editableText.py` 70 to 163), and it reads the line and the whole text once, to say the line.

## Rules

- **A failed send is never 0.** A send that fails is the window gone, or a failure with the code its last error gave; a refused one ends the worker's run. NVDA reads each as 0. An `EM_LINEINDEX` answer of -1 fails the step as no unit (`EditText::line_offsets`), a length past a `u32` fails it as unreadable, and a state answer that is not a number fails it, where NVDA reads states of 0. Reason: a miss is never a default that looks valid; the speech differences are approved in the parity entry.
- **The line rule is NVDA's walk, not a shortcut.** A one-message line is the same only while the text does not change between sends, which nothing tests; the walk costs at most 2 sends more.
- **Rich edit, `Move` and `Select` wait.** Rich edit is the product phase's; `Move` and `Select` come with the review commands, the first job that asks them.
- **`Edit.event_caret`'s drop of an unchanged selection** (`edit.py` 1068 to 1081) comes with `NVDAObject.event_caret`, which it guards; until then a caret event runs only the extension rules, and `CaretAt.offsets` stays empty.

## Limits

- Every application whose text is a rich edit read through MSAA says nothing for its text.
- A caret pass reads the whole text, where NVDA's poll reads only the selection, so a pass's time grows with the text: a later pass inside the caret pass's bound of about 1 to 2 ms at a classic edit's default limit of 32,767 characters, and about 17 ms at a million in a run recorded in detail, past it. What users hear matches NVDA's at both sizes. Reading only the caret's line would take `EM_GETLINE`, a read NVDA does not make (Claude, 2026-12-19).
- In an ANSI window holding double-byte text, the control counts offsets in bytes and they are read as UTF-16 units, so words can be cut wrongly, as in NVDA.

## Figures

The sends per operation are above. The measured pass, starting read and key-to-speech times in the Windows Forms text box at 32,000 and 1,000,000 UTF-16 units are in the jobs and pump design's "The measurements" ([jobs and pump](https://github.com/Neurrone/verbatim/blob/main/docs/design/jobs-and-pump.md)), which [the performance ledger](../../reference/performance.md) names.
