# Review, navigation and say-all

The review cursor, object navigation, the navigator and say-all. These commands stay in Core.

Rules: NVDA's behaviour in [review modes](../nvda/review-modes.md) and [speech](../nvda/speech.md); [the review parity entry](../parity/review.md).

## The work

- [x] Dickson has ruled on the differences from NVDA that were pending in [review](../parity/review.md): the commands do as NVDA's do.

### The shared questions

What NVDA's features ask of a control or a text, each question written once and used by every command that asks it. This comes before the commands below, which use most of them. A question tells of a miss and leaves what is said of it to its caller.

- [ ] Two questions, each built with the first command that uses it: "move there and get its facts", a control reached from another with what is said of it; and "text one step away, with its new place", the unit read and where the caret or the review cursor is then.
- [ ] Then the general form tried again on those commands: a feature names several questions, sends them in one trip and has each answer taken out. It is adopted if the commands and the form together get shorter. Over the callers of today it took 50 lines from them and cost 41 of its own. It must refuse a caret's place from one trip in another, which that form let through.

Ten questions are 83% of what NVDA's features and app modules ask, counted by reading them: 411 uses in 263 functions, browse mode's included. By their uses:

- The facts of a control: 102, half of them in app modules.
- A control at a path from another, such as its parent or the next: 54, 37 of them with facts.
- The text at the caret: 41.
- The text at a place: 39.
- The selection: 26.
- Text moved by a unit, with its new place: 18.
- The nearest ancestor that fits: 17.
- Setting the caret or the selection: 16.
- Giving a control the focus: 16.
- The controls below one: 14, 10 of them in app modules.

These are alike and stay apart, since taking one for the other says something wrong:

- The caret, and a kept place such as the review cursor's.
- A move by line, and one by character.
- Nothing selected, and a selection that cannot be read.
- The parent, and the container NVDA presents a control in.
- The raw view, and the simple one.

### NVDA's review and navigation

