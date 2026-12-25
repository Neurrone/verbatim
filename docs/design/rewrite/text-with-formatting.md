# Text read with its controls and formatting

The design of NVDA's `getTextWithFields` (`nvda/source/textInfos/__init__.py:449`) in Verbatim: a read of text that also answers the controls the text is in and its formatting. Choices are Claude's (2026-12-25) unless marked as Dickson's. NVDA paths are under `nvda/source/`.

## Decided by Dickson, 2026-12-25

- **The answer is sent as a flat list, "but it should be consumed as a tree by our code and extensions, if needed".** For a line that reads "Read the news today", where "the news" is a link and "today" is bold, the list is: the text "Read "; a link starts, with its role, states and name; the text "the news"; the link ends; the text " "; the text "today", bold. Every source of text answers in this one form. "Seen as a tree" gives the tree.
- **The read with formatting is a request of its own.** One new operation, `ReadTextWithFormatting`, stands beside `ReadText`, and with browse mode a second, `ReadRangeWithFormatting`, beside `ReadRange`. This replaces an earlier ruling, that the choice goes on the existing reads. The read with formatting is asked of UI Automation alone, and never with the two options that only terminals use. As its own kind, a request that breaks either rule cannot be written. As a choice on the existing read, a request for a plain MSAA object's formatting could be written and would be refused only when it arrives. The first is built now, the second with browse mode, its first user, which must read a whole link or table cell. The second also gives extensions the formatting of a range, which the text interface left open.
- **Core asks for controls and formatting now,** at the caret and the focus: for the unit spoken after a caret key and for the text spoken when an edit field gets the focus, though only the text is spoken until the text phase. Notepad then needs no second recording in the text phase, on one condition: what is asked must be final now, because a replay fails when a call asks for anything else. So "What is asked, exactly" lists every fact, taken from what NVDA speaks and shows in braille. If the text phase finds one missing, Notepad's scenarios are recorded again then.
- **Reading with controls and formatting may cost more than a plain read.** The added time is measured and reported to him before anything is recorded.
- **The common reads and this text read stay off main until both are done,** then are recorded and landed together.
- **The step is named `ReadTextWithFormatting`,** and it is not asked of plain MSAA, which has no way to read formatting.

Not asked for here: any new event, waiting request or process, and the way a rule applies to a web page's text, which comes with browse mode's design.

## What users hear, and what is replaced

- Speech does not change in this step. Speaking controls and formatting is the text phase's (`docs/roadmap/text.md`, "Text with controls and formatting").
- The formatting is in the model crate's `format.rs`. A plain read answers none, the language among it, which is part of the formatting as in NVDA (`NVDAObjects/UIA/__init__.py:349`).
- The formatting is raw facts, such as a size in hundredths of a point, and Core words them, since wording depends on the user's language.
- The theme's `reported()` (`crates/verbatim-config/src/theme.rs`) gives a `FormatSet` from its switches, and for what it has no switch for, NVDA's default (Claude, 2026-12-25).
- NVDA's lines for the behaviour: about 700 for UI Automation (193 to 450 and 591 to 1041 of its file) and 30 for offset sources (`textInfos/offsets.py:762`). The estimate for Verbatim is 1,450 to 1,850 without tests, of which about 150 are the second step with its operation and answer, and about 450 the remote program. The tree view, about 80, comes with its first consumer.

## The types

In the protocol crate. `ReadText`, `ReadRange` and their answers answer no controls and no formatting, and alone have `whole`, `trim`, `movement` and `padded`, which terminal reads use.

### The operation, on the wire

```rust
// In `steps!`.
/// Units of text with the controls they are in and their formatting.
ReadTextWithFormatting [TextCondition] {
    /// The text's element: UI Automation alone has formatting today.
    subject: Subject<FormattedTextNodeRef>,
    at: Point,
    unit: TextUnit,
    /// How many, 1 to `MAX_UNITS`.
    count: u16,
    /// The formatting the settings report.
    formats: FormatSet,
    /// What is read of each control.
    controls: ReadSet<FormattedTextNodeRef>,
    char_offset: bool,
} => ReaderFormattedChunks,

pub struct ReaderFormattedChunks {
    pub chunks: NonEmpty<ReaderChunk<ReaderFields>>,
    pub char_offset: Option<u32>,
}
```

Each `Reader` type is the form below in a message, with `ReaderNodeAnswer<FormattedTextNodeRef>` for each control.

### The step and its answer, in Core

The step is written by hand beside `Read<S>`, not in `plain!`, whose `parse` knows no set.

```rust
/// Units of text with the controls they are in, each read as the set `S`,
/// and their formatting: NVDA's `getTextWithFields`.
pub struct ReadTextWithFormatting<S> {
    pub subject: Subject<FormattedTextNodeRef>,
    pub at: Point,
    pub unit: TextUnit,
    pub count: u16,
    pub formats: FormatSet,
    pub char_offset: bool,
    pub set: PhantomData<fn() -> S>,
}   // Answer = FormattedChunks<S>

pub struct FormattedChunks<S> {
    pub chunks: NonEmpty<Chunk<Fields<S>>>,
    pub char_offset: Option<u32>,
}

/// One unit of text. `ReadText` answers `Chunk`, which has no fields.
pub struct Chunk<F = ()> {
    pub unit: TextUnit,
    pub text: String,
    pub start: CoreRef<Anchor>,
    pub offset: u32,
    pub fields: F,
    pub first: bool,
    pub last: bool,
    pub truncated: bool,
}

/// `ReadRangeWithFormatting<S>` has a `ReadRange`'s `subject`, `start`, `end`
/// and `through`, then `formats` and `set`, and answers this.
pub struct FormattedRange<S> { pub text: String, pub truncated: bool, pub fields: Fields<S> }

/// The controls and the formatting of a text: balanced, in reading order,
/// and within its limits. Private; made by the parse of a decoded answer,
/// and by `Chunk::unformatted` for a plain one.
pub struct Fields<S> {
    pieces: Vec<Piece<Found<S, FormattedTextNodeRef>>>,
    /// Whether outer controls were left out, the text being too deep.
    outer_missing: bool,
}

/// `C` is a control as it is held: a `Found`, or a node's answer in a message.
pub enum Piece<C> {
    Start(ControlStart<C>),
    Run(TextRun),
    /// A leaf with no text, whole: its run only marks its place. It has no end.
    StandIn { control: C, run: TextRun },
    End(EndEdge),
}

pub struct ControlStart<C> { pub control: C, pub edge: StartEdge, pub inner: Inner }

pub enum StartEdge {
    Here,       // the control starts at this place
    Earlier,    // it started before what was read
}

pub enum EndEdge {
    Here,       // the control ends at this place
    Later,      // it goes on beyond what was read
    Unread,     // the source did not ask
}

/// What is between a control's start and its end.
pub enum Inner {
    Contents,   // text and controls, each read in turn
    LeafText,   // a leaf: nothing inside but its own text, which is real
}

/// Text of one formatting, from the last run's end to `end`, a byte offset
/// in the chunk's text. `Err` when the text is plain: its formatting, or
/// which controls are in it, could not be read, or time ran short.
pub struct TextRun { pub end: u32, pub format: Result<Format, AppFailure> }
```

- **What `op` writes.** `controls` is `asked_of_uia::<S>()`: the set's properties, then those of the identity, as `Read<S>` asks them.
- **What `parse` takes.** Only `Done::ReadTextWithFormatting`; `ReadText` takes only `Done::ReadText`; either refuses the other's as `Malformed::Kind`. Each control goes through `Found::<S, _>::parse`, so one whose properties are not those asked is `Malformed::Properties`.
- A later step names a chunk of either by `PointOf::ChunkStart` and `ChunkEnd`, whose check of the step's kind admits both.
- **`MoveBySentence` asks for no formatting.** Its answer holds the sentence as a bare string (`Sentence::Moved`), so it cannot answer fields for what is spoken. No feature of Core writes the step and no reader runs it yet; its one planned user is the edit control's sentence keys (`docs/design/rewrite/text-interface.md`), whose text has no controls and one formatting. Its `line` is a plain `Chunk`.

