# The port list

Part of [the porting guide](../readme.md). Everything in NVDA's pinned source that a port could miss, read mechanically so that nothing is forgotten: application modules, classes (of objects, text, tree interceptors and drivers), where a class is chosen for an object, its text or its browse document, event handlers and what raises events, scripts, gesture bindings and settings. Dialogs, menu items and NVDA's C++ helper are not read.

- `items.tsv` is generated and never edited. An item is identified by its kind, its file under `nvda/source/` and its name; its lines and a detail follow.
- `rulings.tsv` is edited by hand and never regenerated. A row names an item and gives its phase (a file under `docs/roadmap/`), its ruling and the reason. The ruling is `core`, `extension` or `out`, or is empty until it is made; `out` needs a reason. An item with no row has no phase and no ruling (Claude, 2026-12-04).

The `form` column is empty for an item the source states whole. Any other item is listed by its own code, without comments or layout, for a person to read:

- `computed`: an expression gives the value, such as ten gestures from one f-string, or a class whose base is a class attribute.
- `run time`: code binds or makes it while NVDA runs.
- `literal`: a gesture's text outside every form of binding read here, mostly a list that a run-time binding goes through.
- `data file`: a language's `gestures.ini`, listed as one item.

## Making it again

- When the `nvda` pin moves, or the generator changes, stage the new pin and run `python -I docs/porting/port-list/generate.py`. It needs the Python version it names, because another version can write an item's name differently. It runs its tests, reads the commit the index pins, and writes `items.tsv` and `stamp.txt`.
- `cargo xtask docs` fails until that is done, and for each ruling whose item is no longer in the list. Move such a ruling to the item's new name, or delete it if NVDA dropped the item.
- `python -I docs/porting/port-list/phases.py` adds the phase of each item that a phase file names and that has no row yet. It changes no row, and writes nothing when two rows rule on one item, which it names.
