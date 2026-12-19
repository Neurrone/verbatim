# A process that used UIA can hang or crash as it exits

## Fact

A process that has connected to UIA providers as a client sometimes hangs at full processor use, or crashes with an access violation, as it exits normally and runs its DLLs' process-detach code. It happened in about 1 to 3 percent of runs of the arbitration tests. One crash was captured under cdb with full page heap (`recorded/providers-alive-fault.txt`, one of 152 children of the `providers-alive` setup): `UIAutomationCore.dll`'s detach code destroys its telemetry object (`TelemetryUtility::m_instance`), whose `std::unordered_map` from a provider's process id to a per-provider connection record had a corrupt list, and it faulted destroying the list's head as if it were a record, before anything was freed: the stack runs from the list's `_Freenode` into `AppContainerInfo::~AppContainerInfo` and a `std::basic_string` destructor; the faulting read is at `[rcx-8]`, `rcx` holding the page heap's `0xc0` fill; and the page heap places `rbx` inside the head node that `TelemetryUtility`'s constructor allocated, still allocated.

What the capture shows of how the list got that way: each new connection inserts a record on the thread that connects (`TelemetryUtility::StartConnection`, from `ChannelBasedClientConnectionManager::CreatePipeToProvider`), and in the faulting child three client threads were inside it at once. After their three inserts the forward chain held two records and the size count was 2. The next insert, made alone, left the head's back link naming a node that is not on the forward chain, with a size count of 3 against two nodes, and the list was the same at the destructor's entry. Three other children of the 152 ended with fewer nodes than the size count and the head's back link on the chain's last node, and none of them faulted.

What is inferred, not captured: that nothing locks the map, from `StartConnection`'s disassembly; that the inserts made at once corrupt it, since the corruption followed three of them and connections made one at a time prevented every fault; how an insert made alone then took the back link off the chain (the race is inferred to have left the map's bucket table naming the lost record's node); and, from the destructor's code, that it sets the next link of the node the head's back link names to null and frees nodes forward until it meets a null, so that when that node is not on the forward chain the walk passes the head, frees it, and goes on through freed memory. Under page heap that faults at the head, as captured; without it the walk is inferred to loop without end, the hang, or read a freed page, the crash; no hang was captured under cdb. UIA's I/O thread erases a record when the provider's end of the pipe closes (`TelemetryUtility::CloseConnection`, from `ChannelBasedClientConnection::OnRemoteCloseOrError`); in the earlier cdb run of `exit`'s setup, whose providers end before the exit, 6 of 150 children had an inconsistent list after the inserts and a consistent one at exit, from which it is inferred that erasing records as providers go can repair the links, so whether a corrupted list faults depends on what is left at exit.

The records show the fault only with three or more client threads each connecting to provider processes of its own: with connections from one thread, from two threads to two provider processes, or from six threads to one provider process, none of 230 children faulted; with three, four, six or twelve such threads, 1 to 5 percent of children faulted, even when each only read a window's name. Making the connections one at a time, behind a lock of the process's own, prevented it: none of 1,050 children faulted. A proper teardown before the exit (every handler removed, every UIA object released and COM left on every thread) does not prevent it, and neither does leaving the providers running through the exit (`books/dev/src/reference/uia-bugs.md`, the fault of that name).

## The fault

### Trigger

A process that has connected to UIA providers as a client exits normally, running its DLLs' process-detach code.

### Symptoms

The process sometimes hangs at full processor use, or crashes with an access violation, after its work is done. It happened in about 1 to 3 percent of runs of the arbitration tests, and failed CI on GitHub's runner. A crash captured under cdb with full page heap ([its transcript](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/recorded/providers-alive-fault.txt)) is in `UIAutomationCore.dll`'s own detach code: destroying its global telemetry object (`TelemetryUtility::m_instance`), walking the linked list of the object's per-provider connection records, it faulted destroying the list's head as if it were a record, before anything was freed: the stack runs from the list's `_Freenode` into `AppContainerInfo::~AppContainerInfo` and a `std::basic_string` destructor; the faulting read is at `[rcx-8]`, `rcx` holding the page heap's `0xc0` fill; and the page heap places `rbx` inside the head node that `TelemetryUtility`'s constructor allocated, still allocated. The hang is inferred to be the same walk looping in freed memory; none was captured under cdb.

