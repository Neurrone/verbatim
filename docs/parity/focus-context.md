# Focus context

Deliberate differences in the ancestry spoken with a focus: entered containers, top-level windows and the window announced on switching applications.

### A dialog's text

NVDA never waits for a dialog to be shown: it reads a dialog focused while hidden when its pass reaches the events, and its text depends on whether that read comes after the show. For Verbatim's Import a Theme dialog, NVDA's busy pass read it about 1 s after Enter and said "Import a Theme  dialog  File name:", "File name:  combo box  collapsed" (5 of 5 captures at the pin).

Verbatim: a dialog's text is read only once it is shown, by postponement: a focus read whose top-level window is a hidden dialog is answered with that window, and at the dialog's show, or at a foreground report naming it, Core reads the focus again, so the dialog is said with its text, then its field (Dickson, 2026-11-19 and 2026-11-20). A caret key and a modifier alone pressed while the dialog is hidden read nothing, as in NVDA ([captures](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core/tests/fixtures/hidden_dialog/s7), `import-rightarrow-1` to `-3`, `import-control-1` to `-3`).

What users hear:

- A dialog is said with its text where NVDA says it without, whenever NVDA's pass runs before the show. **Approved** (Dickson, 2026-11-19).
- A character typed while Import is hidden is heard alone, where NVDA says "Import a Theme  dialog  File name:", "File name:  combo box  collapsed", "edit  Alt plus  n  a", then "a" (`import-a-2`, `-3`). **Approved** (Dickson, 2026-11-20).
- Tab while Import is hidden: when Import has moved its focus to "Files of type" before Core's read, that control is committed under the earlier key's fence and its own focus event is its duplicate, so nothing is heard after Tab, where NVDA says "Files of type: combo box Theme packages ( star dot zip) collapsed Alt plus t" (`import-tab-1`, `-2`). **Approved** (Dickson, 2026-11-20), since following NVDA needs state.
- A dialog never shown, and a tray menu's hidden dialog left in front after Escape, are not spoken until a key other than a caret key reads them, where NVDA speaks the focus without the dialog's text ([captures](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core/tests/fixtures/hidden_dialog/s8), `never-shown`, `tray`; stand-in order, no real application recorded). **Approved** (Dickson, 2026-11-20), since following NVDA needs a timer.
- A message box owned by a hidden dialog is spoken, and after OK the owner dialog is said at its show, up to the show's delay later than NVDA, which says it at once (`owned-box`, stand-in order). **Approved** (Dickson, 2026-11-20).
- A state change of the old focus, such as the "Import..." button, reaching its turn while the dialog is postponed can be spoken before the dialog, where NVDA, its focus already the hidden dialog's field, says nothing (`NVDAObjects/__init__.py` 1341 to 1353; from source, no capture). **Approved** (Dickson, 2026-11-20), since matching needs a rule.
- A postponement made before any key in the session carries no key number, so a key's read of it is heard. **Pending**: built with no recorded decision.

Save As and Run are not yet captured with NVDA, so whether NVDA says their text is not known.

### Top-level windows in the ancestry

NVDA reads a window above the process boundary through its own API, and speaks the foreground object, the window's client read at its own address, when the focus line changes just below the desktop (`eventHandler.py` 402 to 413, `NVDAObjects/IAccessible/__init__.py` 564 to 578), whether or not the window has a system menu.

Verbatim:

- A window above the process boundary is described from Windows' state, as [Windows and processes](windows-and-processes.md), "Content hosted in another process's window", records.
- An MSAA walk that reaches a top-level window's client area from a child window's window object reads it as NVDA reads its foreground object, and Core speaks it only as an entered container by NVDA's presentability rule, the system menu and the client role. A top-level window without a system menu entered this way is not said, where NVDA says it. **Approved** (Dickson, 2026-10-30).

### Window announcement on switching applications

NVDA keeps its last queued focus across a foreground change, so when no other focus was queued while the user was away it judges the return's focus against the focus it left. It speaks the window in front only when its focus difference level is at most 1, and drops a later foreground change as a repeat (`eventHandler.doPreGainFocus`, `eventHandler.py` 402 to 413).

Verbatim: when the foreground leaves for a top-level window unrelated to the committed focus, the readers' last focus is emptied, so the return to an application that committed no focus while the user was away is spoken as the switch is, the window's title and then the focus. **Approved** (Dickson, 2026-11-08). The window's title is always said when the focus enters a top-level window it was not in, decided in Core from the focus's chain, so it does not depend on pump timing as NVDA's does. **Approved** (Dickson, 2026-10-30).

What users hear:

- A Windows Forms form or dialog brought to the front with its focus within NVDA's 10 ms pump says its title, where NVDA says none (`two-same-named-dialogs.txt` and `classic-context-menu.txt` in `experiments/focus-pipeline-rework-measurements/captures/`); so does a Windows Forms main window when a dialog closes. **Approved** (Dickson, 2026-10-30).
- A focus reported before its window's foreground change arrives, its window already in front, says the title with the focus, where NVDA drops the later foreground change as a repeat. **Approved** (Dickson, 2026-10-30).
- On the first Escape from Windows 11 Notepad's WinUI context menu, NVDA says "Untitled - Notepad" (`keyboard-opened-context-menu.txt` in the same folder). The menu is a popup in Notepad's foreground, so the title rule adds nothing, and Verbatim says the title only when Notepad's whole-window focus is tried in its run. **Pending**: built with no recorded decision.

### A File Explorer folder window opening

NVDA, opening a folder window as `explorer_folder_window` opens it, says the window's title, "Items View list" and the first item in most openings (27 of 29 captures with alpha-58022), and "pane" before "Items View list" in the rest, from MSAA focus events File Explorer raises on the items view's window while the window is still behind, which NVDA's delayed pump lets through its acceptance test.

Verbatim: judges an MSAA focus as it is handled, while the window is still behind, drops those events, and never says that "pane".

**Approved** (Dickson, 2026-10-12).
