# The port list

Part of [the porting guide](../readme.md). Everything in NVDA's pinned source that a port could miss, read mechanically so that nothing is forgotten: application modules, classes (of objects, text, tree interceptors and drivers), where a class is chosen for an object, its text or its browse document, event handlers and what raises events, scripts, gesture bindings, settings, dialogs and menu items. NVDA's C++ helper is not read.

- `items.tsv` is generated and never edited. An item is identified by its kind, its file under `nvda/source/` and its name; its lines and a detail follow.
- `rulings.tsv` is edited by hand and never regenerated. A row names an item and gives its phase (a file under `docs/roadmap/`, or none for what was built with [the skeleton](../../roadmap.md#skeleton)), its ruling and the reason. The ruling is `core`, `extension` or `out`, or is empty until it is made; `out` needs a reason. An item with no row has no phase and no ruling (Claude, 2026-12-04).

Dialogs and menus are listed as a user meets them (Claude, 2026-12-04):

- `dialog`: each class of a window, a settings panel included.
- `message dialog`: each place that shows a message, or that gives a dialog's class texts of its own.
- `control`: each control a user can change or press, named by its dialog and label, or by its variable where no label is given with it. A control and the setting it saves are two items, because a port can have one without the other; the detail names the setting. The choices in a list, text that only explains, and buttons such as OK that have no label of their own belong to their dialog.
- `menu item`: each item of a menu, submenus included, named by its label.

A setting's detail is its rule in NVDA's `config/configSpec.py`, which states its default and any range; a feature flag's rule only names an enum, so the values of `config/featureFlagEnums.py` are added to it as `options` (Claude, 2026-12-27). Tests of Core's compare Verbatim's settings and commands with these rows (`crates/deterministic/verbatim-core/src/tests/nvda.rs`): each key of the settings file is declared in `crates/deterministic/verbatim-settings/src/nvda.rs`, and each command beside its script, as NVDA's, with the parity entry of any difference and what Verbatim has there, or as Verbatim's own.

The `form` column is empty for an item the source states whole. Any other item is listed by its own code, without comments or layout, for a person to read:

- `computed`: an expression gives the value, such as ten gestures from one f-string, or a class whose base is a class attribute.
- `run time`: code binds or makes it while NVDA runs.
- `literal`: a gesture's text outside every form of binding read here, mostly a list that a run-time binding goes through.
- `data file`: a language's `gestures.ini`, listed as one item.

## Making it again

- When the `nvda` pin moves, or the generator changes, stage the new pin and run `python -I docs/porting/port-list/generate.py`. It needs the Python version it names, because another version can write an item's name differently. It runs its tests, reads the commit the index pins, and writes `items.tsv` and `stamp.txt`.
- `cargo xtask docs` fails until that is done, and for each ruling whose item is no longer in the list. Move such a ruling to the item's new name, or delete it if NVDA dropped the item.
- `python -I docs/porting/port-list/phases.py` adds the phase of each item that a phase file names and that has no row yet. It changes no row, and writes nothing when two rows rule on one item, which it names.

## A phase file's NVDA entries

An NVDA entry of a phase file under `docs/roadmap/` is a list line, indented or not, that starts with a checklist box (`- [ ]` or `- [x]`) or with a bold name that opens with a backticked name, "Dialog" or "Menu item" (`- **`), and that cites a Python file of NVDA's pinned source, `nvda/source/<path>.py` or `.pyw`. A citation of anything else, such as a `gestures.ini` or NVDA's C++ helper, does not make an entry. `phases.py` reads the entries that name the port list's items by this rule, and `cargo xtask parity` counts them by it (`xtask/src/parity.rs`): an entry ticked `[x]` is done, a named entry has no box and is not done, and an entry whose text says "not applicable:" is ruled out of the phase's scope (Claude, 2026-12-07).
