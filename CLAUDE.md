# CLAUDE.md

Verbatim: a screen reader for Windows 11 (x64 and ARM64), written in Rust, porting NVDA's behaviour.

## How work is done

Work is sequential, one item at a time. Match the process to the risk:

- **A straight port of NVDA behaviour, or a small change:** a brief paragraph, the build, the tests it can reach, `cargo xtask selfcheck`, the replays it touches, one code review, and `cargo xtask check` before the review and at the landing. No design document.
- **A new lifecycle** (something that waits, is held across steps, runs on a new thread, or moves a fact to another owner or process) **or complex work beyond NVDA:** a short design of that part only, with `REVIEW.md`'s tables ("Reviewing a design" says what it holds), reviewed once by a separate agent before the build.

For every change:

1. **Find the rules.** List the rulings, ADRs and parity entries that apply, and plan in a few lines in the session's scratchpad what changes and what it replaces. Check every claim about the code with a grep or a test before writing it down.
2. **Port NVDA from its source.** Behaviour copied from NVDA is ported from the pinned source under `nvda/`, read at the functions that produce it, following `docs/porting/readme.md`. A claim about NVDA cites that source or is left out.
3. **Re-adding old functionality.** The old product lives on the `legacy` branch. A feature brought back is traced from its entry points (gesture, command, event) through every caller, and comes back with its tests; everything it took in and gave out is mapped to new code, a roadmap item or a reason.
4. **Choose the tests first,** from `books/dev/src/reference/testing.md` ("Three kinds of test"): replays of real applications for behaviour, the API matrix for Windows, end-to-end scenarios for the product, unit tests for logic needing no recording. No recording or stand-in application is written by hand; the one stand-in allowed is mockapp, the API matrix's scripted provider, for testing Windows' own API behaviour. A test tool produces only sequences a recording shows can happen, and a crash or a hang is a step in a scenario.
5. **Build it** from the design, never from an experiment's code. Before deleting code, list what relies on it, each with a test that passes on the old code first; every doubt becomes a test or goes in the report. Show every new check failing once on a case broken on purpose. Fix root causes: no retry, sleep or one-off mechanism to hide a race, and a workaround needs evidence that the proper fix is not enough. Judge changes on wake-ups, cross-process calls, locks and processor time on the event and speech path; an allocation or a copy is no cost unless a measurement shows it is. Measure where a change could pass a performance budget.
6. **Review and land** as the main session's guide says (`.claude/skills/orchestrate/references/main-session.md`), including when a build stops.

To hear what a reader says live, use the project's tools: a scenario file, run with Verbatim by `cargo xtask e2e <name>` and with NVDA by `cargo xtask scenario nvda <name>`, or `cargo xtask nvda capture` for NVDA with keys no scenario has (`books/dev/src/how-to/nvda.md`). They wait for speech to settle, within a limit. A step the tool lacks is added to the tool or reported, never replaced by a script of your own. Start with the plainest case.

An agent runs a command of up to about four minutes in the foreground; a longer one it splits, or starts in the background and ends its turn until woken. Clean up the processes you started; `cargo xtask clean-targets` clears merged worktrees' build output and the main checkout's stale build output. Studies, reviews and drafts stay in the session's scratchpad; `experiments/` holds only evidence a standing decision cites.

## Who decides

Claude decides everything reversible, records each decision where it lives as "(Claude, <date>)", and lists it in its report. Dickson's decisions carry no tag, and none is written as his before he gives it. Dickson decides only these, and only work on that item waits; the rest go to him as one list with a recommendation each:

1. Public contracts: the extension API, the settings file format, the control and Remote protocols.
2. Trust boundaries: sandboxing, what extensions may do, UIAccess and secure screens.
3. Which process or thread runs which work.
4. A new kind of request, reply, text operation, waiting request or queue hook in Core's protocol (ADR 0003).
5. Scope and order: what each phase includes, the phases' order, new roadmap scope.
6. Adopting or replacing a major dependency, and licensing.
7. This file, `REVIEW.md` and `books/dev/src/reference/testing.md`.

What users hear: matching NVDA needs no decision. A difference from NVDA is built, reported with NVDA's speech beside Verbatim's, and recorded in the parity ledger as pending until Dickson rules. A budget overrun is reported the same way.

## Design principles

Each has its reason and a worked example in `books/dev/src/explanation/principles-in-code.md`.

