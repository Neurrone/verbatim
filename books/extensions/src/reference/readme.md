# Reference

The reference describes extensions as designed. Verbatim does not load them yet. Once the API exists, the pages on hooks, events and imports are generated from it.

## Writing a module

- [The manifests](manifests.md): every key of `manifest.toml` and `module.toml`.
- [Matchers](matchers.md): how a rule or a hook says which windows, events or controls it is about.
- [Rules](rules.md): corrections without code. Start here.
- [Hooks](hooks.md): the functions in your code that Verbatim calls, for what a rule cannot do.
- [Events](events.md): the kinds of event that a hook can have.
- [Commands and gestures](commands.md): keys, and pressing them more than once.
- [Imports](imports.md): the functions your code can call.

## Security and permissions

- [Capabilities and the install dialog](capabilities.md): what each group of imports gives an extension and what the user is shown for it.

## Reliability and performance

- [Limits](limits.md): what is limited and what is not.
