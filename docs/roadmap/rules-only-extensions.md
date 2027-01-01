# Rules-only extensions

Extensions that hold only rules, read from a folder beside Verbatim and reloaded while it runs, so that a correction for an application is written and tried with no build and no restart. It comes before the phase that needs the most corrections (Dickson, 2026-12-28).

Rules: [the rules of extensions](../design/extension-rules.md), the format and its meaning; [the extension system](../design/extensions.md), "Loading" and "What is built when"; [the typed protocol](../design/typed-protocol.md) and [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md). NVDA's corrections written in the format that still wait are in [their own folder](../porting/rules/readme.md); the others ship in `extensions/builtin/`.

Designs: the generations of rules and the reload are built; their model is in [the rules of extensions](../design/extension-rules.md), "When the rules change while Verbatim runs". The matcher's steps and the version of a program are designed and reviewed, and become explanations as they are built.

The rest waits for [changes in few files](few-files.md) (Dickson, 2026-12-29). Rules for every step:

- The first rule of a new type takes at most 15 files and aims at 10, tests and documents counted; the next takes 2 to 6 (Dickson, 2026-12-29). The files are counted before the build from the types and signatures compiled alone. A step that passes the limit stops and is designed again; what is over it is not landed because it is written.
- Nothing is left out of the phase or moved later without Dickson's yes, though no shipped rule needs it yet.
- Applications nobody has thought of are what rules are for, so a fact of a window or a program is made cheap to add.

[The extension host](extension-host.md) keeps extensions with code, installing one, watching the folders and the reload key.

## The work

### The crates' names

- [x] The four crates that ended in `-rewrite` have lost the ending, since the code they replaced is deleted (Dickson, 2026-12-29): they are `verbatim-core`, the readers' shared crate (now `verbatim-reading` and `verbatim-reader-process`), `verbatim-listener-logic` and `verbatim-outpost-logic`, and every document names them so. A landing of its own, before anything else here and while no other work is open in them.

### The format

- [x] A heading for each kind of rule and one form of `action` ([the rules of extensions](../design/extension-rules.md), "A rule's parts"). Each kind is a type and a list of its own in a parsed module.
- [x] The rule types (`crates/deterministic/verbatim-rule-types`) and the parser of `module.toml` with its load checks (`crates/deterministic/verbatim-extension-rules`), which says when each rule is judged. Its tests load every rule under `docs/porting/rules/`. The judging is a crate of its own, `crates/deterministic/verbatim-rule-matcher`, which knows no parser.
- [x] What Windows answers for `window-focused` when another program is in front: no, once the window's thread has handled losing its place. The real-API matrix's test (`crates/verbatim-api-matrix/src/msaa/read_window_focused.rs`) brings one in front, and the rules of extensions, the Extensions guide and the property say so.
- [x] A program's version is read from the numbers its text starts with.
- [x] An attribute's `missing = true` or `blank = true` does not count as the identifying fact that some rules need beside them ([the rules of extensions](../design/extension-rules.md), "What can be matched"; Dickson, 2026-12-28).

### One place for each fact

Before the corrections in code are moved:

- [x] `WindowNow` (`verbatim-window-facts`) is the one description of a window as read, holding the protocol's own type for each fact.
- [x] One file for each fact with a rule of its own in `verbatim-reading` (`src/facts/`): a row declares a property, and a rule's file holds its reads for each API and its tests. The compiler refuses a rule that leaves an API out by oversight, and only a row can make a rule's id.

### Loading and reloading

- [x] The built-in modules' folder, `extensions/builtin/`, beside the program in every copy, as `sounds` is, put there by the build. Core reads it as it starts, by the loader that later reads the developer folder and an installed extension's modules. A file with a mistake is refused whole, logged and spoken, and the other modules load. A test loads every file that ships. The reads are recorded, so a recording holds the files it ran with.
- [x] Rules sent to the readers by generation, with the messages in the design: the listener has its rules before it listens, and an outpost with its program. Every event of the listener names the generation it was judged by, and Core judges it by the same one. The rules' types are a vocabulary crate of their own, `verbatim-rule-types`, since the protocol may not reach the logic crate that holds the parser (Claude, 2026-12-29).
- [x] A reload by a request of the control protocol, for one module or all: the files are checked whole, a file with a mistake leaves its running version in place, and the answer says which modules were loaded or gives each refusal. The result is spoken too ([the extension system](../design/extensions.md), "Loading"). A `cargo xtask` command copies the edited files beside the running Verbatim, asks for the reload and prints the answer.

