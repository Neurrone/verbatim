# Text

Part of [the porting guide](readme.md). How NVDA's `TextInfo` work is ported while the text interface is still to be designed.

## The state of the design

The text interface (how Core's features and extensions read and move through text: ranges, units, the caret and selection, formatting, over the batch's text steps) is not yet designed, and is needed before the prototype grows past the focus slice ([the rewrite's design](../design/rewrite/design.md), "Open"). Until it is:

- A port of text behaviour beyond the slice's caret key and review key waits for it. Where a sketch or a port needs it, write `TODO(port): text interface` and stop that part.
- Do not invent a range type, a unit enum or a movement API in a feature folder; two features doing so would be the two representations the design exists to prevent.

## What is already decided

- Text is read and moved through the batch's text steps. The extensions design maps NVDA's operations onto them (its section 12): the caret to `Caret`, expanding to a unit to `ReadText`, a range's text to `ReadRange`, moving to `Move`, finding to `FindText`, setting the caret or selection to `Select`, a point to a position to `Locate`, and the visible range to `Visible`.
- `MoveBySentence`, `WaitForCaret`, `CompareSelection` and `ReadColours` serve the hot path and stay Core's; extensions do not get them.
- Points and anchors make a range a local value, so NVDA's `collapse`, `copy` and `setEndPoint` cost no request.
- Known gaps, each a field or kind of an existing step and so Dickson's: formatting on `ReadRange`, a case-insensitive `FindText` (NVDA's `find` defaults to case-insensitive, `textInfos/__init__.py` 582), and a comparison of two points that answers rather than skips.
- A read of text carries its formatting and language runs; the text a feature speaks is compared with the last reported formatting in Core, as NVDA's `speakTextInfo` does.
- The edit control's messages (`EM_*`, `WM_GETTEXT`), the tree view's messages and Uniscribe's word breaks are calls of the readers' platform layer, never feature code.
- Terminal reading moves into Core's `features/terminal/`; its segmentation stays in `crates/verbatim-text`.
- Ranges and anchors held across jobs are ids named by a record (`Point::Text { anchor, .. }` in the navigator, the start marker's anchors); a range captured for a delay becomes such an anchor.

## Where NVDA's text code goes

| NVDA | Verbatim |
|---|---|
| `textInfos/__init__.py`: units, positions, `TextInfo`'s operations | the text interface, once designed |
| `editableText.py`: caret and selection scripts | `features/editable_text/`, through the steps above |
| `NVDAObjects/UIA/__init__.py`'s `UIATextInfo`, `NVDAObjects/window/edit.py`'s `EditTextInfo`, `NVDAObjects/IAccessible/__init__.py`'s IAccessible2 text | the backends' executors for the text steps |
| `speech/speech.py`'s `speakTextInfo` and `getTextInfoSpeech` | the announcement of text, with its formatting memory |
| `NVDAObjects/behaviors.py`'s `Terminal` and `LiveText` | `features/terminal/` |
