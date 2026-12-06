# Alerts

Deliberate differences in speech that arrives without a focus change: UIA notifications, toasts and MSAA alerts.

### A toast slow to read

NVDA speaks a Windows 10 and later toast on UIA's window-opened event, by its toast class (`NVDAObjects/UIA/__init__.py` 1282 to 1287), however long reading it takes.

Verbatim: in the rewrite's Core, a toast that is itself slow to read can be dropped once the user has left the application in front.

What users hear: a toast whose read is slow is not spoken after the user switches away, where NVDA speaks it late.

**Approved** (Dickson, 2026-12-04).

### MSAA alerts

NVDA's `event_alert` on an IAccessible object (`NVDAObjects/IAccessible/__init__.py` 2025 to 2066) speaks the object and some of its descendants at priority NOW. An alert-role object is NVDA's `Dialog` class (`_staticMap`, 2849 to 2850), whose description is the dialog's text (`NVDAObjects/behaviors.py` 189 to 194).

Verbatim, with no application known that reaches this path:

- the alert's description is what its snapshot holds, not the dialog's text NVDA's `Dialog` class gives it;
- a help balloon raising an alert is not told apart from any other alert.

**Pending**: recorded as gaps rather than fixed, with no recorded decision.
