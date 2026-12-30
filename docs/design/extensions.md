# The extension system

What an extension is, what it may do, and how Core and the extension hosts run it. Two pages: this one, and [the rules](extension-rules.md), which correct applications without code. No extension code exists yet. Times and sizes are estimates unless marked measured. File names ending in `.py` are NVDA's, under `nvda/source/`.

Some choices here are recommendations that wait for Dickson. Each is marked "open", and "Waiting for Dickson" in [the roadmap](../roadmap/extension-host.md) has them all.

- **Most corrections are data.** A rule says "for a control like this, do that". Verbatim applies it itself and no extension code runs. Corrections of applications and of UI frameworks are extensions, not Core code (Dickson, 2026-12-24).
- **Code runs only where a rule cannot say it.** It is a sandboxed WebAssembly (Wasm) component in a separate process, and Core judges everything it asks for.
- **The API starts small and grows by adding functions,** never by changing a type an extension already uses. It is a public contract.

## Terms

- **Extension:** what a user installs, one `.vext` file. It holds one or more **modules**.
- **Built-in:** a module that ships with Verbatim.
- **Rule:** a matcher and an action, written in a module's `module.toml`.
- **Guest:** a module's compiled code. A **hook** is a function in it that Core calls.
- **Host:** the contained process that runs guests. An **instance** is one running copy of a module.
- **Reader:** the listener, which hears events, or an outpost, which reads one application.
- **Crossing:** a message to another process and its answer. Between Core and a host it takes about a tenth of a millisecond (measured; "Cost").
- **Common reads:** what Core asks about every focus, ancestor and caret, whatever the application. Dickson approved the list on 2026-12-24. The code lists it: `FocusRead` and `EnteredRead` (`crates/deterministic/verbatim-core/src/features/reads.rs`), and `UIA_CACHED` for what comes with an event (`crates/deterministic/verbatim-protocol/src/peer/tell/event_kinds.rs`). An author is not promised what is on it, so a fact can move to a later request (Dickson, 2026-12-25).
- **Any-application module**: one whose rules match a framework or control class in every program.
- **Refuse:** the event never happened. For a focus, it never becomes the focus.
- **Silent:** the focus moves, but Verbatim leaves out the control's own announcement, in speech and braille or in speech alone.
- **Breaker:** what turns an extension off after repeated failures ("Extensions off, or failing repeatedly").
- **Speech reducer:** the part that owns everything said, on a thread of its own in Core's process.
- **Backend:** one of Windows' two accessibility interfaces, `uia` (UI Automation) or `msaa`.

## Goals, and where the line lies

The goals: an author can do what NVDA's application modules and most add-ons do, and cannot take speech down; a user can always get speech back, and is told which extension failed; an extension not installed costs nothing; built-ins use the interface third parties use, which proves it; and a module built today keeps working when Verbatim grows.

**Core's:** reading or presenting a kind of control or a Windows interface, whichever program hosts it; everything on the hot path (keys, caret, typed echo, taking in events, speaking them, the speech pipeline); and any state other features read.

**An extension's:** anything that exists because one application or UI framework reports something wrongly, wherever NVDA keeps it; a command an add-on could write; every synthesizer. The question to ask: if the application or framework were fixed, would this code go?

**On the border:**

- Where a correction needs a mechanism, Core has it under a neutral name and a rule names the controls. "A combo box whose value is its selected item" is Core's. "XAML's `LoopingSelector` is one" is a rule.
- NVDA's two patterns for wrapped class names, the 45 names in its class map, each meaning "this is really" an edit, rich edit or Scintilla control, and most entries in the lists that choose an API, are rules, since each names someone else's control. Standard Windows classes there stay Core's.

## The parts, and who owns each fact

- **Core** owns the rules in force, which extensions are loaded, every instance's record, every handle given to a guest, the committed focus, the event queue, settings, and what is said. Only Core calls a hook.
- **The readers** hold a copy of the few rules they must apply before Core sees anything.
- **The host** owns a guest's memory. It decides nothing about speech.
- **One host per installed extension,** one for all built-ins, one for the developer folder.
- **A DLL** runs only inside its own extension's host. It is either a library a guest calls by passing bytes, or a whole synthesizer behind the C interface `verbatim_synth_v1`.

Core calls every hook and routes every read, because it alone knows the pending focus, keys and lock state, and which extension asked.

### The kinds of extension

One mechanism serves them all: the same package, host, containment, breaker and replay. A kind differs in its interface and in who calls it.

- **Application module:** corrects how its applications are read and adds commands while the focus is in them. One instance per process. NVDA's `AppModule`.
- **Global module:** commands that work everywhere. One instance. NVDA's `GlobalPlugin`.
- **Synthesizer:** receives speech and returns audio and marks. Either a Wasm component or a native DLL behind `verbatim_synth_v1` (Dickson, 2026-12-25: both are supported), called by the speech reducer, one instance per voice in use. eSpeak NG and OneCore are built-ins, each in a host of its own.
- **Speech-text stage:** changes each utterance's text before the synthesizer ("The speech-text stage" below).
- **Recogniser:** takes an image Verbatim captured and returns text, word boxes or a description. Called by Core, from the OCR phase.
- **Braille driver:** drives a display through devices Core opens for it, one instance per display, from the braille phase. The display's keys arrive as items of a standing request Core keeps open on its host.

## The API

### Shape

The shape is open; it is recommended because an extension built for one version then keeps loading in later ones.

- **Handles, not records.** The event, the focus and the foreground are handles with functions. Today the host already has their values, which an author is not promised.
- **Names, not fixed lists.** Properties, roles, states and event kinds are text. Names in `module.toml` are checked at load. Names in code are constants in the Rust SDK; from another language, an unknown name returns an error at the call.
- **One kind of node handle,** for both APIs. Asking an MSAA object for an automation id returns none.
- **A handle lasts for the call that got it,** unless the module calls `keep`; then until it is released or the instance ends. Core gives and counts handles, so nothing is reported back.
- **A hook answers only `pass` or `handled`.** `handled` means the module has dealt with the event, and Verbatim adds nothing of its own for it. For a focus, the new window and the containers entered are announced before the hook is called, as NVDA's are, so `handled` leaves out only the control, and what a hook says comes after them. Changing the control or handing on the focus is a function called before answering, so a new ability is a new function.
- **Changes apply only with the answer.** A guest that sets a role and then crashes changes nothing.

### Reads

Seven functions (open, with the shape), each one request. None holds several reads, since at the figures under "Cost" that is not worth it; an outpost's own read is measured before one is added:

- `read`: properties of a node;
- `path`: the control at a path written as a rule writes it, `"first-child.next"`, with `active-child` among its words (Claude, 2026-12-25). It takes any number of steps, each perhaps a call into the program; a path longer than one request holds takes a second. `ancestor` and `child` need conditions, so `ancestors` and `find` do their work;
- `children`;
- `ancestors`: up to one that a match, written as a rule's, fits;
- `find`: the first descendants that a match fits;
- `window`: a window by its class path or control id in an application the module may read;
- `status-bar`: the foreground's, as Report status bar finds it.

Two more, with the rest for built-ins, ask no application. One gives the time or the date as text in the user's own format; the other gives the battery's charge and the time left. The first is for Speak time and date, the second for Battery status. An extension learns the battery's state and how the user's region writes dates, and nothing else. The list separator and the measurement system are added when Outlook's and LibreOffice's modules need them.

