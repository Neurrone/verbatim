# Extensions and built-ins

Part of [the porting guide](readme.md). How to decide that an NVDA behaviour is an extension, and how a built-in module is laid out and written. The model is [the extension system](../design/extensions.md) and [the rules of extensions](../design/extension-rules.md), whose choices marked open wait for Dickson; [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md) wins where they differ.

## Core or extension

- Anything an NVDA add-on could implement through Verbatim's extension API is an extension. What add-ons build on stays in Core. Anything on the hot path stays in Core: key intake, caret and typing echo, event intake and the queue, event speech, and the speech pipeline.
- A correction for one application or for a UI framework's bug is an extension, wherever NVDA keeps it ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "What lives in Core and what in extensions"). Where Core needs a mechanism for it, the mechanism has a neutral name and the extension's rule says which controls need it.
- Where neither rule settles it, NVDA's own placement does: a behaviour in an app module is an extension; one in `eventHandler`, `api`, `NVDAObjects`, the API handlers, `review`, `speech`, `sayAll`, `braille` or the keyboard handler stays in Core.
- Core is kept as small as possible. The port list classes every item as Core or extension, with its reason; follow it, and report an item you believe is misclassed rather than moving it.
- Review and navigation commands, say-all's commands, the status bar, previous and next command, toasts and help balloons stay in Core until Dickson decides whether they move.
- An extension that needs something the extension API does not offer: write `TODO(port): needs <import or hook>` and report it; every addition to the interface goes to Dickson, as one list per phase.

## A built-in's folder

- A built-in extension groups related commands and modules by theme, never one command per extension: global commands by what they report (window and focus reports; time, date and battery; spoken text and the clipboard), and application modules one extension per application, or per family where NVDA's modules share code. [The Windows built-ins phase](../roadmap/windows-builtins.md) and [the third-party built-ins phase](../roadmap/third-party-builtins.md) give the grouping.
- Each extension lives in `extensions/builtin/<extension>/`, named after its application (`explorer`, `calculator`) or its theme. Within it, each module keeps the order of the NVDA module or script range it ports, so the side-by-side review holds.
- The folder holds `module.toml`, the guest's source (its crate in the guest workspace), its `locale/` strings, its tests through the guest test helper, and `scenarios/` with each scenario file, its recordings and its snapshot.
- Built-ins are GPL tier and may port NVDA's module; the API crate and the SDK are original code.

## From NVDA's pattern to a rule

