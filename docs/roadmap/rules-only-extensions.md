# Rules-only extensions

Extensions that hold only rules, read from a folder beside Verbatim and reloaded while it runs, so that a correction for an application is written and tried with no build and no restart. It comes before the phase that needs the most corrections (Dickson, 2026-12-28).

Rules: [the rules of extensions](../design/extension-rules.md), the format and its meaning; [the extension system](../design/extensions.md), "Loading" and "What is built when"; [the typed protocol](../design/typed-protocol.md) and [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md). NVDA's corrections written in the format, none of them tried in its program, are in [their own folder](../porting/rules/readme.md).

Designs: owed before the build, a short one of the generations of rules and the reload, with `REVIEW.md`'s tables, reviewed once. If its review only adds or renames a field of a message, the build goes on and the report says so; if it changes what a message means, that part waits for Dickson (Dickson, 2026-12-29). Its model and its messages, which he approved, are in [the rules of extensions](../design/extension-rules.md), "When the rules change while Verbatim runs".

[The extension host](extension-host.md) keeps extensions with code, installing one, watching the folders and the reload key.

## The work

### The crates' names

- [ ] The four crates that end in `-rewrite` lose the ending, since the code they replaced is deleted (Dickson, 2026-12-29): `verbatim-core`, `verbatim-reader-rules`, `verbatim-listener-logic` and `verbatim-outpost-logic`, with every document that names them. A landing of its own, before anything else here and while no other work is open in them.

### The format

- [ ] A heading for each kind of rule, one form of `action`, and the names, refusals and messages that an adversarial review of the format changed ([the rules of extensions](../design/extension-rules.md), "The form to build"), before the items below. In one change, since tests load every example and every ported rule: the parser (`crates/verbatim-extension-rules`) and its cases, the 274 rules under `docs/porting/rules/`, by a script, and the examples of the design, of the Extensions guide and of the porting guide. `check_rules.py` and its tests go, since the parser makes the same checks: what only they check, such as how Verbatim's own rules are written, becomes a test in Rust first (Claude, 2026-12-29).
- [x] The rule types and the parser of `module.toml` with its load checks (`crates/verbatim-extension-rules`), which say when each rule is judged and what it reads. Its tests hold the cases of `docs/porting/rules/check_rules.py` and load every rule under `docs/porting/rules/`.
- [ ] What Windows answers for `window-focused` when another program is in front, tested before the matcher uses it. The matrix's test does not bring one in front, and another test suggests that the claim in the rules of extensions, that the fact stays true, is wrong; the three texts that say so are then corrected.
- [ ] `Rule::reads` names every read a rule costs before a focus is accepted, `attributes`, `window-focused`, `current-focus` states and `application-version` among them, and a new fact does not compile until it is placed. A program's version is read from the numbers its text starts with.
- [ ] An attribute's `missing = true` or `blank = true` does not count as the identifying fact that some rules need beside them ([the rules of extensions](../design/extension-rules.md), "What can be matched"; Dickson, 2026-12-28); the loader counts it today (`crates/verbatim-extension-rules/src/raw.rs`).

### One place for each fact

Before the corrections in code are moved:

- [ ] The reader rules' `WindowFacts` becomes `WindowNow`, the one description of a window as read, holding the protocol's own type for each fact.
- [ ] One file for each fact with a rule of its own in `verbatim-reader-rules-rewrite`: a row declares a property, and a rule's file holds its reads for each API and its tests. The compiler refuses a rule that leaves an API out by oversight, and only a row can make a rule's id.

### Loading and reloading

- [ ] The built-in modules' folder, `extensions/builtin/` (planned), beside the program in every copy, as `sounds` is, put there by the build. Core reads it as it starts, by the loader that later reads the developer folder and an installed extension's modules. A file with a mistake is refused whole, logged and spoken, and the other modules load. A test loads every file that ships. The reads are recorded, so a recording holds the files it ran with.
- [ ] Rules sent to the readers by generation, with the messages in the design: the listener has its rules before it listens, and an outpost with its program. Every event of the listener names the generation it was judged by, and Core judges it by the same one. The rules' types move to a small vocabulary crate of their own, since the protocol may not reach the logic crate that holds the parser (Claude, 2026-12-29).
- [ ] A reload by a request of the control protocol, for one module or all: the files are checked whole, a file with a mistake leaves its running version in place, and the answer says which modules were loaded or gives each refusal. The result is spoken too ([the extension system](../design/extensions.md), "Loading"). A `cargo xtask` command copies the edited files beside the running Verbatim, asks for the reload and prints the answer.

### Matching

