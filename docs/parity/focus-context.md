# Focus context

Deliberate differences in the ancestry spoken with a focus: entered containers, top-level windows and the window announced on switching applications.

### A dialog's text

NVDA never waits for a dialog to be shown: it reads a dialog focused while hidden when its pass reaches the events, and its text depends on whether that read comes after the show. For Verbatim's Import a Theme dialog, NVDA's busy pass read it about 1 s after Enter and said "Import a Theme  dialog  File name:", "File name:  combo box  collapsed" (5 of 5 captures at the pin).

Verbatim, in the rewrite's Core, does as NVDA: a dialog focused while hidden is read at its focus job's turn, so its text depends on whether that read comes after the show, and nothing waits for the show. The dialog's text itself is read as NVDA's ([focus announcement](focus-announcement.md), "Dialog text, which NVDA reads on entering a dialog").

### Top-level windows in the ancestry

NVDA reads a window above the process boundary through its own API, and speaks the foreground object, the window's client read at its own address, when the focus ancestry changes just below the desktop (`eventHandler.py` 402 to 413, `NVDAObjects/IAccessible/__init__.py` 564 to 578), whether or not the window has a system menu.

Verbatim:

- A window above the process boundary is described from Windows' state, as [Windows and processes](windows-and-processes.md), "Content hosted in another process's window", records.
- The foreground object, the window in front read through its own API, is said when the focus ancestry changes just below the desktop, as NVDA says it, with or without a system menu (`books/dev/src/explanation/design/focus-in-core.md`, "The foreground").

**Approved** (Dickson, 2026-12-16): in two rare cases of 99 ancestors or more, Verbatim cuts speech and says the foreground object where NVDA does not, because Core's record does not show that NVDA would have met a window the two ancestries share:

- The new focus has exactly 99 ancestors read, the last the top-level window's own object, and the old ancestry was cut at a process boundary.
- The old ancestry has the most ancestors, and the new focus, in another process's window inside it, meets one of them above the boundary.

### Window announcement on switching applications

NVDA keeps its last queued focus across a foreground change, so when no other focus was queued while the user was away it judges the return's focus against the focus it left. It speaks the window in front only when its focus difference level is at most 1, and drops a later foreground change as a repeat (`eventHandler.doPreGainFocus`, `eventHandler.py` 402 to 413).

Verbatim, in the rewrite's Core, does the same: its last queued focus is NVDA's record, kept across a foreground change, so a return to a window whose focus did not change is silent, and the window in front is said only through the foreground steps at a focus difference level of 1 or less, pump timing deciding as it does for NVDA (`books/dev/src/explanation/design/focus-in-core.md`, "The foreground").

### A File Explorer folder window opening

NVDA, opening a folder window as `explorer_folder_window` opens it, says the window's title, "Items View list" and the first item in most openings (27 of 29 captures with alpha-58022), and "pane" before "Items View list" in the rest, from MSAA focus events File Explorer raises on the items view's window while the window is still behind, which NVDA's delayed pump lets through its acceptance test.

Verbatim, in the rewrite's Core, does the same: its drain judges an MSAA focus as NVDA's pump does, so the "pane" is said where NVDA says it (`books/dev/src/explanation/design/pump.md`, "The drain").
