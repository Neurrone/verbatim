# Landing the extension proposal

For a session that knows nothing of this work. Verbatim is to have extensions. Their simplest part is a **rule**: a correction of what one program reports wrongly, written in a file, `module.toml`, and applied by Core and the readers. `extension-proposal.md` ("the proposal") designs the whole system, and its section 4 the rules. Every correction in NVDA was tried in that format; the work is in a folder `sweep/`.

**The files are in a session's scratch folder,** `C:\Users\Dickson\AppData\Local\Temp\claude\s\730411422242\scratchpad\round2`, which a restart may clear. So the first step is to copy the files of the next section to the branch. If the folder is gone and they are not on the branch, only this document is left: the design must be rebuilt from the ADRs, and the rules from NVDA's source by "Where each file goes" and "What waits".

Repository paths were checked at b87c7ce81, on branch `docs/review-findings`. Numbers after "proposal" are its sections.

## Where each file goes

**Land:**

- **`extension-proposal.md`** to `docs/design/extensions.md`: the design. In the present tense, without the word "proposal" and without sections 14 to 17. Its open decisions go to "Waiting for Dickson" in `docs/roadmap/extension-host.md`. When built, it becomes `books/dev/src/explanation/design/extensions.md`.
- **`rule-format.md`** to `books/extensions/src/reference/rules.md`, with proposal 4's "What can be matched" in `matchers.md` beside it and the manifest's keys in `manifests.md`: what an author reads. After Dickson has seen what changed, listed in `sweep/for-dickson.md`.
- **The rules,** `sweep/` `apps-a-to-l`, `apps-m-to-z`, `handlers`, `msaa`, `shared` and `uia` with the ending `.rules.toml`, to `docs/porting/rules/`: 235 rules, each with NVDA's lines and what is heard. The phase "Events and objects" (`docs/roadmap/events-objects.md`, "Rules for corrections") moves each into its module under `extensions/builtin/` as it is built and tried in its program; then the file here goes. None has been tried in a program.
- **`sweep/not-shipped.rules.toml`** beside them: 41 rules, 29 for programs out of scope and 12 for five programs whose scope no record settles. They are test cases for the parser. Deleted with the others.
- **`sweep/check_rules.py` and `check_rules_test.py`** beside them: section 4's load checks as a program, with a valid case for each action and a broken one for each check. The Rust parser's tests take over those cases; then both go.
- **The rows of `sweep/*.verdicts.tsv` whose verdict is `code` or `rule-and-code`,** in one file `docs/porting/rules/hooks.tsv`: 159 rows, each an NVDA function, the hook that replaces it, and how. The phases that write application modules (`windows-builtins.md`, `third-party-builtins.md`, `office-excel.md`, `office-word-outlook.md`) need them. Each row goes when it is built.
- **`docs/porting/rules/readme.md`,** new and short: what these files are, how to run the checker (`python -I check_rules.py *.rules.toml`), and when each goes. `docs/readme.md` links it.
- **`extension-cases.md`,** only its parts "Needs code", "Office's chart keys" and "Waits for a later piece", each case to its application's item in the roadmap.
- **`crossing.md` with its code and results,** `..\work-crossing` without `target` and the logs, to `experiments/what-calling-an-extension-costs/`: a standing decision cites it.

**Delete once the above is on the branch:** every other file of `sweep/`. Their unique content is in this document or in the proposal:

- `decisions.md`: the forms added are proposal 4, those for later proposal 7, those refused "Differences" below. In the rules' comments, a mention of it becomes a mention of the design.
- The other verdict rows: that a unit is Core's, waits for a phase, or needs nothing. `docs/porting/port-list/` already gives each unit its phase; "What waits" below has what it lacks.
- `against-decisions.md`, `recheck.md`, `overlaps.md` and `overlaps.py`, `rewrite-notes.md`, `for-dickson.md`, the reviews, the briefs, the unit lists and the scripts that count them.