A correction in an app module, or in a class NVDA chooses by a raw fact such as a window's class, is a rule. Each example is a rule's id, in `extensions/builtin/` or, while it waits, in [the rules for NVDA's corrections](rules/readme.md). [The rules of extensions](../design/extension-rules.md) says what each word means, and [the extension system](../design/extensions.md), "Finding your way from NVDA", has the rest of an app module: hooks, calls, and how a match says NVDA's tests.

| NVDA | The rule |
|---|---|
| `windowClassMap`, `normalizeWindowClassName` | `read-class-as`: `toolkit-edit-class` |
| `isGoodUIAWindow`, `isBadUIAWindow`, `goodUIAWindowClassNames`, `badUIAWindowClassNames` | `read-with`: `shell-windows-use-uia`, `windows-read-by-msaa`. A choice by a user's setting is Core's |
| `findOverlayClasses`, `_staticMap`, `chooseNVDAObjectOverlayClasses`, `event_NVDAObject_init` | a control rule whose match is the choice and whose action is what the class overrides, by the rows below. For what the class does: `add-behaviours`, `tree-menu-item-is-a-tree-item`; `clsList.remove` is `remove-behaviours`, `aria-dialog-has-no-text`. What no rule can say is `on-node`, with the extension host |
| a choice by `productVersion` or `winVersion.getWinVer()` | `application-version.at-least`, `object-tree-level`; `windows-build.at-least`, `clipboard-name-changes`. A test that every supported version passes is left out. A rule judged as an event arrives, such as any on a UI Automation focus but `silent`, `silent-in-speech` and `redirect-focus`, cannot name the program's version |
| `initOverlayClass` that binds gestures | no rule: a command, with the extension host |
| `role`, as an attribute of the class, set in `event_NVDAObject_init` or by `_get_role`; so for each property below | `set.role`: `task-list-icon`. The new role brings no behaviour, so a dialog also adds `dialog`: `delphi-dialogs` |
| `_get_states` | `add-states`, `remove-states`: `chromium-toggle-button-not-checkable` |
| `_get_name`, `_get_value`, `_get_description` | none: `clear`, `console-has-no-name`, `items-view-value-uia`, `netui-page-has-no-description`. Another text of the control or of a neighbour: `set` with `from`, `drop-down-is-named-by-its-label`. Without its `&`: `transform`, `button-names-without-ampersands`. The module's own words, `{ message = .. }`, and a text worked out, by `on-node`, come with [the extension host](../roadmap/extension-host.md) |
| `_get_positionInfo` | `clear = "position"`: `sdm-position-only-in-lists`. `set.level`: `object-tree-level`. No rule sets the position or the count |
| `presentationType` | `set.presentation`: `web-wrapper-is-layout` |
| `isPresentableFocusAncestor` | `set.announced-as-container`: `task-list-is-not-a-container` |
| `_get_keyboardShortcut`, `_get_roleText`, `_get_childCount`, the row, column and header getters, and any other | no rule: `on-node`, or a property that a rule can correct is added ([A property that a rule can correct](changes.md#a-property-that-a-rule-can-correct)) |
| `_get_container`, `_get_parent` and the other relations | no rule: the tree is the reader's. Where NVDA overrides one only to leave a container unsaid, the row above |
| `shouldAllowIAccessibleFocusEvent` | false: `refuse`, `acrobat-document-before-its-field`. True: `trust-focus`, `acrobat-document-is-trusted` |
| `shouldAllowUIAFocusEvent` | false: `refuse`, by what the event carries, `console-window-focus`. True: no rule, since `trust-focus` is for MSAA; the one class that needs it is in the reader (`focus_reads`) |
| `shouldAllowDuplicateUIAFocusEvent`, `isDuplicateIAccessibleEvent` | `allow-repeat`: `excel-cell-focus-repeats`, `spelling-error-repeats` |
| `focusRedirect`, or an `event_gainFocus` that only gives the focus to a child | `redirect-focus`: `qt-client-with-one-widget`, `help-keyword-list-focus` |
| `SDMChild`, a real field inside a dialog's own window | `event = "use-inner-window"`: `office-dialog-field`, for built-in rules alone |
| `event_gainFocus` that returns and says nothing | `silent`: `staging-windows-are-silent`. A `reportFocus` that does: `silent-in-speech`, `syslink-container-focus` |
| any other `event_` that returns early, `shouldProcessUIAPropertyChangedEvent` | `refuse`, with `property` for one property: `clipboard-name-changes`. By a control around it, only for a change of the focus or an ancestor; for a live region with [browse mode](../roadmap/browse.md) |
| an `event_` that speaks, or passes the event to another object | no rule: `on-event`, with the extension host |
| `requestEvents`, the exceptions of `shouldAcceptEvent`, a true `shouldProcessUIANotificationEvent` | `allow-any-source`: `toasts-are-heard`, `voice-access-is-heard`. It lets the event in; what is said of it is Core's, for [alerts and toasts](../roadmap/focus.md) and [live regions](../roadmap/browse.md) in their phases |
| `TextInfo` chosen by class | `read-class-as` where the window is really an edit, rich edit or Scintilla field; otherwise `read-text-with`, with [the text phase](../roadmap/text.md) |
| `sleepMode`, `disableBrowseModeByDefault` | the module's declarations `sleep-mode` and `browse-mode = "off"`, refused until Verbatim has each |

A file with a word that Verbatim cannot act on yet is refused whole, naming the word. What Verbatim can act on is said in code: [`source.rs`](../../crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/rules/source.rs) for each fact, action and event at each moment, `Core::supported` in `rules.rs` above it for windows and the listener, and `Is::named` in [`behaviours.rs`](../../crates/deterministic/verbatim-core/src/control_behaviours/behaviours.rs) for behaviours.

A row that needs a fact or an action the rules lack starts at [Adding a fact or an action](../../books/dev/src/how-to/adding-to-rules.md).

### When it is code

- **A behaviour of its own kind:** handlers or state that Core does not have. Core gets a variant of `Is` under a neutral name ([A behaviour of the focus](changes.md#a-behaviour-of-the-focus)), and a rule adds it to the controls NVDA names.
- **What must see events in order,** or ask whether another waits: a rule judges one event by itself.
- **What needs a read no fact gives,** such as an annotation, or joins texts. A fact other rules could use is added instead ([A fact that a rule can name](changes.md#a-fact-that-a-rule-can-name)).
- **What depends on a user's setting or the keys held down.**

In a built-in such code is a hook, named in `hooks.tsv`.

### Before a rule ships

- Its comment cites NVDA's lines, read at the class and at the place that chooses it, since each holds part of the condition, and says what is heard.
- It takes nothing away that Verbatim says nowhere else yet: NVDA clears a list view item's description because its name has the columns, so that rule waits for the columns.
- No part of NVDA's fix that makes the rest safe is left out: Excel's validation list is read through UI Automation only together with a parent that does not lead back to it.
- Its role or class rules out an ordinary focus before a relative or another fact read on demand is asked, since each is a call into the program.
- Code that decides the same fact goes in the same change, or the fact has two owners.
- It names no class, build or version that only an older Windows or an obsolete program has.
- It is tried in its program ([Try a rule without a build](../../books/dev/src/how-to/rules.md)) and heard beside NVDA. Until then its comment says "Unverified" and why. A difference from NVDA has its parity entry.
- It leaves `docs/porting/rules/` in that change, with its row of `hooks.tsv` where no code is left to write.

## Writing a module

- Data first: a rule in `module.toml` wherever one can say it, since Core and the readers apply it with no crossing. Most of NVDA's corrections are written already: start from [the rules for NVDA's corrections](rules/readme.md), and from `hooks.tsv` beside them, which names the hook for each NVDA function that needs code.
- Hooks, commands and guest code wait for [the extension host](../roadmap/extension-host.md); the bullets below are its design.
- `on-event` for a focus runs after the focus is committed, as NVDA's `event_gainFocus` does.
- A hook is registered narrowly, by kind and matcher, and its matcher names only what the event already carries. The event waits for the hook, until the user does something; `on-cancel` says what happens to the event then, and is written where NVDA's handler needs other than `pass`.
- Guest code mirrors NVDA's module: each hook's function keeps the NVDA handler's name in snake case (`event_name_change`, `script_calculator_result`), in NVDA's order, with its source cited ([Where NVDA's code goes](map.md#matching-nvdas-structure)).
- The event, the focus and the foreground are handles whose values the host already has, so using them makes no read. Anything else is one of the seven read functions, each one request ([the extension system](../design/extensions.md), "Reads").
- Every effect is judged by Core in turn, by the key fence, attention, the lock-screen rule and the announcement it belongs to. `event.pending` is as fresh as the call's last read, so check it where NVDA calls `isPendingEvents` ([the extension system](../design/extensions.md), "Hooks").
- A command does not hold the queue; its speech is judged by the key fence. A command whose key must pass through takes `pass-through = true`, and its call is due before the events its key causes.
- An instance's memory is its state, one instance per process for an app module, lost at reload and at the instance's end; persistence is explicit. Sharing across an application's processes, which NVDA's module attributes give, is a difference the parity ledger states.
- A built-in that ports an NVDA behaviour speaks NVDA's English text, from its own `locale/`.

## Verifying a built-in

A rule has no unit test of its own, which would only say it again: one test loads every shipped file. A module with code is verified as Core's features are ([Tests, scenarios and recordings](verification.md)): scenarios, recordings and a snapshot in the module's folder, replayed with the real module, NVDA's own app module or `globalCommands` script as the reference, live end-to-end scenarios for its application, and the guest test helper for unit tests. A synthesizer passes the synthesizer contract suite.
