# Experiments

This folder keeps the experiments behind `books/dev/src/reference/uia-bugs.md`, the record of faults in Windows' UI Automation that Verbatim has established: for each one, the scripts or code that were run, the tool patches and prototype source they ran with, the raw text outputs, and a readme that defines each experiment by its identifier, with its setup, its result and its numbers. They were scratch work, run on Dickson's x64 machine (Windows 11, build 26200) between 2026-10-07 and 2026-11-02. Nothing here is built or tested by the workspace: prototype manifests are kept as `Cargo.toml.txt`, and each readme says how to rebuild and rerun its experiments.

Left out everywhere: screen recordings, ETW traces, symbol caches, binaries and build output. Paths to a session's scratch folder are redacted to `<scratch folder>`.

The UIA facts are in `uia-facts/`, a folder per fact with a program that reproduces it and the outputs its figures cite; [`uia-facts/readme.md`](../uia-facts/readme.md) is their index. Every experiment of the two UIA documents has moved there; the October experiments' code is in git at commit b0a1989. Of them, the parallel calls experiment keeps only the debugging tools `books/dev/src/how-to/debugging.md` uses.

The faults in `books/dev/src/reference/uia-bugs.md` rest on the facts, and on commits and tests named in their entries, with no separate experiment.

## Applications

