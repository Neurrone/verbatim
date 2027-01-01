# Commands' keys and saved settings

The keyboard hook swallowing only the gestures Core has a command for, and Core saving the settings file at every change. Each setting, command and binding itself lands with the feature that reads it, as [a ported item](../porting/verification.md#what-a-ported-item-carries) says.

Rules: [the porting guide](../porting/readme.md); every new settings-file key is a public contract and Dickson's.

Designs: [the settings and their dialog](../../books/dev/src/explanation/design/settings.md), "How a change is made".

## The work

### Own work

- [x] A check in `cargo xtask ci` of Verbatim's settings and bindings against NVDA's at the pinned commit, read from [the port list](../porting/port-list/readme.md)'s `items.tsv`: a setting's name, default and range, and a command's desktop and laptop keys. A difference passes only where it names its parity entry. It covers what Verbatim has, and asks for nothing no feature reads.

### Moved from the skeleton

- [x] The hook swallows only gestures Core has a command for, its table built from `features::COMMANDS` and republished whole when bindings change.
- [x] The settings owner's saver thread, Core saving the whole file at every change ([how it works](../../books/dev/src/explanation/design/settings.md)).

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency:

- [x] `verbatim-settings`, whose settings format is a public contract.

## Verification

- Unit tests: a changed binding republishes the hook's whole table; a gesture with no command passes; a changed setting is in the saved file; the check fails on a default and on a key that differ from NVDA's with no parity entry.

## Exit

- The hook swallows only gestures Core has a command for, Core saves the whole settings file at every change, and the check of settings and bindings runs in `cargo xtask ci`.

## Progress

Out of scope: 0 rows.
