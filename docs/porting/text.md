# Text

Part of [the porting guide](readme.md). How NVDA's `TextInfo` code is ported. The interface itself, its types, its operations table and its rules, is [the text interface's design](../design/rewrite/text-interface.md); this page says how a porter uses it.

## Porting a `TextInfo` script

- Write each `TextInfo` call as the method of the same name, in the same place: `info.expand(t, unit)`, `info.move_(t, unit, n)`, `info.collapse(end)`, `info.copy()`, `info.set_end_point(&other, which)`, `info.compare_end_points(t, &other, which)`. The design's operations table gives each method's step.
- Gather every read one decision needs into one `Plan`, send it with one `cx.ask`, then make NVDA's decisions in NVDA's order from the answers. A `try` around a read becomes a match on that step's answer.
- A range a record keeps (the review position, say-all's position, the start marker) comes into a job with `cx.read`, and goes back through the record's transition inside `cx.change`.
- Write the reads a review command makes from `api.getReviewPosition()` with `ask_at_review` ("How a feature reads" in the design), after `cx.read` of the navigator: they start at the kept range, or on NVDA's make-from-object path, at the node's caret, in one plan. When the caret is "not there" or failed, it asks again with `Position::First`, and only if that is "not there" too is the object gone. Write `review.handleCaretMove` as the navigator's transition to `Point::Object`, never as a read of the caret.
- A loop of asks keeps only its newest answer and its position ("How a job holds anchors" in the design).
- Do not invent a range type, a unit enum or a movement API in a feature folder: the interface is the one representation. Until it is built, [the guide's index](readme.md#sketch-conventions) says what stands for it.
- A subclass of `TextInfo` is a source of text in the reader, which answers the steps that every source answers, and no type of Core's: `EditTextInfo` is [`edit.rs`](../../crates/deterministic/verbatim-reader-rules/src/edit.rs). One that overrides some methods of its base and calls `super()` for the rest has no form yet, so it is `TODO(port)`, not a copy of its base.
- An operation the design has no method for (`unitIndex`, `getTextInChunks`, `NVDAObjectAtStart`, a range from a screen point, a move of an uncollapsed range) is `TODO(port): <the operation>`; its step is the phase's that needs it, and Dickson's.

## What stays Core's

- `MoveBySentence`, `CompareSelection` and `ReadColours` serve the hot path and stay Core's; extensions do not get them.
- A read of text carries its formatting and language runs; the text a feature speaks is compared with the last reported formatting in Core, as NVDA's `speakTextInfo` does. That memory is part of the record of the object whose text it is ([the text phase](../roadmap/text.md#text-with-controls-and-formatting)).
- The edit control's messages (`EM_*`, `WM_GETTEXT`) and the tree view's messages are calls of the readers' platform layer, never feature code.
- Terminal reading moves into Core's `features/terminal/`; its segmentation stays in `crates/deterministic/verbatim-text`.

## Where NVDA's text code goes

| NVDA | Verbatim |
|---|---|
| `textInfos/__init__.py`: units, positions, `TextInfo`'s operations | the text interface, in Core's `machinery/text.rs` |
| `editableText.py`: caret and selection scripts | `features/editable_text/`, over the text interface |
| `NVDAObjects/UIA/__init__.py`'s `UIATextInfo`, `NVDAObjects/window/edit.py`'s `EditTextInfo`, `NVDAObjects/IAccessible/__init__.py`'s IAccessible2 text, `NVDAObjects/__init__.py`'s `NVDAObjectTextInfo` | the readers' text sources (the design's "Backends") |
| `speech/speech.py`'s `speakTextInfo` and `getTextInfoSpeech` | the announcement of text, with its formatting memory |
| `speech/sayAll.py`'s `_TextReader` | `features/say_all/`, its positions held ranges in the say-all record |
| `NVDAObjects/behaviors.py`'s `Terminal` and `LiveText` | `features/terminal/` |
