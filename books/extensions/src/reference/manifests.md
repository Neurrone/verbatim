# The manifests

A package has one `manifest.toml`, and each module in it one `module.toml`. A key neither knows is refused by name, never ignored, so a file never seems to work when part of it is left out.

## `manifest.toml`

- `id`, `name`, `description`, `author` and `version`.
- `api`: the version of Verbatim's extension API it needs. An older Verbatim refuses the package and says so.
- `modules`: the modules' folders.

A package is a zip file ending in `.vext`, made by hand: this file, a `locale/` folder and a folder for each module.

## `module.toml`

- `applications`: program names without their file's last ending, such as `.exe`, `.bin` or `.tmp`, or `"any"`. A name that still ends in `.exe` or `.bin` without its last ending, such as that of `setup.exe.tmp`, cannot be written.
- `sleep-mode`: Verbatim stays silent in those programs. Refused with `"any"`.
- `typing-echo = true`: typed keys are spoken outside edit fields too.
- `[[window-rules]]`, `[[event-rules]]` and `[[control-rules]]`: [Rules](rules.md).

A module with code also has:

- `component`: its compiled file.
- `reads`: what a global module may read: applications, or `focus` and `foreground` for those two in any program.
- `[[hooks]]`: `hook`, `backend`, `match` and `on-cancel` ([Hooks](hooks.md)).
- `[[commands]]`: `id`, `gestures`, `description` and `pass-through` ([Commands and gestures](commands.md)).
- `[[settings]]`: `id`, `label`, `kind` (`toggle`, `choice`, `number` or `text`), `default`, and `choices` for a choice.
- `reads-settings`: the Verbatim settings it may see, such as `keyboard.typing-echo`.

No key says what kind of module it is. Whether a global module needs one is not settled.

The keys for code are not settled until the first modules with code are built. [The extension system](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md) describes them.
