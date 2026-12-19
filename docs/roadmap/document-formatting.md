# Document formatting

Document formatting and navigation options and their toggles. Each setting maps onto the theme's indications where one exists (D12); a setting with no indication is ported as a setting.

Rules: NVDA's behaviour in [document formatting](../nvda/document-formatting.md).

## The work

### Document formatting and navigation

- [ ] **`toggleReportFontName`**: Toggles on and off the reporting of font changes. `nvda/source/globalCommands.py:688`.
- [ ] **`toggleReportFontSize`**: Toggles on and off the reporting of font size changes. `nvda/source/globalCommands.py:704`.
- [ ] **`toggleReportFontAttributes`**: Cycles font attribute reporting between speech, braille, speech and braille, and off. `nvda/source/globalCommands.py:722`.
- [ ] **`toggleReportSuperscriptsAndSubscripts`**: Toggles on and off the reporting of superscripts and subscripts. `nvda/source/globalCommands.py:746`.
- [ ] **`toggleReportRevisions`**: Toggles on and off the reporting of revisions. `nvda/source/globalCommands.py:764`.
- [ ] **`toggleReportEmphasis`**: Toggles on and off the reporting of emphasis. `nvda/source/globalCommands.py:780`.
- [ ] **`toggleReportHighlightedText`**: Toggles on and off the reporting of highlighted text. `nvda/source/globalCommands.py:796`.
- [ ] **`toggleReportColor`**: Toggles on and off the reporting of colors. `nvda/source/globalCommands.py:812`.
- [ ] **`toggleReportAlignment`**: Toggles on and off the reporting of text alignment. `nvda/source/globalCommands.py:828`.
- [ ] **`toggleReportStyle`**: Toggles on and off the reporting of style changes. `nvda/source/globalCommands.py:844`.
- [ ] **`toggleReportSpellingErrors`**: Cycles through options for how to report spelling or grammar errors. `nvda/source/globalCommands.py:860`.
- [ ] **`toggleReportPage`**: Toggles on and off the reporting of pages. `nvda/source/globalCommands.py:951`.
- [ ] **`toggleReportLineNumber`**: Toggles on and off the reporting of line numbers. `nvda/source/globalCommands.py:967`.
- [ ] **`toggleReportLineIndentation`**: Cycles through line indentation settings. `nvda/source/globalCommands.py:983`.
- [ ] **`toggleignoreBlankLinesForReportLineIndentation`**: Toggles on and off the ignoring of blank lines for line indentation reporting. `nvda/source/globalCommands.py:999`.
- [ ] **`toggleReportParagraphIndentation`**: Toggles on and off the reporting of paragraph indentation. `nvda/source/globalCommands.py:1016`.
- [ ] **`toggleReportLineSpacing`**: Toggles on and off the reporting of line spacing. `nvda/source/globalCommands.py:1032`.
- [ ] **`toggleReportTables`**: Toggles on and off the reporting of tables. `nvda/source/globalCommands.py:1048`.
- [ ] **`toggleReportTableHeaders`**: Cycle through the possible modes to report table row and column headers. `nvda/source/globalCommands.py:1064`.
- [ ] **`toggleReportTableCellCoords`**: Toggles on and off the reporting of table cell coordinates. `nvda/source/globalCommands.py:1078`.
- [ ] **`toggleReportCellBorders`**: Cycles through the cell border reporting settings. `nvda/source/globalCommands.py:1094`.
- [ ] **`toggleReportLinks`**: Toggles on and off the reporting of links. `nvda/source/globalCommands.py:1108`.
- [ ] **`toggleReportLinkType`**: Toggles on and off the reporting of link type. `nvda/source/globalCommands.py:1124`.
- [ ] **`toggleReportGraphics`**: Toggles on and off the reporting of graphics. `nvda/source/globalCommands.py:1144`.
- [ ] **`toggleReportComments`**: Toggles on and off the reporting of comments. `nvda/source/globalCommands.py:1160`.
- [ ] **`toggleReportLists`**: Toggles on and off the reporting of lists. `nvda/source/globalCommands.py:1176`.
- [ ] **`toggleReportHeadings`**: Toggles on and off the reporting of headings. `nvda/source/globalCommands.py:1192`.
- [ ] **`toggleReportGroupings`**: Toggles on and off the reporting of groupings. `nvda/source/globalCommands.py:1208`.
- [ ] **`toggleReportBlockQuotes`**: Toggles on and off the reporting of block quotes. `nvda/source/globalCommands.py:1224`.
- [ ] **`toggleReportLandmarks`**: Toggles on and off the reporting of landmarks. `nvda/source/globalCommands.py:1240`.
- [ ] **`toggleReportArticles`**: Toggles on and off the reporting of articles. `nvda/source/globalCommands.py:1256`.
- [ ] **`toggleReportFrames`**: Toggles on and off the reporting of frames. `nvda/source/globalCommands.py:1272`.
- [ ] **`toggleReportClickable`**: Toggles on and off reporting if clickable. `nvda/source/globalCommands.py:1288`.
- [ ] **`toggleReportFigures`**: Toggles on and off the reporting of figures and captions. `nvda/source/globalCommands.py:1304`.
- [ ] **`reportFormattingAtReview`**: Reports formatting info for the current review cursor position. `nvda/source/globalCommands.py:2773`.
- [ ] **`reportFormatting`**: Reports formatting info for the current review cursor position. `nvda/source/globalCommands.py:2794`.
- [ ] **`reportFormattingAtCaret`**: Reports formatting info for the text under the caret. `nvda/source/globalCommands.py:2807`.
- [ ] **`reportOrShowFormattingAtCaret`**: Reports formatting info for the text under the caret. `nvda/source/globalCommands.py:2828`.
- [ ] **`activateDocumentFormattingDialog`**: Shows NVDA's document formatting settings. `nvda/source/globalCommands.py:3610`.
- [ ] **`toggleReportCLDR`**: Toggles on and off the reporting of CLDR characters, such as emojis. `nvda/source/globalCommands.py:4915`.
- [ ] **`cycleParagraphStyle`**: Cycles through paragraph navigation styles. `nvda/source/globalCommands.py:5402`.
- [ ] **Setting `documentFormatting.detectFormatAfterCursor`**: default boolean(default=false). `nvda/source/config/configSpec.py:241`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportFontName`**: default boolean(default=false). `nvda/source/config/configSpec.py:242`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportFontSize`**: default boolean(default=false). `nvda/source/config/configSpec.py:243`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.fontAttributeReporting`**: default integer(0, 3, default=0). `nvda/source/config/configSpec.py:245`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportRevisions`**: default boolean(default=true). `nvda/source/config/configSpec.py:246`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportEmphasis`**: default boolean(default=false). `nvda/source/config/configSpec.py:247`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportHighlight`**: default boolean(default=true). `nvda/source/config/configSpec.py:248`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportSuperscriptsAndSubscripts`**: default boolean(default=false). `nvda/source/config/configSpec.py:249`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportColor`**: default boolean(default=False). `nvda/source/config/configSpec.py:250`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportTransparentColor`**: default boolean(default=False). `nvda/source/config/configSpec.py:251`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportAlignment`**: default boolean(default=false). `nvda/source/config/configSpec.py:252`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLineSpacing`**: default boolean(default=false). `nvda/source/config/configSpec.py:253`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportStyle`**: default boolean(default=false). `nvda/source/config/configSpec.py:254`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportSpellingErrors2`**: default integer(min=0, max=7, default=1). `nvda/source/config/configSpec.py:257`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportPage`**: default boolean(default=true). `nvda/source/config/configSpec.py:258`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLineNumber`**: default boolean(default=False). `nvda/source/config/configSpec.py:259`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLineIndentation`**: default integer(0, 3, default=0). `nvda/source/config/configSpec.py:261`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.ignoreBlankLinesForRLI`**: default boolean(default=False). `nvda/source/config/configSpec.py:262`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.indentToneDuration`**: default integer(min=10, max=2000, default=40). `nvda/source/config/configSpec.py:264`. Covered: audio themes' sounds (test-coverage: Themes and sounds). Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportParagraphIndentation`**: default boolean(default=False). `nvda/source/config/configSpec.py:265`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportTables`**: default boolean(default=true). `nvda/source/config/configSpec.py:266`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.includeLayoutTables`**: default boolean(default=False). `nvda/source/config/configSpec.py:267`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportTableHeaders`**: default integer(0, 3, default=1). `nvda/source/config/configSpec.py:269`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportTableCellCoords`**: default boolean(default=True). `nvda/source/config/configSpec.py:270`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportCellBorders`**: default integer(0, 2, default=0). `nvda/source/config/configSpec.py:272`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLinks`**: default boolean(default=true). `nvda/source/config/configSpec.py:273`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLinkType`**: default boolean(default=true). `nvda/source/config/configSpec.py:274`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportGraphics`**: default boolean(default=True). `nvda/source/config/configSpec.py:275`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportComments`**: default boolean(default=true). `nvda/source/config/configSpec.py:276`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportBookmarks`**: default boolean(default=true). `nvda/source/config/configSpec.py:277`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLists`**: default boolean(default=true). `nvda/source/config/configSpec.py:278`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportHeadings`**: default boolean(default=true). `nvda/source/config/configSpec.py:279`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportBlockQuotes`**: default boolean(default=true). `nvda/source/config/configSpec.py:280`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportGroupings`**: default boolean(default=true). `nvda/source/config/configSpec.py:281`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportLandmarks`**: default boolean(default=true). `nvda/source/config/configSpec.py:282`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportArticles`**: default boolean(default=false). `nvda/source/config/configSpec.py:283`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportFrames`**: default boolean(default=true). `nvda/source/config/configSpec.py:284`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportFigures`**: default boolean(default=true). `nvda/source/config/configSpec.py:285`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentFormatting.reportClickable`**: default boolean(default=true). `nvda/source/config/configSpec.py:286`. Legacy: a theme indication where one exists. Generated.
- [ ] **Setting `documentNavigation.initWordSegForUnusedLang`**: default boolean(default=false). `nvda/source/config/configSpec.py:290`. Generated. Under Dickson's ruling on words ([Text and documents](../parity/text.md), "Words are segmented by Unicode's rules") `verbatim-text` loads jieba the first time it segments Chinese, so whether this setting is kept waits for Dickson.
- [ ] **Setting `documentNavigation.paragraphStyle`**: default featureFlag(optionsEnum="ParagraphNavigationFlag", behaviorOfDefault="application"). `nvda/source/config/configSpec.py:292`. Generated.
- [ ] **Settings panel `DocumentFormattingPanel`**: the "Document Formatting" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:3235`.
- [ ] **Settings panel `DocumentNavigationPanel`**: the "Document Navigation" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:3638`.

## Verification

- Scenarios: each document formatting toggle reported in Notepad and a browser.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Parity: 0 of 84 NVDA items in scope done.

Out of scope: 0 rows.
