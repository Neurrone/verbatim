# Maths

MathML in documents is spoken and navigable by subexpression, through MathCAT, the Rust library NVDA uses. Interaction starts with NVDA+Alt+M and gives the cursor keys to the expression; settings choose the speech style, navigation mode and braille code. Wording in other languages comes as rule sets. It depends on browse mode (maths in web documents, quick navigation by formula) and on Word's support for its native maths.

NVDA's behaviour is described in [Maths](../nvda/math.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (`Maths`); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The maths design. It must decide:
  - the engine as a request target that is not a reader, asked with a due time and Cancel, its replies recorded as inputs, since an engine called inside a job breaks the replay's determinism;
  - the engine's per-process state: one expression, its position, placemarkers and modes (`nvda/source/mathPres/MathCAT/MathCAT.py:120`); it parses untrusted markup (`nvda/source/mathPres/MathCAT/MathCAT.py:63`);
  - entering commits a focus Core commits itself, whose kind selects the interaction's gestures; Escape commits the earlier focus again with one read (`nvda/source/mathPres/__init__.py:156`, `nvda/source/mathPres/__init__.py:185`); the readers' last focus stays the document, so its re-raised focus is a duplicate;
  - MathML as a node property (`nvda/source/NVDAObjects/IAccessible/ia2Web.py:387`), and maths inside text read through a chained engine request (`nvda/source/speech/speech.py:925`, `nvda/source/speech/speech.py:1524`).
  - copy as MathML, LaTeX, ASCIIMath or speech as a shell effect plus engine requests (`nvda/source/mathPres/MathCAT/MathCAT.py:245`).
- Decided:
  - MathCAT is adopted (Dickson, 2026-12-03).
- Waiting for Dickson:
  - where the engine runs;
  - the highlight's per-node rectangle map, a bulk location read against the rule that bulk reads carry only cheap properties ([architecture](../../books/dev/src/explanation/architecture.md); `nvda/source/mathPres/MathCAT/_navNodeMapping.py:116`);
  - the speech items maths needs that the speech model lacks (breaks, volume, rate, character mode, phonemes, language change, tones), a change to the synthesizer contract.

## NVDA's items

