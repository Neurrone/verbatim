# A global module: what is playing

A global module's commands work everywhere. In this tutorial you write one that says what Winamp is playing while you work in another program, and copies it when you press the keys twice.

You cannot build or run it yet: neither the extension host nor its SDK exists. The code is a sketch ([Reading the examples](../reference/hooks.md#reading-the-examples)).

## Declare the module

```toml
reads = ["winamp"]
component = "now-playing.wasm"

[[commands]]
id = "say-track"
gestures = ["verbatim+shift+w"]
description = "say-track-description"

[[commands]]
id = "copy-track"
gestures = [{ keys = "verbatim+shift+w", presses = 2 }]
description = "copy-track-description"
```

- There is no `applications` line. Whether a global module has to say in some other way that it is one is not settled.
- `reads` lets it read Winamp and nothing else. The install dialog says so.
- Each press runs its command at once. A double press says the track, then copies it.

## Write the commands

Winamp shows the track in the title of its main window:

```rust
fn on_command(&mut self, cx: &mut Cx, command: &str, _trigger: Trigger) -> Result<(), Error> {
    let title = match cx.window("winamp", "Winamp v1.x")? {
        Some(window) => cx.read::<Name>(&window)?,
        None => None,
    };
    let Some(title) = title else {
        cx.message(msg!("not-playing"));
        return Ok(());
    };
    if command == "copy-track" {
        cx.copy_text(&title, true);
    } else {
        cx.message(title);
    }
    Ok(())
}
```

- `window` finds a window by its class, here `Winamp v1.x`.
- `true` asks Verbatim to say that the text was copied, or that it could not be.
- `msg!` names one of your own texts. [Packaging](packaging.md) shows where they are kept.

## What you learned

- A global module reads only what `reads` names.
- A command can be bound to a number of presses.
- A command does not hold up speech, so its reads delay only its own answer.

Next, [package your modules](packaging.md) so that others can install them.
