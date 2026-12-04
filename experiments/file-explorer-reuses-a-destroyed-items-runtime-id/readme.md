# File Explorer reuses a destroyed item's runtime id

Why the recorder reads the element it last found under a runtime id when another seems to have taken it ([verbatim-capture](../../books/dev/src/reference/crates/verbatim-capture.md), "How it works").

`reuse.py` opens a folder of four items, goes into its subfolder with Enter and back with Backspace 20 times, and looks at each item shown. `hold` keeps a reference to every item seen, and `free` keeps none. It takes the desktop and closes what it opened. Run it with `uv run --no-project --with comtypes python reuse.py free`.

## Results

2026-12-05, Windows 11 26H2 (10.0.26300), 100 items shown in each run:

| | `free` | `hold` |
| --- | --- | --- |
| Items with a destroyed item's runtime id | 29 | 47 |
| Of these, with the destroyed item's name too | 8 | 9 |
| Of these, in the list the destroyed item was in | 0 | 0 |

- A destroyed item's id was reused while references to it were held, so holding one does not prevent it.
- All 77 reads of a destroyed item whose id was reused failed with `UIA_E_ELEMENTNOTAVAILABLE`. None answered for the new item.
- `CompareElements` said all 77 times that the destroyed item and the new one are the same, since it compares their runtime ids.