- A decision is made by a process that sees, in order, every fact it depends on. A reader's guess may cost calls, never change what is spoken.
- One owner and one representation per fact. A lifecycle is one state value whose variants carry their data, never flags and optional fields. A design claiming no fact is held twice proves it with a grep.
- Make invalid states unrepresentable; parse input once at the boundary into a type that holds only valid values.
- A miss is a variant or an error, never a default that looks valid, such as an index of 0.
- No hand-written concurrency: plain events, channels or locks, or a well-tested crate.
- Count the lifecycle states a design adds and remove what you can; add a mechanism only when a measurement shows the simpler design misses a budget.
- A wake is decided from the state at decision time; a waiter on a shared event re-checks its own condition; a loop never times a wake it will not act on.
- A COM object is released only on a thread allowed to block.
- Every request and waiter has exactly one answer path, best a token whose drop answers it.
- State about an owner lives in the owner's record, so its ending drops it.
- A fact that can be committed and in flight is two named facts, after NVDA's split where it has one.
- A Rust file under `crates/` or `xtask/` is at most 1,000 lines, tests included; `cargo xtask ci` checks it, and each exception is listed with what removes it.

## Writing

Everything must read well with a screen reader, rendered and as source: no ASCII art, box drawings or arrow chains.

- Documents describe the present; history is in git. A superseded design is deleted.
- Keep new documents short: the current model, its rules with a brief reason, its limits and key figures.
- Once built, a design becomes an explanation of how it works today in `books/dev/src/explanation/design/`. An ADR in `books/dev/src/reference/adr/` is written only where options were genuinely weighed and the choice was unclear: the problem, the options with their reasons, and the decisions with their dates and no amended-on line. Figures live in the tests that pin them and implementation limits in the code's docs. A narrow decision joins the existing ADR it belongs to as a decision bullet with its reason, instead of a new one.
- Each rule, mechanism and figure lives in one place and others link to it, except that a comment in code links to code, and only a crate's root docs give a page's path, so that a page that moves edits few files: behaviour in its explanation page, NVDA differences in the parity entry, decisions in ADRs, mechanisms in crates' root `//!` docs, figures in the test that pins them, which `books/dev/src/reference/performance.md` names rather than copies.
- A new rule replaces or merges an old one, and gives its reason in one clause where it needs one, never the incident.
- Reports lead with decisions needed and define any invented term.

## Where things are

- `books/dev/src/explanation/architecture.md`: decisions of record; read before any design.
- `docs/roadmap.md`: the phases in order, each linking its file under `docs/roadmap/`.
- `docs/porting/readme.md`: how NVDA patterns are written in Verbatim; read before porting.
- `books/dev/src/reference/testing.md`: the testing standard; read before writing a test.
- Each crate's root `//!` docs (`src/lib.rs` or `src/main.rs`): its purpose, tier, thread and cross-crate invariants; keep them current with the crate's public API. Where a list or macro declares a set of calls, kinds or shapes, the docs name that declaration, not its members, because a copied list drifts.
- `books/dev/src/how-to/`: driving the project, mockapp, the end-to-end suite, NVDA captures, adding a fact or an action to the extensions' rules (`adding-to-rules.md`), and `troubleshooting.md`.
- `books/dev/src/reference/glossary.md`: Verbatim's invented vocabulary.
- `docs/readme.md`: index of agent-only documents. `books/` is published; a page there joins its book's `SUMMARY.md` and names anything outside its book by full GitHub address.
- `nvda/`: NVDA as a read-only submodule, for reference only. Never modify it.

## NVDA provenance and tiers

Ported NVDA code may go in any crate, keeps NVDA's copyright notice and cites its source; NVDA's GPL 2-or-later terms allow it into Verbatim's GPL 3-or-later. `verbatim-ext-api` and the extension SDK hold only original code. NVDA's spoken vocabulary and key layouts are matched; its translations are never imported.

Every crate has one tier in `xtask/src/tiers.rs` (vocabulary, logic, Windows-specific, tool). Vocabulary and logic crates use nothing Windows-specific, so replays stand in for Windows. `cargo xtask ci` enforces the tiers.

## Commands

- `cargo xtask check`: the quick local check of what a branch changed. A builder runs it before the review, and a landing before it pushes; GitHub's run is read before the next push.
- `cargo xtask ci`: exactly what GitHub Actions runs on every push; `check` runs it by itself for a change of build settings or third-party dependencies. After a third-party dependency change, run `cargo hakari generate` and `cargo hakari manage-deps`.
- Builds and tests use the host's architecture; ARM64 is tested on GitHub's `ci-arm64` job. The one exception is a check-only `cargo check` or `cargo clippy` with `--target x86_64-unknown-linux-gnu`.
- One whole build, `ci` or end-to-end run at a time.
