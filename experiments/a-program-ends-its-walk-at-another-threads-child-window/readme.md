# A program ends its walk at another thread's child window

What a remote program that steps through a window's children finds, beside what calls find. Cited by the UI Automation bug list ([uia-bugs.md](../../books/dev/src/reference/uia-bugs.md)). Seen on Windows 11 build 26300 (2026-12-25), over whole trees read both ways by the `experiment_apps` and `experiment_tree` tests of [the program kept with the costs](../what-a-program-costs-beside-calls/experiment.rs.txt), and by [the one that goes on from each end](experiment.rs.txt), over 20 windows on a desktop of their own; [its windows](host.cs.txt) are beside it.

## The fault

### Trigger

Any of these:

- A child window that belongs to another thread or process than its parent window. Windows 11's Notepad has them: its text box is one. So does every window with a WebView2: its page is another process's.
- A WPF element that holds a child window, such as a `WindowsFormsHost`, though both are of one thread.
- A step on from a window that has a provider of its own, of the same thread too, where the program did not walk to it from its parent.
- A step on from Character Map's label "Characters to copy", to a rich edit of the same thread.
- A window given to a program, for some providers: see "Skipped with no sign".

### Symptoms

A step to that window, down or sideways, answers null with no error. The program's walk ends there, so every sibling after it is missing too: from Notepad's window the program found no first child, where calls found four child windows and the title bar. A step up from that window, or from the root of a WPF `ElementHost`, is null too.

The step to the last child skips the window in some cases and answers null in others. Where the window is the only child, first and last are both null, as for an element with no children, so a program cannot tell that it missed one.

### Skipped with no sign

A window with a provider of its own has first its child windows, its title bar and its scroll bars, then what its provider answers. A program given that window steps down straight to the provider's first child: an element, not null. It was so for WPF windows and for Windows Forms windows with a provider that does not ask for COM's threading (`ProviderOptions.UseComThreading`). With that option, the same window's were all found, as mockapp's are, which sets it. A program that walked to such a window from its parent, in the same run, found all of them either way. No other step answered an element that was not the calls'.

### Not affected

- Most child windows of the parent's own thread, and the parts UI Automation adds: the title bar, its buttons and the system menu. A program finds them in a Windows Forms window (87 elements, the same by both ways), in mockapp's, in a message box, the Open dialog and a folder view, though none of those parts can be imported into a program.
- A XAML island of the parent's thread.
- A provider with no window that another process serves, answered among its own children by a window's provider: found, all the same.
- The step up inside one window: every parent a program did answer was the calls' parent.

### Related limits

- A WPF window's root, like a console host's (its record is in [uia-facts](../../uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/readme.md)), has the handle 0 inside a program, no window pattern and no title bar among its children.
- The window of a classic dialog (Character Map, class `#32770`) cannot be imported at all: `E_UNEXPECTED`.
- A run that takes elements of two windows can fail before its first instruction, with `E_UNEXPECTED`. It did for 219 of 477 pairs of windows' elements over three applications, some of one thread; why is not known. No pair within one window failed, of 719.

### Workarounds that worked

- A walk down made of calls finds all of them. After a null parent, one call asks for the parent again.
- A walk by programs that goes on by calls, with two rules: one call asks again at every end the program met, and a program goes on from what it finds; and the step down from a window that a program is given is a call's. It found every element, in the calls' order, in each of the 19 windows whose tree ends. Without the second rule, a window of another thread with such a provider lost its buttons, scroll bars and title bar. A call at the end also tells an element that has gone, whose next step is null in a program and an error by a call.
- In the 20th window a page's provider was put among a provider's own controls, and its tree went round in a circle by calls too. Both ways found the same until they were stopped.

### Workarounds that didn't work

- Comparing the last child with the end of the walk misses a window that is an only child.
- The windows Windows lists, with their threads: windows of the same thread are missed too, and a program that ends at a window misses what comes after it and has no window: the title bar after a WebView2, and a page's whole content after Edge's window for drawing.

### What the walk that goes on costs

Median milliseconds, idle, of 20 rounds, all ways in turn, with 17 properties of each control. "Unasked" is a program's walk with no call at its ends, the least it could take; where it is not given, the program missed controls. The dialog walk is the control view, entering only windows, panes, groups and custom controls.

| Window | Dialog walk by calls | Going on | Unasked | Ten siblings by calls | Going on |
|---|---|---|---|---|---|
| mockapp, 4 controls | 11.9 | 11.2 | 7.9 | none | none |
| Message box, 6 | 6.2 | 5.9 | 5.3 | 5.6 (5) | 4.3 (5) |
| Character Map, 14 | 17.1 | 16.6 | not given | 9.7 | 8.9 |
| Open dialog, 25 | 74.2 | 73.5 | 39.1 | 5.3 | 1.8 |
| Windows Forms, 17 | 38.6 | 49.4 | 33.5 | 15.1 | 15.6 |
| Folder view, 9 | 31.9 | 37.5 | 14.6 | 4.5 | 1.6 |
| WebView2, 12 | 23.9 | 29.0 | not given | 5.0 | 2.0 |
| Edge, 23 | 17.3 | 34.1 | not given | 4.0 | 1.4 |

- **A dialog gains nothing.** Every container entered has an end to ask about, and in Edge every layer between two controls has one too: 101 calls, where the control view's own steps are 37.
- **A row of siblings gains two thirds,** since a walk that stops at the number wanted meets no end. Three siblings and the end of their row took 2.0 to 2.2 ms either way in a folder and the Open dialog, and 0.8 for 1.3 in Edge.
- **The committed recordings** have two dialogs, both Notepad's Open dialog. By the query of `cargo xtask recording batches`, their 25 calls each took 280 and 66 ms, of which the longest call took 223 and 24, and a program would save about 28 and 21. Three of those calls met an end, and took 16 and 10 ms that would stay.

### NVDA

NVDA walks elements by calls, so it is inferred not to meet it.

### Reproduction test

`a_program_ends_its_walk_at_a_child_window_of_another_thread`, which also goes on by a call from where the program ended, in `crates/verbatim-api-matrix/src/contract/facts/walks.rs`. The step with no sign has none, since mockapp's provider does not show it; `host.cs.txt`'s `across` does, and with `EDGES_COM` set does not.
