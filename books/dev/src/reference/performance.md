# Performance

How fast Verbatim answers depends mostly on how many times it waits for another process. A call into an application's process is a round trip through that application's message loop, and a busy application makes every one slow, so the number of such calls is the cost that matters and the one Verbatim controls. Call counts and instruction counts do not vary between runs, so tests pin them exactly; times vary, so they are measurements with their build, conditions and date.

A figure a test pins is written only in that test; these pages name the test and say what it bounds. Figures only a measurement records are kept in the page for their area:

- [The readers](performance/readers.md): what a reader's callback and its remote programs cost.
- [Core and input](performance/core.md): a key to its speech, wake-ups and processor time, a key through the keyboard hook, a caret key's wait, the audio pass, and a line of a process's log.

How a measurement is taken is in [measuring](../how-to/measuring.md). "This machine" is the development machine: x64, a QEMU virtual machine with 12 virtual processors of an AMD Ryzen 7 5700G and 16 GB of memory under Proxmox, running Windows 11 Pro 26H2, build 26300, on which every dated figure of these pages was taken. It ran 25H2, build 26200, until 2026-11-06, so an earlier figure elsewhere is of that build. Its display adapter, a VirtIO display-only driver, has no 3D acceleration, so the Desktop Window Manager composes on the processor.

## What counts as a call

A call counts when it reaches the application's process. The three kinds are counted separately (`verbatim_windows_calls::counts::CallKind`): a UI Automation call the application's provider answers, each `Execute` of a remote program being one; an MSAA call, an `IAccessible` method or acquisition, or a `QueryInterface` for any interface but `IUnknown` on an object from the application; and a window message answered by the application's window procedure. UI Automation calls that connect to a window by its handle are also counted apart, as connections (`CallCounts::connections`).

The rules for the edge cases, each with its reason:

- One API call counts once, however many round trips it makes inside, because the count is what Verbatim decides.
- `QueryInterface` for anything but `IUnknown` counts every time, because COM answers it from its proxy or with a round trip and Verbatim cannot tell which.
- Local work is not counted: cached reads, `GetRuntimeId`, creating a client, cache request, condition or tree walker, element arrays, agile references, and the window functions that read the window manager's state rather than the application's message loop.
- Reference counting is not counted, because COM batches it outside Verbatim's control; nor are event subscriptions, which run on their own threads and belong to no one event.

UI Automation's timeouts are `verbatim_uia::UIA_CONNECTION_TIMEOUT` and `verbatim_uia::UIA_TRANSACTION_TIMEOUT`, and the readers' call limit is `verbatim_model::READER_CALL_LIMIT`; only an unanswered call is affected.
