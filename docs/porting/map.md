# Where NVDA's code goes

Part of [the porting guide](readme.md). Where each NVDA module's behaviour lives in Verbatim, how a folder is laid out, and how a port keeps NVDA's names and order.

## The layout

- Crates stay split by process and tier; the readers are split by accessibility API, as NVDA's `NVDAObjects/UIA` and `NVDAObjects/IAccessible` are ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "How the source is organized").
- Core's source (`crates/deterministic/verbatim-core/src`) is three folders, and a module's folder follows from the NVDA file it ports:
  - `features/`: what users hear and do, one `features/<area>` module per feature, named after the NVDA module it ports, with its `scenarios/`.
  - `control_behaviours/`: what kind a control is, and what differs for it: NVDA's `NVDAObjects/`.
  - `machinery/`: what both stand on. It holds NVDA's API-free core (`eventHandler.py`, `api.py`, `scriptHandler.py`, `inputCore.py`: the focus record and its job, the event lists' running, command resolution and the press count), and Verbatim's own reducer, queue, kinds of job, tickets, peer and application records and held views. Its folders are `jobs/`, `reducer/`, `requests/`, `processes/`, `settings_apps_and_rules/`, `focus/` and `commands_and_events/`, and each one's root file says what it holds and what it does not. It holds no feature's own logic: what a control says, and what a command does, is in its feature.