### Matching

- [x] The identity check for a repeated focus ([how it works](../../books/dev/src/explanation/design/focus-in-core.md), "A list item focused twice"): `settings_dialog` hears its list's item once.
- [x] The relatives NVDA takes by window (`crates/deterministic/verbatim-reading/src/node/windows.rs`): a window reached by a relation, NVDA's usable windows as siblings, and an MSAA parent that skips its own window's object. The desktop is a parent that has none, which `context-menu-has-no-name` asks for.
- [x] A walk past the edge of the program, asked for by Core's rules (`UpBy::ParentPastEdge`): only for a rule about an `ancestor` that none in the application matches, and from the top one of those. It describes the windows above the edge from Windows' state, which Start's search results need. The first of them is the one that the parent below names, since Windows holds no parent or owner of a result's web view. NVDA asks that window itself, by either interface. On a real Start menu both agree with the walk about it: `Windows.UI.Core.CoreComponentInputSource` is not focused while the search box has the focus, when `Windows.UI.Core.CoreWindow` above it is, and is focused once the results page has it. UI Automation then still says that `CoreWindow` is focused, and the walk does not.
- [ ] The matcher, and what the loader says of each rule logged ([the extension system](../design/extensions.md), "What is built when", which lists what this build settles). What else it needs:
  - *The steps, in order:* one gate that every event passes, one statement of where each fact comes from, and the old entry for rules removed, with no change of speech; `refuse` and `allow-any-source` by what an event brings, and what the loader logs; `refuse`, `trust-focus` and `allow-repeat` by the object's facts, and an MSAA object's relatives; `use-inner-window`, which is built and not yet heard in Office; `refuse` at the turn by relatives, from one start, which is built; `silent` and `silent-in-speech`, which are built; `redirect-focus`, and the `active-child` of an element, which are built, with `graphical-table-to-its-selected-cell` left to be tried in its program before it ships, and `tray-toolbar-passes-its-focus` not shipped, since the taskbar of Windows 11 has no such window; the walk past the edge of the program, and the focused window in it; one place that corrects a control, then names, roles, states, level, position and presentation; behaviours; the controls of a dialog's text, which are built; `items-view-value-uia` and a header's text. A header's text by rules changes nothing heard until table cells are said. A path from many starts comes back, as a kind of step of its own, only if timing a rule's relatives over a dialog of 500 controls shows the need (Dickson, 2026-12-30).
  - *`application-version`,* which rules on a window and on a control both test. A program's version is read once and kept with what is known of the program, as NVDA keeps it on its app module (Dickson, 2026-12-29): `nvda/source/appModuleHandler.py:558`. The reader's worker keeps it, in an API of its own that callbacks cannot call, since the read may wait for the disk. A rule on a window that names it is judged where the window's provider is probed, so Core is told the answer and not the version; for a control's fact Core asks once and keeps it in its record of the program. No window, job or event carries it. Built: the version's read; `read-with` by it, for the rich edit fields of Office's programs, whose rules are unverified since Office was not installed; a rule on a control of either interface, with Core's record of the version, for `object-tree-level`, which is not tried in Visual Studio yet; and a rule on an event where the event waits, which no shipped rule uses, since every supported Outlook passes the test that `outlook.py` makes for its grids. `read-class-as` by it, which no ported rule needs, is with [the extension host](extension-host.md) ("For authors"). The tests for Office 16 stay in the rules, for a user with an older Office (Dickson, 2026-12-29).
  - *`windows-build`,* which `suggestion-count-is-named` and `clipboard-name-changes` test: built. One number, read as Core starts, kept with each generation of rules and sent with them, so that Core, the listener and each outpost judge by the same one. Both are shipped.
  - *The limit of 1,000 other controls* a rule may look at ("Relatives are what Verbatim's reader gives" in the rules). The rules' types hold the number (`MOST_CONTROLS_SEEN`); the matcher counts, does nothing at the limit, and logs the rule and the control.
  - *Each control asked for each fact once in one read,* whichever rules, paths or judged controls want it, those the read already holds among them. Otherwise `parent.child` on each of 500 controls in a dialog asks 250,000 times.
  - *Long rows of siblings,* which `child`, `child-count` and `active-child` ask for, are read by one call that lists them all and one for each control looked at. Remote programs for them belong to [UI Automation performance](uia-performance.md) (Dickson, 2026-12-30).
