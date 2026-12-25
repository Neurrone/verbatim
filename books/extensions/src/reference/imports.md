# Imports

An import is a function of Verbatim's that your code calls. What your component imports also decides what [the install dialog](capabilities.md) says. You can call one only while Verbatim is calling you, in a [hook](hooks.md).

Nothing here can be run yet. The names are the design's. Arguments and types are not settled ([Reading the examples](hooks.md#reading-the-examples)). When the API exists, this page is generated from it.

## Controls

A control is a handle: your code cannot make one up. It lasts for the call that gave it to you. To use it in a later call, `keep` it.

You start from one of these:

- The control your hook was called for.
- `focus` and `foreground`: the control with the focus, and the window in front.
- `window`: a window, found by its class path or control id, in an application you may read.
- `status-bar`: the bar that Report status bar would find. It skips your own `status-bar` hook.

An application module reads its own applications. A global module reads what `reads` names in [`module.toml`](manifests.md).

## Reading

Each of these is one request to the program, and holds up speech in a hook that holds an event.

- `read`: properties of a control.
- `path`: the control at a path, written as in a rule: `"first-child.next"`. It takes any number of steps. `ancestor` and `child` are not among them, since they need conditions.
- `children`: all children.
- `ancestors`: the controls above, up to one that fits a match.
- `find`: the first controls inside that fit a match.

