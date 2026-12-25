# Hooks

A hook is a function in your module's code that Verbatim calls. Write one only when [a rule](rules.md) cannot do the job, such as joining two texts or answering a key. **A hook costs time:** the event you hook, and every event after it, waits to be spoken until your code answers, and each read you make adds a call into the program.

The extension host is not built, so no code on this page can be run yet.

## Reading the examples

Each example is a whole `module.toml` and the functions that go with it, in Rust.

- The names of hooks and imports are the design's. How arguments are passed, the names of Rust types, and how a module's functions are tied to the SDK are not settled, so the code is a sketch.
- `cx` is how your code reaches Verbatim. [Imports](imports.md) lists what it can do.
- `?` ends the function with the error a read gave. What then becomes of an event is not settled, except that an `on-node` hook leaves the control as it was.

## The hooks

- `on-event`: something happened in your application.
- `on-node`: Verbatim read a control, to speak it.
- `on-command`: the user pressed one of your gestures.
- `status-bar`: the user asked for the status bar.
- `on-list-dialog`: the user answered a list you showed.

Only application modules have `on-event` and `on-node` at first. A module is called for nothing that it did not register in a `[[hooks]]` entry or, for a command, in `[[commands]]`.

## `on-event`

The `match` is written as [a rule's](matchers.md) is, with the event's `kind` in it. It names only what [the event carries](events.md), so no nearby control: your code reads that when it needs it. `kind = "any"` with nothing else asks for every event of the program.

Your code gives one of two answers:

- `pass`: go on as if you had not been called.
- `handled`: you have dealt with it, and Verbatim says nothing of its own.

For a focus, the new window and the containers entered are announced before you are called. So `handled` leaves out only the control, and what you say comes after them.

This one speaks the new tab when you switch tabs in File Explorer:

```toml
applications = ["explorer"]
component = "explorer-tabs.wasm"

[[hooks]]
hook = "on-event"
backend = "uia"
[hooks.match]
kind = "selection"
role = "tab"
```

```rust
fn on_event(&mut self, cx: &mut Cx, tab: &mut Control, event: &Event) -> Result<Answer, Error> {
    // Explorer reports each switch twice. Speak for the last one only.
    if event.pending_same() {
        return Ok(Answer::Pass);
    }
    let states = cx.read::<States>(tab)?;
    if !states.is_some_and(|states| states.contains("selected")) {
        return Ok(Answer::Pass);
    }
    let list = cx.path::<AutomationId>(tab, "parent")?;
    if list.as_deref() != Some("TabListView") {
        return Ok(Answer::Pass);
    }
    cx.announce(tab);
    Ok(Answer::Handled)
}
```

A rule cannot do this, since no rule makes Verbatim speak.

**When your hook is ended early.** If the user presses a key, clicks or touches the screen while your hook holds an event, the call is cancelled. `on-cancel`, beside `hook`, says what becomes of the event: `"pass"`, which is meant when you leave it out, or `"handled"`. That meaning may still change. [The Calculator tutorial](../tutorials/calculator-result.md) uses it.

## `on-node`

Called for matching controls that Verbatim reads for its own speech. It may read the control and change it, but not speak. It is not called for terminal output or for progress.

A toggle button in Quick Settings has a status in words, which only code can read. This one speaks it as the button's value:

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
fn on_node(&mut self, cx: &mut Cx, button: &mut Control) -> Result<(), Error> {
    if let Some(status) = cx.read::<ItemStatus>(button)? {
        button.set_value(status);
    }
    Ok(())
}
```

Changes apply only when your function has returned. If it crashes halfway, nothing changes. To give a control a fixed text, or one from a control beside it, write a rule with `set.name` instead.

## `on-command`

Called for each press of a gesture in `[[commands]]` ([Commands and gestures](commands.md)). Later keys and events do not wait for it.

This one says how much of a track has played in foobar2000, from the status bar:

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
    // The fifth part of the text is "1:23 / 4:56".
    let elapsed = text
        .as_deref()
        .and_then(|text| text.split('|').nth(4))
        .and_then(|times| times.split('/').next())
        .map(str::trim);
    match elapsed {
        Some(time) => cx.message(msg!("elapsed", time = time)),
        None => cx.message(msg!("no-track")),
    }
    Ok(())
}
```

`msg!` names one of your own texts, in your `locale/` folder.

## `status-bar`

Gives Report status bar a control to read, or the text to say. It may read, but not speak. You need it only where Verbatim does not find the bar by itself.

Notepad's bar is found by a text inside it:

```toml
applications = ["notepad"]
component = "notepad-status.wasm"

[[hooks]]
hook = "status-bar"
```

```rust
fn status_bar(&mut self, cx: &mut Cx) -> Result<Option<StatusBar>, Error> {
    let window = cx.foreground()?;
    let texts = cx.find(&window, "automation-id = 'ContentTextBlock'")?;
    let Some(text) = texts.first() else {
        return Ok(None);
    };
    let bar = cx.path::<Control>(text, "parent")?;
    Ok(bar.map(StatusBar::Control))
}
```

With none, the next layer is asked, and at last Verbatim looks for itself.

## `on-list-dialog`

Called when the user answers a list that `show-list` showed. This one lists the tabs open in File Explorer and spells the name of the one you choose:

```toml
applications = ["explorer"]
component = "tab-names.wasm"

[[commands]]
id = "spell-a-tab"
gestures = ["control+shift+t"]
description = "spell-a-tab-description"
```

```rust
#[derive(Default)]
struct TabNames {
    names: Vec<String>,
}

fn on_command(&mut self, cx: &mut Cx, _command: &str, _trigger: Trigger) -> Result<(), Error> {
    let window = cx.foreground()?;
    let lists = cx.find(&window, "automation-id = 'TabListView'")?;
    let Some(list) = lists.first() else {
        cx.message(msg!("no-tabs"));
        return Ok(());
    };
    self.names.clear();
    for tab in cx.children(list)? {
        self.names.extend(cx.read::<Name>(&tab)?);
    }
    cx.show_list(msg!("tabs-title"), &self.names);
    Ok(())
}

fn on_list_dialog(&mut self, cx: &mut Cx, chosen: Option<usize>) -> Result<(), Error> {
    if let Some(name) = chosen.and_then(|place| self.names.get(place)) {
        cx.spell(name);
    }
    Ok(())
}
```

What is remembered between calls is your module's own memory, here `names`. A list's buttons, the form of its answer, and whether this hook needs a `[[hooks]]` entry are not settled.

## Order

1. Every layer's rules. An event that any rule refuses reaches no hook.
2. The hooks, from the highest layer down: an installed extension's or the developer folder's, then the built-in's. Each sees the control as those before it left it. `pass` goes on, `handled` ends it.
3. Verbatim's own handling.

For `status-bar`, the highest layer that gives one wins.

One copy of your module runs one call at a time, so it needs no locks. A hook that holds an event cancels a running command or caret call of the same module.

[The design](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md) has the reasons, and the measured cost of a call and a read.
