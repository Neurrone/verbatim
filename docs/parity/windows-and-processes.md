# Windows and processes

Deliberate differences for windows whose parts live in different processes.

### A window and its content in two processes

NVDA handles the events of a window and its content in one queue, in the order they were raised ([Event handling](../nvda/events.md), "Queuing"), so of two focus reports in the Settings app's window, a frame control's and the page's, it speaks each.

Verbatim's two outposts, one for each process, report them with nothing ordering them, and a focus observed before the other but reaching Core after it is stale and not spoken ([ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), "One input to Core, in arrival order").

**Approved**.

### Content hosted in another process's window

NVDA's raw-view walk from content one process serves inside another process's window, such as WebView2 content in a WinUI or Win32 host's window, or a dialog owned by another process's window, goes on up through the host's windows, reading each through UIA when it has a provider and through MSAA otherwise ([The UIA client](../nvda/uia.md), "The per-window UIA decision").

Verbatim's focus listener stops at the process boundary, and the outpost of the focus's application completes the chain with the host or owner window and every window above it, read from Windows' own state with no call into the other process, each described as NVDA's MSAA client for it ([the listener without connections](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/listener-without-connections.md), decision 7; [ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), "Object identity"). What users hear: a window NVDA reads through UIA, as a WPF or WinUI host its probe finds UIA, is said by its title alone where NVDA says "<title> window", and an application whose MSAA client reports another role is still a pane. Reading such hosts through their own outpost by UIA is reconsidered if an NVDA capture of entering one differs from Verbatim's announcement.

**Approved**.

### Console windows

NVDA gives a console window's events to the client's app module whatever the event's thread, its object for the window taking the window's process, the client, rather than UIA's (`NVDAObjects/UIA/__init__.py` 2336 to 2346), and takes the window's thread from each event without opening it (`IAccessibleHandler/internalWinEventHandler.py` 151 to 153 and 266 to 273).

Verbatim routes them to the console host's outpost, and drops them when the host cannot be read from the event's thread, so that no outpost but the console host's reads its window ([the listener without connections](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/listener-without-connections.md), section 10, step 3).

**Approved**.

### A program that denies access has no name

NVDA names a process from a snapshot of all processes, which opens none (`appModuleHandler.py`, `getAppNameFromProcessID`), so a program that denies it access still gets its application module.

Verbatim: a name is read from the opened process, so a program Windows lets it not open, such as one of the system's or of another account's, has only the rules for every program (`program` in `verbatim_reader_rules::answers::windows`).

What users hear: in such a program, what the rules for that program alone correct is said uncorrected, where NVDA's application module for it still applies. By source: no such program has been heard.

**Approved** (Dickson, 2027-01-01): until such a program is heard.