Each new connection inserts a record into the object's map from a provider's process id to its record, on the thread that connects (`TelemetryUtility::StartConnection`), and UIA's I/O thread erases it when the provider's end of the pipe closes (`TelemetryUtility::CloseConnection`). In the captured child, three client threads were inside `StartConnection` at once; their three inserts left two records on the list, and the next insert, made alone, left the head's back link naming a node off the forward chain, which the destructor's walk then met. Inferred, not captured: that nothing locks the map (from `StartConnection`'s disassembly), that inserts made at once are what corrupt it, and, from the destructor's code, that it clears the next link of the node the head's back link names and frees forward until it meets a null, so that when that node is not on the chain the walk passes the head and goes on through freed memory. Erasing records as providers go is inferred to repair the links in some exits, from an earlier cdb run in which 6 of 150 children had an inconsistent list after the inserts and a consistent one at exit. The records show faults only with three or more client threads each connecting to provider processes of its own, and none in 230 children with two.

### Not affected

A process that never connected to a provider, whose list stays empty, and one that never makes two connections at once (inferred from the mechanism; the second measured below).

### Workarounds that worked

- Verbatim's choice: its processes end themselves with `TerminateProcess` once they have shut down, so the detach code never runs: outposts and the listener (`books/dev/src/explanation/architecture.md`, "Containment and ending"), and the mockapp test runner after printing its results (legacy:crates/mockapp/tests/common/harness.rs).
- Making connections one at a time: in uia-facts' `serial` case, each thread holding one lock of the process's while it connected and read, none of 1,050 children faulted, against 8 in 230 with connections made at once. Verbatim does not use it, since it would put one lock across every thread that connects.

### Workarounds that didn't work

- Releasing every UIA object first: in uia-facts' `clean` case, removing every handler, releasing every UIA object and calling `CoUninitialize` on every thread before an ordinary exit left 5 faults in 120 children in each order of ending the providers, against 8 in 230 with no teardown.
- Waiting after every provider had gone: 12 seconds still left 2 hangs in 100 runs.
- Leaving the providers running through the exit, so no record is erased first: uia-facts' `providers-alive` case left 36 faults in 900 children.
- Fixing UIA's first-time setup race: the arbitration test binary hung in 1 run in 40 before and 1 in 100 after.
- `CoUninitialize`, which does not end UIA's own CoreMessaging thread.

In uia-facts' `candidates`, children connecting from one thread, from two threads to two provider processes, or from six threads to one provider process faulted in none of 230 each, while three, four, six or twelve threads, each connecting to provider processes of its own, faulted in 1 to 5 percent of children, even when each only read a window's name ([`uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/readme.md)).

### NVDA

NVDA exits the same way after releasing its UIA client, so it is inferred to be exposed.

### Reproduction test

No test reproduces it reliably; at 1 to 3 percent of runs it is not a test.

### Evidence

Commits 1f69859e and fed532be (2026-10-03), which recorded the fault and made the mockapp test runner end its process without detach code; the debugger guide and records in [`uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/readme.md) (2026-11-06), which found what corrupts the list.

## What Verbatim relies on

Its processes end themselves with `TerminateProcess` once shut down, so the detach code never runs: outposts and the listener (`books/dev/src/explanation/architecture.md`, "Containment and ending"), and the mockapp test runner (legacy:crates/mockapp/tests/common/harness.rs). A proper teardown does not prevent the fault. Making connections one at a time does, but would put one lock across every thread that connects, so ending without the detach code is what avoids it.

## Method

Each child process (the `exiter` role) makes UIA's first-time setup on its main thread, starts provider programs of its own and, from threads of its own, connects as a UIA client to their windows and reads each window's name, as its setup says. It then ends its providers, as the mockapp tests' providers ended before their test process, and ends normally with `std::process::exit`, running every DLL's detach code. Children run one after another. Only children that report their work done count. A child that has not ended 3 s after its work is a hang, since the detach code spins without end once it hangs, and one that ends with an access violation a crash; a child that fails in any other way makes the claim inconclusive, with its outcome among the evidence.

- `exit`: 150 children of the setup with the most faults a minute among the candidates: four provider programs with a UIA window each, a thread each, connecting and reading the name, the clients, elements and cache requests left in place. Judged as a rate against that setup's 8 of 230; 90 children would already make none differ.
- `candidates`, run only when named, 230 children of each setup: the first build's, six provider programs of three windows each (a UIA window, one with its own `IAccessible`, a plain one), a thread each, every connection reading, searching its subtree and registering a name-change handler; then that setup with one step removed or changed at a time, and smaller and larger ones. 230 children show a setup with none below the first build's rate of about 1 in 75. The rate and the faults a minute are printed as new.
- `clean`, run only when named: `exit`'s setup torn down before the exit: each thread removes its handlers, releases every element, cache request, handler and client and leaves COM, and the main thread does the same, the providers ended after the teardown in one run and before it in another, 120 children each, at which none separates the clean rate from 8 of 230 with a margin (0.965 to the 120th power is about 0.014). Judged against the dirty rate: differ when apart from it, pass when no difference shows.
- `serial`, run only when named: `exit`'s setup, each thread holding a lock of the child's own while it connects and reads, so no two connections are made at once; 150 children. Its record is a rate apart from 8 of 230, which none in 150 shows (0.965 to the 150th power is below 0.005): pass when apart, differ when no difference shows.
- `providers-alive`, run only when named: `exit`'s setup with the providers left running through the exit, so UIA erases no record before it; their jobs end them once the child has ended. 150 children, judged as `clean` is.

## Recorded results

| Figure | Date | Machine | Source | Threshold |
|---|---|---|---|---|
| About 1 to 3 percent of the arbitration tests' runs; 2 hangs in 100 runs after waiting 12 s for the providers to go; 1 in 40 before the first-time setup fix and 1 in 100 after; six threads each with a mockapp of its own 1 in 40, one thread 0 in 40 | 2026-10-03 | Build 26200 | Commits 1f69859e and fed532be | A rate, 1 of 100 |
| First uia-facts run, `exit`: 0 of 150 by default and with both settings; 1 of 150, a crash, with `--recovery` and with `--coalescing` | 2026-11-06 | Build 26200.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | 132b6af4 | Inconclusive with none, pass with one, against 1 in 100 |
| `exit`, the children one after another, only access violations and hangs counted: 2 of 150, both hangs | 2026-11-06 | As above | 93fed1a0 | Pass |
| `candidates`, 230 children each, a 10 s hang limit: the first build's setup 6 (3.4 faults a minute); no search 6; no registration 8; connect and read only 6; one thread 0; the UIA window alone 11; one provider and one thread 0; connect and read the UIA window alone 8 (5.9 a minute); the same with two providers and threads 0; one provider with six UIA windows and six threads 0; one provider's window with six threads each to it 0; four providers and threads 8 (6.6 a minute); six providers and three threads 3; twelve providers and threads 5 | 2026-11-06 | As above | cdb6b4d6 | New; four providers and threads chosen |
| `exit` with four providers and threads: 2 of 150, both hangs, in 22 s | 2026-11-06 | As above | cdb6b4d6 | Pass against 8 of 230 |
| `clean`: the providers ended after the teardown 2 of 90, before it 3 of 90, all hangs | 2026-11-06 | As above | cdb6b4d6 | Pass: no difference from the dirty rate |
| `clean` at 120 children: the providers ended after the teardown 5 of 120 (4 hung, 1 access violation), before it 5 of 120, all hangs | 2026-11-06 | As above | f0b18b2a | Pass: no difference from the dirty rate |
| `serial`: 0 of 150 in each of seven runs; `exit` in the same first run 2 of 150 | 2026-11-06 | As above | 6636322e | Prevents it: apart from 8 of 230 |
| `providers-alive`: 2, 13, 4, 9, 4 and 4 of 150 in the same six runs, hangs and access violations both | 2026-11-06 | As above | 6636322e | No difference shown; one run of 13 inconclusive |
| Under cdb with full page heap, 150 children of `exit`'s setup: two or three client threads inside `StartConnection` at once in most children; after it, the forward chain shorter than the size count, or the head's back link not naming the chain's last node, in 6 of them (children 9, 16, 69, 78, 81 and 100); none faulted at exit, since the providers' erases left each list consistent first | 2026-11-06 | As above | 6636322e | The mechanism |
| `exit`, its children no longer multiplied by `--trials`: 5 of 150, all hangs | 2026-11-06 | As above | 9b2ed29a | Pass against 8 of 230 |
| Under cdb with full page heap, 152 children of `providers-alive`'s setup: child 48 ended with an access violation freeing the telemetry list's head node as a record, after three client threads inside `StartConnection` at once and a later insert that left the head's back link off the forward chain; children 10, 13 and 33 ended with fewer nodes than the size count and did not fault | 2026-11-06 | As above | `recorded/providers-alive-fault.txt` | The fault's stack |

## How to rerun

`uia-facts/build.ps1`, then `target\debug\a-process-that-used-uia-can-hang-or-crash-as-it-exits.exe`, which runs `exit`; `--case candidates` takes about 20 minutes, `--case clean` about 35 seconds, and `--case serial` and `--case providers-alive` under a minute each. No desktop or application.

## Debugger guide

What it shows: the client threads that insert into the telemetry map at once, the list each insert and erase leaves, and the list the destructor walks. A child runs alone with `--role exiter` and the setup's words: providers, windows, every window a UIA window, threads, every thread to every window, search, register, serial, and the end (`dirty`, `clean-after`, `clean-before` or `providers-alive`). `exit`'s setup is `4 1 0 4 0 0 0 0 dirty`.

1. Fill the symbol cache first (`books/dev/src/how-to/debugging.md`, "Filling the cache without freezing anything"). The offsets below are for `UIAutomationCore.dll` 7.2.26100.9549; after an update, find them again with `uf UIAutomationCore!TelemetryUtility::StartConnection` and `uf UIAutomationCore!TelemetryUtility::CloseConnection` in a `-z` session, which give each function's address and its `ret`; the destructor is `TelemetryUtility::'scalar deleting destructor'`, found with `x UIAutomationCore!*Telemetry*`.
2. From this folder, start the child under cdb, breaking at process creation: `cdb -xe cpr -y <symbol path> -cf cdb-commands.txt ..\..\target\debug\a-process-that-used-uia-can-hang-or-crash-as-it-exits.exe --role exiter 4 1 0 4 0 0 0 0 dirty`.
3. `cdb-commands.txt` runs in this order. Full page heap without `gflags`, which needs an elevated shell: at the creation break, `ed @$peb+bc 02000000` (the heap's page-allocation flag in the PEB's global flags), `sxe ld:verifier.dll`, `g`; at that load, `.reload /f verifier.dll`, `ed verifier!AVrfDphGlobalFlags 3`, `sxd ld:verifier.dll`; cdb prints `page heap enabled with flags 0x3` before the initial breakpoint. Then `sxe ld:UIAutomationCore.dll` and `g`; at that load, `$$><cdb-breakpoints.txt`, which runs the file as one block, so that each breakpoint's quoted command string reaches cdb whole; `bl`, which must list five breakpoints, each with its command; `sxd ld:UIAutomationCore.dll`; an access violation handler, `sxe -c "k 30; r; !ext.heap -p -a @rbx" av`; and `g`. With an elevated shell, `gflags /p /enable a-process-that-used-uia-can-hang-or-crash-as-it-exits.exe /full` gives page heap to every run instead, and `gflags /p /disable` with the same name undoes it.
4. The breakpoints of `cdb-breakpoints.txt`, each printing a line and going on with `gc`; the object is `poi(UIAutomationCore!TelemetryUtility::m_instance)`, whose list size count is at offset 0x20 (the list head's address is at 0x18; a node is its next link, then its back link, then the key):
   - `UIAutomationCore+dfdd8`, `StartConnection`'s entry: `start tid <thread> key <the provider's process id>`, the key at `poi(@rsp+28)`.
   - `UIAutomationCore+dff82`, its `ret`: `start ret tid <thread> size <count>`.
   - `UIAutomationCore+237858`, `CloseConnection`'s entry: `close key <key>`, the key in `@r8`.
   - `UIAutomationCore+2379a1`, its `ret`: `close ret size <count>`.
   - `UIAutomationCore+237828`, the telemetry object's destructor: `destructor size <count>`.

   To see the list itself, break at a `ret` or at the destructor and walk it by hand: `dq poi(poi(UIAutomationCore!TelemetryUtility::m_instance)+18) L3` gives the head's next link, back link and key, and the same on each next link walks the chain back to the head.
5. Run each child with a limit (25 s did) and kill cdb past it: a hung child spins in the destructor.

The stacks to expect, innermost first:

- An insert, on a client thread: `TelemetryUtility::StartConnection`, `ChannelBasedClientConnectionManager::CreatePipeToProvider`, `ChannelBasedClientConnectionManager::CreateLowBoxChannelBasedClientConnection`, `ChannelBasedClientConnectionManager::CreateChannelBasedConnection`, `ProviderEntryPoint::GetUiaNode`, `ProviderEntryPoint::GetNativeUiaNode`, `UiaNodeFactory::CompleteNodeInfo`, `UiaNodeFactory::FromPartialNodeInfo`, `UiaNodeFactory::FromProviderEntryPoint`, `CUIAutomation::GetNodeFromFactory`, `CUIAutomation::ElementFromHandle`, then the program's `use_uia`.
- An erase, on UIA's I/O thread: `TelemetryUtility::CloseConnection`, `ChannelBasedClientConnection::OnRemoteCloseOrError`, `ReadWriteChannelInfo::Service`, `OverlappedIOManager::IoThreadProc`, `OverlappedIOManager::StaticIoThreadProc`.
- The walk, on the exiting thread: `TelemetryUtility::scalar deleting destructor`, `std::_Ref_count<TelemetryUtility>::_Destroy`, `std::_Ref_count_base::_Decref`, the dynamic atexit destructor for `TelemetryUtility::m_instance`, `ucrtbase!execute_onexit_table`, `dllmain_crt_process_detach`, `dllmain_dispatch`, `ntdll!LdrShutdownProcess`, `ntdll!RtlExitUserProcess`, `KERNEL32!ExitProcessImplementation`, then the program's `std::process::exit`.

The result matches when a second `start tid` line comes on another thread before the first one's `start ret`, and a count the files print differs from the inserts less the erases: a `start ret` size below the inserts made, or a `destructor size` that is not 0, such as `ffffffff` after four inserts and four erases. In the records above, read with the earlier, longer breakpoint commands whose output is `recorded/providers-alive-fault.txt`, inconsistent lists came in 6 of 150 children of `exit`'s setup and in 4 of 152 of `providers-alive`'s, one of which faulted. With `serial` set (`4 1 0 4 0 0 0 1 dirty`), in 20 children under cdb on 2026-11-06, each of the 80 inserts began after the previous one's `ret`. The files were checked under cdb on 2026-11-06 with one child of `exit`'s setup, bounded at 2 minutes: `bl` listed the five breakpoints with their commands, and the run printed two inserts overlapping, the four erases, and `destructor size ffffffff`.

## Evidence kept

`cdb-commands.txt` and `cdb-breakpoints.txt`: the debugger guide's command and breakpoint files, run from this folder.


`recorded/providers-alive-fault.txt`: the cdb transcript of child 48 of the `providers-alive` run under full page heap, trimmed to the list's walks, the access violation's registers and stack, and the page heap's record of the faulting address. The arbitration tests' figures are in commits 1f69859e and fed532be.
