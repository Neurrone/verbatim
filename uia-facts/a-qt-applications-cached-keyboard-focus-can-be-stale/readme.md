# A Qt application's cached keyboard focus can be stale

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

Page Up or Page Down in WeChat's conversation list, whose Qt UIA provider raises an intermediate focus event for the list container before the item's.

### Symptoms

The keyboard focus cached with the container's event can still say it has the focus when the event is judged, so a client that judges by the cached value announces the container before the item ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764), fixing [NVDA #20763](https://github.com/nvaccess/nvda/issues/20763)).

### Not affected

Up Arrow and Down Arrow ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764)).

### Workarounds that worked

- NVDA reads the sender's keyboard focus live when it judges a focus event ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764), in the pinned source). Verbatim's listener reads it plainly too (ab18245e).

### Workarounds that didn't work

None recorded.

### NVDA

This is NVDA's record; Verbatim has not met it.

### Reproduction test

No test reproduces it; Verbatim has no Qt application in its tests.

### Evidence

NVDA commit [3ca80a5fa](https://github.com/nvaccess/nvda/commit/3ca80a5faaee941bb4deb76728088cef091012e0) ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764)).
