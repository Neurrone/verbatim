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

**Approved** (Dickson, 2026-12-28) until [the events and objects phase](../roadmap/events-objects.md) matches NVDA.

### A notification marked "most recent" from Voice access or a window snapped by the keyboard

NVDA speaks both through its application modules, which never stop earlier speech (`appModules/voiceaccess.py` 37 to 50, `appModules/explorer.py` 519 to 550). For other programs a notification marked "most recent" does stop it (`NVDAObjects/UIA/__init__.py` 2528).

Verbatim: not built. A rule, `allow-any-source`, only lets the notification in, so it will be spoken as any other.

What users hear: when one marked "most recent" arrives during speech, NVDA finishes what it was saying and then says it; Verbatim stops and says it at once.

**Approved** (Dickson, 2026-12-28).

### The emoji panel as it opens, when File Explorer sends the event

NVDA's File Explorer module hands a window opened in the input panel's process to that process's own module, which announces the panel (`appModules/explorer.py:484`).

Verbatim: not built. No rule or first hook hands one program's event to another program's module.

What users hear: NVDA announces the panel as it opens; Verbatim says nothing until the focus moves in it.

**Approved** (Dickson, 2026-12-28) until [the Windows built-ins phase](../roadmap/windows-builtins.md) matches NVDA.