Every row of the port list in this phase (143 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Interaction and navigation

- [ ] Command `interactWithMath`: Begins interaction with math content (NVDA: `kb:NVDA+alt+m`). NVDA: `nvda/source/globalCommands.py:4825`. Disposition: Core; maths interaction. Verbatim: not yet.
- [ ] Command `exit`: Exit math interaction (NVDA: `kb:escape`). NVDA: `nvda/source/mathPres/__init__.py:170`. Disposition: Core; maths presentation. Verbatim: not yet.
- [ ] Event `loseFocus` handled by `MathInteractionNVDAObject` in `mathPres`. NVDA: `nvda/source/mathPres/__init__.py:173`. Disposition: Core; maths presentation. Verbatim: not yet.
- [ ] Event `gainFocus` handled by `MathCATInteraction` in `mathPres`. NVDA: `nvda/source/mathPres/MathCAT/MathCAT.py:129`. Disposition: built-in extension; MathCAT, a maths provider. Verbatim: not yet.
- [ ] Command `rawdataToClip`: Copy navigation focus to clipboard (NVDA: `kb:control+c`). NVDA: `nvda/source/mathPres/MathCAT/MathCAT.py:252`. Disposition: built-in extension; MathCAT, a maths provider. Verbatim: not yet.
- [ ] Command `movePrevious`: Move to previous item in math (NVDA: `kb:leftArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:22`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveNext`: Move to next item in math (NVDA: `kb:rightArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:28`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `zoomOut`: Zoom out in math (NVDA: `kb:upArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:34`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `zoomIn`: Zoom in in math (NVDA: `kb:downArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:40`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveCellPrevious`: Move to previous table cell or digit in math (NVDA: `kb:control+leftArrow`, `kb:control+alt+leftArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:46`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveCellNext`: Move to next table cell or digit in math (NVDA: `kb:control+rightArrow`, `kb:control+alt+rightArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:52`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveCellUp`: Move to cell or digit above in math (NVDA: `kb:control+upArrow`, `kb:control+alt+upArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:58`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveCellDown`: Move to cell or digit below in math (NVDA: `kb:control+downArrow`, `kb:control+alt+downArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:64`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `readPrevious`: Read previous item in math (NVDA: `kb:shift+leftArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:70`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `readNext`: Read next item in math (NVDA: `kb:shift+rightArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:77`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `toggleZoomLockUp`: Change math navigation mode to larger (NVDA: `kb:shift+upArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:84`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `toggleZoomLockDown`: Change math navigation mode to smaller (NVDA: `kb:shift+downArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:90`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `describePrevious`: Describe previous item in math (NVDA: `kb:control+shift+leftArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:96`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `describeNext`: Describe next item in math (NVDA: `kb:control+shift+rightArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:103`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `zoomOutAll`: Zoom out all the way in math (NVDA: `kb:control+shift+upArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:110`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `zoomInAll`: Zoom in all the way in math (NVDA: `kb:control+shift+downArrow`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:116`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `whereAmI`: Report current position in math (NVDA: `kb:enter`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:122`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `whereAmIAll`: Report global position in math (NVDA: `kb:control+enter`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:129`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `readCurrent`: Read current item in math (NVDA: `kb:space`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:136`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `readCellCurrent`: Read current table cell in math (NVDA: `kb:control+space`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:143`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `toggleSpeakMode`: Toggle math speech mode between read and describe (NVDA: `kb:shift+space`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:150`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `describeCurrent`: Describe current item in math (NVDA: `kb:control+shift+space`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:156`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveStart`: Move to start of math expression (NVDA: `kb:home`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:163`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveLineStart`: Move to start of line in math (NVDA: `kb:control+home`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:169`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveColumnStart`: Move to start of column in math (NVDA: `kb:shift+home`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:175`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveEnd`: Move to end of math expression (NVDA: `kb:end`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:181`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveLineEnd`: Move to end of line in math (NVDA: `kb:control+end`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:187`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveColumnEnd`: Move to end of column in math (NVDA: `kb:shift+end`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:193`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Command `moveLastLocation`: Move back to last position in math (NVDA: `kb:backspace`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:199`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Commands `moveTo0` to `moveTo9`: Jump to placemarker N in math, for placemarkers 1 to 10 (NVDA: `kb:0`, `kb:1`, `kb:2`, `kb:3`, `kb:4`, `kb:5`, `kb:6`, `kb:7`, `kb:8`, `kb:9`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:212`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Commands `setPlacemarker0` to `setPlacemarker9`: Set placemarker N in math, for placemarkers 1 to 10 (NVDA: `kb:control+0`, `kb:control+1`, `kb:control+2`, `kb:control+3`, `kb:control+4`, `kb:control+5`, `kb:control+6`, `kb:control+7`, `kb:control+8`, `kb:control+9`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:218`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Commands `read0` to `read9`: Read placemarker N in math, for placemarkers 1 to 10 (NVDA: `kb:shift+0`, `kb:shift+1`, `kb:shift+2`, `kb:shift+3`, `kb:shift+4`, `kb:shift+5`, `kb:shift+6`, `kb:shift+7`, `kb:shift+8`, `kb:shift+9`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:224`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.
- [ ] Commands `describe0` to `describe9`: Describe placemarker N in math, for placemarkers 1 to 10 (NVDA: `kb:control+shift+0`, `kb:control+shift+1`, `kb:control+shift+2`, `kb:control+shift+3`, `kb:control+shift+4`, `kb:control+shift+5`, `kb:control+shift+6`, `kb:control+shift+7`, `kb:control+shift+8`, `kb:control+shift+9`). NVDA: `nvda/source/mathPres/MathCAT/navCommands.py:231`. Disposition: built-in extension; MathCAT navigation. Verbatim: not yet.

### Settings panel

- [ ] Settings panel `MathSettingsPanel`, titled "Math". NVDA: `nvda/source/gui/settingsDialogs.py:2782`. Disposition: port to the MathCAT built-in extension; settings panel. Verbatim: not yet.

### Maths settings

Each item is one section of NVDA's `math` configuration, whose values MathCAT reads as its preferences.

- [ ] Settings section `math.speech`: `impairment`, `language`, `verbosity`, `mathRate`, `pauseFactor`, `speechSound`, `subjectArea`, `chemistry`, `mathSpeak`. NVDA: `nvda/source/config/configSpec.py:406`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 9, through `nvda/source/config/configSpec.py:421`. Verbatim: not yet.
- [ ] Settings section `math.speech.speechOverrides`: `capitalLetters`, `leftParen`, `rightParen`. NVDA: `nvda/source/config/configSpec.py:425`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 3, through `nvda/source/config/configSpec.py:429`. Verbatim: not yet.
- [ ] Settings section `math.speech.ClearSpeak`: `capitalLetters`, `absoluteValue`, `fractions`, `exponents`, `roots`, `functions`, `trig`, `log`, `impliedTimes`, `paren`, `matrix`, `multiLineLabel`, `multiLineOverview`, `multiLinePausesBetweenColumns`, `sets`, `multSymbolX`, `multSymbolDot`, `triangleSymbol`, `ellipses`, `verticalLine`, `setMemberSymbol`, `prime`, `combinationPermutation`, `bar`. NVDA: `nvda/source/config/configSpec.py:434`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 24, through `nvda/source/config/configSpec.py:480`. Verbatim: not yet.
- [ ] Settings section `math.__many__`: `speechStyle`. NVDA: `nvda/source/config/configSpec.py:485`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 1, through `nvda/source/config/configSpec.py:485`. Verbatim: not yet.
- [ ] Settings section `math.navigation`: `navMode`, `resetNavMode`, `overview`, `resetOverview`, `navVerbosity`, `autoZoomOut`, `copyAs`. NVDA: `nvda/source/config/configSpec.py:488`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 7, through `nvda/source/config/configSpec.py:499`. Verbatim: not yet.
- [ ] Settings section `math.braille`: `brailleCode`, `brailleNavHighlight`, `useSpacesAroundAllOperators`. NVDA: `nvda/source/config/configSpec.py:503`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 3, through `nvda/source/config/configSpec.py:507`. Verbatim: not yet.
- [ ] Settings section `math.braille.nemeth`: `sansSerif`, `bold`, `doubleStruck`, `script`, `italic`. NVDA: `nvda/source/config/configSpec.py:513`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 5, through `nvda/source/config/configSpec.py:517`. Verbatim: not yet.
- [ ] Settings section `math.braille.UEB`: `startMode`, `useSpacesAroundAllOperators`, `doubleStruck`, `fraktur`, `sansSerif`, `greekVariant`. NVDA: `nvda/source/config/configSpec.py:521`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 6, through `nvda/source/config/configSpec.py:532`. Verbatim: not yet.
- [ ] Settings section `math.braille.vietnam`: `useDropNumbers`, `doubleStruck`, `fraktur`, `sansSerif`, `greekVariant`. NVDA: `nvda/source/config/configSpec.py:536`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 5, through `nvda/source/config/configSpec.py:547`. Verbatim: not yet.
- [ ] Settings section `math.braille.LaTeX`: `useShortName`. NVDA: `nvda/source/config/configSpec.py:551`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 1, through `nvda/source/config/configSpec.py:551`. Verbatim: not yet.
- [ ] Settings section `math.other`: `decimalSeparators`, `blockSeparators`, `decimalSeparator`, `useWordNativeMath`. NVDA: `nvda/source/config/configSpec.py:556`. Disposition: port to the MathCAT built-in extension; maths setting. Rows: 4, through `nvda/source/config/configSpec.py:563`. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] MathML taken from a text position and handed to the provider, with the document's language inserted. NVDA: `nvda/source/mathPres/__init__.py:201`, `nvda/source/mathPres/__init__.py:260`. Disposition: Core. Verbatim: not yet.
- [ ] Maths spoken inline in reading, through the provider's speech for the MathML. NVDA: `nvda/source/mathPres/MathCAT/MathCAT.py:378`. Disposition: built-in extension, called from Core's speech. Verbatim: not yet.

## Verbatim's own work

- [ ] LaTeX input read and navigated as MathML is; NVDA reads no LaTeX input.
- [ ] Wording in other languages, such as Greek, as rule sets.
- [ ] [NVDA's maths](../nvda/math.md), line 4, which calls maths unscheduled, corrected to name this phase; `math.md`'s "navigation state lives in the provider" gains the source object, parent and rectangle map NVDA keeps.

## Verification

- Recordings: MathML in a browser document read inline, then interacted with by subexpression; Verbatim's speech is compared with live NVDA's MathCAT speech in the same scenarios (Dickson, 2026-11-28; [ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)).
- The engine's answers are recorded as inputs, so replays need no engine.
- Live end-to-end: MathML in Edge, and Word's native maths once the office phase supports Word.
- Matrix cells: the MathML property reads by IAccessible2 and UI Automation.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.
- MathML in a browser document is spoken and navigable by subexpression.

## Progress

Parity: 0 of 52 NVDA items in scope done.

Verbatim's own: 0 of 3 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