- [Windows Terminal raises focus from a second runtime identity](windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md): the identity judge and its three 150-round runs.
- [File Explorer reuses a destroyed item's runtime id](file-explorer-reuses-a-destroyed-items-runtime-id/readme.md): how often it does on going into a folder and back, and what a read of the destroyed item and a comparison with it answer (2026-12-05).

## Design experiments

- [A caret key in a classic control raises no repeated focus](a-caret-key-in-a-classic-control-raises-no-repeated-focus/readme.md): `verbatim-event-record` captures of caret keys in Character Map's plain edit control and arrow keys in the Sound control panel's list view, which Core's pump, drain and waits cites (2026-12-10).
- [A list view raises its focus, then its item's](a-list-view-raises-its-focus-then-its-items/readme.md): a `verbatim-event-record` capture of the focus moving into a `SysListView32` list, its window's MSAA focus at child 0 and its item's microseconds later (2026-12-10).
- [The Start menu opens with its search box focused](the-start-menu-opens-with-its-search-box-focused/readme.md): three `verbatim-event-record` captures of the Windows key opening the Start menu, whose one MSAA focus is on the search host's window, with none from the taskbar (2026-12-10).

- [A stuck hook skips the hooks installed before it](a-stuck-hook-skips-the-hooks-installed-before-it/readme.md): a low-level keyboard hook installed first, beside the guardian's tests whose suspended Cores hooked after it, is skipped for most keys yet stays installed; and a probe of the hook thread's raw input window, which `docs/design/containment.md`, section 4, cites (2026-12-19).


- [The listener's read below another process's window](the-listeners-read-below-another-processs-window/readme.md): how a busy parent window of another process, and a remote operation queued in its process, delay or drop the listener's read of a focus in the child window (`legacy:books/dev/src/explanation/design/listener-without-connections.md`, decision 13 and risk 14).
- [The console host raises its caret events on its blink timer](the-console-host-raises-its-caret-events-on-its-blink-timer/readme.md): whether the console host gives a held caret key's watch any evidence sooner than its console caret event; every caret signal it raises comes on the next tick of its 530 ms cursor blink timer, and nothing between ticks (2026-10-26).
- [A terminal's read ends at the document end it started with](a-terminal-read-ends-at-the-document-end-it-started-with/readme.md): why a read during a flood under a scroll region leaves out the footer below the caret (`conhost_footer_flood`, GitHub run 40317394858); output that moves the document's end between the document range and the snapshot's text cuts the text at the old end, in both terminals, in 93 and 65 percent of reads during a fast flood and none after it (2026-10-26).
- [A redraw in a key's window is spoken as its answer](a-redraw-in-a-keys-window-is-spoken-as-its-answer/readme.md): the one failed run of `conhost_footer_overflow` behind the terminal reading's known limit, Core's inputs and the timeline, where a footer redrawn 90 ms after a key was spoken ahead of the queued flood (2026-11-03).
- [CoCancelCall ends an MSAA COM call, but not a window message](cocancelcall-ends-an-msaa-com-call-but-not-a-window-message/readme.md): whether `CoCancelCall`, as NVDA's watchdog uses it, can end the outpost's MSAA calls into a hung application; it ends an `IAccessible` call through a proxy, but not the `WM_GETOBJECT` of an acquisition ([`docs/design/phase6-design.md` at commit f0628c76](https://github.com/Neurrone/verbatim/blob/f0628c76/docs/design/phase6-design.md), "Time limits that hold (2026-10-11)").
- [Debugging tools of the parallel UIA calls experiment](parallel-uia-calls/readme.md): the cdb and trace scripts and the `puia` program that `books/dev/src/how-to/debugging.md` uses; the experiment moved to `uia-facts/`.

- [GetFocusedElement after the focus moves](getfocusedelement-after-the-focus-moves/readme.md): whether the outpost's `GetFocusedElementBuildCache` connects into another application when the system focus moves to it between the outpost's check and the call, with the race made to happen every time between two shown mockapp windows (the same study, 2026-10-29).
- [The runtime-id search enters another process's child window](the-runtime-id-search-enters-another-processs-child-window/readme.md): the outpost's search of a top-level window's subtree connects to a shown child window of another process and makes 481 provider calls there, and with that process busy waits 2 seconds and answers not found (the same study).
- [A process-scoped hook takes events by the window's owner](a-process-scoped-hook-takes-events-by-the-windows-owner/readme.md): a `WinEvent` one process raises naming another's window reaches the hook scoped to the window's owner, not the raiser's, and an outpost handed such an event calls into the other process (the same study).
- [A walk up whose window changes after its check](a-walk-up-whose-window-changes-after-its-check/readme.md): with the order forced, the classic walk's step after a reparenting or an owner shown connects into the other process and waits on its thread, the chain still right (the same study).
- [accFocus names no other process's child window](accfocus-names-no-other-processs-child-window/readme.md): with the keyboard focus moved into another process's child window after the MSAA focus read's check, Windows' standard proxy names nothing (the same study).
- [A replacement outpost's lookup beside its predecessor's operation](a-replacement-outposts-lookup-beside-its-predecessors-operation/readme.md): the first fault with the outposts' own calls, the replacement's lookup refused after the busy time and one connection timeout, 6 of 6 (the same study).
- [The listener's registration waits on the foreground application](the-listeners-registration-waits-on-the-foreground-application/readme.md): the desktop-wide registration reads the foreground application's focus and waits up to about 6 seconds for one that does not answer (the same study).
- [The MSAA continuation waits on the parent window's application](the-msaa-continuation-waits-on-the-parent-windows-application/readme.md): a focus below a busy parent window is reported only when the parent answers, and never when it is busy for 12 seconds (the same study).
- The focus pipeline rework's measurements (`focus-pipeline-rework-measurements/`, 2026-10-29): the four captures of NVDA and Windows that `docs/parity/focus-context.md` and mockapp's focus tests cite, under `captures/` with the six scripts that made them, and the provider description `experiments/getfocusedelement-after-the-focus-moves/readme.md` cites. The tallies, programs and other captures are in git at commit e29c8f3a ([the folder then](https://github.com/Neurrone/verbatim/tree/e29c8f3a/experiments/focus-pipeline-rework-measurements)).
- [The terminals report no language, links or annotations](the-terminals-report-no-language-links-or-annotations/readme.md): a survey of every UIA text attribute and annotation in Windows Terminal, the console host and Windows 11 Notepad, with what each costs to read remotely and classically, the material for which attributes the caret's read fetches (2026-10-07).
- The Settings frame comes in front after its foreground event (`the-settings-frame-comes-in-front-after-its-foreground-event/`, 2026-10-30): NVDA's capture of five launches of Settings, `nvda-capture.txt`, which `docs/parity/windows-and-processes.md` cites; it says "Settings" from the frame's client pane, as the focus when its defer finds the frame in front and as an entered ancestor of the content's focus when it does not. The timing program and its runs are in git at commit e29c8f3a ([the folder then](https://github.com/Neurrone/verbatim/tree/e29c8f3a/experiments/the-settings-frame-comes-in-front-after-its-foreground-event)).

- [What calling an extension costs](what-calling-an-extension-costs/readme.md): the time from Core to a WebAssembly guest in a contained host and back, with and without reads, the start of a host, and walking a thousand rules, which `docs/design/extensions.md`, "Cost", cites (2026-12-24).

## Planning

- [Schedule rates](schedule-rates/readme.md): the agent-minutes each piece of the session of 2026-12-07 cost, measured from its transcripts, and the rates and capacity the roadmap's plan is dated by (`docs/roadmap.md`, "How loads and dates are estimated", 2026-12-07).

## Shared code

- [The cross-process calls study's program](cross-process-calls-study-program/readme.md): the one scratch program behind the cross-process calls study's experiments, the evidence for `books/dev/src/reference/adr/0005-calls-that-reach-another-application.md`, with its patch.
