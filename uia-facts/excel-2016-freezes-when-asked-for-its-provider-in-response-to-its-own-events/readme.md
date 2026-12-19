# Excel 2016 freezes when asked for its provider in response to its own events

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

In certain builds of Excel 2016, calling `UiaHasServerSideProvider` on the `EXCEL7` window in response to the MSAA WinEvents Windows proxies from Excel's UIA events.

### Symptoms

A freeze of several seconds (NVDA's comment, `nvda/source/IAccessibleHandler/internalWinEventHandler.py`, lines 139 to 150).

### Not affected

Not recorded.

### Workarounds that worked

- NVDA drops proxied WinEvents for `EXCEL7` windows with a positive object id early, before asking.

### Workarounds that didn't work

None recorded.

### NVDA

This is NVDA's record; Verbatim has not met it.

### Reproduction test

No test reproduces it.

### Evidence

`nvda/source/IAccessibleHandler/internalWinEventHandler.py`, lines 139 to 150.
