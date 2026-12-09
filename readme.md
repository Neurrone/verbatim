# Verbatim: a Modern Windows Screen Reader

Verbatim is a rewrite of NVDA that attempts to fix the following problems.

## Status

See the [roadmap](docs/roadmap.md).

## Goals

- **Rust core on modern Windows**: Rewrite the screen reader core in Rust, targeting Windows 11 x64 and ARM as equal first-class platforms, with wxWidgets (through a small C++ layer) for a GUI that is itself accessible.
- **Responsiveness above all**: Never block on the foreground application. Use per-application "outposts" (or a comparable isolation mechanism) so a hung app can't hang Verbatim, and target low event-to-speech latency even on low-end hardware.
- **Core decides, readers read**: Core judges every event and command in one queue, as async jobs over its own records, split into what Core decided and what it observed. The readers in each application's outpost answer Core's batched questions. The logic builds and runs headless, so recorded worlds replay deterministically.
- **Better UIA handling**: Fix pain points like terminal output floods, and use UIA remote operations for batched reads, proven against plain calls by a contract suite.
- **Sandboxed Wasm extension system**: Replace the broad Python add-on surface with a minimal, deliberately grown host API covering tree queries, event subscriptions, speech/braille output, configuration, and per-extension storage. Behaviour an NVDA add-on could implement is an extension, built-in or third-party; the path to speech, and what extensions build on, stays in Core. NVDA add-on binary compatibility is a non-goal, though important add-ons should be portable.
- **Synthesizer extensibility**: Support porting synthesizers via two paths — Wasm for source-available synths and sandboxed native extensions for closed-source ones (Eloquence as the proof of concept) — both meeting the speech-latency target. Ship OneCore and eSpeak built in, on a WASAPI backend designed to allow alternative audio backends.
- **Feature parity and beyond**: Preserve or improve speech, braille, input gestures, review cursor/object navigation, browse mode, configuration profiles, localization, dictionaries, and secure desktop support, with multilingual support from day one. Add scan-mode-style navigation outside browsers, interaction on large web pages before full buffer render, focus highlight, screen curtain, and a magnifier. Extensions can later trigger OCR and AI-generated synthetic accessibility objects.
- **Testability for LLM-driven development**: Verbatim's own recordings of its live runs in real applications, replayed with no desktop, each with Verbatim's expected speech stored as a snapshot beside live NVDA's speech and every difference explained; a matrix testing every accessibility API call against real providers; and live end-to-end runs in a Windows 11 VM, with audio and video, locally and in GitHub Actions.
- **Dev tooling that becomes remote support**: Event inspection and simulated keyboard input for driving Verbatim in a VM, built so the same code paths later power a built-in remote-control feature.
- **Observability**: Correlate accessibility events with the speech actually heard, including event-observed-to-speech-queued latency.
- **Late**: Braille comes near the end, before only the magnifier, for lack of hardware.

## Licence

Verbatim is free software: you can redistribute it and modify it under the
terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later
version. The full text is in `LICENSE`. Contributions are accepted under
the contributor licence agreement in `CLA.md`.