A match is written as [a rule's](matchers.md) is, as text: `"automation-id = 'TabListView'"`.

What you read has Verbatim's own corrections, never another extension's. You can ask for the raw facts instead. Whether your own rules count too is not settled.

A read gives nothing where the control lacks the property, and otherwise one of these errors:

- `outside`: the control is not in what you may read, or is below the lock screen.
- `gone`: it no longer exists.
- `failed`: the program did not answer the question.
- `cancelled`: your call was ended. Return at once.
- `limit`: a limit was passed.
- `bad-request`: the request was wrong, such as a word in a path that is none. It says why.

### Example: watch a value

One command remembers the control you are on. Another says its value later, from anywhere in the program. It shows `focus`, `keep`, `read` and an error that matters.

```toml
applications = ["handbrake"]
component = "watch.wasm"

[[commands]]
id = "watch"
gestures = ["control+shift+w"]
description = "watch-description"

[[commands]]
id = "say-watched"
gestures = ["control+shift+v"]
description = "say-watched-description"
```

```rust
#[derive(Default)]
struct Watch {
    watched: Option<Control>,
}

fn on_command(&mut self, cx: &mut Cx, command: &str, _trigger: Trigger) -> Result<(), Error> {
    if command == "watch" {
        let control = cx.focus()?;
        cx.keep(&control);
        self.watched = Some(control);
        cx.message(msg!("watching"));
        return Ok(());
    }
    let Some(control) = &self.watched else {
        cx.message(msg!("nothing-watched"));
        return Ok(());
    };
    match cx.read::<Value>(control) {
        Ok(Some(value)) => cx.message(value),
        Ok(None) => cx.message(msg!("no-value")),
        Err(Error::Gone) => cx.message(msg!("watched-is-gone")),
        Err(error) => return Err(error),
    }
    Ok(())
}
```

A kept control lasts until you release it or your module's copy ends.

### Where the others are shown

- `path`: the File Explorer tab, in [`on-event`](hooks.md#on-event).
- `status-bar`: foobar2000, in [`on-command`](hooks.md#on-command).
- `foreground`, `find` and `children`: the list of tabs, in [`on-list-dialog`](hooks.md#on-list-dialog).
- `ancestors`: [Calculator's result](../tutorials/calculator-result.md).
- `window`: [What is playing](../tutorials/global-module.md).

## Facts that need no request

- `event.pending("focus")`: another focus is waiting. `event.pending_same()`: another event of this kind is.
- `cx.keys()`: Caps Lock, Num Lock and Scroll Lock, and Alt, Control, Shift and Windows as they were when the event came.
- `cx.application()`: the program, with its version. To do something for some versions only, put `application-version` in the match instead.
- `cx.setting("id")`: one of your settings, or one of Verbatim's that `reads-settings` names.

## Speaking and showing

- `message`: says a text and shows it in braille. `.speech_only()` and `.braille_only()` limit it. The text is one read from the program, or one of your own by name.
- `announce`: speaks a control as Verbatim does a focus.
- `spell`: spells a text, with the user's capitals and character descriptions.
- `cancel-speech`: stops speech.
- `tone`: plays a tone.
- `browseable-message`: shows a text in a window to read.
- `show-list`: shows a list to choose from. The answer comes to `on-list-dialog`.
- `copy-text`: copies a text. If you ask, Verbatim says that it did, or that it could not.
- `log`: writes to Verbatim's log. Never write there what the user reads or types.

When they work:

- A command's speech is dropped once another key is pressed. Speech for a program that is not in front waits, and never interrupts.
- `copy-text`, `show-list` and `browseable-message`: only from a command, or while your application is in front.
- `cancel-speech` and `tone`: only while your application is in front, or during its command until another key is pressed.

### Example: read what you copied

`clipboard-text` gives the clipboard's text. This global module's command opens it in a window, to read line by line:

```toml
component = "clipboard-window.wasm"

[[commands]]
id = "read-clipboard"
gestures = ["verbatim+shift+c"]
description = "read-clipboard-description"
```

```rust
fn on_command(&mut self, cx: &mut Cx, _command: &str, _trigger: Trigger) -> Result<(), Error> {
    match cx.clipboard_text()? {
        Some(text) => cx.browseable_message(msg!("clipboard-title"), text),
        None => cx.message(msg!("clipboard-has-no-text")),
    }
    Ok(())
}
```

### Example: a beep in place of a message

A chat program tells of each new message. With the user's setting on, you hear a beep instead; a command turns that on and off. Verbatim shows the setting on a page of its own and saves it.

```toml
applications = ["example-chat"]
component = "chat-beep.wasm"

[[settings]]
id = "beep"
label = "beep-label"
kind = "toggle"
default = false

[[commands]]
id = "toggle-beep"
gestures = ["control+shift+b"]
description = "toggle-beep-description"

[[hooks]]
hook = "on-event"
backend = "uia"
[hooks.match]
kind = "notification"
activity = "NewMessage"
```

```rust
fn on_event(&mut self, cx: &mut Cx, _control: &mut Control, _event: &Event) -> Result<Answer, Error> {
    if !cx.setting("beep")? {
        return Ok(Answer::Pass);
    }
    cx.tone(880, 50);
    Ok(Answer::Handled)
}

fn on_command(&mut self, cx: &mut Cx, _command: &str, _trigger: Trigger) -> Result<(), Error> {
    let beep = !cx.setting("beep")?;
    cx.set_own("beep", beep)?;
    cx.message(if beep { msg!("beep-on") } else { msg!("beep-off") });
    Ok(())
}
```

`set_own` changes your own settings only. It is not settled whether modules may.

## Changing a control or moving on

- In a hook, functions such as `control.set_value` change the control. They apply when you answer.
- `navigate`: moves the navigator object to a control.
- `hand-on`: has Verbatim handle a change of a control now, or take a control as the focus. To move a focus to a nearby control, write a rule with `redirect-focus` instead.
- `raise`: puts an event on a control behind those that wait.

### Example: move to the status bar

After this command you can review foobar2000's status bar letter by letter:

```toml
applications = ["foobar2000"]
component = "go-to-status.wasm"

[[commands]]
id = "go-to-status"
gestures = ["control+shift+s"]
description = "go-to-status-description"
```

```rust
fn on_command(&mut self, cx: &mut Cx, _command: &str, _trigger: Trigger) -> Result<(), Error> {
    match cx.status_bar()? {
        Some(bar) => {
            cx.navigate(&bar);
            cx.announce(&bar);
        }
        None => cx.message(msg!("no-status-bar")),
    }
    Ok(())
}
```

## Not settled enough for an example

- The arguments of `hand-on` and `raise`.
- The names of two reads: the time or date in the user's format, and the battery's charge with the time left.
- The name of the request to ask Windows again which control has the focus.
- `click`: for Verbatim's own modules only, at first.
- Reading a text by line or word, with its formatting, and selecting in it.

## What no extension gets

UI Automation or COM directly, code inside other programs, their memory, the registry, starting programs, threads, changing Verbatim's settings, and every key the user presses.
