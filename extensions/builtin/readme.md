# Built-in modules

The rules by which Verbatim corrects what applications report wrongly, one folder for each module, named as the module is, with its rules in a `module.toml`. The format is in `docs/design/extension-rules.md`.

The build puts this folder beside the program, and Core reads it as it starts, so a changed rule needs no build of the code. A file with a mistake is refused whole: its reasons are in the log, and Verbatim says that the module failed to load. A file directly in this folder, such as this one, is no module.

A module ships once Verbatim can do everything its rules ask. Those that wait are in `docs/porting/rules`.