- What Core decides of NVDA's `IAccessibleHandler/` and `UIAHandler/`, and the readers do not, is in `machinery/`: the limiter of win events and the deferral of #3831 beside the drain, `pumpAll`, in `machinery/commands_and_events/msaa_events/`, the desktop switch in `machinery/focus/desktop.rs` and the window cache in `machinery/processes/verdicts.rs`.
- `control_behaviours/` is arranged as NVDA's `NVDAObjects/`: the general behaviours, `Is` and the overlay choice's frame in `control_behaviours/behaviours.rs`, as `NVDAObjects/behaviors.py`; and a module per API holding that API's overlays, its part of the choice (its `findOverlayClasses`) and its overrides, as `NVDAObjects/IAccessible/`, `UIA/` and `window/` do: `control_behaviours/iaccessible.rs`, `control_behaviours/uia.rs` and `control_behaviours/window.rs`, each an NVDA `__init__.py`, with a class of its own NVDA file in a file of the same name beneath it, such as `control_behaviours/iaccessible/sys_tree_view32.rs` for `IAccessible/sysTreeView32.py`. `Is` stays one enum, and feature code judges the model's facts, a rule held in review.
- A built-in extension lives in `extensions/builtin/<extension>/`, named after its application or its theme ([Extensions and built-ins](extensions.md)).
- One central `features.rs`, written by hand, declares the enums features extend, each variant wrapping the feature's own type: the queue's `Job`, with the `Features` record and the command tables' registration. A new feature's 2 to 4 lines there are an allowed outside touch.
- Its lines there, each where it applies: a variant of `Job` and its name in `entries!`; a field of `Features`, for a feature with a record; a `CommandName` variant and its table in `COMMANDS`; and `focus_text`, for a behaviour that changes what text the focus has. Its event handlers go in the kinds' lists in `features/events.rs`, and an event that has none yet begins with its row of `nvda_events!` (`machinery/commands_and_events/event_names.rs`).
- A feature folder holds its rules, its record, its own `Job` enum, its behaviours and their facts if it has any (`Composed`, [the state plan](state.md#core-the-focus)), its commands, its phrases, its record tests, and a `scenarios/` folder with each scenario file, its recordings and its snapshot. The scenario runner finds scenarios by walking `features/*/scenarios/` and the built-ins' `scenarios/` folders, so no registry is edited.
- Each feature folder's module comment names the NVDA files it mirrors, with their pinned paths, and describes its mechanism, which is where a reviewer looks first.
- A reader never gets a feature folder. A new property's read is an allowed outside touch ([its files](changes.md#a-property-of-a-control)); a new step is a contract touch ([Asking the readers](readers.md)).

## The map

The homes ADR 0007 and the source organization study name, and the ones that follow from the same rule (Claude, 2026-12-03, marked "rule" in the last column). An area whose phase design is still open says so; the port list places every remaining item.

| NVDA module | Verbatim's home | Source |
|---|---|---|
| `eventHandler.py`: event acceptance, the focus's queueing and execution, overtaken focus speech | `machinery/focus.rs` (the focus job) and `machinery/commands_and_events/events.rs` (running an event's list); overtaken focus speech is spoken with `Cx::say_about` (`machinery/cx.rs`) and dropped by the speech reducer at `DropStaleSpeech` | study |
| `api.py`: the focus object, the foreground, `getFocusAncestors` | `Core::focus` in `machinery/focus/commit.rs`, the `Foreground` record in `machinery/focus/foreground_object.rs`, and the controls of both in the table, `machinery/tracked_controls.rs` | study |
| `api.py` and `globalCommands.py`: the navigator, review and object navigation | `features/review/`, with the navigator's record in `machinery/navigator.rs` | study |
| `speech/speech.py`: `speakObject`, `getPropertiesSpeech`, the state and role order | `features/announcement/` | study |
| `editableText.py` and `NVDAObjects/behaviors.py`'s `EditableText` | `features/editable_text/` | study |
| `inputCore.py`, `scriptHandler.py`, `keyboardHandler.py`: gesture execution, the speech cut, the press tally | `machinery/commands_and_events/commands.rs` (resolution, `may_run`, the press tally) and `machinery/commands_and_events/keys.rs` (the unsent keys), with the hook thread in `crates/verbatim-input-windows`; the key's speech cut is decided by the hook as the key arrives, and carried on Core's press as `KeySpeech::Cancels` (`machinery/commands_and_events/keys.rs`) | study |
| `NVDAObjects/behaviors.py`'s `Terminal` and `LiveText`, `NVDAObjects/UIA/winConsoleUIA.py`, `winConsoleHandler.py` | `features/terminal/`, with segmentation staying in `crates/deterministic/verbatim-text` | scope |
| `speech/sayAll.py` | `features/say_all/`, its stop at the key's speech cut | study |
| `NVDAObjects/behaviors.py`'s `ProgressBar` | `features/progress_bar/` | study |
| Live regions: `NVDAObjects/__init__.py` 1238, `NVDAObjects/UIA/__init__.py` 1641 | `features/live_region/` | study |
| Toasts: `NVDAObjects/UIA/__init__.py`'s `Toast_win10` | `features/toast/` | study |
| Menus: `IAccessibleHandler/__init__.py` 976 to 1002 | `features/menus/` | study |
| `speech/manager.py`, `speech/commands.py` | the speech reducer, on its own thread in Core's process | scope |
| `synthDrivers/` | synthesizer extensions, each passing the contract suite | scope |
| `appModules/<name>.py` | `extensions/builtin/<name>/`, an app module; discontinued applications are out of scope | scope |
| `globalCommands.py`: commands an add-on could write through the extension API | global built-in modules, grouped by NVDA's own categories | scope |
| `globalCommands.py`: review, navigation, say-all's commands, the status bar, previous and next command | Core for now; whether they move is decided later | scope |
| `UIAHandler/` and `NVDAObjects/UIA/`: registration, events, reads | the parsing and rules in `crates/deterministic/verbatim-reading`, and the registrations in `crates/deterministic/verbatim-reader-process`, over the calls themselves in `crates/verbatim-uia` and `crates/verbatim-uia-rops` | scope |
| `IAccessibleHandler/` and `NVDAObjects/IAccessible/`: win events, MSAA and IAccessible2 reads | the parsing and rules in `crates/deterministic/verbatim-reading`, and the hooks in `crates/deterministic/verbatim-reader-process`, over the calls themselves in `crates/verbatim-ia2` | scope |
| `IAccessibleHandler/orderedWinEventLimiter.py` | `machinery/commands_and_events/msaa_events/ordered_win_event_limiter.rs` | rule |
| `IAccessibleHandler/internalWinEventHandler.py`: the deferral of events until the foreground's window is in front (#3831) | `machinery/commands_and_events/msaa_events/internal_win_event_handler.rs` | rule |
| `IAccessibleHandler/__init__.py`: `pumpAll` and the events it processes; `processDesktopSwitchWinEvent` | `machinery/commands_and_events/msaa_events.rs`; `machinery/focus/desktop.rs` | rule |
| `UIAHandler/__init__.py`: `UIAWindowHandleCache` | `machinery/processes/verdicts.rs` | rule |
| `core.py`: `requestPump` and `CorePump` | `crates/deterministic/verbatim-jobs/src/pump.rs` (the request) and `queue.rs` beside it (when it runs), and `machinery/commands_and_events/pump.rs` (what it sorts) | rule |
| `winUser.py`: what is read of a window, and `appModuleHandler.py`'s name of a program | `crates/deterministic/verbatim-window-facts`, over the calls themselves in `crates/verbatim-win32` | scope |
| `NVDAObjects/window/`: window messages, `edit.py`'s `EM_*` reads | the `EM_*` calls in `crates/verbatim-ia2/src/window.rs`, and their rules in `crates/deterministic/verbatim-reading/src/edit.rs` | scope |
| Overlay classes chosen by predicates (`findOverlayClasses`) | control rules of the application's module, or of `every-program` for a toolkit's class ([the table](extensions.md#from-nvdas-pattern-to-a-rule)); what no rule can say in Core, `behaviours::choose`, with each API's part in that API's module | rule |
| `NVDAObjects/behaviors.py`: the general behaviours | `control_behaviours/behaviours.rs`, or the feature that owns one (`features/editable_text.rs`) | rule |
| `NVDAObjects/IAccessible/__init__.py` and its class files | `control_behaviours/iaccessible.rs`, and `control_behaviours/iaccessible/<file>.rs` for each class file | rule |
| `NVDAObjects/UIA/__init__.py` and its class files | `control_behaviours/uia.rs`, and `control_behaviours/uia/<file>.rs` for each class file | rule |
| `NVDAObjects/window/__init__.py` and its class files | `control_behaviours/window.rs`, and `control_behaviours/window/<file>.rs` for each class file | rule |
| `NVDAObjects/window/__init__.py`: `windowClassMap` and `normalizeWindowClassName` | the window rules of `extensions/builtin/every-program/module.toml`, judged by `WindowJudge` in `crates/deterministic/verbatim-rule-matcher`, which Core and the readers both apply | rule |
| `UIAHandler/__init__.py`: `isUIAWindow`'s good and bad class lists, with `appModules/explorer.py`'s shell roots | the `read-with` rules of the built-in modules `every-program` and `explorer` (`extensions/builtin`), judged by `WindowJudge` | rule |
| `eventHandler.py`: the show classes and the toasts of `shouldAcceptEvent` | the rules `notices-are-heard-to-appear` and `toasts-are-heard` of the built-in module `every-program`, judged by Core's gate (`machinery/commands_and_events/event_judging.rs`) | rule |
| `config/`, `config/configSpec.py` | the `Settings` record of `crates/deterministic/verbatim-settings`, which Core's shell's `saver` writes; speech values in the speech reducer | scope |
| `gui/` | the GUI shell (`crates/verbatim-gui`) | rule |
| `textInfos/` and each API's `TextInfo` | the text interface in Core's `machinery/text.rs`, and each API's text source in its reader ([the design](../design/rewrite/text-interface.md), [Text](text.md)) | scope |
| `browseMode.py`, `cursorManager.py`, `virtualBuffers/`, `nvdaHelper/vbufBase/` | [ADR 0012](../../books/dev/src/reference/adr/0012-reading-web-pages.md) for web pages, the rest decided by the browse document's design ([the browse phase](../roadmap/browse.md)) | scope |
| `JABHandler.py`, `NVDAObjects/JAB/` | the Java reader ([the Java phase](../roadmap/java.md)) | rule |
| `braille/`, `brailleDisplayDrivers/` | [the braille phase](../roadmap/braille-core.md) | rule |
| `mathPres/` | [the maths phase](../roadmap/maths.md) | rule |
| `contentRecog/` | [the OCR phase](../roadmap/ocr.md) | rule |
| `_remoteClient/` | [the Remote phase](../roadmap/remote.md) | rule |
| `addonHandler/`, `addonStore/`, `extensionPoints/` | not translated ([Don't translate](dont-translate.md)) | scope |

NVDA has central dispatch lists too (`NVDAObjects/window/__init__.py` 100 to 141, `NVDAObjects/UIA/__init__.py` 1464 to 1474), so one central list of features is NVDA-like.

## Matching NVDA's structure

GPL-tier feature code is written so a reviewer can hold it beside NVDA's file and read down both. The rules:

- Names: a function keeps NVDA's name in snake case, with `script_` and `event_` prefixes kept, so a search for NVDA's name finds it: `script_caret_moveByLine` is `script_caret_move_by_line`, `event_gainFocus` is `event_gain_focus`. A run of two or more capitals is one word: `isUIAWindow` is `is_uia_window` (Claude, 2026-12-03).
- Order: functions appear in the order NVDA's file defines them, and a function's statements in NVDA's order, so each `if` and early `return` lines up.
- Control flow: NVDA's branches stay branches. Where Verbatim's model changes a step (a wait, a read that crosses, a timer), the step becomes the idiom's one expression in place, and the rest of the function keeps NVDA's flow around it.
- Each function's doc comment cites its NVDA source by path and line range at the pinned commit, as `editableText.py` 181 to 192; writing the citation is what exposes logic left out.
- A reshape the model forces (a decision moved to the job's turn, a read gathered into one batch) is described in the doc comment that cites NVDA's lines, saying what differs and why, so the side-by-side reviewer is not misled.

## Measuring a change

A change is measured by its outside touches and its spread (the homes it touches against the files NVDA touches for the same behaviour). Both figures were chosen in [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "How the source is organized". Outside touches are the files an item edits outside its home, the folder its port-list entry names:

- Allowed, and listed apart: the item's lines in `features.rs`; a new property's files ([What each kind of change touches](changes.md#a-property-of-a-control)); and the contract touches, each a reviewed decision: a batch step, a message type or an extension import.
- Not counted: its checkbox in its phase file, and the documents CLAUDE.md requires.
- Every other one counts.

[Markers and the per-item record](markers.md) says where the figures are written.