- [x] `toggleSimpleReviewMode`: Toggles simple review mode on and off. `nvda/source/globalCommands.py:1493`. Traversal: typed-protocol site 14.
- [ ] `navigatorObject_current`: Reports the current navigator object. Pressing twice spells this information, and pressing three times Copies name and value of this object to the clipboard. `nvda/source/globalCommands.py:1515`. Legacy: "Report current object". The second and third presses read the selection or the caret's line for any object with a text interface (`nvda/source/globalCommands.py:1530` to 1557). The first press is built; spelling and copying are left.
- [ ] `reportReviewCursorLocation`: Reports information about the location of the text at the review cursor, or location of the navigator object if the text gives no place, and "No location information" only when that is missing too. `nvda/source/globalCommands.py:1584`. Legacy: "Review location".
- [ ] `reportCurrentNavigatorObjectLocation`: Reports information about the location of the current navigator object. `nvda/source/globalCommands.py:1595`.
- [ ] `navigatorObject_currentDimensions`: Reports information about the location of the text or object at the review cursor. Pressing twice may provide further detail. `nvda/source/globalCommands.py:1635`. Legacy: "Review location".
- [x] `navigatorObject_toFocus`: Sets the navigator object to the current focus, and the review cursor to the position of the caret inside it, if possible. `nvda/source/globalCommands.py:1668`. Legacy: "To focus".
- [ ] `navigatorObject_moveFocus`: Pressed once sets the keyboard focus to the navigator object, pressed twice sets the system caret to the position of the review cursor. `nvda/source/globalCommands.py:1694`.
- [x] `navigatorObject_parent`: Moves the navigator object to the object containing it. `nvda/source/globalCommands.py:1738`. Legacy: "Parent". Traversal: typed-protocol site 15.
- [x] `navigatorObject_next`: Moves the navigator object to the next object. `nvda/source/globalCommands.py:1769`. Legacy: "Next sibling". Traversal: typed-protocol site 15.
- [x] `navigatorObject_previous`: Moves the navigator object to the previous object. `nvda/source/globalCommands.py:1799`. Legacy: "Previous sibling". Traversal: typed-protocol site 15.
- [x] `navigatorObject_firstChild`: Moves the navigator object to the first object inside it. `nvda/source/globalCommands.py:1828`. Legacy: "First child". Traversal: typed-protocol site 15.
- [ ] `review_activate`: Performs the default action on the current navigator object (example: presses it if it is a button). `nvda/source/globalCommands.py:1862`. Legacy: "Activate". Traversal: typed-protocol site 10. The walk up tries the object and at most 1,024 parents, where NVDA has no cap, and stops at one visited before, saying "No action" either way; the difference goes back into [the parity entry](../parity/review.md#object-activation).
- [ ] `review_top`: Moves the review cursor to the top line of the current navigator object and speaks it. `nvda/source/globalCommands.py:1913`. Legacy: "Top".
- [ ] `review_previousLine`: Moves the review cursor to the previous line of the current navigator object and speaks it. `nvda/source/globalCommands.py:1939`. Legacy: "Previous line".
- [ ] `review_currentLine`: Reports the line of the current navigator object where the review cursor is situated. If this key is pressed twice, the current line will be spelled. Pressing three times will spell the line using character descriptions. `nvda/source/globalCommands.py:1975`. Legacy: "Current line".
- [ ] `review_nextLine`: Moves the review cursor to the next line of the current navigator object and speaks it. `nvda/source/globalCommands.py:2001`. Legacy: "Next line".
- [ ] `review_previousPage`: Moves the review cursor to the previous page of the current navigator object and speaks it. `nvda/source/globalCommands.py:2040`. Legacy: "Review previous and next page".
- [ ] `review_nextPage`: Moves the review cursor to the next page of the current navigator object and speaks it. `nvda/source/globalCommands.py:2074`. Legacy: "Review previous and next page".
- [ ] `review_bottom`: Moves the review cursor to the bottom line of the current navigator object and speaks it. `nvda/source/globalCommands.py:2112`. Legacy: "Bottom".
- [ ] `review_previousWord`: Moves the review cursor to the previous word of the current navigator object and speaks it. `nvda/source/globalCommands.py:2137`. Legacy: "Previous word". Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per the ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] `review_currentWord`: Speaks the word of the current navigator object where the review cursor is situated. Pressing twice spells the word. Pressing three times spells the word using character descriptions. Local layouts generated. `nvda/source/globalCommands.py:2173`. Legacy: "Current word". Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per the ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] `review_nextWord`: Moves the review cursor to the next word of the current navigator object and speaks it. `nvda/source/globalCommands.py:2199`. Legacy: "Next word". Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per the ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] `review_startOfLine`: Moves the review cursor to the first character of the line where it is situated in the current navigator object and speaks it. `nvda/source/globalCommands.py:2238`. Legacy: "Start of line".
- [ ] `review_previousCharacter`: Moves the review cursor to the previous character of the current navigator object and speaks it. `nvda/source/globalCommands.py:2266`. Legacy: "Previous character".
- [ ] `review_currentCharacter`: Reports the character of the current navigator object where the review cursor is situated. Pressing twice reports a description or example of that character. Pressing three times reports the numeric value of the character in decimal and hexadecimal. Local layouts generated. `nvda/source/globalCommands.py:2306`. Legacy: "Current character".
- [ ] `review_nextCharacter`: Moves the review cursor to the next character of the current navigator object and speaks it. `nvda/source/globalCommands.py:2351`. Legacy: "Next character".
- [ ] `review_endOfLine`: Moves the review cursor to the last character of the line where it is situated in the current navigator object and speaks it. `nvda/source/globalCommands.py:2389`. Legacy: "End of line".
- [ ] `review_startOfSelection`: Moves the review cursor to the first character of the selection, and speaks it. `nvda/source/globalCommands.py:2417`. Legacy: "Selection start and end".
- [ ] `review_endOfSelection`: Moves the review cursor to the last character of the selection, and speaks it. `nvda/source/globalCommands.py:2445`. Legacy: "Selection start and end".
- [ ] `review_sayAll`: Reads from the review cursor up to the end of the current text, moving the review cursor as it goes. `nvda/source/globalCommands.py:2649`. Legacy: "Say all from review".
- [ ] `sayAll`: Reads from the system caret up to the end of the text, moving the caret as it goes. `nvda/source/globalCommands.py:2661`. Legacy: "Say all from caret". For every program, say all ends at a line that does not advance; without this, it reads the last line for ever (`nvda/source/speech/sayAll.py:288`).
- [ ] Read the active window (Verbatim+B) is built here, with say all, as Core's own command; its item is in [the Windows built-ins](windows-builtins.md).
- [ ] `readStatusLine`: Reads the current application status bar. `nvda/source/globalCommands.py:3038`.
- [ ] `spellStatusLine`: Spells the current application status bar. `nvda/source/globalCommands.py:3056`.
- [ ] `copyStatusLine`: Copies content of the status bar of current application to the clipboard. `nvda/source/globalCommands.py:3073`.
- [ ] `reviewCursorToStatusLine`: Reads the current application status bar and moves navigator object into it. `nvda/source/globalCommands.py:3090`. Traversal: typed-protocol site 7.
- [ ] `reportStatusLine`: Reads the current application status bar. If pressed twice, spells the information. If pressed three times, copies the status bar to the clipboard. `nvda/source/globalCommands.py:3111`. Legacy: "Report status bar". Traversal: typed-protocol site 7.
- [ ] `toggleCaretMovesReviewCursor`: Toggles on and off the movement of the review cursor due to the caret moving. `nvda/source/globalCommands.py:3391`. Legacy: "Follow caret toggle".
- [x] `toggleFocusMovesNavigatorObject`: Toggles on and off the movement of the navigator object due to focus changes. `nvda/source/globalCommands.py:3408`.
- [ ] `review_markStartForCopy`: Marks the current position of the review cursor as the start of text to be selected or copied. `nvda/source/globalCommands.py:4139`. Legacy: "Set start marker".
- [ ] `review_moveToStartMarkedForCopy`: Move the review cursor to the position marked as the start of text to be selected or copied. `nvda/source/globalCommands.py:4157`. Legacy: "Move to start marker".
- [ ] `review_copy`: If pressed once, the text from the previously set start marker up to and including the current position of the review cursor is selected. If pressed twice, the text is copied to the clipboard. `nvda/source/globalCommands.py:4190`. Legacy: "Select then copy". With nothing between the marker and the cursor it says "No text to copy". A copy whose text cannot be read says nothing and keeps the marker, as in NVDA, and plays the error sound; one that the clipboard refuses says "Unable to copy", as in NVDA (`nvda/source/api.py:399`), and plays it too.
- [ ] `navigatorObject_nextInFlow`: Moves to the next object in a flattened view of the object navigation hierarchy. Local layouts generated. `nvda/source/globalCommands.py:4616`. Traversal: typed-protocol site 16.
- [ ] `navigatorObject_previousInFlow`: Moves to the previous object in a flattened view of the object navigation hierarchy. Local layouts generated. `nvda/source/globalCommands.py:4654`. Traversal: typed-protocol site 16.
- [ ] Local layouts for `review_currentLine` (its command is above): `kb(laptop):shift+NVDA+ز` (ar), `kb(laptop):NVDA+shift+.` (fa), `kb(laptop):nvda+shift+;` (fr), `kb(laptop):NVDA+shift+ю` (ru), `kb(laptop):NVDA+shift+ю` (uk); the `gestures.ini` file of each NVDA locale folder. port: key layouts are matched for familiarity. Generated.
- [x] Setting `reviewCursor.simpleReviewMode`, `boolean(default=True)`. `nvda/source/config/configSpec.py:295`. port: review cursor. Generated.
- [x] Setting `reviewCursor.followFocus`, `boolean(default=True)`. `nvda/source/config/configSpec.py:296`. port: review cursor. Generated.
- [ ] Setting `reviewCursor.followCaret`, `boolean(default=True)`. `nvda/source/config/configSpec.py:297`. port: review cursor. Legacy: "Follow caret toggle". Generated.
- [ ] Setting `speech.sayAllReadingUnit`, `featureFlag(optionsEnum="SayAllReadingUnitFlag", behaviorOfDefault="sentence")`. `nvda/source/config/configSpec.py:53`. port: say all settings. Legacy: "Say all settings". Generated.
- [ ] Setting `keyboard.allowSkimReadingInSayAll`, `boolean(default=False)`. `nvda/source/config/configSpec.py:210`. port: keyboard setting. Generated.