- [ ] The facts by which a rule refuses a focus before the commit ("Refusing a focus" in the rules of extensions). They cover NVDA's `shouldAllowIAccessibleFocusEvent` overrides in its application and toolkit code. What the build has to join (Dickson, 2026-12-25: with the matcher, since nothing asks for them before):
  - *Built already.* The candidate's read is `CandidateRead` (`crates/deterministic/verbatim-core/src/features/reads.rs`), asked in `machinery/focus/candidate.rs` and, for a menu and for a focus Core looks for itself, in `machinery/focus/with_focus.rs`. The readers answer, for an MSAA object, `PropertyId::FocusInside` (the rules' `focus-inside`) and `PropertyId::WindowFocused` (`window-focused`) in any read, and `active-child` as `Relation::Names` with `NamedChild::Focused` or `Selected`, in a `PathFrom` step. For a UI Automation element `Selected` is the first that its selection pattern names, and `Focused` is not there. All of these have their cases in the real-API matrix, and the rules on a focus ask for them, but never an element for its `Focused`. `Test` and `Condition` (`crates/deterministic/verbatim-protocol/src/peer/condition.rs`) already let one step run only if an earlier one found an object with given values.
  - *Built too:* `refuse`, `trust-focus` and `allow-repeat` by the object's own facts and by `current-focus`, in a request of the rules' own once the candidate's read has told the role and states ("Refusing a focus" says why it is a second one). With no rule still possible nothing is asked, so no recording changes. By the `ancestor`, `child`, `active-child` and `child-count` of the object too, each walk to its bound (`machinery/focus/rules_request.rs`). *Left:* the relatives at a place, such as `parent` and `first-child`, which are refused at load until a rule on a focus needs them.
  - *Core checks a named child,* since some controls name a wrong one: that it is a child of the control, and says that it is focused or selected.
  - *Left:* Start's results. Their three rules are written (`results-` in `docs/porting/rules/apps-m-to-z.rules.toml`), and the ancestor in another program is reached. They ship once a `msedgewebview2` process is named by the program it works for ([IAccessible2 and the injection helper](ia2-helper.md), Dickson, 2026-12-30), since the results page's windows are of that process.
  - *To show in the tests:* that a control no rule names costs no further call, by the counts of a focus's calls, and the calls of each kind of rule against "What it costs" in the rules of extensions.

### What a rule's author sees

Before the first corrections are tried, since each is written from it (Dickson, 2026-12-28).

- [x] `verbatim-inspect focus` prints each property a rule changed of the focus and each ancestor, with the rule's module and id and what the application had said ([Inspecting](../../books/dev/src/how-to/inspect.md)). The control protocol has the field `changed_by` on every entry of the ancestry (Dickson, 2026-12-29). A fact Core does not hold is read for the command alone, never with every focus.
- [x] The log names the module and the rule that refused a focus or another event, or left its announcement out, with the control as far as it was read. A refused focus never becomes Core's, so `verbatim-inspect focus` cannot show it. It is routine detail of the category `events`, which the level `debug` alone does not write: the listener's line for an event it refuses, of which Core is never told, and Core's for one it refuses, with whether the event or the object decided it, for a window's content put in a control's place, for a focus given to another control, where the control named is the one that reported it, and for an announcement left out, with how much of it. Core's line has the control's role, states and name as far as the judge of the rule held them, with no read made for the log, and the line of the job that the same trace starts has its window and program. The listener's has the kind of the event, its ids, the window and its class where they were asked, and of a UI Automation element the texts that the event brought: it holds no role, no states, and no name of an MSAA object.

