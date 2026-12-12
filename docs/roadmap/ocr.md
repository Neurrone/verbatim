# OCR

Windows OCR reads the pixels of the navigator object and presents the text as a result the user reviews with the cursor keys, refreshed on a timer when asked. OCR also becomes screen review's second text source, for windows whose pixels hold text no API exposes, and its capability is open to extensions. It depends on the extension host's recogniser kind ([the extensions design](../design/rewrite/extensions-design.md), section 3) and on screen review in Core.

NVDA's behaviour is described in [OCR and content recognition](../nvda/ocr-and-content-recognition.md).

## Rules that apply

- [The state plan](../porting/state.md): the planned records this phase builds (`Recognition`); a record the plan lacks is shaped there first.

## Designs needed before building

- The recognition design. It must decide:
  - the recognition result as a focus Core commits itself, with no reader behind it, holding the result's lines and word rectangles;
  - the recogniser interface in the extension API (an image in; text, word boxes or a description out), with Windows OCR as its built-in;
  - how screen review takes OCR as its second text source;
  - capture: Windows Graphics Capture when the screen curtain or the magnifier is on, and the classic screen copy otherwise (`nvda/source/contentRecog/recogUi.py:49`, `nvda/source/contentRecog/recogUi.py:84`); the Windows Graphics Capture path lands with the screen curtain piece, which comes after this one.
- Waiting for Dickson:
  - the recogniser interface, an extension API addition;
  - which process captures pixels and runs recognition.

## NVDA's items

Every row of the port list in this phase (17 rows), one item per behaviour, with key bindings grouped onto their command. Each item's placement, Core or a built-in extension, is in the port list's rulings.

### The recognition result

- [ ] Command `activatePosition`: Activates the text at the cursor if possible. `nvda/source/contentRecog/recogUi.py:139`.
- [ ] Command `exit`: Dismiss the recognition result. `nvda/source/contentRecog/recogUi.py:148`.
- [ ] Command `find`: the `find` command, which NVDA leaves undescribed. `nvda/source/contentRecog/recogUi.py:157`.
- [ ] Command `findNext`: the `findNext` command, which NVDA leaves undescribed. `nvda/source/contentRecog/recogUi.py:161`.
- [ ] Command `findPrevious`: the `findPrevious` command, which NVDA leaves undescribed. `nvda/source/contentRecog/recogUi.py:165`.
- [ ] Command `refreshBuffer`: Refresh the recognition result. `nvda/source/contentRecog/recogUi.py:236`.
- [ ] Event `gainFocus` handled by `RefreshableRecogResultNVDAObject` in `contentRecog`. `nvda/source/contentRecog/recogUi.py:267`.
- [ ] Event `loseFocus` handled by `RefreshableRecogResultNVDAObject` in `contentRecog`. `nvda/source/contentRecog/recogUi.py:276`.

### Commands

- [ ] Command `activateWindowsOCRSettings`: Shows NVDA's Windows OCR settings. `nvda/source/globalCommands.py:3637`.
- [ ] Command `recognizeWithUwpOcr`: Recognizes the content of the current navigator object with Windows OCR. `nvda/source/globalCommands.py:4856`.
- [ ] Command `cycleOcrLanguage`: Cycles through the available languages for Windows OCR. `nvda/source/globalCommands.py:4870`.
- [ ] Command `toggleAutomaticRefreshOfRecogResult`: Toggle periodical refresh of a Windows OCR result. `nvda/source/globalCommands.py:4891`.

### Settings

- [ ] Setting `uwpOcr.language`, `string(default="")`. `nvda/source/config/configSpec.py:357`. Generated.
- [ ] Setting `uwpOcr.autoRefresh`, `boolean(default=false)`. `nvda/source/config/configSpec.py:358`. Generated.
- [ ] Setting `uwpOcr.autoRefreshInterval`, `integer(default=1500, min=100)`. `nvda/source/config/configSpec.py:359`. Generated.
- [ ] Setting `uwpOcr.autoSayAllOnResult`, `boolean(default=false)`. `nvda/source/config/configSpec.py:360`. Generated.
- [ ] Settings panel `UwpOcrPanel`, titled "Windows OCR". `nvda/source/gui/settingsDialogs.py:4267`.

### NVDA mechanisms behind the items

- [ ] Recognition of the navigator object's rectangle, refused for an object with no location and while a recognition is running. `nvda/source/contentRecog/recogUi.py:291`.
- [ ] Result as lines and words with their rectangles, so routing and the review cursor reach a word's place on screen. `nvda/source/contentRecog/__init__.py:205`, `nvda/source/contentRecog/__init__.py:271`.
- [ ] OCR language chosen from the installed Windows OCR languages, defaulting to the interface language. `nvda/source/contentRecog/uwpOcr.py:32`, `nvda/source/contentRecog/uwpOcr.py:53`.
- [ ] Capture through Windows Graphics Capture where supported, so the curtain and the magnifier do not blank the image. `nvda/source/contentRecog/_wgcCapture.py:37`, `nvda/source/contentRecog/recogUi.py:69`.
- [ ] The screen curtain cannot be turned on while a refreshing result is focused. `nvda/source/contentRecog/recogUi.py:75`.

## Verbatim's own work

- [ ] The recogniser provider module kind: Core captures the navigator object, a window or the screen through Windows Graphics Capture, which works under the screen curtain, and hands only the image to the module, which returns text, word boxes or a description. Its design settles how a recogniser that sends images to a service is consented to, and an inference import with which Verbatim runs a local model on the GPU while the module stays Wasm, its runtime chosen as a major dependency.
- [ ] OCR exposed to extensions as a capability, through the recogniser kind.
- [ ] OCR as screen review's second text source, for windows whose text no API exposes.
- [ ] A review of an image or a window as a synthetic subtree.

## Verification

- Recordings: recognising a fixed window of known text, the result reviewed by line and word, and dismissed with Escape. The recognised text is recorded as the recogniser's answer, so a replay needs no OCR engine.
- The recogniser's contract suite against the real Windows OCR engine on this machine, with a fixed image.
- Live end-to-end: Notepad recognised with NVDA+R, its result read by line.
- Matrix cells: the location reads OCR depends on (bounding rectangles by UI Automation, MSAA and IAccessible2) are already rows; capture is not an accessibility API and has no cell.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.

## Progress

Parity: 0 of 22 NVDA items in scope done.

Verbatim's own: 0 of 4 done.

Out of scope: 0 rows.