### Seen as a tree

Beside `Fields`, a view that borrows the list. A node is a place in it, so no fact is held twice and nothing can disagree with the list.

```rust
/// A control, a stand-in or a run of text, seen with what is around it.
pub struct Node<'a, S> { fields: &'a Fields<S>, at: usize }     // Copy; never at an `End`
pub struct Children<'a, S> { fields: &'a Fields<S>, next: usize }

impl<S> Fields<S> {
    /// The list, in reading order.
    pub fn pieces(&self) -> &[Piece<Found<S, FormattedTextNodeRef>>];
    /// The outermost nodes.
    pub fn roots(&self) -> Children<'_, S>;
}

impl<'a, S> Node<'a, S> {
    pub fn piece(self) -> &'a Piece<Found<S, FormattedTextNodeRef>>;
    pub fn parent(self) -> Option<Self>;
    /// Empty for text and for a stand-in.
    pub fn children(self) -> Children<'a, S>;
}

impl<'a, S> Iterator for Children<'a, S> { type Item = Node<'a, S>; /* next */ }
```

- **No recursion.** `next` gives the node at its place, then passes that node's contents by counting starts and ends until they balance, and stops at the end of the parent. `parent` counts the same way backwards. So a page's depth costs steps along the list, never stack.
- **Who uses which.** What must follow reading order walks `pieces`: speech, braille, browse mode's search backwards for the innermost control, the correction of the list and the comparison with what was last spoken. The tree is for a question about one control: what a link or a cell contains, which control a run is in, or a rule or an extension that looks at a control's children.
- **Extensions.** The same list crosses to them, and the SDK gives this view over it, written there as the SDK's own code.
- It is built with its first consumer, which this step does not have.

### Which text can be asked

**The subject is a `FormattedTextNodeRef`,** an enum declared and widened as `TextNodeRef` is, whose one variant today is a UI Automation element, so a plain MSAA object does not compile. Each control's reference is one too. It is an enum from the start because a message writes a reference inside an enum under its API's name: another API's text then joins with no change to the references a recording holds. The step's `controls` is another matter: a `ReadSet` writes a list for each API, so its lists are chosen by the subject's API, and a UI Automation subject's request has the MSAA and IAccessible2 lists empty, whatever properties the set names. A later API fills its own lists for its own subjects alone, or Notepad's recorded request would change (Claude, 2026-12-25).