- [x] The identity check for a repeated focus ([how it works](../../books/dev/src/explanation/design/focus-in-core.md), "A list item focused twice"): `settings_dialog` hears its list's item once.
- [x] The relatives NVDA takes by window (`crates/verbatim-reader-rules-rewrite/src/node/windows.rs`): a window reached by a relation, NVDA's usable windows as siblings, and an MSAA parent that skips its own window's object. The desktop is a parent that has none, which `context-menu-has-no-name` asks for.
- [ ] A walk past the edge of the program. `walk_step` ends at `ProcessBoundary`; Start's search results need the windows above described from Windows' state in the same request. NVDA asks that window itself, by either interface, so both answers are compared on a real Start menu.
- [ ] The matcher, and what the loader says of each rule logged ([the extension system](../design/extensions.md), "What is built when", which lists what this build settles). What else it needs:
  - *`application-version`,* which five of the rules use and nothing in Verbatim reads yet. The process that reads from the program reads it on demand ([the rules of extensions](../design/extension-rules.md), "What can be matched"), with this build or with the first rule that needs it, and it must be in the recording. It is a property of the control's window, asked in three places: by Core of the outpost before it judges an MSAA focus, by the listener's check worker for a UI Automation focus, and by the outpost as it chooses the interface. The program is the one that owns the window: the application inside a Store app's frame, not the frame. Office's four rules test only for versions that every supported Office reaches (10 and 16), so without those tests the fact is needed for `object-tree-level` alone, in Visual Studio and Management Studio, until [Word's module](office-word-outlook.md). For `windows-version` Core holds the build of Windows from its start (`Reducer::windows`).
  - *The limit of 1,000 other controls* a rule may look at ("Relatives are what Verbatim's reader gives" in the rules). The parser holds the number (`MOST_CONTROLS_SEEN`); the matcher counts, does nothing at the limit, and logs the rule and the control.
  - *Each control asked for each fact once in one read,* whichever rules, paths or judged controls want it, those the read already holds among them. Otherwise `parent.child` on each of 500 controls in a dialog asks 250,000 times.
  - *What a `redirect-focus` costs.* `Rule::reads` in `crates/verbatim-extension-rules/src/moment.rs` leaves out where the focus goes, so for `"active-child"`, which may look through 1,000 children, the log would say that nothing more is read.
  - *Long rows of siblings,* which `child`, `child-count` and `active-child` ask for: a remote program may read them in place of calls, by the two rules under "Rows of siblings" in [the extension system](../design/extensions.md), "What is built when".
  - *A parity entry for `redirect-focus = "ancestor"`,* which looks further than NVDA's four parents ("When the focus goes to an ancestor" in the rules; approved by Dickson, 2026-12-25).
- [ ] The facts by which a rule refuses a focus before the commit, carried by the candidate's one read ("Refusing a focus" in the rules of extensions). They cover NVDA's `shouldAllowIAccessibleFocusEvent` overrides in its application and toolkit code. What the build has to join (Dickson, 2026-12-25: with the matcher, since nothing asks for them before):
  - *Built already.* The candidate's read is `CandidateRead` (`crates/verbatim-core-rewrite/src/features.rs`), asked in `machinery/focus/candidate.rs` and, for a menu and for a focus Core looks for itself, in `machinery/focus/with_focus.rs`. The readers answer, for an MSAA object, `PropertyId::FocusInside` (the rules' `focus-inside`) and `PropertyId::WindowFocused` (`window-focused`) in any read, and `active-child` as `Relation::Names` with `NamedChild::Focused` or `Selected`, in a `PathFrom` step. All three have their cases in the real-API matrix, and no request of Core's names them yet. `Test` and `Condition` (`crates/verbatim-protocol/src/peer/condition.rs`) already let one step run only if an earlier one found an object with given values.
  - *Core first judges what the event itself carries,* the program, window and ids. For the rules still possible it adds to that one request the `ancestor`, `child`, `child-count`, `focus-inside`, `attributes`, `window-focused` or `current-focus` states they name, each under a condition that leaves its rule possible. With no such rule the request is as it is today, so no recording changes. A request holds 16 steps.
  - *Core checks a named child,* since some controls name a wrong one: that it is a child of the control, and says that it is focused or selected.
  - *Not read yet:* the child that a UI Automation element names as selected. `Relation::Names` answers "not there" for an element.
  - *Not reachable yet:* an ancestor in another program, which Start's results need; it waits for the walk past the edge of the program, above.
  - *To show in the tests:* that a control no rule names costs no further call, by the counts of a focus's calls, and the calls of each kind of rule against "What it costs" in the rules of extensions.

### What a rule's author sees

Before the first corrections are tried, since each is written from it (Dickson, 2026-12-28).

- [ ] `verbatim-inspect focus` prints, of the focus and each ancestor, the facts a rule can name, under the names rules use, so that a line can be copied into one: its states, which the control protocol sends and the command leaves out; its window's classes, real and corrected, and control id; its automation id, UI Automation class name and framework, or its IAccessible2 attributes; and each property a rule changed, with the rule's module and id and what the application had said. The control protocol gains the fields, on every entry of the ancestry (Dickson, 2026-12-29): `window_class`, seen and real; `control_id`; `identity`, which is UI Automation's automation id, class name, framework and control type, or MSAA's attributes, or a plain window's none; and `changed_by`, a list of the module, the rule, the property and what it was. A fact Core does not hold is read for the command alone, never with every focus.
- [ ] The log names the module and the rule that refused a focus or another event, or left its announcement out, with the control as far as it was read. A refused focus never becomes Core's, so `verbatim-inspect focus` cannot show it.

### The first corrections