**What a read returns:** the control with Verbatim's corrections, or raw on request (Dickson, 2026-12-24), and never another extension's corrections. Built-in rules are Verbatim's. Whether the module's own rules count too is open; recommended: yes.

A global module reads only what `reads` names: applications, or the words `focus` and `foreground` for those two controls and their ancestors in any program. ADR 0003 does not yet allow the two words; that change is open.

**Errors are values:** `outside`, `gone`, `failed`, `cancelled`, `limit`, `bad-request` with the reason, such as a word of a path that is none.

### Hooks

- `on-event`: for what its `match` says, which is written as a rule's is, with `kind` in it. It names only what the event carries, so no nearby control: that would be a read for each event, and the code makes it when it wants it. `kind = "any"` with nothing else asks for every event of the program that code is called for (below). A focus is one of the kinds, after it is committed. A hook that must act before that cannot exist; a rule does it. The event waits for the answer.
- `on-node`: for matching controls Core reads for its own speech. It may read and change the control, but not speak. Not for terminal output or progress, whose answers nothing waits for; rules still apply there.
- `on-command`: a gesture. Later keys and events do not wait.
- `status-bar`: gives Report status bar a control to read, or the text to say, as NVDA's two hooks do (`api.py`, `getStatusBar` and `getStatusBarText`). File Explorer and Visual Studio Code use the second. It may read, but not speak.
- `on-list-dialog`: the user answered a list the module showed.

A module is called for nothing it did not register.

**Code is the way out when a rule cannot do a job,** so what it asks for is not limited: any number of events and controls, and any path, none of them listed beforehand (Dickson, 2026-12-25). It is not called for these:

- *Terminal and console output.* One command can print thousands of lines, more than a call for each could keep up with, and Core reads the terminal's text, not its events.
- *Typed characters,* which are the hot path and would show an extension all that is typed. They are planned with Office's second set.
- *An event that does not happen for Verbatim:* one that a rule refuses, or that Core leaves out for where it comes from and no `allow-any-source` lets in.

*What it costs:* a call of the module holds up speech by about 0.13 ms and each read by 1 to 1.5 ms more, so a hook on 1,000 changes a second that reads for each never catches up; name in the `match` what you need, and read many controls in one call.

For one event, every layer's rules apply first. Then the hooks run from the highest layer down, each seeing the control as those before it left it. `pass` goes on to the next layer, and after the last to Verbatim's own handling; `handled` ends it. For `status-bar`, the highest layer that gives one wins. This order is part of the API's shape, so it is open too. "Layers" are in [the rules](extension-rules.md), "How rules combine".

`on-cancel` says what happens to the event if the hook is ended early; left out, it is `pass` (open, with the defaults for the first proof):

```toml
[[hooks]]
hook = "on-event"
backend = "uia"
on-cancel = "pass"
[hooks.match]
kind = "selection"
role = "tab"
```

That is Explorer's tab switch. Its code asks for the tab's states and its parent's automation id, and calls `cx.announce` if the tab is still selected, the parent is `TabListView` and no other selection is waiting. The event does not carry the states.

**A module never waits for itself.** One instance runs one call at a time, so:

- No read runs a hook. `cx.status_bar()` skips the module's own `status-bar` hook and finds the bar the ordinary way, which is what NVDA's modules do by raising `NotImplementedError`.
- `announce` is carried out when the call has answered, and whatever the call says after it waits behind it. The event keeps its place in the queue until the announcement and its `on-node` calls are done, so its default speech cannot come first. The module's own `on-node` then runs as for any control. NVDA does the same: a module's corrections apply when the module speaks an object, and Winamp's playlist depends on it, since `script_changeItem` speaks an item whose name the module itself supplies. Explorer's tab is the same either way, since that module corrects no tab.

Only application modules have `on-event` and `on-node` at first. NVDA's global plugins can handle every program's events; here that waits for any-application code.

**Event kinds** arrive with their first users, under the names [the rules](extension-rules.md) give them ("What each kind of event carries"). The first are `focus`, `selection`, `name-change` and `notification`. NVDA's own application modules use, by number of handlers: `gainFocus` 20, `valueChange` 10, `nameChange` 9, notifications 5, selected elements 5, `stateChange` 4, `show` 3, and `selection`, `focusEntered`, window opened and the application's gaining the focus 2 each, with 3 for its losing it. Those that a module for Windows' own applications uses come next: `window-open` (Explorer, the emoji panel), `show` (Explorer's tool tips, MMC, the emoji panel), `item-status-change` (Quick Settings), and three that only a hook has:

- `focus-entered`: the focus enters this container (Open With, the emoji panel).
- `application-gained` and `application-lost`: the focus comes to the module's application or leaves it (the lock screen, Word). They run before the focus they come with is committed; every other focus hook runs after.

A `state-change` also brings the states gained and lost since Core last announced the control. A registration's `match` names only what a rule may name as the event arrives, so matching makes no call.

**`caret-moved`: told after Verbatim has done its own work for the move, with nothing waiting for the module** (Dickson, 2026-12-25). It arrives with its first user, Eclipse's module, which closes its suggestions by it (`eclipse.py` 36).

- *Who has it:* application modules only, in their own applications. Never on a secure screen, and as for every hook, not while Windows is locked.
- *What it says:* that the caret moved, and in which control. The module reads the text itself.
- *What it cannot do:* change or delay what is said for that move, so its answer means nothing. Correcting a text is for `on-text`, which is designed later.
- **Several moves can come as one.** While the module is busy with one, those that follow become one, the newest. So never count them. Core holds that one waiting move in the module's record, in one place with no queue, and it goes with the record.
- *Beside the module's other hooks* it stands as a command does: a hook that holds an event goes first, and ends a running call for a caret move, which then waits as the newest (Claude, 2026-12-25).
- *What it costs an author:* about 0.13 ms for a call, and 1 to 1.5 ms for each read, in the program where the user is typing. Speech waits for none of it, but a module that reads much for each move is seldom told of every one.
- *Not the same as* `caret-move`, Windows' own event, which a rule may one day refuse before Verbatim does anything with it ([the rules](extension-rules.md), "How the format grows").

**Handing an event on.** Three functions, each with its first user, called before the hook answers:

- `hand-on`: Core runs another event in turn, a state, name, value or description change of this control or of the focus, either from the start, as an event that has just arrived (NVDA's `executeEvent`) or from the control's own handling (`obj.event_x()`). Thunderbird's drop-shadow menu needs it (`thunderbird.py` 53 to 58). For a focus, it commits the named control as the focus now (`spotify.py` 41).
- `raise`: queues an event on a control behind what waits, its facts read at its turn, and judged like any other (`queueEvent`; the emoji panel's selection).
- `navigate`: moves the navigator object to a control (`api.setNavigatorObject`).

`event.pending("focus")` says whether another focus is waiting, and `event.pending_same()` whether another event of this kind is. After a read they are as fresh as that read. `cx.keys()` gives Caps Lock, Num Lock and Scroll Lock as Core last saw them, and Alt, Control, Shift and Windows as they were when the event arrived. None of these is a crossing.

For every property a rule or hook changed, the focus report names the module and the rule or hook.

### Effects

- `message(text)`: speech and braille (Dickson, 2026-12-24), with `.speech_only()`, `.braille_only()`, or a separate braille text.
- `announce(node)`: as Verbatim announces a focus, in the user's theme.
- `spell`, `cancel-speech`, `tone`, `browseable-message`, `show-list`, `copy-text`, `log`.
- `click`: built-ins only at first. The tray lists are its one user, and a click from an event could reach a program running as administrator.
- **Asking Windows again which control has the focus,** with the rest for built-ins: a request with no answer. Core reads the focused control itself and judges it as a focus that has just arrived. The extension is told nothing, not even which control it was. The one cost is a read of the focus, only when asked, and a repeated focus meets Core's repeat test. First user: clipboard history, where the control you came back to is otherwise not said, since the module cannot name a control of another program. NVDA also looks there for any event still waiting; the design tells of a waiting focus, or of one of the same kind, and that is tried first.

Core refuses any effect or read outside the extension's imports, which it lists at load. Core, not the outpost, enforces a read's reach (Dickson, 2026-12-25), since it alone knows the pending focus, the keys and whether Windows is locked. A hostile DLL shares its host's pipe, so the host's word is not enough. Speech is judged at its turn by Verbatim's own rules: a command's is dropped once another key is pressed, and speech for an application not in front waits and never interrupts. `copy-text`, `show-list` and `browseable-message` are taken only from a command, or while the module's application is in front. `cancel-speech` and `tone` act only while the module's application is in front, or during its command until another key is pressed.

An effect that needs work after the hook asks for it is owned by the call, and the call's end waits for it, so no effect outlives its call and a cancelled call withdraws it:

- `announce`: Core reads what the announcement needs.
- `click`: Core reads the control's place, then moves the pointer and clicks from a shell thread.
- `copy-text(text, announce)`: a shell thread writes the clipboard and checks it, as NVDA does (`api.py` 399 to 424), and answers `copied` or `failed`. With `announce`, Core says "Copied to clipboard: " and the text, the number of characters from 1,024 on, or "Unable to copy" (`ui.py` 219 to 243).

`spell` uses Verbatim's own capitals and character descriptions.

### Commands

Declared in `module.toml` with gestures, a number of presses and a description. `pass-through = true` also sends the key to the application. An application module's commands work while the focus is in it. Two keys have no name yet, and adding them breaks no file: a command that also speaks in on-demand mode, and one that works from inside the control it belongs to (step 6 of the order).

**Order** (Dickson, 2026-12-24), following `_yieldObjectsForFindScript` in NVDA's `scriptHandler.py`:

1. installed global modules (NVDA's global plugins);
2. the application's module, installed before built-in;
3. the braille display driver's own commands, from the braille phase;
4. the browse document's commands, while browse mode is on;
5. the focused control's own commands: Core's, such as caret keys and table movement, and later a module's commands on one control;
6. the same for the focus's ancestors, only commands marked to work from there;
7. the commands that switch configuration profiles;
8. NVDA's general commands, whether Core or a built-in global module holds them, Report title included. No two may share a default gesture; a test checks it.

NVDA also asks its vision enhancement providers, after step 3; they have no counterpart here. The user's own gesture changes are checked at the step of the command they name, as NVDA does. "While Windows is locked" limits the result.

**Gestures** are written with their source, as NVDA's are: `verbatim+t`, later `touch:...` and `braille:...`. The two prefixes are reserved now and refused at load until their phases.

### More on commands

- Every press runs its command at once. Only a list dialog waits, where the module binds the same keys to a higher count: it is held until the time for a further press has passed and every later press has answered, so a double press never shows the first press's list.
- A key bound by a module in force is resolved before the caret keys, as NVDA runs a module's script in place of the caret's. The key then speaks no caret move.
- A command does not hold the queue, so its speech is judged by its press's place among the keys. It starts only once every held key ahead of it has been passed on and read after, as Core's own commands do.
- A `pass-through` key goes on at once. Its call is made due before any later call of the same instance, so Calculator's flag is set before the notification that reads it.
- A command that must act before later keys reach the application, such as one that moves the focus, has no order against them. That waits for [Office's second set](../roadmap/office-second-set.md).

### Settings and declarations

- `[[settings]]` has an `id`, a `label` named in `locale/`, a `kind` (`toggle`, `choice`, `number`, `text`) and a `default`; a `choice` also has `choices`, a list of `{ id, label }`. Core owns the values: it shows them on a page under the extension's name and saves them under the extension's and module's ids. `cx.setting("id")` reads one without a crossing, fresh at every call, so there is no hook for a change.
- `cx.set_own("id", value)` changes one of the module's own settings (open, with the defaults for the first proof), as a command that toggles it would; Core saves it and says nothing. Its errors: `unknown`, `wrong-kind`, `out-of-range`. An extension never changes Verbatim's settings.
- `reads-settings` lists the Verbatim settings a module may see, by public names such as `keyboard.typing-echo`. The list of public names belongs to the settings file's contract.
- Declarations are data Core applies on the hot path without a call: `sleep-mode`, which seeds Core's own list, and `typing-echo = true`, with which "only in edit controls" counts as always, as in NVDA's Calculator module (`calculator.py` 61 to 70). Tying a declaration to one of the module's own toggles would need a table with `when = { setting = "..." }`, which can be added later.

### The user's language

An extension's texts are Fluent files under `locale/<language>/`, with English as the fallback, in the language of Verbatim's interface. Every text a manifest shows (names, descriptions, setting labels) is a message id, and `message` takes a text read from the application or a message id with arguments. A built-in keeps its texts in its own `locale/` folder in the same way. One that ports NVDA uses NVDA's English text, so the two readers' speech compares word for word; NVDA's translations are never imported.

### Text, tables, web documents, packages

- **Text:** its own interface ([the text interface](rewrite/text-interface.md), "Extensions"). It reads by unit, with formatting, and can find and select. A position is a handle, never a number, because on web pages the browser helper will own the caret.
- **Tables:** a cell's place and the table's size are properties. Moving by cell is Core's.
- **Web documents:** what rules do to the text of a document is in [the rules](extension-rules.md), "Rules in documents". The browse phase adds `browse-mode = "off"` and a kind of item to search for, given as a matcher.
- **A package** is a zip made by hand: `manifest.toml` with `id`, `name`, `description`, `author`, `version`, `api` and `modules`; a `locale/` folder; and a folder for each module holding its `module.toml` and component. An unknown key is refused by name.
- **A built-in** is one folder for each module, `extensions/builtin/<module>/` beside the program, with its `module.toml` and its own `locale/` folder. It has no `manifest.toml` (Dickson, 2026-12-28): it ships with Verbatim and has no version of its own. A manifest would save no code, since the developer folder's modules have none either.
- **Packages of data** (open; recommended): an extension may have no modules, only folders of speech dictionaries, symbol dictionaries or braille tables. Each works from the phase that reads that kind of file.
- **Braille display drivers** and synthesizers are extensions of their own kinds, with the same package, host and consent but their own interfaces. A driver's comes with the braille phase and is not designed here.

## Worked examples

Drafts, not compiled.

A correction that is only a rule, for WPF's text view, is in [the Extensions guide](../../books/extensions/src/reference/rules.md), "A correction for every program".

### A correction that needs code

A toggle button in Quick Settings has a status in words, UI Automation's item status. NVDA gives it as the button's value (`shellexperiencehost.py` 33). A rule can copy only the texts it can test, and the item status is not one.

```toml
applications = ["shellexperiencehost"]
component = "quick-settings.wasm"

[[hooks]]
hook = "on-node"
backend = "uia"
[hooks.match]
role = "toggle-button"
uia-class-name = "ToggleButton"
```

```rust
fn on_node(&mut self, cx: &mut Cx, control: &mut Control) -> Result<(), Error> {
    if let Some(status) = cx.read::<ItemStatus>(control)? {   // one read
        control.set_value(status);
    }
    Ok(())
}
```

If the read fails, the control keeps its value. A text from a nearby control needs no code: `set.name = { from = "first-child.next.name" }` is a rule.

### An application module with a command

NVDA's foobar2000 module reports the elapsed time from the status bar.

```toml
applications = ["foobar2000"]
component = "foobar2000.wasm"

[[commands]]
id = "elapsed"
gestures = ["control+shift+e"]
description = "elapsed-description"
```

```rust
fn on_command(&mut self, cx: &mut Cx, _command: &str, _trigger: Trigger) -> Result<(), Error> {
    let text = match cx.status_bar()? {
        Some(bar) => cx.path::<Name>(&bar, "first-child")?,
        None => None,
    };
    let elapsed = text.as_deref()
        .and_then(|t| t.split('|').nth(4))
        .and_then(|t| t.split('/').next())
        .map(str::trim);
    match elapsed {
        Some(time) => cx.message(msg!("elapsed", time = time)),
        None => cx.message(msg!("no-track")), // a string in locale/
    }
    Ok(())
}
```

### A global feature, like an add-on

Report title speaks the title once, spells it on the second press and copies it on the third. It is a global module with `reads = ["foreground"]` and three commands; the second binds `gestures = [{ keys = "verbatim+t", presses = 2 }]`. Its code calls `cx.foreground()`, reads the name, falls back to `cx.foreground_application()`, and calls `message`, `spell` or `copy_text`. Below the lock screen `cx.foreground()` answers `outside`, so the module cannot forget that check.

### Calculator

NVDA's Calculator module (`calculator.py`) needs most of the API at once:

- The digit keys are commands with `pass-through = true`. Their hook sets a flag in the module's memory.
- A hook on every `notification` clears the flag. For `DisplayUpdated` it shows the notification's text in braille, then finds `LandmarkTarget`; if the first child is an entry field and the flag was set, it speaks nothing. Otherwise it calls `cancel-speech`, says the result child's name and answers `handled` (94 to 141).
- That hook has `on-cancel = "handled"`, since the notification's own text can be cut short, and must never be spoken in place of the result.
- Names of history and memory items come from their children, by `on-node`. The typed echo is the declaration `typing-echo`.

Its name-change hook may not be needed: on Windows 11 22H2 and later NVDA by default registers only selectively for such events (`UIAHandler/utils.py` 407). Listen to NVDA before porting it. Which view NVDA's `children` walks here is checked against a capture first.

### Finding your way from NVDA

- `chooseNVDAObjectOverlayClasses`: a rule that changes the control or its behaviours, or `on-node`.
- `event_NVDAObject_init`: a rule on the control, or `on-node`.
- `event_x` with `nextHandler()`: `on-event`, answering `pass`; without it, `handled`. In a rule: `silent` for `event_gainFocus`, `silent-in-speech` for `reportFocus`, `refuse` for any other event.
- `shouldProcessUIAPropertyChangedEvent`: `refuse` with `property`. `shouldProcessUIANotificationEvent`: `allow-any-source`.
- `shouldAllow...FocusEvent`: `refuse` or `trust-focus`. `isDuplicateIAccessibleEvent`: `allow-repeat`.
- `isPresentableFocusAncestor`: `set.announced-as-container`. `presentationType`: `set.presentation`. `positionInfo`: `set.level`, `clear = "position"`.
- `obj.name is None`: `missing`, with `backend = "msaa"`. `not obj.name`: `blank`. `event_objectID` and `event_childID` compared with the client: `is-window-content`.
- `isGoodUIAWindow`, `isBadUIAWindow`: `read-with`. `windowClassMap`: `read-class-as`. `requestEvents`: `allow-any-source`.
- `script_x`: a command. `getLastScriptRepeatCount`: `presses`.
- `sleepMode`, `disableBrowseModeByDefault`: declarations. `productVersion`: `cx.application()`.
- `api.getStatusBar()`: `cx.status_bar()`. `_get_statusBar`: the `status-bar` hook.
- `ui.message`: `message`. `speech.speakObject(obj, FOCUS)`: `announce`. `config.conf`: `cx.setting`.
- `core.callLater`, `queueHandler`, `winUser.sendMessage`, `api.getClipData`, a script on one control, own windows: not in the first version ("What is built when").

**Testing.** An author unit-tests their own decisions with a small hand-made tree, then records Verbatim using the application and replays it with the changed module, which shows every changed word. A module that reads or asks for something new must be recorded again, and the replay says so.

## How it grows without breaking built modules

**Checked:** the Bytecode Alliance's component validator (`wasmparser` 0.264, `component_types.rs` 4296 to 4346) accepts two record or variant types only when they have the same fields or cases in the same order. An instance may export more functions than a component needs. So adding a function is safe, and adding a field or a case is not.

- Growing lists are names or functions, as above. The variants that remain are closed on purpose: `pass` and `handled`, the errors, and the shapes a value can have.
- Each hook and each area (text, network, web, braille) is its own interface with its own version. The host asks a component which hooks it has.

**Versions** (open, with the defaults for the first proof): 0.x, with no promise, until the Windows built-ins are ported and one real guest in Rust, and one in another language, have been measured. By a reading of Wasmtime's `names.rs`, to be tested with the first host, a component built for 0.2.0 still finds 0.2.1 but not 0.3.0. So an addition raises the last number and a break raises the middle one. Then 1.0 for commands, rules, events, reads, messages and settings. A breaking change is a second track beside the old; at most two are kept.

The rule format's own promise is in [the rules](extension-rules.md), "How the format grows".

**One source.** The WIT files in the API crate are the only definition. `wasmtime::component::bindgen!` generates the host's side, `wit-bindgen` the guests', and an xtask step the guide's reference, which `cargo xtask ci` checks is current. A JSON Schema comes from the manifest's types. Conversions between Verbatim's types and the API's are exhaustive matches, so a new internal case fails to compile until someone decides how modules see it. `wasm-tools component semver-check` compares each new version with the last. A component's imports are the authority on what it needs, and the manifest's `api` must agree with them.

**Guests** target `wasm32-wasip2`, whose Rust standard library imports WASI, so the host serves a virtual one: Verbatim's clock and random numbers, no environment, output to the log under the module's id, files only in the extension's data folder, no sockets, and outgoing HTTP only as the network import, for the hosts the manifest names (open, with the defaults for the first proof). The API crate and the SDK hold only original code, none of NVDA's.

## Lifecycles

Each is one state value.

**An extension, owned by Core**

- **Loading** becomes Active when its rules are valid and its code, if any, is compiled; Failed when either is not. Nothing of it applies before Active. Code is compiled at install or update, by the extension's own host, and kept; a later start loads the compiled code, in about 0.5 ms (measured). It is compiled again only when Verbatim's own Wasm runtime has changed, or the kept copy is gone.
- **Active** becomes Disabled when the user or the breaker turns it off. Built-ins cannot be turned off as a whole. A valid reload replaces its version; a failed one keeps the running version.
- **Failed** or **Disabled** goes back to Loading by a reload or by the user.

So rules never take effect and are then withdrawn, and no event waits for a compiler. The cost is that an installed extension's rules arrive a compile later, once per install or update: about 40 ms for a 225 KB guest (measured). Built-in `module.toml` files are read as Core starts, before the listener listens, so their rules apply to the first event. A built-in command pressed before its code is ready does nothing and is logged; its key is not passed on.

**An instance, owned by its record in Core.** An application module has one per process; a global module has one.

- **Closed** becomes Open when a call is due.
- **Open** becomes Closed at a crash, a limit, a reload, a disable, the host's end or the application's exit.

**A call**

- **Waiting** becomes Running at its turn, or Ended if cancelled.
- **Running** becomes Ended when the hook answers, or Finishing when cancelled.
- **Finishing** becomes Ended when the guest returns or its instance ends. Core has moved on and ignores everything the call does; only its instance is busy.

A hook that holds an event goes ahead of a waiting command of the same module, and cancels a running one. So where an application raises a hooked event every second, a slow command of that module may never finish. That is accepted and logged.

**A host process:** Not running, Starting, Running. It starts before any event needs it, since starting one takes about 11 ms (measured), which is over the budget by itself:

- the built-ins' host, and the host of an installed extension with a global module, when Verbatim starts;
- the host of an installed application module, when Verbatim first learns that one of its applications is running. An event that arrives while it is starting waits for it.

It stays until its extension is turned off or Verbatim ends.

Staying (Dickson, 2026-12-25) serves the first focus of an application that has only just started. It costs about 2.3 MB for each host left running (measured, with one instance), and is looked at again with the first installed extensions.

### What each disturbance does

- **Crash of a guest or host.** Every call out to it ends once. An event goes on as `on-cancel` says: `pass`, the default, or `handled`. A command says nothing. The module's memory is lost.
- **Timeout.** No clock limits how long a hook may wait. ADR 0003 still gives it a short limit; that change is open. A read ends at Core's ordinary due time, at most 11 seconds. A limit on the guest's own processor time ends a guest that spins. A DLL cannot be interrupted: if it ignores a cancel for a second (provisional), its instance is given up.
- **What ends a hook that holds an event:** the user doing something. A key from the keyboard, Remote or a braille display, a touch gesture, or a left or right mouse button, at which NVDA cuts speech. Moving the mouse does not. The guest gets `cancelled` from its next import and keeps its memory. If the user does nothing, later events wait behind the hook. That is accepted, since NVDA waits the same way.
- **Focus moves during a call.** Nothing is cancelled. The new focus waits behind an event hook, which can see it with `pending`.
- **Reload.** The running call is cancelled and the next one runs the new version.

## Hosts and messages

- **A host is a peer of Core,** as a reader is. Core's shell launches, holds and ends it, probes it with `Ping`, and starts it again with the outposts' backoff. Only hosts and scenario replay link Wasmtime; Core and the readers run no module code. A synthesizer's host is asked by the speech reducer, never by Core.
- **A lane** in the host is one instance: a worker whose store never leaves its thread, running one call at a time. Every import that can block runs on the host's own input and output threads, so a waiting guest can always be cancelled. The one import that cannot is a call into a DLL.
- **An instance has its own memory limit,** well below its host's, so a module that grows too large ends alone and by name.

**The messages** (new kinds in Core's protocol, so each goes to Dickson, field by field, before the build):

- `Instance { module, version, application }`, a standing request, is exactly one instance. After a trap or a reload Core opens a new one. It ends once: `Trapped`, `OverCompute`, `OverMemory`, `Stuck` or `Cancelled`. `Stuck` is a lane that has not returned from a cancelled call within a grace: the host judges it, by the lane's call state and its own clock, and abandons the lane. So a crash, a reload, a disable and the application's exit all reach the instance the same way.
- `Call { instance, hook, event, args }`, a standing request. Its items are effects and wanted reads (`Wants`), and its final answer is the hook's. The host writes all that one run of the guest produces at once, so Core never acts on part of a run.
- `Resume { call, results }` answers a `Wants`.

**The records in Core.** An application module's instance record is in its application's record, and a global module's in its extension's, so the owner's end drops it. The record owns and orders every call of its instance; the host keeps no queue Core cannot see. Core judges a call's effects and reads in turn, with every fact it owns: a holding call's in the event's own job, any other's in a job made for it.

**Handles.** Core gives and counts them, and names those an instance holds to the outposts, so nothing it holds is released under it. The handles a call was given go when it ends, those under `keep` when they are released or the instance ends. When an outpost ends, its handles answer `gone` without a message; the instance stays open.

**Cancelling is cooperative** (open, with the defaults for the first proof). Core cancels a call when the user acts during a holding hook, when a holding call of the same instance is due, and when the entry, the instance or the extension ends. The call is over for Core at once and everything it sends later is dropped. The guest gets `cancelled` from its next import and runs only to return, so its memory is never lost by timing. A guest cannot run a second call while one is suspended, and a second instance would not share its memory, which is why a holding call cancels instead.

**The bounds:** none on waiting (open, as a change to ADR 0003). The guest's own processor time per call is limited (open, with the defaults for the first proof), paused while it waits, and set generously from the built-ins' measured times. One read at a time per instance; ADR 0003 has one per extension, and the change is open.

## Loading

- **One loader for a module's folder,** whoever's it is. The built-in and developer folders are searched for modules; an installed extension's manifest is checked first and names them.
- **The built-in folder is beside the program,** installed, portable or in development, as `sounds` is, and Core reads it as it starts. So a changed rule needs no build (Dickson, 2026-12-28).
- **A reload is asked for by the control protocol,** for one module or all (Dickson, 2026-12-28), and the answer gives what was loaded or every refusal. The messages, in version 11 (Dickson, 2026-12-29):

  ```rust
  Request::ReloadRules { of: ReloadOf }
  enum ReloadOf { All, Module(String) }
  ReplyPayload::RulesReloaded { generation: u64, modules: Vec<ModuleReload> }
  struct ModuleReload { module: String, outcome: ReloadOutcome }
  enum ReloadOutcome {
      Loaded { rule_count: u32, warnings: Vec<RuleMessage> },
      Refused { refusals: Vec<RuleMessage>, old_still_runs: bool },
      Removed,
  }
  struct RuleMessage { rule: Option<String>, key: String, reason: String }
  ```

  The request carries no path and no rule, so a client can only have Verbatim read its own folder again. The answer comes once the listener uses the new generation and every outpost was written it, so a key pressed after it meets the new rules. The watched folders and the reload key, which come with the extension host, use the same reload. How Core and the readers change over is in [the rules](extension-rules.md), "When the rules change while Verbatim runs".
- **A reload's files are read and parsed on a thread of Core's,** started for that reload and ended by its answer. Nobody waits for the thread, so a disk that never answers stops neither speech nor Core's exit. It holds that reload until Verbatim is restarted: every later one is refused as one under way, a client that waits for Core to be idle is told it is not, and Core writes no checkpoint, so a recording begun meanwhile cannot be replayed. A folder that cannot be read changes nothing, and is not read again until another reload asks.
- A loader thread of Core's reads folders and packages, checks manifests and rules, derives what each component may do from its imports, and has the extension's own host compile it. Conflicts are judged from everything a scan found, never by which came first. The checks run again at every load, so a folder changed after its install fails instead of loading.
- **Installing** unpacks into a hidden staging folder beside the destination, renamed into place once every file is written and checked, because a package that writes outside its folder would undo the sandbox.
- **At most one installed extension claims an application,** above the built-in, and no two modules of one extension claim the same one; a second is refused at install. So installed extensions need no order among themselves there. While the developer folder has a module for an application, it takes the installed one's place, as NVDA's scratchpad does.
- **Which application a process is** is decided by one function, `app_name` in `verbatim_reader_rules::answers::windows`. Both reads of a program call it: `program`, by which the listener, the outposts and Core's shell read the program of a window, and `held_exe`, by which an outpost names the program it takes hold of as Core assigns it. The name goes with each window that a message names, and Core keeps no record of names (Claude, 2026-12-29). Both reads will see through a console to its client, `wwahost.exe` to the application it hosts, and `msedgewebview2.exe` to its parent.
- **The developer folder** is watched, and a change is checked whole before it replaces what runs.
- **What is spoken:** "Loaded" and the module's name in the developer folder; "Reloaded" and the module's name, or "Reload of" the module "failed" with the reason's first line, for any reload, one asked for by the control protocol included (Dickson, 2026-12-29); and "Built-in module" its name "failed to load", or "Built-in modules failed to load" where their folder cannot be read, both owed to the first focus, which would cut off what was said before it. A reload of all names only the modules that changed or failed, and says "Reloaded" alone if none did. Where the folder cannot be read, "Reload failed" and the reason are said, and the request is answered with the error frame. That frame also answers a request made while another reload is under way, and one for a name that can be no module's, and nothing is said of those two.

## Trust, and what is refused

### An installed extension

What an installed extension may do is open; this is the recommendation. The goals and the threat model are in [the security model](security-model.md).

- It runs in its own AppContainer with a memory cap and a processor cap. It can write only its own data folder.
- What it can do comes from the functions its component imports, never from what it claims. The install dialog is built from that.
- **Its rules and hooks never apply to Verbatim's own windows and menu,** whatever they name (Dickson, 2026-12-24). So the Extensions dialog always speaks. Core checks this for every module that is not built in, as it judges a rule or offers a hook, by whether Verbatim itself made the window. A window or menu made for an extension, once extensions can make them, is not covered, so extensions can correct those; each such window therefore carries which extension it was made for.
- An application module reads its own applications. A global module reads what its manifest names. Core refuses the rest before anything is sent, and accepts only handles it gave that instance.
- The dialog warns: "Sees what you type" for a command on a plain character key; "Changes how Verbatim reads every application" for any-application rules, which are data: the readers apply those about a window, and Core the rest; and that a DLL runs outside the Wasm sandbox, though the container still holds it.
- **An update asks again** if it would add anything to what the install dialog showed: an import, an application, any-application rules, a DLL, or a command on a plain key. Until the user agrees, the old version stays.
- On secure screens only extensions an administrator allowed load, with a scratch folder in place of the data folder.
- **The manifest names only what an import cannot say:** the network hosts, a braille driver's devices, and whether a DLL uses the network.
- **Warnings that come with later imports:** "Can send what you copy to" the host, for reading the clipboard together with the network; "Can send what you type to" the host, for a command on a plain key together with it; and "moves the caret in it", on an application's row, for selecting text.
- An update also asks again for a new way out for the user's content, or a new source of it in an extension that already has one.
- **Third parties' rules for every application,** shown at install as above, are open; recommended: allowed.
- **The data folder** can be read and written, has a size cap, resolves every path inside itself and holds no links. A store for secrets such as an API key is apart from the settings file. An instance's memory is otherwise its only state; Verbatim saves nothing about it.
- **Not promised:** Verbatim does not keep content from an extension the user installed, nor protect the install dialog from other programs the user runs.

### While Windows is locked

This list is open; it is the recommendation. Whether an extension's rules or Core serve the sign-in and lock screens is open too.

NVDA runs only a fixed list of its own commands there (`scriptHandler.py` 101 to 108, `utils/security.py` 71). The whole boundary for Verbatim:

- **Commands:** only those on NVDA's list run. Most are Core's: review, object navigation, the mouse, braille and touch. Four are built-in modules': Report title, Report focus, time and date, and battery status. No installed extension's command runs.
- **Extension code:** only those four commands' own `on-command` hooks. No other hook is called, built-in or installed. Any call running when Windows locks is cancelled, and nothing it does afterwards is taken: no speech, clipboard, dialog, click or change. NVDA does run add-ons' event code there; this is stricter, because a module can hold text from before the lock.
- **Core's own code** does what NVDA's lock-screen module does (`appModules/lockapp.py` 75 to 106): when the review position does not follow the focus, it moves to the lock screen, so that nobody can read its old place, and returns afterwards; and the mouse object moves too.
- **The sign-in screen counts as locked.** NVDA reads its message boxes again when the last button, right after the message, gets the focus (`logonui.py` 111 to 129). No hook may run there, so Core does it, as part of the same lock-screen code. Without it you would hear only "OK button" after a wrong password. Rules for that screen, such as the one that makes its window a dialog, do apply.
- Every read of anything below the lock screen, and every handle to it, answers `outside`.
- Rules go on applying, installed ones too. They are data and can hide something but not reveal anything.
- No list dialog's answer reaches a module, and no timer fires, until Windows is unlocked.
- If Verbatim does not know whether Windows is locked, it counts as locked (security model, B3).
- A synthesizer still gets the text, since it speaks. A speech-text stage from an installed extension does not.

Core has the command check but not the lock state yet: `Gate::NOW` always says unlocked. Judging which windows are below the lock screen waits for UIAccess.

### Refused for good

Raw UI Automation or COM; code inside other processes; other processes' memory; the registry; starting programs; threads; another extension's functions; changing Verbatim's settings; and seeing every key before Verbatim, which would show an extension everything typed and make each key wait for another process. Winamp's playlist needs another process's memory; what to do about it is open.

**Left out, and an author will notice:** speaking after the default announcement, which no NVDA application module does; Python; settings panels of one's own design; install and uninstall code. A sound on every focus has no place yet. Hearing or reading all that Verbatim speaks comes in a later phase ([Office's second set](../roadmap/office-second-set.md)). Speech history is built into Verbatim ([speech text](../roadmap/speech-text.md)), so repeating and copying the last spoken information are Core's own commands, and so is reading the active window.

**Considered and left out,** each because no user is left for it or because it can be added later without breaking a file:

- *An action that changes a control's content.* Outlook's address buttons are told by role and state alone, so Core corrects them for every program, and Word's texts are `on-text`'s.
- *`supports = "table"` in documents.* Its one user is Chromium read through UI Automation, where Core's own reading knows a layout table.
- *Correcting a control's relatives.* Where a parent or children are read from is planned as a rule ([the rules](extension-rules.md), "How the format grows"), and the other cases are the readers' own.
- *Hooks for Report location, for turning pages and for going on with say all.* They are parts of the text that a module supplies.
- *A hook as a control loses the focus, and one as an instance starts or ends.* Each has one user, whose own phase can meet it: mIRC's by live text of a control that a rule names, Word's maths reader with Word.
- *More for add-on authors:* reading the navigator object or the review position, a language or priority for a message, a help file and home page, and a menu item. Each only adds a function or a key, so each waits for the first author who asks.
- *New hooks for NVDA's extension points.* Those that change or watch speech, tell of a gained or lost application, and serve braille are designed here or planned with their phases. Those that see every key are refused for good, and those about windows, sounds, synthesizers and secure screens are Core's own. The others wait for an author, since each can be added as a function.

## The speech-text stage

For translation, language detection and rewriting; NVDA's `filter_speechSequence`. It is a step of the speech reducer, not of Core, in a host of its own that only the speech reducer asks. Interruption is the speech reducer's fact, so judging a waiting utterance in Core would judge it in two places, and Core's queue would wait for a translation.

- It takes each utterance's text and language tags and returns new ones. Its registration names the kinds of utterance it takes, so a translator can leave typed characters alone.
- The utterances it takes keep their order among themselves. Others pass by, so a toast can be spoken before an earlier utterance still being translated. NVDA keeps the order only by blocking all speech.
- Whatever cuts an utterance cancels its call. So typing interrupts a slow translation as it interrupts speech.
- Never sent through a stage: Verbatim's messages about extensions, and a stage's own failure message. Stages do apply to Verbatim's own dialogs, menus and settings (Dickson, 2026-11-06); leaving those out too, so that the speech needed to turn a stage off never depends on it, is recommended and waits for Dickson ([the extension host phase](../roadmap/extension-host.md), "Waiting for Dickson").
- The original text is never spoken in place of a failed answer; the stage declares what is said instead, such as "Translation failed".
- What gives speech back from a stage that never answers is not settled, and comes with the stage's own design.

## Recording and replay

Rules and guests run again in a replay, and DLL calls are recorded like calls to Windows (Dickson, 2026-12-24).

- A replay takes only what came from outside: each import's answer, clock, random numbers, files, network, and each DLL call with its answer.
- **A recording that no built-in hook matches still replays** after the host is built. One holding a hook's trigger, such as a File Explorer tab switch, is recorded again when that built-in lands.
- **Moving a correction into a rule** leaves the calls the same, but a recording made before it holds no rule file, so it is made again and its speech compared with the old one's (Dickson, 2026-12-29). Core judges the two that need the parent's automation id, the task switcher's items and search suggestions, by the focus ancestry, so a rule for them changes no call. `LoopingSelector`'s value, which the reader works out, is in no recording.
- **A replay runs the module files its recording holds,** built-in ones too, so it is exact and an edited rule breaks no recording (Dickson, 2026-12-29). To try a changed rule on an old run, the rule is edited in a copy of the recording's database. For a window rule or an early refusal, each message that carries it, to the listener and to the outposts, is edited to match, or the replay fails on it; any other rule is in no message. A rule that needs a read or a message the run did not make needs a new recording.
- **The rules' generations** add messages at the start and a number to every event told, so the recordings are made again for them, in the one round that ends [the phase](../roadmap/rules-only-extensions.md).
- With no extension loaded, Verbatim makes no call and sends no message it would not make otherwise.
- A read the recording does not hold is a miss, never invented. A guest stopped at a limit ends at its last import, and a reload is a recorded event.

**In every replay:** an instance holds no handle Core's records do not name; every call, read and instance ends once; no effect applies after its call has ended; nothing below the lock screen reaches a guest while Windows is locked.

**Other tests:**

- *Contracts:* a component for each import and export, with every type there and back; each import outside the API refused with its exact message; every import mapped to a line of the install dialog or to nothing; matchers and layers; packages whose paths escape.
- *Cost:* the build fails if an event of the hot path waits for a host and its registration is not listed with its measurement.
- *Live:* the container, the memory cap and Wasmtime on ARM64, in the host's own tests.
- *Built-ins:* one scenario per ported behaviour, compared with NVDA's module run live ([ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)). A built-in from an NVDA add-on may have the add-on run beside it.

## Cost

The budget is 10 ms from event to speech queued. [Measured](../../experiments/what-calling-an-extension-costs/readme.md) on 2026-12-24, optimised, with a contained host and an idle or busy computer:

- a hook with no read: about 0.13 ms at a key's pace, 0.18 at the 90th percentile;
- each read, between host and Core only: 0.06 to 0.09 ms more;
- a thousand rules, walked in full: 0.01 to 0.02 ms;
- a host's launch to its first answer: about 11 ms, 12 at worst.

**Not measured:** what a read costs in the program being read. Below it is 1 to 1.5 ms, an old figure from a debug build that also counted logging, so probably too high. It is now nearly all of every total. Totals are estimates.

- **A key, a caret move, a typed character:** nothing, unless a module binds the key. A module that asks for `caret-moved` is called after Verbatim's own work for the move.
- **An event reaching the listener, choosing an API, an event nobody registered for:** one table lookup each.
- **A rule, today:** a lookup. With a relative or a focus fact, one more read, 1 to 1.5 ms, only when the control's own facts match.
- **A hook:** 0.13 ms, plus the guest's own work. **Each read by a hook:** about 1.1 to 1.6 ms.
- **Explorer's tab switch:** a call, a read, and Core's read to announce the tab: 2.2 to 3.2 ms.
- **Three separate reads in one hook:** 3.3 to 4.8 ms, within budget. **Total Commander's left or right panel:** 4.4 to 6.4 ms on each panel change, within budget.
- **Mouse tracking and object navigation** read many controls, and each that matches an `on-node` registration costs a hook, 0.13 ms.
- **The first call to an installed extension:** nothing extra once its host is running. If the application's first event arrives sooner, it waits for what is left of the 11 ms.

**Limits of the measurement:** the guest was written by hand and not in Rust, on a virtual machine and x64 only, with 20 samples a case, so a rare delay would not show. Asynchronous imports and the memory and processor caps were not in it. Windows' own boost for a woken thread keeps a hook quick on a busy computer; without it a hook took 8 to 15 ms, so it is never turned off.

## Extensions off, or failing repeatedly

**Built-ins are always on, rules and code** (Dickson, 2026-12-24), on secure screens too. This matches NVDA: `--disable-addons` skips installed add-ons and the developer's scratchpad folder (`addonHandler/packaging.py` 43), and every application module that ships with NVDA still loads. So "extensions off", which the user can ask for, means installed extensions and the developer folder only.

- **An installed extension fails three times in a minute:** it is turned off for the session, spoken with its name.
- **One built-in's code fails three times in a minute:** that module's code alone is turned off for the session, spoken once. Its rules and every other built-in stay on. A failure is a crash, a limit passed, a stuck DLL, or the host ending while its call was running. *Cost:* that application loses the corrections that need code until Verbatim restarts, and if the host ends with two built-ins' calls running, an innocent one may be counted. *The other choice* is never to turn one off, as NVDA does, which logs each error and goes on. In NVDA an error is instant; here a guest that spins would delay each of its events by the whole processor limit, for the rest of the session.
- **The built-ins' host ends with no call running:** it is started again when next needed. Nothing is turned off.
- **Verbatim itself crashes twice in two minutes:** the guardian's last restart leaves installed extensions off. Whether it may also leave built-in code out is open; recommended: it stays on.

## What is built when

Sizes are estimated product lines.

1. **Skeleton.** The fixed list of what each event carries, with class name, automation id and framework, on ancestors too; the focus facts the rules need where a read must carry them. The readers tell a missing text, an empty one and a control that no longer answers apart. `variant_string` (`crates/verbatim-uia/src/com.rs` 120) turns an empty text, a failure and "not supported" all into none, and `text_field` (`crates/verbatim-ia2/src/accessible.rs`) turns a null text into an empty one. What Core speaks must then skip an empty text itself. It changes what a recording holds, so it comes before the scenarios are recorded again. One way to read a control as presented.
2. **Rules-only extensions,** a phase of its own before events and objects ([its work](../roadmap/rules-only-extensions.md)). Built: the rule types, the `module.toml` parser with its load checks and a heading for each kind of rule, and the built-in modules read from `extensions/builtin/` beside the program as Core starts. Built too: the reload by the control protocol, which sends the readers each new generation of rules. To build: the matcher in Core and the readers. A test loads every file that ships, so a bad one fails the tests, not the user's start. The corrections in code then move into files, and events and objects writes its own as files from the start. *Of `module.toml`:* `applications`, the rules and `sleep-mode`. `{ message = ... }` is refused until the `locale/` folder exists, in the next step.

   `BehaviourRule` has no matcher in the code, and `Rewrite` cannot set a role; both change here.

   To settle in this step's build:

   - *Rules that change a control never reach Core's focus test.* A test holds that. Qt's application, whose focused state NVDA removes so that false focuses fail the test (`qt.py` 127 to 135), is therefore a `refuse` that restates the test: `qt-application-focus-proves-nothing`, in `docs/porting/rules/msaa.rules.toml`.
   - *The loader says what each rule costs, and what its text does not show.* For each rule it logs, at debug, who judges it, when, of which events, and what its match names; and for a `refuse` with a `not`, that it also refuses when what stands in the `not` cannot be read, as of a control that is closing, since what cannot be read passes no test. That is no warning, because such a rule can be right as it stands (Claude, 2026-12-30). The moment shows a `refuse` that one more fact has moved from before Core is told of an event, where it costs nothing, to a later one, with a read for every event of a flood. Which reads a rule adds is not known at load: the matcher asks for a dearer fact only once the cheaper ones leave the rule possible. Its message for an unknown fact named `id` or `backend` says that the line must stand above the match.
   - *`value-from-selection` takes a second request only where a rule gives it.* A combo box with no value pattern, and a list whose class names a `LoopingSelector`, have their selected item's name read as their value, by the read of the control (`crates/deterministic/verbatim-reader-rules/src/facts/value.rs`). For any other control Core asks the first selected item's name after a rule has given it the behaviour, together with any relatives: Core holds the rules, and a reader that always asked would call the application for every list. The price is 1 to 1.5 ms by an old figure, on these controls only. The reader's `ValueFromSelection` flag, which says that a control is one of the first two, goes; the plain `HasValuePattern` stays.
   - *`value-after-list-selection` takes no request when the box is focused,* since its value is read as usual. When a list item's selection arrives from the box's process with window class `ComboLBox`, and the box is the focus, Core makes one request: which window is the box's own list, and the box's value now. It speaks the value only if that window is the event's. The reader keeps the mechanism (`GetComboBoxInfo`) and loses the test for Windows Forms, which becomes the rule. The rule's own `supports = "selection"` is asked for only when its other facts match.
   - *Rows of siblings by a remote program.* From two or three steps a program is quicker than calls ([when a program is worth it](../../experiments/when-a-program-is-worth-it/readme.md)), but it can [end early at a child window](../../experiments/a-program-ends-its-walk-at-another-threads-child-window/readme.md) with no error, so children would go missing. Two rules make its walk whole: at every end the program meets, one call asks for the next again, and a program goes on from what that finds; and the first step down from a window that a program is given is a call. A row that stops at the number wanted meets no such end, and gains most. A dialog's text stays with calls: every container in it has an end to ask about, so it gains nothing. Built in the phase [UI Automation performance](../roadmap/uia-performance.md); until then rows are read by calls (Dickson, 2026-12-30).
3. **Extension host, first proof.** Report title, then Explorer's tab switch, about 5,000 lines before the first word. *Of `module.toml`:* `component`, `reads`, `[[commands]]`, `[[hooks]]`, and the `locale/` folder. From here `refuse` can stop a hook that NVDA would still call: record it in the parity ledger with the first hook, and say it in the guide.
4. **Extension host, the rest for built-ins,** about 4,000: `on-node`, status bar, lists, the reload of code, the watched folders and the reload key, and the read `clipboard-text`, for Report clipboard text; the time, the date and the battery in the user's format; and asking Windows again which control has the focus. *Of `module.toml`:* `pass-through`, `[[settings]]`, `reads-settings`, `typing-echo`.
5. **Extension host, for authors,** about 3,500: loading installed files from disk, compiling at install, starting their hosts early, `manifest.toml` and packages, install and Extensions dialogs, settings pages, the published SDK and guide. No new part of `module.toml`. Nothing before it needs it, so it could follow browse mode without rework.

At every step the parser refuses a key it does not know, by name, so a file never seems to work when part of it is ignored.

6. **Synthesizers,** then the **Windows built-ins.** The corrections for the month calendar and the toolkits are rules, but for the keys of Qt's table cells, which wait for commands on one control, in Office's second set.
7. **Browse mode:** `browse-mode = "off"`.
8. **After the deadline:** third-party application modules, and `caret-moved` with Eclipse's; the speech-text stage, network and data folder; other programs asking Verbatim to speak; braille and its drivers; the console; and Office's second set, listed whole in `docs/roadmap/office-second-set.md`: acting on controls, setting the focus among it; sending keys; window messages; own windows and controls a module makes up; commands on one control; text supplied by a module, and caret keys; typed characters; the mouse; packaged sounds and say all; reading every application. Also: send a key, wait until a read differs, the time ends, a key is pressed or a focus arrives, then say which; and the control at a place on the screen. And:
   - **Timers,** which fire only while the module's application is in front. An hourly chime therefore has no place.
   - **Reading the clipboard beyond its text,** and hearing that it changed. NVDA's application modules never read it.
   - **`on-text`,** by which a module corrects a text after it is read, such as Visual Studio's line numbers, and Word's bullets and end-of-row marks. The stretches to be spoken go in and come back; the text itself and the places in it never change. Never for a protected field, for Verbatim's own windows or while Windows is locked. It gives a module every text unasked and lets it hide or change what is said, so installing one says that it reads and changes the text, and built-in modules get it first. Its design comes with Office's second set and still needs Dickson's approval.
   - **A caret event that a rule may refuse,** with Word's module, and **a role in words,** with PowerPoint's ([the rules](extension-rules.md), "How the format grows").

## The built-in modules

The Windows built-ins, as `docs/roadmap/windows-builtins.md` plans them. Their rules are in [the rules for NVDA's corrections](../porting/rules/readme.md), and the hooks each NVDA function needs in `hooks.tsv` beside them.

- **File Explorer:** hooks for tab switches, the notification area's focus and the menu bar's exit, the last two answering `handled` while another focus is pending; its status bar by the `status-bar` hook. Its tool tips and the mouse moved out of the tray's way wait for the mouse (Office's second set), and its handing of a window's opening to the input panel for the emoji panel. Its list view's repeated focus is Core's repeat test.
- **Notepad:** tab switches, the status bar, the line number box as an edit field.
- **Calculator:** as above. **Settings, Task Manager, Quick Settings, Open With, Start and search:** rules, and `on-node` for what no rule can copy, such as the status of a Quick Settings button.
- **Windows Terminal:** a rule for its second identity. The terminal itself is Core's.
- **Global modules:** the system tray and taskbar lists, from NVDA's `systrayList` add-on; time and date; battery status; Report focus; Report title.
- **Synthesizers:** eSpeak NG and OneCore.

## Limits

- **Five points of the API for code are open,** to be settled with Dickson when the host is designed: a notification's text and activity have no named way to be read, which Calculator needs; what an error from `on-event` does to the event (recommended: the same as `pass`); `path` gives a control in one place and a property in another; no read gives a control's own window; and the answer to a list dialog can do little.
- **What a read costs in the program being read is unmeasured,** and is most of every hook's time. Nor has a real Rust guest been timed.
- An extension that answers in time but wrongly is not caught. Turning installed extensions off recovers.
- `REVIEW.md`'s tables are owed: Decisions for the two reader moments before the rules are built; Order, Failures and Lifetimes before the host is.