```rust
/// ```compile_fail,E0308
/// fn formatted(edit: &CoreRef<PlainMsaaNode>) -> batch::ReadTextWithFormatting {
///     batch::ReadTextWithFormatting { subject: Subject::from(edit), /* the rest */ }
/// }
/// ```
```

The real doctest writes every field, beside one that compiles with a `CoreRef<UiaNode>`, so that it fails for the subject alone. Whether an element has a text is known only by asking it: one with none answers `StepRefusal::NoText`, as for every text step.

**A classic edit control's text is read by `ReadText`.** One place in Core turns it into the form speech takes: `spoken_text::<S>(at, unit)` of a plan about a node, in `machinery/focus/kept.rs` beside `text_subject`, which already chooses a text step's subject from the node. For an element it adds a `ReadTextWithFormatting<S>`; for a plain MSAA object it adds a `ReadText`, whose chunk `Chunk::unformatted` turns into a `Chunk<Fields<S>>` of one run, every attribute `None`, in no control. An IAccessible2 object and a plain window are refused, as `text_subject` refuses them. Both give the feature the same type, and no feature matches on the API.

**How another kind of text joins,** each when it gains a source that has formatting, with no refusal at run time:

- **IAccessible2 text.** `Ia2Node` is a kind of reference already. `FormattedTextNodeRef` gains the variant `Ia2`, for the subject and the controls alike, and the step's `ia2` and `msaa` lists are filled for such a subject alone. A plain MSAA object still does not compile.
- **Rich edit controls and Scintilla.** Core holds them as plain MSAA nodes today, and only the window's class tells them apart. The reader, which sees the class, gives them a kind of reference of their own when it makes the reference, as it does for `Ia2Node`, and the enum gains it. A plain edit control never has that kind.
- NVDA's "Report formatting changes after the cursor" is obeyed only by these sources (`NVDAObjects/window/edit.py:909`; `textInfos/offsets.py:765`), so it comes with them, as a bit of `FormatSet`: it is off by default, so no request of the default settings changes.

In the model crate:

```rust
/// Raw formatting. `None`: not asked, or the source has no one value for
/// it, an attribute whose own read failed among them, as in NVDA.
#[derive(Default, PartialEq)]
pub struct Format {
    pub language: Option<String>,             // always asked
    pub font_name: Option<String>,
    pub font_size: Option<FontSize>,          // Points(hundredths) or Css(String)
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<LineStyle>,
    pub strikethrough: Option<LineStyle>,
    pub emphasis: Option<Emphasis>,           // Strong, Emphasised or Both
    pub highlighted: Option<bool>,
    pub position: Option<TextPosition>,       // Baseline, Superscript or Subscript
    pub color: Option<Colour>,                // Rgb(u8, u8, u8), Transparent or Named(String)
    pub background: Option<Colour>,
    pub style: Option<String>,
    pub alignment: Option<Alignment>,
    pub indents: Option<Indents>,             // first line, left and right, hundredths of a point
    pub line_spacing: Option<String>,
    pub link: Option<bool>,
    pub heading: Option<HeadingLevel>,        // 1 to 9
    pub bullet: Option<BulletStyle>,
    pub spelling_error: Option<bool>,
    pub grammar_error: Option<bool>,
    pub revision: Option<Revision>,           // Inserted or Deleted
    pub comment: Option<Comment>,             // Open, Draft or Resolved
    pub bookmark: Option<bool>,
    pub page: Option<String>,
    pub section: Option<u32>,
    pub line_number: Option<u32>,
    pub collapsed: Option<bool>,
}
```

`FormatSet` is a bit set of 32 bits, with one member for each setting of NVDA's document formatting (`config/configSpec.py` 239 to 286) that changes what a provider is asked, by any of NVDA's sources; one with an unknown bit does not decode. Pages, highlighting, tables, lists and graphics, which NVDA reports by default, are members though only Office's object models are asked them, and so are line numbers, layout tables and cell borders. So the set the settings give is the same for every text, and the office phase changes no request of Notepad's. A source with no such formatting asks nothing for the member and answers `None`: nothing is refused. What `Format` holds of Word's tables, borders and text columns is added by the office phase, as new fields.

A range read with formatting is cut by a chunk's limits, not by the 1 MB of a plain one. It has no `code_points`: the count said of a long selection stays the plain read's.

### How each case is represented

- **A range that starts inside a control.** Every control around the start, below the object whose text it is, comes first, outermost first, its start `Earlier`. The object itself is left out, as NVDA leaves out the root (`NVDAObjects/UIA/__init__.py:825`).
- **A range that ends inside one.** The control is still ended, `Later`. So the list is always balanced.
- **Text runs.** They hold no text of their own. The chunk's text is the one copy, and is the runs joined, a stand-in's run among them, so a run cannot overlap another or leave a gap.
- **Which read owns the text.** The outpost's assembly of the one step, which joins the runs' texts in order, whichever run of the program read each. They are joined as UTF-16 and the join is decoded once: decoded one by one, an emoji split between two runs would become two replacement characters, which nothing after could repair. The unit's plain text is read first, by a program as by calls; it is used only when time runs short, or as the text of a stretch that is the whole range, and otherwise dropped. `offset` is the length of the text from the unit's start to the point, read with the first run, cut to the joined text and moved back to a character's start, as `at_offset` does today (`crates/verbatim-reader-rules-rewrite/src/text.rs`). A run's end is a byte offset too, and is moved back to its character's start the same way: a provider counts UTF-16 units, so its formatting can change between the two halves of an emoji, whose whole then belongs to the later run. Half a pair alone is one character, the replacement character. `FormattedText::of`, the one way a reader makes a text with its list, does both. When that list breaks a rule, which is a defect and logged, the same call gives the unit's plain text in one run with the failure `Unreadable`, so no list can cost the text. So an edit during the read can leave `offset` a little out, never past the text or inside a character, and the edit's own event follows. The anchor keeps this same text. When calls take over, they read the unit again from its start.
- **Formatting changes.** Each run has its whole formatting, as each of NVDA's `formatChange` fields does. Core finds what changed.
- **Embedded objects.** A picture with no text interface is one piece, a `StandIn` with its control and its run. NVDA puts a space there and the object's name in the field's `content` (`NVDAObjects/IAccessible/ia2TextMozilla.py:324`); here the name is a raw property and Core decides that it is the content.
- **A control whose range answers only itself,** such as a check box in UI Automation, is `LeafText`. The only child is compared with the control being read, or at the top with the text's own element, as NVDA does, and never with the enclosing one. NVDA stops descending there and still yields its text (`NVDAObjects/UIA/__init__.py:756` to 766), so a control with the text "OK" is spoken "OK". Only its web class replaces that text, when the control has a value or a name to say instead (`NVDAObjects/UIA/web.py:236`), and Core does that. Core tests that value or name as NVDA does, by whether it is empty, so one the provider gives empty and one it does not give are the same here, and one that could not be read is neither.
- **A child that only touches the range.** `GetChildren` also returns a child that ends where the range starts or starts where it ends, as Edge does with a link beside plain text. A child that ends at or before the range's start is skipped, and the first that starts at or after its end finishes the list, as in NVDA (`NVDAObjects/UIA/__init__.py:913` to 934). So a control is answered only when some of its text is in the range, or when it is empty strictly inside it.
- **Children that cannot be read.** One child that has gone while its parent still lists it makes `GetChildren` fail for the whole range, in a program and by calls alike. The calls fill each child's cache by a call of its own and never use `GetChildrenBuildCache`: for such a child, on Windows 11 build 26300, it throws a C++ exception through its caller instead of failing, which would end the outpost (Claude, 2026-12-25). The range is then one plain run: its text whole, its format the failure of `GetChildren`, inside the controls already open around it, which still end. The rest of the unit is read as usual. So the text is never lost, and the controls and formatting inside that one range are, until the next read.
- **A control that goes during a run.** A program answers null in its place ("The remote program"), its properties lost with it. The outpost drops its start and its end and keeps what is between them; of a stand-in it keeps the run. By calls, a control that goes after its cache was filled is answered from that cache.
- **No text at all.** An answer always has a run. An empty document answers one empty run, whose formatting NVDA also reads.
- **Truncation.** A chunk is cut at 64 KB of text, as today, at 2,048 controls or at 2,048 runs, whichever comes first; a stand-in counts as one of each. Ends are not counted, so the controls open at the cut can always be ended, `Later`, and `truncated` is set. A read of several units adds no further unit once its controls or its runs reach 2,048.
- **Very deep text.** The opening controls are the starts before the first run, stand-in or end, whether they start here or earlier. They take at most 1,024 of the 2,048, so there is room for text. Controls with no text before it can still fill the list, and the text is then read plain. Deeper than that, the innermost 1,024 are kept, `outer_missing` is set and the outermost are left out with their ends and logged; the text is still spoken. One of those kept that goes during the read, or is empty, is dropped after this cut, so a list with `outer_missing` may open in fewer than 1,024. A walk up also ends at a control already reached, which a faulty tree can cause.

### Options weighed

- **A list of starts, texts and ends, as NVDA's, each text a string.** Rejected in that exact form: the text would be held twice, in the chunk and in the pieces.
- **Spans beside the text,** each control a byte range. Rejected: a picture with no text has an empty span, so the order of it and what touches it needs a second rule.
- **A tree of controls holding their contents, sent as one.** It cannot be unbalanced, and Dickson finds it the more natural form, so the list is seen as one where that helps. Rejected as the form sent, for four reasons. `serde_json` stops at 128 levels, and each control takes at least two, its own and its list of contents, so a page about 60 controls deep would fail. Dropping a deep tree recurses. Types in the component model's interface language cannot be recursive today. And NVDA walks the flat list: speech (`speech/speech.py:1792`, and backwards at 1632), braille (`braille/regions/textInfo.py:134`) and browse mode (`browseMode.py:2004` and 2086, both backwards). The private, checked list gives the same guarantee of balance.

## What Core asks

**Recommended: an operation of its own,** the decision above. Weighed against one operation, `ReadText`, whose `details` is `Plain { whole, trim }` or the fields asked:

- That enum keeps fields from `whole` and `trim`, but not from a plain MSAA subject, which only decoding could refuse. The answer would need the same split again, and each parse would have to refuse the other half.
- The emitter table (`programs/table.rs`) declares for each kind of step that joins a program that its largest step always fits, as `ReadText`'s does, or that it can go on: the read with formatting takes what is left of a program, and its run answers that it read all or where another goes on (`Reached`), which its caller must match. A bound past the limit does not compile, so no step is left to the calls for its size.
- An operation of its own adds a row to each table that lists kinds, and repeats `ReadText`'s fields for the point, unit, count and offset. The project prefers more kinds to combinations that must not be written.

**The formatting choice names what NVDA's `formatConfig` changes in the calls,** which `_getFormatFieldAtRange` lists (`NVDAObjects/UIA/__init__.py:391` to 418). Settings that only change what is spoken, such as whether links, lists or landmarks are announced, are never sent: Core tests them on the answer, as `getPresentationCategory` does (`textInfos/__init__.py:71`). NVDA's `extraDetail` is Core's too. Core drops spelling errors from the set for a paragraph or a table cell moved to with the caret, as NVDA does (`speech/speech.py:1597`).

**Which reads ask, in this step:** the unit spoken after a caret key (`post_moved`, `features/editable_text.rs`) and the line at the focus (`machinery/focus/text.rs`), both through `spoken_text`. The line that each pass of a caret key's wait reads stays plain, since it is only compared; otherwise every pass would pay. The selection at the focus, a dialog's text and a terminal's reads stay plain too. Review and say-all ask when they are given the text phase's speech.

## What is asked, exactly

At the caret and the focus, for UI Automation. These lists are arguments of recorded calls, so for each kind of text they are fixed, in this order, and no rule or setting of a control's speech changes them.

**The control properties are a set for each kind of text.** The table below is the common set, `TextControl`, which every UI Automation text asks in this step, Notepad's among them. Word and the browsers later get sets of their own, `TextControl`'s properties and then theirs, so Notepad's recorded cache request never changes for them:

- **Word's** adds the equation's MathML, which NVDA reads as a property of the element (`NVDAObjects/UIA/wordDocument.py:1030`). The office phase adds it.
- **The browsers'** adds whether the invoke pattern is available, from which NVDA makes static text, a grouping, a section or a graphic clickable (`NVDAObjects/UIA/web.py:380`). The browse phase adds it.

Core chooses the set by the kind of the object whose text it is. A control's kind is its behaviours, chosen once from its `ClassRead` (`objects/behaviours.rs`) and kept in the focus ancestry, so each later set comes with a behaviour, and `ClassRead` holds every fact NVDA's tests need (`NVDAObjects/UIA/__init__.py:1264` to 1349): for Word, a text pattern, with the class name or window class `_WwG` or an automation id that starts with `UIA_AutomationId_Word_Content`; for the browsers, the window class `Chrome_RenderWidgetHostHWND` or the framework `Chrome`. `ClassRead::is_word_document` makes Word's test for a caret event, and also asks for the document role, by which NVDA chooses between `WordDocument` and `WordDocumentNode`. The outpost sees only the list it is sent and never chooses one. Each set turns its controls into the one corrected type, so speech has one input.

**Text attributes,** those `_getFormatFieldAtRange` asks with NVDA's default settings, which the default theme matches: link, style id, annotation types and culture. They give `link`, `heading`, the spelling, grammar, comment, bookmark and revision fields, and `language`. Turning on another setting adds its attributes, so a scenario that does so records its own calls.

**Control properties of the common set,** 53 in one cache request, which `cache_for` (`crates/verbatim-reader-rules-rewrite/src/values.rs`) makes from the set, with what each property's rule reads. NVDA's own two lists come first, then what it reads by separate calls:

| Speech or braille reads | UI Automation properties |
|---|---|
| role, layout | control type, localized control type, ARIA role, is dialog, content element, control element |
| states | has keyboard focus, keyboard focusable, enabled, offscreen, password, required, data valid, value is read-only, toggle state, expand state, selection item available, is selected, can select multiple, is grabbed |
| name, description, value | name, full description, help text, value, range value with its minimum and maximum, value pattern available, text pattern available |
| shortcut, level, place in a set | access key, accelerator key, level, position in set, size of set |
| tables: number, span, size, headers, which table | grid item row, column, row span, column span and containing grid; grid row count and column count; row header items and column header items; table pattern available |
| landmark, role text, current item, placeholder | landmark type, ARIA properties |
| has comment | annotation types |
| rules, and Word's and the browsers' own tests | framework, automation id, class name, provider description, process id, native window |

Four more properties of the set are facts of the control's nearest window, which rules match on: its class, its control id, its parent window's class and its top-level window's class. They need only the native window from the cache request, and Windows answers them.

The runtime id comes with the element. The keys come from `getControlFieldSpeech`, `getPresentationCategory`, `getTableInfoSpeech` and braille (`braille/regions/properties.py:244` to 405). Browse mode's own readers of a field use its role and states alone, and the long description's state (`browseMode.py:2004` and 2086). Verbatim's property table (`crates/verbatim-model/src/property.rs`) has a row for each, and Core's `TextControl` (`crates/verbatim-core-rewrite/src/features.rs`) lists them. The containing grid is answered as its runtime id, which needs no call. The headers are answered as their texts, joined, without the cell's own: each header, of a cell alone, is compared with the cell and filled by one call, and one with a text pattern has its text read too, as NVDA does (`NVDAObjects/UIA/__init__.py:2257` to 2309).

**A control is read as any object is.** `Found::<S, _>` holds each property as a value, as none, or as its own failure, and a text the provider gives empty is empty, not none. The outpost reads them out of the control's cache by the rules that read a focus (`values/uia_values.rs`), so a value the provider does not give is taken as NVDA takes it there too. Those rules make calls of their own in three cases, with a program as without: the texts of a cell's headers, above; whether the text is read-only, of a control with a text of its own whose value pattern does not say, and the value of a combo box with no value pattern.

**Left out, and why:**

- `isHidden`, `labelledByContent`, `descriptionIsContent`, where a description came from, error message and long description: the browser's buffer alone fills them, so the web source brings them.
- The equation's MathML and clickable: in Word's and the browsers' own sets, above.
- A list's item count and the roles of details: facts of other nodes, so other calls. The browse phase adds each as a property of the control it is said of.
- Table information in the formatting, which `getTableInfoSpeech` reads: Word's object model gives it, with the office phase.

## How each source fills it

Each is a `TextSource` or the edit source, as the text interface's "Backends" lists. The outpost reports what the provider says, and Core changes it.

| Source | Controls | Formatting | What it cannot supply, and its named miss |
|---|---|---|---|
| UI Automation, by calls | A port of `_getTextWithFieldsForUIARange` (726 to 1035): the enclosing element and its parents, then `GetChildren`, each child cut to the range and read in turn | A port of `_getTextWithFields_text` (660 to 721): the whole range, then by format, word and character while a value is mixed | A value unsupported, or still mixed at one character: `None`. Formatting that cannot be read at all, or a range whose children cannot: the run's `Err` |
| UI Automation, by a remote program | The same walk, over as many runs as it needs; see "The remote program" | The same | The same. Time running short: the rest of the text in one run, `Err`, its open controls `Unread` |
| Edit control by window messages, by `ReadText` | None: Core makes the list one run | None | Every attribute `None`. NVDA gives the line number when its setting is on (`textInfos/offsets.py:428`), which is off by default; the text phase adds it to `ReadText`'s answer |
| IAccessible2 text | Ports of `_getText` and `_iterRecursiveText` (`ia2TextMozilla.py:356` and 302), descending at each embedded object character | `IAccessibleText::attributes`, which gives its own run | An object with no unique id: no identity. A failed attribute read: the run's `Err` |
| Web pages, through the helper | The helper's one walk of the live page | The text's own run, never an ancestor's; but in Firefox a run held directly in a container has none, so that container is asked, about 10 ms after each change to a huge one (ADR 0012) | Whether a large ancestor ends here would need its length, so its `EndEdge` is `Unread` |
| Basic text of an object with none | None | None | Every attribute `None` |

- **UI Automation.** One read for every application, which tests for none. Three of NVDA's rules correct Word alone, and so belong to Word's built-in extension, not to the source or the program (Dickson, 2026-12-25): text always split by format unit first, never tried whole, since a whole stretch can give annotation types that belong to a part of it (`NVDAObjects/UIA/wordDocument.py:526`); a table cell's child that is really the page the cell is on, which is skipped (`NVDAObjects/UIA/__init__.py:892` to 898); and an empty cell read from its collapsed start, which alone is answered as in the cell (`NVDAObjects/UIA/wordDocument.py:718` to 734). Everything NVDA does to the finished list is Core's.
- **Embedded detection** in UI Automation is NVDA's: a range whose only child is the element itself (758) is `LeafText`, never `StandIn`, since UI Automation does not say that a leaf has no text.
- **Web pages.** The helper answers in a message of its own to its outpost, which checks every bound and offset before making a chunk, since the browser may be hostile (rule X8). What counts as a page's text, such as a button's name shown as its text, has to be the helper's, because line lengths and positions depend on it; browse mode's design states those rules. A web control's node reference names it by window and unique id, and the outpost fetches the object only when a later step uses it.
- **Positions.** The chunk's anchor and a byte offset name any place in it, a control's start included, as today. A source whose chunk joins several objects resolves the offset itself. Word's bullet is in its text, but Word's own moves by character pass over it. So a move by a count of characters leaves the bullet out of the count; without this, a braille key that routes the caret into a bulleted line lands too far along by the bullet's length (`nvda/source/NVDAObjects/UIA/wordDocument.py:599`).

## Rules, and raw or corrected

- The step's `controls` is what speech needs and, for UI Automation, always every fact a rule may name, so loading an extension changes no recorded call. For IAccessible2, `attributes` joins it; a set's property that an interface cannot read is not asked of it. It never holds a fact a rule reads on demand (`docs/design/extension-rules.md`, "Rules in documents").
- So a control's start carries, for a matcher: in both interfaces `role`, `states`, `name`, `value` and `description`; for UI Automation `automation-id`, `uia-class-name`, `framework`, `provider-description`, `control-type`, `supports` with `value` or `text`, and the native window for `is-window-content`; for IAccessible2 `attributes`. The window's facts, its class, its control id and the classes of its parent and top-level windows, are properties of the set too (`WindowClass`, `WindowControlId`, `ParentWindowClass` and `TopLevelWindowClass`), asked with the others from the start, since the reference's window holds none of the four and asking them later would change every recorded caret key. Windows answers them for the control's nearest window, with no call into the application, once for all the controls in one window; that window is the control's own, else that of the control around it, else the text's (Claude, 2026-12-25). In UI Automation these are properties of the one cache request, with no call more.
- For web pages the same place holds the facts, whatever form a rule takes later. The helper must not ask a browser for HTML attributes to fill them before the check of ADR 0013 has passed.
- Raw values cross to Core. One function there turns `Fields` into what is spoken, once, before any comparison, in this order: Core's own reading of roles and states; the built-in rules, then the extensions'; then NVDA's work on the whole list. The first two are the one way Core reads any object (`machinery/object.rs`): `TextControl` is an `AncestryRead`, so `Object::of` makes each control an `Object` with its kind, `Object::under` chooses the kind again by the automation id of the control around it in the list, or of the text's own object for an outermost one, and `correct` makes the reads its kind's corrections need. NVDA's work on the list is the removal of obvious states (`NVDAObjects/UIA/__init__.py:615`), "clickable" said once of controls inside each other (`NVDAObjects/UIA/web.py:277`), Edge's extra white space and ends removed (293 and 303), a control's content replacing its text (321), Word's bullets and equations (`NVDAObjects/UIA/wordDocument.py:712`), and the removal in Word of a control whose start repeats one just before it, with no text or end between (838 to 862).
- The chunk's text and offsets stay raw, so moving Word's bullet out of the text changes what is spoken and never where a position is.

## What an extension sees

- The same list, from the same steps, through its own text interface, and the SDK's view of it as a tree. A control's start gives a node handle and its properties, corrected by default and raw on request, as every read of an extension does (`docs/design/extensions.md`, "Reads"). Handles end with the call.
- The formatting is a record with the fields above, each absent or present.
- A plain read costs what it does today.
- The exact interface text is a public contract, brought to Dickson in the extensions phase. A read of `attributes` never returns HTML attributes.

## Comparing with what was last spoken

NVDA keeps, for each object, the controls last spoken around the text, the last formatting and the last indentation (`SpeakTextInfoState`, `speech/speech.py:1494`). `getTextInfoSpeech` takes the controls and formatting at the start of the new list, counts how many outer controls are the same in both, speaks the ones left, then the ones entered (1625 to 1746). The shape gives that port all it needs:

- **The opening controls,** as "Very deep text" defines them, and the control of a stand-in when that comes right after them, since NVDA's start of a picture also comes before its space. The ends after the last run are the same controls closed.
- **Identity** is `Found::identity`: a runtime id, or the window and unique id. NVDA takes two IAccessible2 or web controls as the same when their unique ids are equal, whatever else changed (`virtualBuffers/__init__.py:446`; `ia2TextMozilla.py:56`). It sets no unique id for UI Automation, so there it compares every fact, the runtime id among them (`speech/speech.py:1650`; `NVDAObjects/UIA/__init__.py:609`). So for UI Automation, the same control whose name changed is spoken again. Two controls with no identity are compared by their facts.
- **Very deep text is aligned first.** Keeping the innermost 1,024 shifts the list when the depth changes by one, so a comparison from the outermost would find nothing in common. When `outer_missing` is set on either side, the comparison first finds the outermost control that both lists hold, by identity, and starts NVDA's count there. The controls outside it, on either side, are spoken neither as left nor as entered.
- **Raw or corrected:** whether two are the same object reads the raw identity. Whether what would be said of it changed reads the corrected facts, as NVDA does. "Raw or corrected" in the rules' document gains that sentence.
- `StartEdge` and `EndEdge` are left out of the comparison, as NVDA deletes both first (1604 to 1618). Braille uses them (`braille/regions/textInfo.py:185`; `properties.py:343` and 350): for `Unread` it shows no end, as for `Later`. Where NVDA would show one, that is a difference for browse mode's design.

**Where the memory lives:** in Core, in the record of the object whose text it is, so it goes when that record does: the committed focus's; the navigator's, for a review of an object that is not the focus; and later the browse document's. The navigator on the focus itself uses the focus's, as NVDA keeps one for each object. It is a value: each control's identity and corrected facts, whether outer ones were missing, the formatting and the indentation. It holds no references, so nothing is kept in an outpost between two lines. Say-all copies it and gives it back, as NVDA does. The text phase builds it.

## The cost

A crossing is one trip into the application: one call, or one run of a remote program, however many calls it makes inside. NVDA's counts are read from the source lines above. The runs are estimates from "Instructions" below.

| Read | Between Core and the outpost | Crossings it adds to today's plain read | By calls, where no program can run |
|---|---|---|---|
| A caret line in Notepad | None: the same request | None: the one program that reads the line reads these too | 3 for one format: `GetChildren`, the enclosing element, and one `GetAttributeValues`. NVDA makes another, `CompareElements` |
| A line in a Word table, up to about 28 cells | None | None | `GetChildren` and the enclosing element; 4 for each enclosing control (its range, two comparisons, its parent); about 10 to 13 for each child, whose own children and text are read in turn; for each stretch of text 3, and about 9 for each format unit in it (its text, its attributes and seven to step over it, `UIAHandler/utils.py:114`); and 1 for `offset`: for 30 cells, hundreds |
| A line of 130 linked words | None | 2: three runs, or fewer when time runs short | The same rates: about 2,100 |
| A line in a classic edit control | None | None: it is the plain read | None |
| A line on a web page | None; one message each way between outpost and helper | None: the questions are function calls inside the browser. Asked lean, a line took under 3 ms but for the two cases ADR 0012 names | Not by UI Automation |

**Measured** (2026-12-25, release build, medians of 20 reads each way in turn, the outpost's share alone, on a quiet machine): in Edge a plain line takes 0.5 ms plain and 2.2 with controls and formatting, a line with one link 0.6 and 3.0, one with 30 links 2.5 and 21. Every read is one crossing. NVDA took 170 ms for the 30 links. In Notepad, a plain line after Down Arrow took 8.1 ms from the key to the speech request before, and 8.9 with controls and formatting (two live runs of 20 keys each). In a web page in Edge, from the key to the speech request, a plain line took 12.0 and 12.7 ms, a line with one link 15.0 and 19.0, and one with 30 links 42.0 and 42.4 (two live runs of 20 keys each). Most of it is Edge's own: moving its caret, 5 to 9 ms, and for the 30 links the read, 22 ms.

**What it goes to in Edge.** For each control about 0.2 ms, to fill its cache of 55 properties and carry it to the outpost: no one property stands out. For the line's one formatting, 0.3 ms for a short line and 2.4 for the 30 links. About 0.3 ms for the size of the program, whose split of mixed text is written out at each of its four places. Two costs were taken away (Claude, 2026-12-25), since a browser takes longer for them the longer the line is:

- To compare a place with the end of the line took 0.2 to 0.3 ms, ten times as long as with a place before it, and was done twice for each child. Now the last child is compared with it once, and a child that ends before the last one starts needs no more.
- The formatting was read of each run of text, 0.4 ms a run. Now the unit's is read once, first, and is that of each run when it is one, as a run's is that of each part of it. When it is mixed or names an annotation, each run is read as before.

These leave out the properties that make calls of their own ("What is asked, exactly"). Notepad reports no controls inside a line (seen live, 2026-12-25).

### The remote program

The step is two shapes in its program: `ReadText`, for the plain text of every unit and `offset`, and `Fields`, the walk of one range (`crates/verbatim-live/src/program/fields.rs`), here the first unit's. The walk is lent what the program's other steps leave of the platform's limit, stops short of it, and says where it stopped. The next run is `Fields` alone, a fresh read of the range left (`crates/verbatim-reader-rules-rewrite/src/execute/formatted/runs.rs`).

**One flat loop with an explicit stack,** one thing done in each pass:

- **The walk up:** take the enclosing element, or its parent, until the text's own element; add its start and edges.
- **A control's contents:** take the next child. Skip it, or cut it to the range, read the text before it, add its start and go in. After the last, read the text left and add the end. The reads of a child are caught together: one that fails skips the child, whose text is then read with the text around it. A failed `GetChildren` is caught too, and gives the range's text and the failure.
- **A stretch of text:** with the unit's formatting when that is one, else whole, then by format, word and character while a value is mixed. One that answers an annotation whole is split by format too, by programs and calls alike, because Word answers a part's annotation for the whole (`NVDAObjects/UIA/wordDocument.py:528`); pieces that prove alike are joined again (Claude, 2026-12-25).

It counts each pass's declared worst cost, and stops before a pass that could take the whole program past 10,000.

**Its last work, after the last step,** is to read every element it answers again, each read caught, and to put null in the place of one that has gone. Without it, one such element fails the whole run, though its cache is filled, and every step of the program with it, the caret's among them. Each control added to the answer adds the cost of this read to the count at once, so there is always room for it.

**What a control lacks.** A cache that a program fills holds a property's default where a call's says "not supported", so every link would be a half-pressed toggle button that is read-only, in row 1. The one function that reads a cached property answers "not supported" as a case of its own (`ById::cached`, `crates/verbatim-uia`, by `lack_told`), so a recording holds the right answer too; an element from a program can be read only there (`Answered`), and only with what the program told it lacks. For a property of a pattern, the program caches beside it whether the pattern is there, which costs a control no instruction. For the control type, whether it is enabled and whether its data is valid, the last read asks each control, for 8 instructions more in all. A property that the lists do not name is asked as these are, so a new one is right before anyone lists it (Claude, 2026-12-25).

**Whether a text is read-only** is its document's attribute where its value does not say (`_getReadOnlyState`, `NVDAObjects/UIA/__init__.py:2105`). The last read asks it of a control that has a text and no `Value` pattern, and answers it beside the elements (`FieldsAnswer::read_only`), so no call follows the run for it (Claude, 2026-12-25). A read that joins no program, as of a focus or its ancestors, asks it by a program of its own in an outpost (`programs/alone.rs`): one request in place of three. The listener, which runs no program ([ADR 0007](../../../books/dev/src/reference/adr/0007-the-rewrite.md)), asks it by calls.

**Calls after a run.** The other kinds of step that join a program make none: their answers are assembled without the platform. The name of the selected item of a combo box that has no `Value` pattern is asked after the last read, with what is left of the instructions lent (`FieldsAnswer::selected`).

**A cell's headers** are in its cache as elements. All the headers of the cells that a run answers are read by one program after it, each once, known by its runtime id: its properties and its text pattern's text (`Headers::read`, `values/table_facts.rs`). A line without cells runs no second program, and past 32 headers another program goes on with the rest. The same function reads the headers of a cell read outside a text. The calls read what no program did: all the headers of a run that failed, as it does when one of them has gone since the text was read (Claude, 2026-12-25).

**Where a run stops.** A run with no more room answers the state of its loop: each range whose children it was reading, outermost first, with the place of the next child and how many there are, and a range that ends where the text is read to. Everything it answered stands, but when time then runs short: the last text of the last run, and a control just started, may be read again as plain text. A page that lists another number of children than before gives the run no place to go on from, and the calls read the unit. One that lists as many, but others, moves the next place by one: a control is passed over, its text read as plain, or met again as an empty one, and no text is lost or doubled. It takes a unit of over 30 controls and a change in the milliseconds between two runs, so it is accepted (Claude, 2026-12-25). A control's start says how the control will end, so those around the unit need no end of their own.

**The next run** takes that state up: it is given the ranges and the runtime ids of the controls open, asks each range for its children again, and goes on with the next one. Nothing is found again from a place in the text, because what a text says of a place does not tell which controls NVDA's walk had passed by, and a control whose range holds all that is left of a group is not among the group's children (Claude, 2026-12-25). Another number of children means that the page has changed: the run reads nothing and the unit is the calls'. Each later unit is a run of its own, from its start. A run that goes on holds the place in its instructions, so its program is built once and not kept.

**The join** adds each run's pieces to the list the calls' walk makes, which then drops, merges and cuts alike for both. Neighbouring runs of equal formatting, with no start or end between, become one: a run that begins inside mixed text tries the rest whole, then the same units. An empty control that is its parent's first or last child is dropped, as NVDA skips it.

**Progress.** A run finishes its range, answers at least one piece, or leaves the unit to the calls, so no run repeats.

**The bound on time.** The outpost reads the clock before each later run and each of the walk's own calls. Once less than half of the time from the step's start to the request's due (`Run.deadline`) is left, it reads no more controls and makes no more crossings. It ends those open at the last clean place, `Unread`, gives the plain text left as a run of format `Err(TimedOut)`, adds no unit, and logs it. That text is the unit's, read first, less the length of what was read since. So the user hears the whole line, after at most half that time, about 5.5 seconds, and the crossing then under way, without the later controls and formatting. The line is lost only when that crossing passes the due, or when a first run does and a plain read would not. With no due (`None`) there is no bound, as for a step that acts; Core gives every read of text one. The worker does not see Core's cancel, so a withdrawn read ends by the same bound. A run cannot read the clock, and the application answers it as one piece of its window thread's work, so a first run in a slow application lasts as long as its instructions take there. So a key can wait longer than for today's plain read, on a line of very many controls and in a slow application; both go to Dickson with the measurement.

**Calls remain** where a program cannot run, fails or reads nothing. They read the unit whose run did so once, from its start, and the log says why; what the runs before read of it is dropped, since a read that failed is rare and a join of two kinds of read is not needed (Claude, 2026-12-25). A control with no runtime id, or a Windows where the text of an id does not tell its items, ends a run, so the calls read that unit too, and the log says that this is why. A window is marked classic only when an import is refused, an instruction is unsupported or there are no remote operations (`Plan::run`, `programs/mod.rs`), and only by a first run, since the window of a later one has just run a program. An unsupported instruction in a program that reads controls marks it for this read alone (`Classic::Formatted`), so its simpler programs go on (Claude, 2026-12-25). The text's own element gone before a run is none of these: it imports, and the run then fails whole, before its first instruction, where no program can catch it. The calls answer that failure.

**The text's own element,** and a child that is one of the controls it is in, are known by runtime id: the id's text is the key in a map of the controls open, so neither the length of an id nor how deep controls are nested costs more, and there is no cap on either (Claude, 2026-12-25). The calls compare the ids too, which needs no call into the application, and use `CompareElements` for an element that gives none.

**Why resume.** Sending long lines to the calls instead would save about 150 lines of code, an estimate, and no lifecycle state. Resuming earns its place: 130 links take three runs, against about 2,100 calls, and about 20 ms against 300 over mockapp.

**Differences from NVDA.** Those that are heard while only the text is spoken have their entries in [the ledger](../../parity/text.md#a-line-whose-controls-cannot-all-be-read). Two are heard once controls and formatting are, and get theirs then: how an annotated stretch is split, and a control's own window. A stretch that answers an annotation whole is split by format in every application, where NVDA splits one outside Word only for mixed values: it says a misspelling at the start of the stretch, Verbatim at the word. When `GetChildren` fails, NVDA's error rises out of the read (755), so nothing is spoken, and here the text is. NVDA reads the text before an empty first or last child without moving its place (984): "abc", an empty child, "def" gives "abc" then "abcdef", and here "abcdef". And NVDA counts skipped children as first or last; the join cannot. When the units a stretch is split by answer one piece twice, NVDA stops there and loses the rest of the stretch (`UIAHandler/utils.py:147`), and here the rest is read. And a control has its own window here, where NVDA gives every control the text's (`NVDAObjects/UIA/__init__.py:830` and 839) and chooses its class by it: in Word, a control that is a window of its own, of an unknown control type, is "edit" in NVDA (`NVDAObjects/UIA/wordDocument.py:1037` to 1044), and here neither that nor a rule on Word's window class is about it, so "unknown" may be said. No such control was seen in a recording.

**Instructions:** the program charges itself for each part (`crates/verbatim-live/src/program/cost.rs`), and the matrix counts what each line of mockapp's page executes, within what it was charged (`crates/verbatim-api-matrix/src/contract/facts/fields.rs`). A line with one link is one run, one of 30 links is one, which is charged about 7,100 and executes about 4,500, and one of 130 is three (`contract/step_read_text_with_formatting.rs` pins the runs). Lines of many cells are not counted yet.

**What is proven,** each a case of the real-API matrix in mockapp (`crates/verbatim-api-matrix/src/contract/facts.rs`), whose page answers as Edge was seen to:

- `RangeFromChild` runs in a program, as `(10014 << 10) | 4`, and gives the range a call gives. A failed one is caught, inside a loop too, and the run goes on.
- The text of an array tells its items, so the text of a runtime id is its key. Each program checks this first.
- An array is kept inside another, not copied, so the stack holds each open control's children.
- Elements answered in an array keep the cache `PopulateCache` filled.
- Loops, array writes, `try_catch`, `GetChildren`, the enclosing element and the walk by `Navigate` work, and a mixed value, a single one and one not supported are told apart.
- `GetChildren` of a range that starts inside a link and goes past it returns that link; a range wholly inside the link has the link as its enclosing element and no child.
- No message of the application's own window is handled during a run, so nothing it does there takes an element away in the middle of one.

**Element-valued properties** are asked by the program: the containing grid and the header items are kept in the cache of an element a program answers, as after a call (`crates/verbatim-api-matrix/src/contract/facts/element_properties.rs`). One that had gone before the run costs at most its own property. One that goes in the middle of a run fails the whole run, though its cell is read again at the end, and the calls then answer; nothing more guards against that, since no message of the application's window is handled during a run (Claude, 2026-12-25).

**Measured before anything is recorded:** the read after Down Arrow in Notepad, in a Word table and in a paragraph of 130 links, 20 keys each, plain and with formatting, with the number of runs; the read at a focus in the same places; and a slow application, up to the longest wait. Word is not installed here, so its table is replaced by one in the nearest real application. The added time is reported to Dickson.

**Bytes.** The worst chunk has 64 KB of text, 2,048 controls and 2,048 runs. At about 2 KB for the properties listed above, an estimate, that is 4 MB, and under 8 MB for a read of several units, against a frame's 32 MB (`MAX_BODY_BYTES`). Absent formatting fields are not written, so a run is some tens of bytes. An ordinary line is a few KB. A name of many megabytes could pass the frame limit; the step then fails, as any too large answer does.

## What is built now, and what waits

**This step:** the types and their decoding; `ReadTextWithFormatting`; the UI Automation source's fields by a program and by calls; `spoken_text` and the two reads that ask; the eight rows of the property table; the additions to the raw calls (`UiaApi`, `crates/verbatim-windows-calls/src/api/uia.rs`), which are the children of a range, its enclosing element, the range of a child, several attributes in one call, a cached property that is an element, and elements among what a program answers; and the measurement. mockapp has the calls already, with a page to read.

It is built on the common reads, and both stay off main until they are recorded and landed together.

**Waits:**

- The correction of the list, the memory and all speech: the text phase.
- The view as a tree: its first consumer.
- `ReadRangeWithFormatting`, the helper's source and IAccessible2's: the browse and helper phases. In Edge, `GetChildren` of a range over several paragraphs does not return the links inside them, since the paragraphs are not in the control view, so that read must go paragraph by paragraph or by another way that finds them.
- Word's and the browsers' own sets of control properties: the office and browse phases.
- Word's own attributes, such as page and section, which NVDA reads by a remote call each (`NVDAObjects/UIA/wordDocument.py:865`), but for the two that crash Word ([Word through UI Automation](../../roadmap/office-word-outlook.md#microsoft-word)), and rich edit controls: the office and text phases.
- Formatting keys with no field yet: highlight colour, table information, text columns, section and column breaks, and hidden text, from Word's object model; its kinds of revision beside insertions and deletions, such as a formatting change or text moved (`NVDAObjects/window/winword.py` 1239 to 1242); vertical alignment, borders, second background colour and pattern, from Excel. All the office phase. Font family, from Java and the old Internet Explorer engine, comes with those sources. The line prefix, Word's bullet, is made by Core from the text.
- Whether a control's whole text is blank, which decides if its label is spoken in its place (`NVDAObjects/UIA/web.py:236`). Core cannot see it when only part is read, so browse mode's design makes it a fact the source answers.

The recordings committed today stop replaying with this change, since the caret keys and focuses then run other programs, as with the common reads. The one new recording replaces them in the same landing.

**What the recordings hold:** in Notepad, the programs that read controls and formatting after each caret key and at each focus of a text, with NVDA's default settings; in the text box, a classic edit control, the plain read, with no call more. So the text phase can speak them without a new recording there. Word, web pages and settings that are off by default are in none of the ten scenarios, and are recorded when their phases add them.

## Review tables

Only added or changed rows.

**Facts**

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| The text of a chunk | `Chunk.text` | The outpost, once | Core; runs name places in it |
| A control's raw facts in one read | That answer | The outpost | The job that asked |
| Which controls enclose the text | The answer's order | The outpost | The same job |
| What was last spoken of a text (text phase) | The record of the text's object | The job that speaks it | The next such job |
| Which formatting is reported | Core's settings | The settings | Core, which sends the set |
| Which kind of text it is, and so which step and which properties are asked | The record of the text's object: its node's API and its behaviours | The commit, from the object's `ClassRead` | Core, which sends the list |
| How far a read has got: the list so far and the range left | The outpost's loop over the step | Each run, or the calls | The next run, or the calls |

**Decisions made outside Core**

| Decision | Facts it needs | Does the outpost see them |
|---|---|---|
| Where a child is cut, and which edges are reached | The provider's order of two ends | Yes, only it can ask |
| Whether to split mixed formatting further | The provider's mixed value | Yes |
| Whether a control is a leaf, and whether it has text | Its only child is itself; it has no text interface | Yes |
| Where a chunk is cut | Its bytes, controls and runs | Yes |
| When to read the rest as plain text | The request's due time and the clock | Yes: the request carries the first, and the worker reads the other |

**Mechanisms:** one, the program that goes on where it stopped, by the same read of a shorter range, as Dickson asked.

**States:** no lifecycle or waiting state is added; the list so far and the range left live in the outpost's loop over one step, and no open frame crosses between runs. The invalid values each type could hold:

| Type | Invalid value | Why, and what is done |
|---|---|---|
| `ReadTextWithFormatting` | A plain MSAA subject, or `whole` or `trim` | Cannot be written: the subject is an element, and it has neither field |
| `ReadTextWithFormatting.count` | 0, or over `MAX_UNITS`, 32 | Decoding refuses both, as for `ReadText`. 32 units cost about 850 of a program |
| The answer's kind | An answer with fields to a plain read, or the reverse | Each step's parse refuses the other's answer, `Malformed::Kind` |
| `Fields` | An end with no start, a start left open, a control or a stand-in inside a leaf, no run at all, or more than 2,048 controls or runs | Private list; decoding refuses each |
| `Fields` | More than 1,024 opening controls | Decoding refuses it |
| `Fields.outer_missing` | Set where every opening control would have fitted | Left: controls that went during the read leave fewer than 1,024, and it only says that some are missing |
| `Node` | A place at an `End`, or in another list | Cannot be made: private, made only by the view, and it borrows its list |
| `TextRun` | `end` before the last run's, off a character boundary, or the last one short of the text | Depends on the text beside it. A chunk's fields are private: `FormattedText::of` moves an end inside a character to its start and gives the plain text for the rest, and decoding refuses each. The range's decoding does the same |
| `FormattedRange` | Over a chunk's limits of text, controls or runs | Decoding refuses it |
| `FormatSet` | An unknown bit | Decoding refuses it. An empty set is valid, as the language is always asked |
| A control | Properties other than those asked | `Found::parse` refuses it, `Malformed::Properties` |
| `StartEdge`, `EndEdge` | Nested edges that contradict, such as a control that starts `Here` around one that started `Earlier` | Left: a faulty provider can say it, and refusing would lose the text. Harmless, as edges are never compared |
| `StandIn` | A run of several characters | Left: a provider can give it; Core ignores the run's text |
| `Format` | A `None` that does not tell not asked, mixed and failed apart | Left: NVDA merges them too, and speaks nothing for each. All of them failing is the run's `Err` |
| `Format` | A mix no program shows, such as inserted text at heading 9 | Left: each attribute is the provider's word |

**Order**

| Rule | What keeps it |
|---|---|
| A start comes before its end, innermost ended first | An `End` names no control, so it can only end the last one opened; a stand-in has no end to misplace |
| A run goes on where the one before stopped | The program answers its loop's state and the next is made from it; the calls end a unit cut short at the last clean place they noted |
| Corrected before compared or spoken | The text phase's speech takes the corrected type, which only the correcting function makes |
| Measured before recorded | The roadmap's order |

**Threads and lifetimes**

| Resource | Thread | Owner, and until when |
|---|---|---|
| The provider's ranges and elements during the read | The outpost's worker, which may block | The step, or the outpost's table for those answered |
| Each control's reference | Core's thread; the outpost releases it on its worker | The job's answer. It is let go with the answer, and at most two answers are held in a loop |
| The memory of what was spoken | Core's thread | The text object's record |

**Failures**

| Failure | Becomes |
|---|---|
| `GetChildren` fails | That range is one plain run, its `Err` the call's reason; logged. A pending difference from NVDA, whose error rises |
| A control has gone when a run ends | Null in the answer; its start and end are dropped and its text stays; logged |
| The text's own element has gone before a run | The run fails whole; the calls then fail on it too, and the step answers that failure. The window is not marked classic |
| The enclosing element, or a parent's range, cannot be read | The walk up ends and what was found is used (NVDA, 776 and 791) |
| A child's range, or its cache in a program, cannot be read | The child is skipped (NVDA, 907), its text read with the text around it |
| A control's property fails | That property's `Err`, as in any read |
| One attribute fails | `None`, as in NVDA (`UIAHandler/utils.py:248`) |
| Every attribute fails | The run's `Err`, as for any plain run: Core speaks the text and leaves the last formatting as it was, so a failure is never spoken as "no bold". NVDA lets a failed `GetAttributeValues` rise out of the read (`UIAHandler/utils.py:265`). The ledger records it as pending when formatting is spoken |
| The application stops answering | The request's own outcome, as today |
| A later run fails, cannot import its ranges, or reads nothing | The calls read that unit from its start; logged, and the window is not marked classic |
| The first run reads nothing | The calls read the first unit; the window is not marked classic |
| Time runs short | The rest of the unit as the plain text already read, `Err(TimedOut)`; logged |
| The calls' first `GetText` fails | The step fails, as a plain read would |
| A later call on the text's own ranges fails | The rest of the unit as the plain text already read, `Err` with the reason, from the last clean place; logged (Claude, 2026-12-25) |

One quirk of NVDA is ported as it is: when the walk up ends early, NVDA still removes the last control found, taking it for the root (825).

**Test tools**

| Tool | What it can do that reality cannot | What it cannot do |
|---|---|---|
| mockapp with children of ranges | Answer children in an order no program gives; its cases are kept to orders seen in a capture | Word's own faults, such as the page as a cell's child, which its extension corrects |

## Tests

- **Unit, protocol:** decoding accepts each case under "How each case is represented", and refuses each value the table says it refuses, each broken once on purpose. Each of the two steps refuses the other's answer, and a control with a property missing. The `compile_fail` doctest holds the subject. With the tree view: the children and the parent of each node of a nested list, and 1,024 levels walked.
- **Unit, readers, over the scripted world:** NVDA's walk with a child cut at each side, before, after and empty; the only child being the element itself; a parent with no range; mixed formatting split by format, word and character; the cut at 2,048 controls inside two open ones; text 2,100 controls deep, spoken with its innermost 1,024, and the same with a link starting the line, which still answers 1,024 opening controls; a leaf with the text "OK"; a child that ends where the range starts and one that starts where it ends, neither answered; a range whose children fail, at the top and inside a control, with its text whole and the rest of the unit read; a control answered as null, with text, as a stand-in, and open at the clean place, its text whole each time; a line with no children, pinned at one crossing by the program and at 3 more calls without it. Over several runs: two answers joined; a second run that fails to import, with the window still read by programs; a run that reads nothing; and time running short before a run and during the calls, with the whole text answered and no crossing more; crossings of 5.6 seconds, where the line is still spoken.
- **Unit, Core:** each pass of a caret key's wait asks plain text, and the spoken read asks `ReadTextWithFormatting` of an element and `ReadText` of a classic edit control, both giving one type. With the text phase's memory: two texts deeper than 1,024 whose depths differ by one are aligned, and only the control that differs is spoken.
- **Program and calls alike:** the contract suite (`crates/verbatim-api-matrix/src/contract/`) gains the step's case, which its table row requires. The fields of the two ways are compared whole: one format; mixed formats; nested controls cut at each edge; an empty child in the middle, and first. Each is joined at every place where a run can stop, which must give the same list, one inside the split of an annotated stretch among them; and a page changed between two runs is read no further. Its comparison of `languages` goes with the field.
- **Instructions:** the program has a loop, so its length no longer bounds what it executes, as `crates/verbatim-live/src/program/tests.rs` assumes of today's. Those tests hold each branch of a pass to its declared cost, and the contract suite counts whole runs with `counting`, at a stop below 5,000, since counting doubles what is executed.
- **API matrix, mockapp:** a cached property that is an element; a link disconnected before the read, with the line's text whole by the program and by calls; one disconnected during a run, with the caret read in the same program still answered; the step over a line with a link, a picture, a nested list and two formats; the runs joined equal `GetText` of the range.
- **Replays:** Notepad and the text box, the ten scenarios' new recordings, with speech unchanged.
- **Word:** the read runs there as a program, like everywhere. It is first tried in a real Word by the office phase, since Word is not installed on the development machine.
- **Web pages, later:** Chrome and Firefox, in browse mode's scenarios and the matrix.
