# ADR 0008: Verification without recordings of NVDA

## Status

Accepted (Dickson, 2026-12-09). It replaces the recording parts of [ADR 0007](0007-the-rewrite.md)'s "Verification", which points here. Every other decision of ADR 0007 stands. NVDA's source is cited from its pinned copy under `nvda/` ([the repository](https://github.com/Neurrone/verbatim/tree/main/nvda)).

## The problem

The goal is a fast check that Verbatim behaves as NVDA does on the same input, the check that successful rewrites assisted by language models had: a large corpus run in seconds against a reference the rewritten program must match.

Live end-to-end runs are too slow to be that check. A scenario takes seconds to tens of seconds on a desktop, one screen reader at a time, and only one machine runs NVDA.

Recordings of NVDA driving real applications were meant to give three things:

- NVDA's reference speech for each step;
- a trace of the calls NVDA made, to show a porter what NVDA reads in each step;
- a recorded application that could be replayed to both screen readers, so that Verbatim's replay and NVDA's could be compared on one world.

## What makes it hard

NVDA and Verbatim ask applications different questions, in different shapes and at different times, and an application answers only what is asked while it runs. A recording holds the answers to the questions asked during it, and nothing else:

- On a focus change, NVDA reads the focused object's properties lazily, as its speech code needs them: `getObjectSpeech` asks the object for its role, whether it has navigable text and each allowed property in turn (`nvda/source/speech/speech.py` 865 to 925), and each is a property its object class fetches when first asked (`nvda/source/baseObject.py` 121 to 160). Verbatim's Core asks for a whole property set for the focus and for each of its ancestors in one batch, with the `Read` and `Ancestors` steps (`crates/verbatim-model/src/peer/batch.rs`, asked in `crates/verbatim-core-rewrite/src/machinery/focus.rs`).
- In a terminal, NVDA waits for a text change and then reads the whole text (`nvda/source/NVDAObjects/behaviors.py` 467 to 495). Verbatim reads the terminal's visible range with its `Visible` step (`crates/verbatim-model/src/peer/batch.rs`), a question NVDA does not ask.
- In MSAA object navigation, NVDA moves to the next, previous and first child with `accNavigate` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1263 to 1370). Verbatim's reader lists the parent's children with `AccessibleChildren` and picks the neighbour (`msaa_related` in `crates/verbatim-reader-rules-rewrite/src/node.rs`). These are different questions to the application, and its answer to one does not give the other.
- After a caret key, NVDA reads the caret, sends the key and polls the caret every 10 ms until it moves or a timeout ends (`nvda/source/editableText.py` 70 to 124 and 181 to 192). Verbatim ports the same script (`crates/verbatim-core-rewrite/src/features/editable_text.rs`). The caret's answer depends on the moment it is asked, and Verbatim's reads come at other moments than NVDA's, so NVDA's answer at its moment cannot answer Verbatim's poll at another.
- Review by word asks the application's text range to move by a word (`nvda/source/globalCommands.py` 2199 to 2205). An application's answer to a move NVDA never made cannot be inferred from the moves it did make.

NVDA reaches applications by many routes, and a recording of NVDA's calls would need each of them:

- the accessibility interfaces, UI Automation, MSAA, IAccessible2 and the others;
- window messages, which NVDA sends through its own hooks of `SendMessage` and `SendMessageTimeout` (`nvda/nvdaHelper/local/nvdaHelperLocal.cpp` 85 to 162);
- its helper code running inside applications: the browse buffer is rendered on the browser's own thread (`nvda/nvdaHelper/vbufBase/backend.cpp` around 41 and 237);
- callbacks from that code into NVDA, such as live regions, typed characters and input method updates (the `nvdaControllerInternal_` functions, `nvda/source/NVDAHelper/__init__.py` 287 to 680).

A second reader's reads slow the application and can change what NVDA says. NVDA's speech depends on when the application answers: after a caret key, NVDA polls only until its timeout (`nvda/source/editableText.py` 86 to 88), so an application that answers later because another process is reading it can be spoken differently.

Standing rules bound the answer: every recording rule applies to every program, with no exceptions per program; NVDA itself is not changed; and only real recordings are used, never generated or hand-written worlds.

## The options weighed

- A separate recorder that reads around each event NVDA hears. Rejected: it answers only what it guessed NVDA would ask, so each new feature needed new reads, and reading what NVDA avoids slowed applications and changed NVDA's speech.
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
- When Verbatim's code asks something new, the scenario is recorded again live.