- [ ] The rules to try first, each in its program, since each rests on a different part of the format:
  - `list-view-unfocused-state-change`, Select All in a long list view, which must cause no read;
  - `qt-application-focus-proves-nothing`, `qt-container-is-trusted` and `qt-container-focus`, in a Qt 5 list, with their time behind a key: VLC 3, which Dickson installs;
  - `acrobat-document-before-its-field`, tabbing through a form in Acrobat Reader, which Dickson installs;
  - `results-not-really-focused`, in Start's search;
  - `desktop-background-is-silent`, by Windows+D;
  - `help-keyword-list-focus`, in HTML Help's index;
  - `web-block-quote`, in Firefox and Chrome, and `chromium-figure`, in Chrome and Visual Studio Code. In a dialog's text both read IAccessible2's attributes, which the walk does not ask of its controls: a request of their own, of its sections and groups, brings them.

  Two that need Office are tried with [Word and Outlook](office-word-outlook.md). uTorrent's `list-focus-every-second` is not tried in its program, and its comment says so (Dickson, 2026-12-29).

Corrections in code today that have a rule. The code goes in the change that ships its rule, or one fact has two owners.

- [ ] `crates/verbatim-window-classes/src/lib.rs`:
  - `CLASS_MAP`, `inner_name` and `normalize`: `windows-forms-class`, `atl-class`, `toolkit-edit-class`, `toolkit-rich-edit-class`, `toolkit-rich-edit-20-class`, `rich-edit-50-class` and `scintilla-class`;
  - `GOOD`, `BAD` and `SHELL_ROOTS`: `windows-read-by-uia`, `windows-read-by-msaa` and `shell-windows-use-uia`. Core applies the last in every process, the rule in Explorer only.
- [ ] `provider_used` in `crates/verbatim-reader-rules-rewrite/src/node/choice.rs`: `list-views-by-msaa`. The code asks for the prefix `WindowsForms10.`, the rule for `WindowsForms`.
- [ ] The listener's drops in `crates/verbatim-reader-rules-rewrite/src/win_event.rs`: `excel-cells-proxied-events`, `ime-candidate-menus`, `desktop-and-taskbar-foreground` and `messenger-hidden-window`.
- [ ] `crates/verbatim-reader-rules-rewrite/src/values/uia_values.rs`: `dialogs-known-by-class`, `terminals-are-terminals` (not the console's half), `looping-selector-value`, and `search-fields-are-edit-fields` in part.
- [ ] `value_of` in `crates/verbatim-core-rewrite/src/objects/uia.rs`: `items-view-value-uia`. The reader answers the value, which a dump of the tree shows, and Core leaves it out, of the focus, its ancestors, a dialog's texts and a change of the value. `text_of` in `crates/verbatim-reader-rules-rewrite/src/values/table_facts.rs` leaves it out of a cell's header text too, which the reader joins.
- [ ] `TOAST_PARENT` in `crates/verbatim-core-rewrite/src/machinery/acceptance.rs` and `SHOW_CLASSES` in `verbatim-window-classes`: `notices-are-heard-to-appear` and `toasts-are-heard`.
- [ ] `focus_event`'s test of `bosa_sdm` in `crates/verbatim-core-rewrite/src/machinery/drain.rs`: `sdm-child-windows-are-not-focused`.
- [ ] `crates/verbatim-core-rewrite/src/objects/iaccessible.rs`: `tree-menu-item-is-a-tree-item`, in part, and `msi-dialog`. `is_generic_client` there names about 40 window classes whose clients are no generic ones; once rules or Core claim those clients, that they are claimed is the test, not their names.
- [ ] `ChromiumToggleButton` in `crates/verbatim-core-rewrite/src/objects/behaviours.rs`: `chromium-toggle-button-not-checkable`.
- [ ] `crates/verbatim-core-rewrite/src/features/own_program.rs`: `own-invisible-unknowns` and `own-invisible-unknowns-state`. Core tests its own process, the rule a program's name.
- [ ] A terminal's notifications, which repeat its output, are dropped in the listener (ADR 0003). `console-notifications` and `terminal-notifications` are the one place.

### Recordings

- [ ] Every committed recording made again, in one round, as the last work of the phase (Dickson, 2026-12-29): the rules' messages, the matcher's reads and the rule files of the corrections moved out of the code each change what a recording holds. The change that first stops the old recordings replaying deletes them and lists their scenarios in `crates/verbatim-scenario-replay/awaiting-recording.txt`; until the round, those scenarios are judged by their live runs. Each one's speech is then compared with its old recording's, from git, and any difference is reported.

## Verification

- No shipped rule has a unit test of its own, which would only say the rule again (Dickson, 2026-12-29): one test loads every file that ships, and a rule is judged in its program or by a scenario.
- The matcher and the layers by unit tests; the generations by tests of Core with a listener and an outpost that change over at different times, a focus told on each side of the change among them; the facts by the real-API matrix.
- One scenario that edits a rule, reloads it and hears the difference, with the focus moving during the reload.

## Exit

- A rule is edited and reloaded with no build and no restart, and no focus is lost during a reload.
- Every item checked or ruled, and the committed recordings, made again, say what they said before, or each difference is reported.