Also deleted: the reviews `extension-fable.md`, `extension-review.md`, `extension-review-2.md`, `format-review.md` and `format-review-2.md`, and every file whose name holds `-before`. The other files of the scratch folder belong to other work.

## Waiting for Dickson

- *2a:* five additions to what Core asks. *2b:* a built-in refusal by an event's own facts may be judged by the listener. *2d:* whether rules reach the text of a document. All are in proposal 16.
- Whether an extension's rules or Core serve the sign-in and lock screens (`docs/roadmap/secure-screens.md`, line 13). Four rules wait for it: `sign-in-window-is-a-dialog`, `sign-in-window-passes-its-focus`, `lock-screen-is-content`, `frame-before-the-lock-screen`.
- The scope of Miranda, Loudtalks, Azardi, Tween and the old calculator. Recommended: leave them out.

The format itself he approved on 2026-12-24.

## Order

1. Copy the files.
2. Decision 2a and ADR 0007's clause, once approved: they block the skeleton.
3. `docs/design/extensions.md`, with the parts to keep merged in; then the two old designs deleted.
4. The roadmap, porting guide, ADRs, security model and parity ledger.
5. The Extensions guide's notice, and the links.

## What Core asks: `docs/roadmap/skeleton.md`, "The common reads"

- **The UI Automation class name with a followed control's changes.** WPF's text view reports name and state changes every second (`nvda/source/NVDAObjects/UIA/__init__.py:2841`), and only its class tells it apart.
- **A window's control id.** Media Player Classic (`nvda/source/appModules/mplayerc.py`), Outlook, Word's spelling field and Explorer tell windows apart by it. Windows answers it.
- **The class of a control's parent window.** Explorer's address bar (`nvda/source/appModules/explorer.py`, `event_NVDAObject_init`) and Excel need it. Events already carry it; reads of a control do not.
- **Only when a rule names them:** whether something inside an object has the focus, and the child a control names as focused or selected. Users and costs are in decision 2a.
- *Already on the approved list:* whether an MSAA focus's window has its thread's keyboard focus.

## What ADR 0004 must gain

`books/dev/src/reference/adr/0004-focus-validity.md`, once the rule format lands:

- **A candidate's request also carries what the rules need.** Core first tests the rules on what the event carries. For those still possible it adds their ancestor, child, focus-inside, attributes, window focus and current focus's states to the candidate's one request, each a step that runs only if a `Test` step finds the role and states the rule needs. The protocol can say this today (`Condition` and `StepHolds`, `crates/verbatim-protocol/src/peer/condition.rs`; `runs`, `crates/verbatim-reader-rules-rewrite/src/execute.rs`), with matchers on equal values, not on parts of a text. A test reads role and states again, two calls in MSAA. So there is no second request and no new waiting state. A caret key's confirming read is that same request.
- **New rows of the definition of validity,** in this order: a `refuse` on the event's own facts; where the event comes from, lifted by `accept`; the read; `use-inner-window`; every other `refuse`; the focused state, lifted by `trust-focus`; the duplicate test, changed by `allow-repeat`.
- **`allow-repeat` widens the identity check.** For a control so marked, the same ids no longer decide, child id 0 included; the check for items does. In UI Automation it lifts the runtime-id test.
- **No rule causes a read of an event's control.**

**Not in the rewrite's code yet:**

- The identity check itself; `last_focus.rs` has only NVDA's test by ids. Until it is built, a focus on an `allow-repeat` control is never a repeat.
- The two answers above, and the third already approved.
- *A walk past the program's edge.* `walk_step` ends at `ProcessBoundary`. Start's results need the windows above described from Windows' state in the same request, with `focused` for the window that has the keyboard focus. NVDA asks that window itself, by either interface, so compare both answers on a real Start menu.
- The relatives `relations.rs` marks `TODO(port)`: a window reached by a relation, NVDA's usable windows as siblings, and an MSAA parent that skips its own window's object. Until then the desktop is no parent, so `context-menu-has-no-name` does not match.

