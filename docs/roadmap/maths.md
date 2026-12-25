# Maths

MathML in documents is spoken and navigable by subexpression, through MathCAT, the Rust library NVDA uses. Interaction starts with NVDA+Alt+M and gives the cursor keys to the expression; settings choose the speech style, navigation mode and braille code. Wording in other languages comes as rule sets. It depends on browse mode (maths in web documents, quick navigation by formula) and on Word's support for its native maths.

NVDA's behaviour is described in [Maths](../nvda/math.md).

## Rules that apply

- [The state plan](../porting/state.md): the planned records this phase builds (`Maths`); a record the plan lacks is shaped there first.

## Designs needed before building

- The maths design. It must decide:
  - the engine as a request target that is not a reader, asked with a due time and Cancel, its replies recorded as inputs, since an engine called inside a job breaks the replay's determinism;
  - the engine's per-process state: one expression, its position, placemarkers and modes (`nvda/source/mathPres/MathCAT/MathCAT.py:120`); it parses untrusted markup (`nvda/source/mathPres/MathCAT/MathCAT.py:63`);
  - entering commits a focus Core commits itself, whose kind selects the interaction's gestures; Escape commits the earlier focus again with one read (`nvda/source/mathPres/__init__.py:156`, `nvda/source/mathPres/__init__.py:185`); the readers' last focus stays the document, so its re-raised focus is a duplicate;
  - MathML as a node property (`nvda/source/NVDAObjects/IAccessible/ia2Web.py:387`), and maths inside text read through a chained engine request (`nvda/source/speech/speech.py:925`, `nvda/source/speech/speech.py:1524`).
  - copy as MathML, LaTeX, ASCIIMath or speech as a shell effect plus engine requests (`nvda/source/mathPres/MathCAT/MathCAT.py:245`).
- Decided:
  - MathCAT is adopted.
- Waiting for Dickson:
  - where the engine runs;
  - the highlight's per-node rectangle map, a bulk location read against the rule that bulk reads carry only cheap properties ([architecture](../../books/dev/src/explanation/architecture.md); `nvda/source/mathPres/MathCAT/_navNodeMapping.py:116`);
  - the speech items maths needs that the speech model lacks (breaks, volume, rate, character mode, phonemes, language change, tones), a change to the synthesizer contract. For every program, a space follows spoken maths; without this, the character after an equation runs into it (`nvda/source/mathPres/MathCAT/speech.py:112`).

## NVDA's items

Every row of the port list in this phase (143 rows), one item per behaviour, with key bindings grouped onto their command. Each item's placement, Core or a built-in extension, is in the port list's rulings.

### Interaction and navigation

