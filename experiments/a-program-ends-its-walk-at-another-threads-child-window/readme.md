# A program ends its walk at another thread's child window

What a remote program that steps through a window's children finds, beside what calls find. Cited by the UI Automation bug list ([uia-bugs.md](../../books/dev/src/reference/uia-bugs.md)). Seen on Windows 11 build 26300 (2026-12-25), over whole trees read both ways by the `experiment_apps` and `experiment_tree` tests of [the program kept with the costs](../what-a-program-costs-beside-calls/experiment.rs.txt).

## The fault

### Trigger

Either of these:

- A child window that belongs to another thread than its parent window. Windows 11's Notepad has them: its text box is one.
- A WPF element that holds a child window, such as a `WindowsFormsHost`.

### Symptoms

A step to that window, down or sideways, answers null with no error. The program's walk ends there, so every sibling after it is missing too: from Notepad's window the program found no first child, where calls found four child windows and the title bar. A step up from that window, or from the root of a WPF `ElementHost`, is null too.

The step to the last child skips the window in some cases and answers null in others. Where the window is the only child, first and last are both null, as for an element with no children, so a program cannot tell that it missed one.

### Not affected

- Child windows of the parent's own thread, and the parts UI Automation adds: the title bar, its buttons and the system menu. A program finds them in a Windows Forms window (87 elements, the same by both ways) and in mockapp's, though none of those parts can be imported into a program.
- The step up inside one window: every parent a program did answer was the calls' parent.

### Related limits

- A WPF window's root, like a console host's (its record is in [uia-facts](../../uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/readme.md)), has the handle 0 inside a program, no window pattern and no title bar among its children.
- The window of a classic dialog (Character Map, class `#32770`) cannot be imported at all: `E_UNEXPECTED`.
- A run that takes elements of two windows can fail before its first instruction, with `E_UNEXPECTED`. It did for 219 of 477 pairs of windows' elements over three applications, some of one thread; why is not known. No pair within one window failed, of 719.

### Workarounds that worked

A walk down made of calls finds all of them. After a null parent, one call asks for the parent again.

### Workarounds that didn't work

Comparing the last child with the end of the walk misses a window that is an only child.

### NVDA

NVDA walks elements by calls, so it is inferred not to meet it.

### Reproduction test

`a_program_ends_its_walk_at_a_child_window_of_another_thread` in `crates/verbatim-api-matrix/src/contract/facts/walks.rs`.
