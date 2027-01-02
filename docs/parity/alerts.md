# Alerts

Deliberate differences in speech that arrives without a focus change: UIA notifications, toasts and MSAA alerts.

### A toast slow to read

NVDA speaks a Windows 10 and later toast on UIA's window-opened event, by its toast class (`NVDAObjects/UIA/__init__.py` 1282 to 1287), however long reading it takes.

Verbatim: in the rewrite's Core, a toast that is itself slow to read can be dropped once the user has left the application in front.

What users hear: a toast whose read is slow is not spoken after the user switches away, where NVDA speaks it late.

**Approved**.

### MSAA alerts

NVDA's `event_alert` on an IAccessible object (`NVDAObjects/IAccessible/__init__.py` 2025 to 2066) speaks the object and some of its descendants at priority NOW. An alert-role object is NVDA's `Dialog` class (`_staticMap`, 2849 to 2850), whose description is the dialog's text (`NVDAObjects/behaviors.py` 189 to 194).

Verbatim, with no application known that reaches this path:

- the alert's description is what its snapshot holds, not the dialog's text NVDA's `Dialog` class gives it;
- a help balloon raising an alert is not told apart from any other alert.

**Approved** until [the events and objects phase](../roadmap/events-objects.md) matches NVDA.

### A notification marked "most recent" from Voice access or a window snapped by the keyboard

NVDA speaks both through its application modules, which never stop earlier speech (`appModules/voiceaccess.py` 37 to 50, `appModules/explorer.py` 519 to 550). For other programs a notification marked "most recent" does stop it (`NVDAObjects/UIA/__init__.py` 2528).

Verbatim: a rule, `allow-any-source`, has the notification spoken whichever program has the focus, and it is then spoken as any other (`notification`, `crates/deterministic/verbatim-core/src/control_behaviours/uia.rs`).

What users hear: when one marked "most recent" arrives during speech, NVDA finishes what it was saying and then says it; Verbatim stops and says it at once.

**Approved**.

### A notification with no text from Voice access, the touch keyboard or a snapped window

NVDA's application modules give the text to `ui.message`, which says "blank" for an empty one (`appModules/voiceaccess.py` 37 to 50, `appModules/explorer.py` 534 to 550, `appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py` 372 to 389). For other programs NVDA says nothing (`NVDAObjects/UIA/__init__.py` 2528).

Verbatim: says nothing for any program.

What users hear: NVDA says "blank"; Verbatim is silent. No program is known to send one.

**Approved** until [the Windows built-ins phase](../roadmap/windows-builtins.md) matches NVDA.

### The touch keyboard's notifications

NVDA's module for the modern keyboard says each one without stopping earlier speech, and for suggested actions says the element's name in place of the text (`appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py` 372 to 389).

Verbatim: the rule `keyboard-notifications` has each one's own text spoken, as any other program's.

What users hear: when one marked "most recent" arrives during speech, NVDA finishes what it was saying first and Verbatim stops it; for suggested actions, NVDA says the first suggestion and Verbatim the notification's text. Read from NVDA's source, not heard from either reader.

**Approved** until [the Windows built-ins phase](../roadmap/windows-builtins.md) matches NVDA.

### Calculator's notification of a changed display

NVDA's Calculator module takes the notification whose activity is "DisplayUpdated" (`event_UIA_notification`, `appModules/calculator.py` 94 to 141). After a digit key it says nothing. Otherwise it stops earlier speech and says the result's name, read from the display, because the notification's own text is cut short after a paste. Any other notification of Calculator's is spoken as another program's is.

Verbatim: speaks each notification's own text, as for any program (`notification`, `crates/deterministic/verbatim-core/src/control_behaviours/uia.rs`).

What users hear: at each digit typed, NVDA says nothing for the notification and Verbatim says its text; after a paste, Verbatim may say only the start of the number. Read from NVDA's source, not heard from either reader.

**Approved** until the extension host runs NVDA's handler ([the Windows built-ins phase](../roadmap/windows-builtins.md), "Calculator").

### A notification while a page in another program's window has the focus

NVDA speaks a notification while the focus is in the program whose process serves its element, and takes the focus's from its element too (`processID`, `NVDAObjects/UIA/__init__.py` 2336), however it came to the focus.

Verbatim: the same for a focus that a UI Automation event told. One that Core read from its program, as at its start, when a menu closes or the user's desktop returns, after its listener was replaced or its rules changed, or as a rule gives a control the focus in another's place, is of the program that owns its window, because no answer names the process that serves the element (`Lasting::program`, `crates/deterministic/verbatim-core/src/machinery/control.rs`).

What users hear: until the focus next moves in a web page that another program's window holds, Verbatim is silent at the page's notifications and speaks the host's, and NVDA does the reverse. Read from NVDA's source, not heard from either reader.

**Approved** until [the focus phase](../roadmap/focus.md) matches NVDA.

### A notification whose window ends as it is checked

NVDA has the window's handle once it has walked to it, and goes on though the window has ended (`getNearestWindowHandle`, `UIAHandler/__init__.py`).

Verbatim: a window that ends after it is found and before its facts are read is told as no window (`NoWindow::InNone`, `in_window`, `crates/deterministic/verbatim-reading/src/event/check.rs`), and a notification in none is dropped.

What users hear: NVDA says the notification of a window that closes at that moment, and Verbatim does not. It is rare, since nothing is asked of the program between the two. Read from the source of both, not heard.

**Approved**.

### The emoji panel as it opens, when File Explorer sends the event

NVDA's File Explorer module hands a window opened in the input panel's process to that process's own module, which announces the panel (`appModules/explorer.py:484`).

Verbatim: not built. No rule or first hook hands one program's event to another program's module.

What users hear: NVDA announces the panel as it opens; Verbatim says nothing until the focus moves in it.

**Approved** until [the Windows built-ins phase](../roadmap/windows-builtins.md) matches NVDA.