- [ ] Command `interactWithMath`: Begins interaction with math content. `nvda/source/globalCommands.py:4825`.
- [ ] Command `exit`: Exit math interaction. `nvda/source/mathPres/__init__.py:170`.
- [ ] Event `loseFocus` handled by `MathInteractionNVDAObject` in `mathPres`. `nvda/source/mathPres/__init__.py:173`.
- [ ] Event `gainFocus` handled by `MathCATInteraction` in `mathPres`. `nvda/source/mathPres/MathCAT/MathCAT.py:129`.
- [ ] Command `rawdataToClip`: Copy navigation focus to clipboard. `nvda/source/mathPres/MathCAT/MathCAT.py:252`.
- [ ] Command `movePrevious`: Move to previous item in math. `nvda/source/mathPres/MathCAT/navCommands.py:22`.
- [ ] Command `moveNext`: Move to next item in math. `nvda/source/mathPres/MathCAT/navCommands.py:28`.
- [ ] Command `zoomOut`: Zoom out in math. `nvda/source/mathPres/MathCAT/navCommands.py:34`.
- [ ] Command `zoomIn`: Zoom in in math. `nvda/source/mathPres/MathCAT/navCommands.py:40`.
- [ ] Command `moveCellPrevious`: Move to previous table cell or digit in math. `nvda/source/mathPres/MathCAT/navCommands.py:46`.
- [ ] Command `moveCellNext`: Move to next table cell or digit in math. `nvda/source/mathPres/MathCAT/navCommands.py:52`.
- [ ] Command `moveCellUp`: Move to cell or digit above in math. `nvda/source/mathPres/MathCAT/navCommands.py:58`.
- [ ] Command `moveCellDown`: Move to cell or digit below in math. `nvda/source/mathPres/MathCAT/navCommands.py:64`.
- [ ] Command `readPrevious`: Read previous item in math. `nvda/source/mathPres/MathCAT/navCommands.py:70`.
- [ ] Command `readNext`: Read next item in math. `nvda/source/mathPres/MathCAT/navCommands.py:77`.
- [ ] Command `toggleZoomLockUp`: Change math navigation mode to larger. `nvda/source/mathPres/MathCAT/navCommands.py:84`.
- [ ] Command `toggleZoomLockDown`: Change math navigation mode to smaller. `nvda/source/mathPres/MathCAT/navCommands.py:90`.
- [ ] Command `describePrevious`: Describe previous item in math. `nvda/source/mathPres/MathCAT/navCommands.py:96`.
- [ ] Command `describeNext`: Describe next item in math. `nvda/source/mathPres/MathCAT/navCommands.py:103`.
- [ ] Command `zoomOutAll`: Zoom out all the way in math. `nvda/source/mathPres/MathCAT/navCommands.py:110`.
- [ ] Command `zoomInAll`: Zoom in all the way in math. `nvda/source/mathPres/MathCAT/navCommands.py:116`.
- [ ] Command `whereAmI`: Report current position in math. `nvda/source/mathPres/MathCAT/navCommands.py:122`.
- [ ] Command `whereAmIAll`: Report global position in math. `nvda/source/mathPres/MathCAT/navCommands.py:129`.
- [ ] Command `readCurrent`: Read current item in math. `nvda/source/mathPres/MathCAT/navCommands.py:136`.
- [ ] Command `readCellCurrent`: Read current table cell in math. `nvda/source/mathPres/MathCAT/navCommands.py:143`.
- [ ] Command `toggleSpeakMode`: Toggle math speech mode between read and describe. `nvda/source/mathPres/MathCAT/navCommands.py:150`.
- [ ] Command `describeCurrent`: Describe current item in math. `nvda/source/mathPres/MathCAT/navCommands.py:156`.
- [ ] Command `moveStart`: Move to start of math expression. `nvda/source/mathPres/MathCAT/navCommands.py:163`.
- [ ] Command `moveLineStart`: Move to start of line in math. `nvda/source/mathPres/MathCAT/navCommands.py:169`.
- [ ] Command `moveColumnStart`: Move to start of column in math. `nvda/source/mathPres/MathCAT/navCommands.py:175`.
- [ ] Command `moveEnd`: Move to end of math expression. `nvda/source/mathPres/MathCAT/navCommands.py:181`.
- [ ] Command `moveLineEnd`: Move to end of line in math. `nvda/source/mathPres/MathCAT/navCommands.py:187`.
- [ ] Command `moveColumnEnd`: Move to end of column in math. `nvda/source/mathPres/MathCAT/navCommands.py:193`.
- [ ] Command `moveLastLocation`: Move back to last position in math. `nvda/source/mathPres/MathCAT/navCommands.py:199`.
- [ ] Commands `moveTo0` to `moveTo9`: Jump to placemarker N in math, for placemarkers 1 to 10. `nvda/source/mathPres/MathCAT/navCommands.py:212`.
- [ ] Commands `setPlacemarker0` to `setPlacemarker9`: Set placemarker N in math, for placemarkers 1 to 10. `nvda/source/mathPres/MathCAT/navCommands.py:218`.
- [ ] Commands `read0` to `read9`: Read placemarker N in math, for placemarkers 1 to 10. `nvda/source/mathPres/MathCAT/navCommands.py:224`.
- [ ] Commands `describe0` to `describe9`: Describe placemarker N in math, for placemarkers 1 to 10. `nvda/source/mathPres/MathCAT/navCommands.py:231`.

### Settings panel

- [ ] Settings panel `MathSettingsPanel`, titled "Math". `nvda/source/gui/settingsDialogs.py:2782`.

### Maths settings

Each item is one section of NVDA's `math` configuration, whose values MathCAT reads as its preferences.