### Verbatim's work

- [ ] With say-all at the latest: Shift pauses speech though words of an earlier key come just after it. Today those words end the pause and what was held, since `TogglePause` loses its key's number on the way to speech (`to_speech`, `crates/verbatim-speech-shell/src/from_hook.rs`; `say`, `crates/verbatim-speech/src/reducer.rs`). NVDA says what was queued before Shift, then pauses (`nvda/source/inputCore.py:608` to 613). The pause names its key, and words of an older key wait behind what is held. Recordings with Shift change.
- [ ] An interrupting priority that resumes: a MostRecent or ImportantMostRecent UI Automation notification during say-all is spoken at once and say-all resumes where it was, as NVDA's NOW priority; without this, "Loading complete" in Edge ends the reading of a page (`nvda/source/NVDAObjects/UIA/__init__.py:2546` to 2552, `nvda/source/speech/priorities.py:22`, `nvda/source/speech/manager.py:257`); say-all pauses in the same step that emits the notification. It adds two queues in front of the reducer's one, NVDA's `Now` and `Next`, which use the same way of taking back what is handed on. They come with the lane half of the old `next_lane_jumps_ahead_of_queued_and_each_completes_once_played`. Until this is built, neither queue is in the reducer. [Its design](../design/interrupting-announcements.md) is written, not reviewed.
- [ ] An MSAA alert (an alert-role object raising its alert event) spoken at NOW priority, interrupting queued speech (`nvda/source/NVDAObjects/IAccessible/__init__.py:2025`).
- [ ] The audit of the speech pipeline against NVDA ([the speech reducer's](speech-reducer.md)) for what this phase adds: priorities, and say-all's continuation.
- [ ] NVDA's six cases of `nvda/tests/unit/test_speechManager/` with priorities, as behaviour cases of the speech reducer beside those built (`crates/verbatim-speech/src/reducer/tests/nvda.rs`), and a scenario of say-all with an interrupting notification.
- [ ] The review cursor on objects that no longer exist: review commands read live from the application; a gone answer for the navigator's node re-seeds it from the focus, or says "No navigator object" when the dead node is the focus; held MSAA nodes are forgotten with their window; flat review's current-line command does not move the review position; object navigation from a node whose element is gone says what NVDA says ("No next", "No objects inside", or the window for a parent step, `nvda/source/NVDAObjects/UIA/__init__.py:2136`), settled against a capture; after an outpost ends and its element is retaken, the review position is kept, as NVDA keeps it.
- [ ] Formatting in review commands and say-all.
- [ ] Where NVDA's say-all starts, settled from NVDA's speech log before any say-all expectation changes.
- [ ] Say-all by sentence held to the sentence ends of `nvda/tests/unit/test_sentenceHelper.py`, which [the text phase](text.md) ports.
- [ ] Navigation that reaches another program's window hands over to that program's reader ([objects](../design/objects.md), "Another program's window"), and with it first child of the desktop, which is refused until then.
- [ ] Simple review asks for the text of a static text whose name, value and description are blank and that says it has a text pattern ([the parity entry](../parity/review.md), "Text that only a text pattern has").

### The old product's features

- [ ] A matrix test of object navigation over a real list view comes before its commands are built, and settles which children each way reaches. Object navigation walks by first child and next sibling. Seen through UI Automation, a list view's header is its first child and has no next sibling, and its items are reached from its last child. NVDA's commands go the same way, by a tree walker (`nvda/source/NVDAObjects/UIA/__init__.py:2172` and 2185), while its `children` asks for all of them at once with `TreeScope_Children` (`nvda/source/NVDAObjects/UIA/__init__.py:2211`).
- [ ] Re-add: Review, object navigation and say-all as the old product bound them, desktop and laptop keys: report current object, parent, siblings, first child, move to focus, activate, the review cursor by line, word and character, top, bottom, line ends and pages, selection start and end, the start marker with select then copy, the follow-caret toggle (Verbatim+6), review cursor location, the review column kept down a text table, status bar, say-all from review and caret by sentence, paragraph or line, keeping the display on, and "No navigator object" on a dead object, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `review_dead_object`, `notepad_review_cursor`, `text_box_review_cursor`, `notepad_say_all`, `notepad_review_words`, `text_box_review_words`, `text_box_say_all`, `object_navigation_over_uia`, `system_information_tree`, `demo_review_cursor`, `demo_say_all`; tests `legacy:old/verbatim-core/src/flat_review_tests.rs`, `legacy:old/verbatim-core/src/navigator_tests.rs`, `legacy:old/verbatim-core/src/review_text_tests.rs`, `legacy:old/verbatim-core/src/say_all_tests.rs`. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per the ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules. Legacy rows: "Review cursor on objects that no longer exist".

## Verification

- Recorded here for the first time, since they use this piece's commands: `review_word`, `say_all_in_notepad`, `say_all_stopped`, and `fast_keys_in_notepad`, which also uses the typed character echo of [keys](keys.md). Its step 2 no longer tests a caret key that moves nothing: Down on Notepad's last line moves the caret to the line's end, 48, and speaks "nine ten", so its wait is `until caret 48` (2026-12-20); covering that case needs a key that really moves nothing, such as a second Down at the end, decided with the scenario's NVDA runs.
- Scenarios: the review cursor and say-all in Notepad and the text box, object navigation over UI Automation and System Information's tree, and the navigator on a dead object.
- The review cursor's page commands have no scenario here, since neither Notepad nor the text box has pages; [Word's scenarios](office-word-outlook.md#verification) test them live.

## Exit

- The review and say-all scenarios match NVDA.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
