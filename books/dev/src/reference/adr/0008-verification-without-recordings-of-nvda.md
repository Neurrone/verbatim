# ADR 0008: Verification without recordings of NVDA

## Status

Accepted (Dickson, 2026-12-09). It replaces the recording parts of [ADR 0007](0007-the-rewrite.md)'s "Verification", which points here. Every other decision of ADR 0007 stands. NVDA's source is cited from its pinned copy under `nvda/` ([the repository](https://github.com/Neurrone/verbatim/tree/main/nvda)).

## The problem

The goal is a fast check that Verbatim behaves as NVDA does on the same input, the check that successful rewrites assisted by language models had: a large corpus run in seconds against a reference the rewritten program must match.

Live end-to-end runs are too slow to be that check. A scenario takes seconds to tens of seconds on a desktop, one screen reader at a time, and only one machine runs NVDA.

A recording of NVDA driving real applications would give three things:

- NVDA's reference speech for each step;
- a trace of the calls NVDA made, to show a porter what NVDA reads in each step;
- a recorded application that could be replayed to both screen readers, so that Verbatim's replay and NVDA's could be compared on one world.

## What makes it hard

NVDA and Verbatim ask applications different questions, in different shapes and at different times, even where they say the same thing, and an application answers only what is asked while it runs. A recording holds the answers to the questions asked during it, and nothing else.

The differences come from Verbatim's design. Core decides, and asks the application's outpost, a reader in another process, for every read ([ADR 0003](0003-readers-tell-core-asks.md), "Readers tell, Core asks"). Every question is a batch of steps, and on UI Automation a run of steps is one remote operation wherever one can do the read (`crates/verbatim-uia-rops`; [the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md), "What Core may ask" and "Remote operations in the replay"). NVDA makes each call as its Python needs it. So, once Verbatim's speech matches NVDA's:

- On a focus change, NVDA reads the focused object's properties lazily, as its speech code needs them: `getObjectSpeech` asks the object for its role, whether it has navigable text and each allowed property in turn (`nvda/source/speech/speech.py` 865 to 925), and each is a property its object class fetches when first asked (`nvda/source/baseObject.py` 121 to 160). Verbatim's read names a set of properties fixed at compile time, from which its cache request and remote operation are built ([ADR 0003](0003-readers-tell-core-asks.md), "Properties, event kinds and requests"), and Core asks for that set for the focus and for each of its ancestors in one batch, with the `Read` and `Ancestors` steps (`crates/verbatim-protocol/src/peer/batch.rs`, asked in `crates/verbatim-core-rewrite/src/machinery/focus.rs`). A UI Automation focus is read by two processes in turn, the focus listener and then the outpost ([ADR 0003](0003-readers-tell-core-asks.md), "A UI Automation focus read"). Verbatim asks for properties NVDA's speech never reached, and NVDA's recording holds no answer to them.
- Review by character in NVDA expands the line, moves a character and compares, and then reads either the character reached or the old position, by the comparison's answer (`nvda/source/globalCommands.py` 2351 to 2378). The text interface's design puts the reads of both branches in one batch, since neither needs an answer of the first beyond a point, to run as one remote operation ([the text interface](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/text-interface.md), "The operations" and "Performance"). A recording of NVDA holds only the branch NVDA took.

NVDA reaches applications by many routes, and a recording of NVDA's calls would need each of them:

- the accessibility interfaces, UI Automation, MSAA, IAccessible2 and the others;
- window messages, which NVDA sends through its own hooks of `SendMessage` and `SendMessageTimeout` (`nvda/nvdaHelper/local/nvdaHelperLocal.cpp`, the `fake_` functions 117 to 137, installed 146 to 162);
- its helper code running inside applications: the browse buffer is rendered on the browser's own thread, by `update()` called from `renderThread_timerProc` and `renderThread_initialize` (`nvda/nvdaHelper/vbufBase/backend.cpp` 102 to 121 and 123 to 128);
- callbacks from that code into NVDA, such as live regions, typed characters and input method updates (the `nvdaControllerInternal_` functions, `nvda/source/NVDAHelper/__init__.py` 287 to 680).

A second reader's reads slow the application and can change what NVDA says. NVDA's speech depends on when the application answers: after a caret key, NVDA polls only until its timeout (`nvda/source/editableText.py` 86 to 88, the polling loop 93 to 161), so an application that answers later because another process is reading it can be spoken differently.

Standing rules bound the answer: every recording rule applies to every program, with no exceptions per program; NVDA itself is not changed; and only real recordings are used, never generated or hand-written worlds.

## The options weighed

- A separate recorder that reads around each event NVDA hears. Rejected: it answers only what it guesses NVDA will ask, so each new feature needs new reads, and reading what NVDA avoids slows applications and can change NVDA's speech.
- Reading the foreground window's whole tree at each step. Rejected: it still guesses, since the system's objects, navigation's links and other windows lie outside that tree, and it reads far more than either screen reader needs, at a risk of lag in the application.
- Reading around the objects NVDA touched, at each step's end. Rejected: it misses walks made within one key press, and steps in which a key is held.
- Logging NVDA's own calls and building the recording from them. Rejected: it needs a hook on every route above, including below NVDA's own hooks and inside applications, which is large tooling. It answers only what NVDA asked, so Verbatim's replay would be weakest where real bugs were found, in terminals and text. And its trace shows little that NVDA's source does not.
- Running Verbatim's readers beside NVDA while recording. Rejected: a recording then serves only the build that made it, and only one screen reader can own the keyboard.
- Recording at the applications' providers, or below the accessibility interfaces. Rejected: that layer is undocumented, and one call becomes many messages there.
- Comparing live NVDA runs with live Verbatim runs as the verifier. Rejected as the verifier: it is too slow, and an application varies between runs. Kept for exploration.
- Live NVDA as the reference, and Verbatim's own recordings for replay. Taken:
  - each scenario runs NVDA live, and NVDA's speech per step is the reference;
  - Verbatim runs live in the same scenario and records its own world;
  - Verbatim's fast replay of that recording is compared with NVDA's reference speech, and each difference cites a parity entry;
  - NVDA's behaviour is ported from its source.

## The decision

Live NVDA as the reference, and Verbatim's own recordings for replay (Dickson, 2026-12-09). A scenario's workflow is NVDA live for the reference speech, then Verbatim live with its own recording, then Verbatim's replay of that recording against the reference.

## Limits

- There is no record of NVDA's calls, so whether Verbatim reads what NVDA reads is judged from NVDA's source.
- An edge case NVDA handles is found only where a scenario exercises it, through a difference in speech.
- The reference comes from one live run, so an application's variation between runs can show as a difference.
- When Verbatim's code asks something its recording holds no answer to, the scenario is recorded again live ([the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md), "Run recording").