- [ ] Settings section `math.speech`: `impairment`, `language`, `verbosity`, `mathRate`, `pauseFactor`, `speechSound`, `subjectArea`, `chemistry`, `mathSpeak`. `nvda/source/config/configSpec.py:406`. Rows: 9, through `nvda/source/config/configSpec.py:421`.
- [ ] Settings section `math.speech.speechOverrides`: `capitalLetters`, `leftParen`, `rightParen`. `nvda/source/config/configSpec.py:425`. Rows: 3, through `nvda/source/config/configSpec.py:429`.
- [ ] Settings section `math.speech.ClearSpeak`: `capitalLetters`, `absoluteValue`, `fractions`, `exponents`, `roots`, `functions`, `trig`, `log`, `impliedTimes`, `paren`, `matrix`, `multiLineLabel`, `multiLineOverview`, `multiLinePausesBetweenColumns`, `sets`, `multSymbolX`, `multSymbolDot`, `triangleSymbol`, `ellipses`, `verticalLine`, `setMemberSymbol`, `prime`, `combinationPermutation`, `bar`. `nvda/source/config/configSpec.py:434`. Rows: 24, through `nvda/source/config/configSpec.py:480`.
- [ ] Settings section `math.__many__`: `speechStyle`. `nvda/source/config/configSpec.py:485`. Rows: 1, through `nvda/source/config/configSpec.py:485`.
- [ ] Settings section `math.navigation`: `navMode`, `resetNavMode`, `overview`, `resetOverview`, `navVerbosity`, `autoZoomOut`, `copyAs`. `nvda/source/config/configSpec.py:488`. Rows: 7, through `nvda/source/config/configSpec.py:499`.
- [ ] Settings section `math.braille`: `brailleCode`, `brailleNavHighlight`, `useSpacesAroundAllOperators`. `nvda/source/config/configSpec.py:503`. Rows: 3, through `nvda/source/config/configSpec.py:507`.
- [ ] Settings section `math.braille.nemeth`: `sansSerif`, `bold`, `doubleStruck`, `script`, `italic`. `nvda/source/config/configSpec.py:513`. Rows: 5, through `nvda/source/config/configSpec.py:517`.
- [ ] Settings section `math.braille.UEB`: `startMode`, `useSpacesAroundAllOperators`, `doubleStruck`, `fraktur`, `sansSerif`, `greekVariant`. `nvda/source/config/configSpec.py:521`. Rows: 6, through `nvda/source/config/configSpec.py:532`.
- [ ] Settings section `math.braille.vietnam`: `useDropNumbers`, `doubleStruck`, `fraktur`, `sansSerif`, `greekVariant`. `nvda/source/config/configSpec.py:536`. Rows: 5, through `nvda/source/config/configSpec.py:547`.
- [ ] Settings section `math.braille.LaTeX`: `useShortName`. `nvda/source/config/configSpec.py:551`. Rows: 1, through `nvda/source/config/configSpec.py:551`.
- [ ] Settings section `math.other`: `decimalSeparators`, `blockSeparators`, `decimalSeparator`, `useWordNativeMath`. `nvda/source/config/configSpec.py:556`. Rows: 4, through `nvda/source/config/configSpec.py:563`.

### NVDA mechanisms behind the items

- [ ] MathML taken from a text position and handed to the provider, with the document's language inserted. `nvda/source/mathPres/__init__.py:201`, `nvda/source/mathPres/__init__.py:260`. An equation made with MathType gives its MathML only through MathType's own library, `MT6.dll`, which NVDA loads into its own process and which needs MathType on the machine; without this, such an equation is only "maths" or an embedded object and cannot be read. Verbatim supports these equations the same way; which process loads the library, another company's code, is decided with the maths design (`nvda/source/mathType.py:16`).
  - In Word through the object model (`nvda/source/NVDAObjects/window/winword.py:1461`).
  - On a PowerPoint slide, an embedded object whose program id is MathType's has the role maths; in a slide show too. In both, NVDA leaves out the step that prepares the object (`RunForConversion`), which makes the focus jump (`nvda/source/appModules/powerpnt.py:593`, 987, 1403).
- [ ] Maths spoken inline in reading, through the provider's speech for the MathML. `nvda/source/mathPres/MathCAT/MathCAT.py:378`.

## Verbatim's own work

- [ ] LaTeX input read and navigated as MathML is; NVDA reads no LaTeX input.
- [ ] Wording in other languages, such as Greek, as rule sets.
- [ ] [NVDA's maths](../nvda/math.md), line 4, which calls maths unscheduled, corrected to name this phase; `math.md`'s "navigation state lives in the provider" gains the source object, parent and rectangle map NVDA keeps.

## Verification

- Recordings: MathML in a browser document read inline, then interacted with by subexpression; Verbatim's speech is compared with live NVDA's MathCAT speech in the same scenarios ([ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)).
- The engine's answers are recorded as inputs, so replays need no engine.
- Live end-to-end: MathML in Edge, and Word's native maths once Office's second set supports Word.
- Matrix cells: the MathML property reads by IAccessible2 and UI Automation.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.
- MathML in a browser document is spoken and navigable by subexpression.

## Progress

Verbatim's own: 0 of 3 done.

Out of scope: 0 rows.