### The first corrections

- [ ] The rules to try first, each in its program, since each rests on a different part of the format:
  - `list-view-unfocused-state-change`, Select All in a long list view, which must cause no read: it ships. In Notepad++'s list of three windows no such event came, so it did not act;
  - `qt-application-focus-proves-nothing`, `qt-container-is-trusted` and `qt-container-focus`, in a Qt 5 list: heard in VLC 3, in its playlist of 1,000 rows, where the last two act and say what NVDA says. The first only refused the focus of a button that the next key had left, which NVDA was not heard with. From the key to the speech, in a release build, against NVDA (2026-12-30): the first Tab to the playlist 43 to 61 ms against 161 to 252, the arrows, Home and End 18 to 34 ms against 35 to 48, and Shift+Tab back to it 254 to 304 ms against 171 to 204. That last is two asks of VLC for its selected row, about 80 ms each, one to let the focus in and one at its turn to hand it on. Left: whether the row that the first found is kept for the second;
  - `acrobat-document-before-its-field`, tabbing through a form in Acrobat Reader: in a form of one page the fields are said as NVDA says them, but as the window comes to the front the document's focus follows its field's and is said after it, since both are judged while the focus is still in the window before ([the ledger](../parity/focus-events.md#a-documents-focus-as-acrobats-window-comes-to-the-front)). Left: a form of several pages;
  - `results-not-really-focused`, in Start's search: it does not ship yet, and without it the results page is said after the search box and the suggestions are not. It waits for the page's process to be named by the program it works for;
  - `desktop-background-is-silent`, by Windows+D;
  - `help-keyword-list-focus`, in HTML Help's index: the list calls itself a pane on Windows 11, so neither the rule nor NVDA's own class acts;
  - `web-block-quote`, in Firefox alone, by Tab to a link in a quotation: "block quote" is said, as NVDA does, but by the role that Firefox 162 gives, and the rule did not act. In a dialog's text the attributes that it and `web-figure` need are asked of its sections and groups alone.

  Trying a rule in Chrome or Visual Studio Code waits for [browse mode](browse.md).

  Two that need Office are tried with [Word and Outlook](office-word-outlook.md). uTorrent's `list-focus-every-second` is not tried in its program, and its comment says so (Dickson, 2026-12-29).

Corrections in code today that have a rule. The code goes in the change that ships its rule, or one fact has two owners.

- [x] The class map and the lists of windows read through each API:
  - the class map and the unwrapping of a class: `windows-forms-class`, `atl-class`, `toolkit-edit-class`, `toolkit-rich-edit-class`, `toolkit-rich-edit-20-class`, `rich-edit-50-class` and `scintilla-class`;
  - the lists: `windows-read-by-uia`, `windows-read-by-msaa` and `shell-windows-use-uia`, the last in Explorer only.
- [x] The test for list views in `crates/deterministic/verbatim-reading/src/node/choice.rs`: `list-views-by-msaa`.
- [x] The listener's drops by a window's class: `excel-cells-proxied-events`, `ime-candidate-menus` and `desktop-and-taskbar-foreground`.
- [x] NVDA's rule for Windows Live Messenger's hidden window is not shipped, since the program is not supported (Dickson, 2026-12-29).
- [ ] `search-fields-are-edit-fields`: no code names its fields any more. It ships with the class `InputFieldWithSuggestions` ([focus](focus.md)), and with it an edit field that has no text pattern says a changed value, as NVDA has it (`nvda/source/NVDAObjects/UIA/__init__.py:2511`).
- [ ] `scintilla-is-an-edit-field`: waits for the class `Scintilla` ([text](text.md)). Its code, `plain_field` in `crates/deterministic/verbatim-reading/src/values.rs`, says what a hung window is, and no rule is on a plain window.
- [x] The value of an item of File Explorer, which is its name again: `items-view-value-uia`, for the focus, its ancestors, a dialog's texts and a change of the value. A cell's headers come with [table cells](focus.md).
- [x] A window that UI Automation names a dialog's class, and Windows Terminal: `dialogs-known-by-class` and `terminals-are-terminals` (not the console's half).
- [x] The windows whose appearing is heard, and toasts: `notices-are-heard-to-appear` and `toasts-are-heard`.
- [x] `focus_event`'s test of `bosa_sdm` in `crates/deterministic/verbatim-core/src/machinery/commands_and_events/msaa_events.rs`: `sdm-child-windows-are-not-focused`.
- [x] `crates/deterministic/verbatim-core/src/control_behaviours/iaccessible.rs`: `msi-dialog`.
- [x] The same file: `tree-menu-item-is-a-tree-item`. An item's place, level, check box, count and missing value stay the reader's.
- [ ] `is_generic_client` there names the window classes whose clients are no generic ones. A client that a rule gives a behaviour is none, whatever its class, so a name goes in the change that ships such a rule or has Core choose a behaviour for it.
- [x] The behaviour of a toggle button of Chromium in `crates/deterministic/verbatim-core/src/control_behaviours/behaviours.rs`: `chromium-toggle-button-not-checkable`.
- [x] `crates/deterministic/verbatim-core/src/features/own_program.rs`: `own-invisible-unknowns` and `own-invisible-unknowns-state`. The name of Verbatim's menu stays there.
- [x] A terminal's notifications, which repeat its output, are dropped in the listener (ADR 0003). `console-notifications` and `terminal-notifications` are the one place.

- [x] Every ported rule that Core and the readers can carry out ships, each not yet heard in its program marked "Unverified" in its comment (Dickson, 2026-12-30). Those left are in [their own folder](../porting/rules/readme.md), and each says there, or as it is loaded, what it waits for. A rule that waits for a feature is named by the roadmap item that builds it, in the phase that ships it.

### Applications on GitHub

- [x] End-to-end tests of applications as a job apart from the present end-to-end one, which it does not hold up: VLC alone, with `vlc_playlist`. Its version is pinned, and its archive is unpacked and cached.

### Measurements

- [x] What a flood of events costs a focus, to its speech, by MSAA and by UI Automation, and the event rates VLC and Acrobat Reader reach ([a flood that goes on](../../books/dev/src/reference/performance/readers.md#a-flood-that-goes-on)). Normal use shows no delay, so the item in [resilience and security](resilience.md) stays where it is.
- [x] What a refused notification of a terminal costs, measured with Windows Terminal itself ([a notification before a focus](../../books/dev/src/reference/performance/readers.md#a-notification-before-a-focus)), and Verbatim's start with every shipped rule ([what the rules cost](../../books/dev/src/reference/performance/core.md#what-the-rules-of-extensions-cost)), in a release build.

### Recordings

- [x] Every committed recording made again, in one round, as the last work of the phase (Dickson, 2026-12-29): the rules' messages, the matcher's reads and the rule files of the corrections moved out of the code each change what a recording holds. The change that first stops the old recordings replaying deletes them and lists their scenarios in `crates/verbatim-scenario-replay/awaiting-recording.txt`; until the round, those scenarios are judged by their live runs. Each one's speech is then compared with its old recording's, from git, and any difference is reported.

## Verification

- No shipped rule has a unit test of its own, which would only say the rule again (Dickson, 2026-12-29): one test loads every file that ships, and a rule is judged in its program or by a scenario.
- The matcher and the layers by unit tests; the generations by tests of Core with a listener and an outpost that change over at different times, a focus told on each side of the change among them; the facts by the real-API matrix.
- One scenario that edits a rule, reloads it and hears the difference, with the focus moving during the reload: `rules_reloaded`, extended. The reload's message and the moving focus race and both orders are right, so that step compares what is said and not its order.
- At the end, someone who has only the documents adds a fact and an action to the rules on a throwaway branch, and reports the files and what was hard to find.

## Exit

- A rule is edited and reloaded with no build and no restart, and no focus is lost during a reload.
- Every item checked or ruled, and the committed recordings, made again, say what they said before, or each difference is reported.
