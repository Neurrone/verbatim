# Generated settings and gesture tables

The settings table generated from NVDA's `config/configSpec.py`, and the command and gesture map from its `@script` decorators, `__gestures` tables, drivers' gesture maps and locale `gestures.ini` layouts. A port-list entry marked "Generated." is covered by these items: its setting or binding comes from the table, and the feature that reads it keeps its own item in its piece.

Rules: [the porting guide](../porting/readme.md); every new settings-file key is a public contract and Dickson's.

## The work

### The generators

- [ ] The settings table: each of NVDA's settings as a typed key with its default, range and section, generated from `config/configSpec.py` at the pinned commit and checked current by `cargo xtask ci`; a key no feature reads yet is loaded and kept, never dropped.
- [ ] The command and gesture map: each script's name, description, category and default desktop and laptop bindings, generated from the `@script` decorators and `__gestures` tables, feeding Core's commands and the hook's map; NVDA's locale layouts generated from each locale folder's `gestures.ini`, chosen by the keyboard layout setting.
- [ ] The braille drivers' gesture maps generated from each driver's `gestureMap`, each binding naming its command.
- [ ] Every entry marked "Generated." checked off when its table carries it and a test reads its value back.

## Verification

- Unit tests: a setting and a binding read back from the generated tables for each section and layout; a stale table fails `cargo xtask ci`.

## Exit

- Every "Generated." entry is carried by a table, and the hand-written setting and binding tables are gone.

## Progress

Parity: 0 of 0 NVDA items in scope done.

Out of scope: 0 rows.
