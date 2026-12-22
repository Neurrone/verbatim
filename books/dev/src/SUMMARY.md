# Summary

[Introduction](introduction.md)

# Tutorials

- [Tutorials](tutorials/readme.md)

# How-to guides

- [Tooling guide](how-to/readme.md)
  - [Contributing](how-to/contributing.md)
  - [Setup and builds](how-to/setup.md)
  - [Driving a running Verbatim with verbatim-inspect](how-to/inspect.md)
  - [Running mockapp by hand](how-to/mockapp.md)
  - [Measuring](how-to/measuring.md)
  - [The end-to-end suite](how-to/e2e.md)
  - [Code coverage](how-to/coverage.md)
  - [The NVDA transcript](how-to/nvda.md)
  - [Debugging other processes with cdb](how-to/debugging.md)
  - [Troubleshooting](how-to/troubleshooting.md)

# Reference

- [The testing standard](reference/testing.md)
- [Test coverage](reference/test-coverage.md)
- [Performance](reference/performance.md)
  - [The readers](reference/performance/readers.md)
  - [Core and input](reference/performance/core.md)
- [Faults in UI Automation](reference/uia-bugs.md)
- [Glossary](reference/glossary.md)
- [Decision records](reference/adr/readme.md)
  - [ADR 0001: Focus](reference/adr/0001-focus.md)
  - [ADR 0002: No screen reader per outpost](reference/adr/0002-no-screen-reader-per-outpost.md)
  - [ADR 0003: Readers tell, Core asks](reference/adr/0003-readers-tell-core-asks.md)
  - [ADR 0004: One definition of focus validity, decided in Core](reference/adr/0004-focus-validity.md)
  - [ADR 0005: Calls that reach another application](reference/adr/0005-calls-that-reach-another-application.md)
  - [ADR 0006: One owner for every fact](reference/adr/0006-one-owner-per-fact.md)
  - [ADR 0007: The rewrite](reference/adr/0007-the-rewrite.md)
  - [ADR 0008: Verification without recordings of NVDA](reference/adr/0008-verification-without-recordings-of-nvda.md)
  - [ADR 0009: Recording and replay](reference/adr/0009-recording-and-replay.md)
  - [ADR 0010: The guardian](reference/adr/0010-the-guardian.md)
  - [ADR 0011: Logging and latency](reference/adr/0011-logging-and-latency.md)
- [Settings file format](reference/settings-format.md)
- [Control protocol](reference/control-protocol.md)

# Explanation

- [Verbatim Architecture](explanation/architecture.md)
- [The design principles in code](explanation/principles-in-code.md)
- [Design records](explanation/design/readme.md)
  - [Focus in Core: NVDA's focus rules ported](explanation/design/focus-in-core.md)
  - [Core's pump, drain and waits](explanation/design/pump.md)
  - [The focus listener without connections](explanation/design/listener-without-connections.md)
  - [Holding caret keys as NVDA does](explanation/design/key-holding.md)
  - [Classic edit text](explanation/design/classic-edit.md)
  - [Recording and replay](explanation/design/recording.md)
  - [Copying the ring to files](explanation/design/copying-the-ring.md)
  - [The end-to-end suite](explanation/design/e2e.md)
- [Windows background explainers](explanation/windows/readme.md)
  - [The Windows accessibility landscape](explanation/windows/accessibility-landscape.md)
  - [COM for accessibility work](explanation/windows/com.md)
  - [Windows, messages, hooks, and winevents](explanation/windows/windows-and-messages.md)
  - [MSAA: Microsoft Active Accessibility](explanation/windows/msaa.md)
  - [IAccessible2](explanation/windows/ia2.md)
  - [UI Automation](explanation/windows/uia.md)
  - [ARIA: web semantics for accessibility APIs](explanation/windows/aria.md)
  - [The Java Access Bridge](explanation/windows/java-access-bridge.md)
  - [Windows IPC primitives for screen reader work](explanation/windows/ipc.md)
  - [Rust concurrency as Verbatim uses it](explanation/windows/rust-concurrency.md)
  - [Processes, integrity, and the security walls a screen reader crosses](explanation/windows/processes-and-security.md)
  - [Keyboard input and text entry on Windows](explanation/windows/input-and-text.md)
  - [Audio output on Windows](explanation/windows/audio.md)
  - [The Windows speech synthesis APIs](explanation/windows/speech-apis.md)
