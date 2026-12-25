# Faults in UI Automation

One entry per fault or limitation in Windows' UI Automation (UIA) that Verbatim has established by experiment, each linking the record of its trigger, symptoms, what was tried against it, whether NVDA meets it, and how it is reproduced. A behaviour gets an entry only once a test or a recorded experiment shows it. The terms the records use and the machine their figures come from are in [uia-facts' readme](https://github.com/Neurrone/verbatim/blob/main/uia-facts/readme.md).

## Faults in UI Automation

### A new connection fails while another process's remote operation is queued

Cause: the delay to every other call follows from the application's one UIA request reader ([UI Automation, inside the provider process](../explanation/windows/uia.md#inside-the-provider-process-the-one-request-reader)); why a new connection then answers wrongly instead of failing is not known ([Not known](../explanation/windows/uia.md#not-known)). [Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/readme.md).

### UiaHasServerSideProvider says no for a new conhost window while another process has an event handler

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/readme.md).

### A hung window named in a system focus event holds a process's UIA events

Cause: UIA's focus tracking runs on the client process's event worker, which every other event waits behind; two client objects in a process were seen sharing that worker, and one per process is inferred ([UI Automation, events into the client](../explanation/windows/uia.md#events-into-the-client)). [Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/readme.md).

### A flood of UIA events from one application stops all of a process's UIA events

Cause: every handler of a client process is called from its event worker, so one application's backlog holds them all; that the worker is one per process is inferred ([UI Automation, events into the client](../explanation/windows/uia.md#events-into-the-client)). [Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/readme.md).

### The connection timeout applies to the whole process

Cause: both timeouts are settings of the client process's UIA, not of a client object ([UI Automation, timeouts and cancelling](../explanation/windows/uia.md#timeouts-and-cancelling)). [Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-connection-timeout-applies-to-the-whole-process/readme.md).

### Desktop-wide focus handlers in a second process deliver late

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/readme.md).

### A new process's focus events reach the desktop-wide handler late or not at all

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-new-processs-focus-events-reach-the-desktop-wide-handler-late-or-not-at-all/readme.md).

### A registration that times out reports success

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-registration-that-times-out-reports-success/readme.md).

### A remote operation's keyboard focus read can differ from a plain read

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-remote-operations-keyboard-focus-read-can-differ-from-a-plain-read/readme.md).

### Inside a remote operation, conhost's window has no handle or title

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/readme.md).

### A cache request fails while UIA's first-time setup runs on another thread

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-cache-request-fails-while-uias-first-time-setup-runs-on-another-thread/readme.md).

### A process that used UIA can hang or crash as it exits

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/readme.md).

### Reading a range's children with a cache ends the process when one has gone

[Its record](https://github.com/Neurrone/verbatim/blob/main/experiments/a-ranges-children-with-a-cache-end-the-process-when-one-has-gone/readme.md).

### A program ends its walk at another thread's child window

[Its record](https://github.com/Neurrone/verbatim/blob/main/experiments/a-program-ends-its-walk-at-another-threads-child-window/readme.md).

### One call for the children answers none when one has gone

[Its record](https://github.com/Neurrone/verbatim/blob/main/experiments/one-call-for-the-children-answers-none-when-one-has-gone/readme.md).

## Limitations

These are not faults: UIA works as designed, or as far as is known, but the design rules out something Verbatim would have used.

### Focus events cannot be limited to one application

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/focus-events-cannot-be-limited-to-one-application/readme.md).

### Elements cannot be passed to another process

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/elements-cannot-be-passed-to-another-process/readme.md).

### Ancestors cannot be cached or listened to

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/ancestors-cannot-be-cached-or-listened-to/readme.md).

### A timeout bounds each request and window message, not an operation

Cause: each request and window message an operation makes waits on its own bound in turn, one of its window messages on the connection timeout in force when its start element was fetched ([UI Automation, timeouts and cancelling](../explanation/windows/uia.md#timeouts-and-cancelling)). [Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-timeout-bounds-each-request-and-window-message-not-an-operation/readme.md).

## Applications

Faults in applications' providers rather than in UIA, which Verbatim or NVDA has had to handle.

### File Explorer reuses a destroyed element's runtime ID

[Its record](https://github.com/Neurrone/verbatim/blob/main/experiments/file-explorer-reuses-a-destroyed-items-runtime-id/readme.md).

### Windows Terminal raises focus from a second runtime identity

[Its record](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md).

### UI Automation's copy of an element's runtime id lapses

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/ui-automations-copy-of-an-elements-runtime-id-lapses/readme.md).

### A Qt application's cached keyboard focus can be stale

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-qt-applications-cached-keyboard-focus-can-be-stale/readme.md).

### Excel 2016 freezes when asked for its provider in response to its own events

[Its record](https://github.com/Neurrone/verbatim/blob/main/uia-facts/excel-2016-freezes-when-asked-for-its-provider-in-response-to-its-own-events/readme.md).
