# Try a rule without a build

The rules by which Verbatim corrects applications are in [`extensions/builtin`](https://github.com/Neurrone/verbatim/tree/main/extensions/builtin), a folder for each module with its rules in `module.toml`. [The rules' design](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md) gives their format. If a rule needs a word that the format lacks, see [Adding a fact or an action](adding-to-rules.md).

1. Start the Verbatim of this repository's version.
2. Edit the module's `module.toml` in the repository.
3. Run `cargo xtask reload-rules <module>`, or without a name for every module.

The command copies the module beside the Verbatim that runs, has it read the rules again, and prints what came of each module, with every mistake's file, rule, key and reason. Verbatim says "Reloaded" and the module's name, or "Reload of" its name "failed" and the first reason. A module with a mistake keeps the rules it had. A module deleted in the repository is deleted in the copy too.

To see what a rule did, move the focus away and back, then run `verbatim-inspect focus`: it gives each property of the focus and its ancestors as the application said it, and on the lines after names each rule that changed it and what it made of it ([Inspecting](inspect.md)). A rule that is not named did not match, or changed nothing.

The command fails where a module was refused, where no Verbatim runs, and where the one that runs speaks another version of the control protocol. It writes only in the `extensions/builtin` folder beside the running Verbatim, which the next build makes the same as the repository's again.

At the log level `debug`, a line "Core decided" with `ByRule` names each rule that acted on an event or a focus, what it did and the control it was about. A rule that did not match has no such line.