## Rules whose Core or reader code goes when they ship

27 rules repeat what code does today. The code named goes in the same change, or one fact has two owners.

- **`crates/verbatim-window-classes/src/lib.rs`**, `CLASS_MAP`, `inner_name`, `normalize`: `windows-forms-class`, `atl-class`, `toolkit-edit-class`, `toolkit-rich-edit-class`, `toolkit-rich-edit-20-class`, `rich-edit-50-class`, `scintilla-class`.
- **The same file,** `GOOD`, `BAD`, `SHELL_ROOTS`: `windows-read-by-uia`, `windows-read-by-msaa`, `shell-windows-use-uia`. Core applies the last in every process, the rule in Explorer only.
- **`crates/verbatim-reader-rules-rewrite/src/node/choice.rs`**, `provider_used`: `list-views-by-msaa`. The code asks for the prefix `WindowsForms10.`, the rule for `WindowsForms`.
- **`crates/verbatim-reader-rules-rewrite/src/win_event.rs`**, the listener's drops: `excel-cells-proxied-events`, `ime-candidate-menus`, `desktop-and-taskbar-foreground`, `messenger-hidden-window`.
- **`crates/verbatim-reader-rules-rewrite/src/values/uia_values.rs`:** `dialogs-known-by-class`, `terminals-are-terminals` (not the console's half), `items-view-value-uia`, `looping-selector-value`, `search-fields-are-edit-fields` (in part).
- **`crates/verbatim-core-rewrite/src/machinery/acceptance.rs`**, `TOAST_PARENT`, and `SHOW_CLASSES` of `verbatim-window-classes`: `notices-are-heard-to-appear`, `toasts-are-heard`.
- **`crates/verbatim-core-rewrite/src/machinery/drain.rs`**, `focus_event`'s test of `bosa_sdm`: `sdm-child-windows-are-not-focused`.
- **`crates/verbatim-core-rewrite/src/objects/iaccessible.rs`:** `tree-menu-item-is-a-tree-item` (in part), `msi-dialog`.
- **`crates/verbatim-core-rewrite/src/features/own_program.rs`:** `own-invisible-unknowns`, `own-invisible-unknowns-state`. Core tests its own process, the rule a program's name.

**Decided but not wired into the rewrite today:**

- *Terminal notifications.* ADR 0003 says that the listener drops them, but `ignores_notifications` (`crates/verbatim-uia/src/map.rs`, 423) is called only by its tests. `console-notifications` and `terminal-notifications` become the one place, judged in the listener (proposal 4, "When each rule is judged"), and the function goes.
- *Direction marks.* `docs/parity/text.md`, line 121, has them removed from every name, value and description. Only the old `crates/verbatim-uia` does it. The rewrite's readers must, since no rule does.

## Differences from NVDA for the parity ledger

Pending until Dickson rules, each recorded when its rule or hook is built:

- *Focus.* A focus sent twice for one move of an `allow-repeat` control is said once. A list item that one of Office's dialogs reports without the keyboard is not announced in Outlook (`lists-are-trusted` with `sdm-focus-elsewhere`).
- *Notifications* marked "most recent" stop earlier speech, also in Voice access and Explorer.
- *Word's old spelling field* has the dialog's label as its name, and MSAA's place on the screen.
- *The emoji panel* is not announced as it opens when Explorer sends the event.
- *Adobe Acrobat and similar fields:* a selection is spoken if the field reports its caret, where NVDA is silent.
- *Task Manager:* a part inside a content container in a layout row is found under the mouse.
- *MMC's disk view:* a focused cell beats the selected one.
- *A page's figure* whose tag is written in mixed case is not called a figure.
- *Order:* an installed application module beats installed any-application ones, where NVDA's global plugins have the last word; a `refuse` stops hooks NVDA would still call; two class names are unwrapped differently (all proposal 4).

## What waits, beside what the port list says

NVDA corrections that no rule or first hook can carry, by the piece they need and the file that plans it:

- **Office's object models** (`office-excel.md`, `office-word-outlook.md`): most of Excel, Word, Excel's charts, PowerPoint and Outlook.
- **Office's second set** (`office-second-set.md`): *commands on one control,* also for Winamp and Eclipse; *controls a module makes up,* for Excel, its charts and PowerPoint; *a module's own text; waiting after a key; sending keys; window messages; the mouse beyond a click,* also for Explorer's tray; *setting the focus,* for Bookshelf and Word's protected documents. New there: send a key, wait until a read differs, the time ends, a key is pressed or a focus arrives, then say which; the control at a place on the screen; asking Windows again which control has the focus.
- **Code for every program** (`extension-scope.md`): the child of a Qt window that holds nothing else gets the focus (`qt.py` 34 to 57), without which you hear the window; the description of Windows Forms' menu items; list items without column support.
- **Browse mode** (`browse-documents.md`): Visual Studio Code's document that must not be browsed; wxWidgets' web views; HTML Help's list, whose neighbours must never be asked for; a page's text corrected as NVDA's buffer does (decision 2d).
- **Text** (`text.md`): which reader gives a control's text, for DevExpress and Scintilla; direction marks in a field's text (Explorer's property windows, `dllhost`); TeamTalk's encoding.
- **The display model** (`display-model.md`): the drawn text of owner-drawn lists; MMC's nameless tool tips; mIRC, FastLog Entry, Mintty and SecureCRT.
- **Tables** (`text.md` and `browse-documents.md`), **input composition** (`ime.md`), **Java** (`java.md`), **maths** (`maths.md`): as their files say.
- **Winamp's playlist:** decision 12 of proposal 16.

## Replaced whole, then deleted

### `docs/design/rewrite/extensions-design.md`

Not in the proposal, to be kept:

- Section 3: the recogniser and speech-text stage kinds, and synthesizer instances.
- Section 4: application identity; at most one installed extension per application; the staging folder.
- Section 5: warnings for clipboard and network together, and "moves the caret in it"; re-consent for a new flow; native code's rules.
- Section 6: "The messages", "Records in Core", "The host's reducer", "Held views and generations"; per-instance memory limits. To be reconciled with proposal 8.
- Section 7: the loader thread, reload in developer mode, the spoken load failures.
- Section 8: "The event kinds" (`window-opened`, `shown`, `item-status`, `application-gained` and the rest, with the order of the last two against the focus commit); provenance in the focus report.
- Section 9: `hand-on`, `raise` and `navigate`, for their first users; "The speech-text stage", whole.
- Section 10: multi-press and held list dialogs; commands on caret keys; `pass-through` order; held keys ahead of a command.
- Section 11: "Cancellation" and "Bounds".
- Section 12: "Typed reads in one request", because `docs/design/typed-protocol.md` cites it; first decide what that page keeps.
- Section 13: each effect's owner; `set-own`; `[typing-echo]`'s form.
- Sections 14 and 15: the data folder; strings and message ids.
- Section 16: WIT as the single source; WASI under `wasm32-wasip2`; Fluent and the SDK's licence.
- Section 17: contract tests, live tests, Wasmtime in replay.
- Section 20: the built-in modules' list, with each module's rules and hooks.

### `docs/design/rewrite/extension-api-additions.md`

Not in the proposal, to be kept:

- Section 2, "Text": the guest interface and its gaps, for `docs/design/rewrite/text-interface.md`.
- Section 3: the lock keys and modifiers a guest can see.
- Section 4: `copy-text`'s announcement and result.
- Section 6: the survey of NVDA's events and the kinds' users.
- Section 7: `choices`, `when`, and public setting names.
- "Worked examples": Calculator.

## Replaced in part

- `docs/porting/extensions.md`: "Core or extension" (NVDA's placement as the tie-breaker); "Writing a module" (focus vetoes in the listener, `on-focus`, `ends-on`, following hooks, the context, sixteen typed steps). Keep "A built-in's folder", "Verifying a built-in", and mirroring NVDA's names and order.
- `docs/roadmap/extension-host.md`:
  - "Waiting for Dickson": replaced by the proposal's open decisions.
  - "The extension machinery": the items on relatives in matchers, readers' rules, hosts, protocol steps, Core's enforcement (18 operations), the breaker, loading, rules as data, focus vetoes, registration matching, hooks, command order, effects, and starting with extensions off.
  - Keep the rest, among them packaging, folders, objects an extension supplies, DLL copies, recording, fault finding, "Security", "Global commands in Core", "Installing extensions" and "Verification".
- `docs/roadmap/events-objects.md`, "Rules for corrections": the last queued focus's facts leave the list, since no rule needs them (ADR 0004); the renamed facts and the ones read on demand (proposal 4); Windows Forms' and ATL's class names; the points to settle in the build (proposal 13, step 2), the two value behaviours among them; the task switcher and search suggestions move to the skeleton (proposal 10).
- `docs/roadmap/skeleton.md`, "The common reads": the additions above; the task switcher's and search suggestions' corrections (proposal 10).
- `docs/roadmap/browse-documents.md`, `docs/roadmap/text.md` and `docs/roadmap/display-model.md`: the pieces `extension-cases.md` says rules wait for.
- `docs/roadmap/extension-host.md`, "The extension machinery": recording every scenario again when rule sets are numbered (proposal 10).
- `docs/parity/`, each when it is built: installed application modules beating installed any-application ones, where NVDA's global plugins have the last word; a `refuse` stopping hooks NVDA would still call; and the two class names unwrapped differently (all proposal 4).
- `docs/roadmap/office-second-set.md` and `docs/roadmap/extension-scope.md`: what waits, against proposal 13.
- `books/dev/src/reference/adr/0003-readers-tell-core-asks.md`, "Extensions": one read per extension; the short bound on a hook; reading across a built-in's application. Keep the rest.
- `books/dev/src/reference/adr/0007-the-rewrite.md`, "What lives in Core and what in extensions": the listener's early drop, for built-in rules only, as the exception to Core judging a refusal; "Limits", the wait of a holding call.
- `docs/design/security-model.md`: A6 and A9 (deadlines, the built-ins' breaker), A8 (built-ins stay on), X4 (host lifetime, who enforces), the 2026-11-06 list. Add that installed rules and hooks never apply to Verbatim's own processes (proposal 9). Keep the rest, which the proposal does not repeat.

## The Extensions guide

`books/extensions/src/`: every page predates the rewrite. Mark it out of date now, in `introduction.md`; rewrite it with the extension host phase. Keep from it:

- `reference/capabilities.md`: the install dialog's wording.
- `reference/rules.md`, "Order and conflicts": the focus report's example.
- `reference/rules.md` and `reference/matchers.md`: nothing else; their forms, `subject`, `regex` and property names are replaced by `rule-format.md`.
- `reference/limits.md`, "Resources" and "Packages".
- `explanation/security-model.md` and `explanation/reliability.md`: the reasons given to authors.
- `tutorials/`: the shape of each.

Also check `books/user/src/how-to/extensions.md`, `books/user/src/reference/extension-install-dialog.md` and `books/user/src/explanation/extensions-and-privacy.md` against proposal 9 and 12.

## Links to repoint

- `docs/readme.md`, `docs/roadmap.md`, `docs/design/rewrite/readme.md`, `docs/design/typed-protocol.md`, `docs/porting/state.md`.
- `docs/roadmap/extension-host.md`, `ocr.md`, `office-second-set.md`, `skeleton.md`, in `docs/roadmap/`.
- `books/dev/src/explanation/architecture.md` (D6 and "Extensions"), `books/dev/src/reference/glossary.md`, ADR 0007.
