# Commands and gestures

A command is something the user does with a gesture, such as a key press. You declare it in `module.toml`, and Verbatim calls your [`on-command`](hooks.md#on-command) hook for each press. A rule cannot answer a key, so a command always needs code.

Extension code cannot be run yet.

## Declaring a command

Each command starts with `[[commands]]` and has:

- `id`: its name, once in the module.
- `gestures`: the keys, as a list.
- `description`: the name of a text in your `locale/` folder, saying what the command does.
- `pass-through`, optional: `true` sends the key to the application too.

An application module's commands work while the focus is in one of its applications. A global module's work everywhere.

## Gestures

Write a gesture as `"verbatim+t"` or `"control+shift+e"`. For more than one press, write the keys and the number of presses:

```toml
gestures = [{ keys = "verbatim+shift+w", presses = 2 }]
```

[A global module: what is playing](../tutorials/global-module.md) has the whole example, with a second command on a single press.

Names that begin with `touch:` and `braille:` are reserved, and refused until Verbatim has those gestures.

## Several presses

- Every press runs its command at once. Verbatim does not wait to see whether another press follows.
- Only a list waits. If you bind the same keys to more presses, the list that a press opens is held until the time for a further press has passed. So a double press never shows the first press's list.
- What a third press does when you have bound only two is not settled.

## Keys that also go to the application

With `pass-through = true`, the key goes to the application at once, and your code runs without holding it up. So do not count on running first. A command that must act before the application gets the key cannot be written yet.

## When two commands share a gesture

The first of these that has the gesture gets it:

1. An installed global module.
2. The application's module, an installed one before the built-in.
3. Verbatim's own commands for the control or the document.
4. Verbatim's general commands.

The install dialog lists each gesture of yours that is already in use, with what it replaces. The user can change your gestures.

## Not settled

- What `on-command` is told of the keys that were pressed, beside the command's `id`.
- How a command says that it also speaks in on-demand mode, or that it belongs to one control.
