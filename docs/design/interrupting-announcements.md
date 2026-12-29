# An announcement that interrupts, and speech that resumes

Design for the item "An interrupting priority that resumes" of [review, navigation and say-all](../roadmap/review.md), where Dickson moved it on 2026-12-27. Not reviewed and not built. Written against `437775e8a`. It covers one thing: an announcement said at once while say-all reads, after which say-all goes on where it was, as NVDA's priority `NOW` does. It changes two parts of Speech (`books/dev/src/explanation/design/speech.md`), "The queue" and "The messages".

Terms: an **announcement** is an utterance said at the priority `Now`. **Ordinary** speech is every other utterance. The rest (part, place, live, dropped range, taking back) are as `speech.md` defines them.

## What NVDA does

All in `nvda/source/speech/manager.py` unless said.

- **Three queues,** one for each priority, `NORMAL`, `NEXT` and `NOW` (`priorities.py` 13 to 31). The highest that holds anything is served first (`_getNextPriority`). NVDA gives the synthesizer one utterance at a time.
- **An interruption.** Speech at `NOW` cancels the synthesizer only when the `NOW` queue was empty (`_queueSpeechSequence`, `speak`). The interrupted utterance is not removed: its queue keeps what follows the last index NVDA has handled.
- **Resuming.** With the higher queue empty, what is left of the interrupted utterance is spoken, with the pitch and other parameters then in force put back (`_buildNextUtterance`). With no index handled, it is spoken again whole. NVDA's tests hold both cases (`nvda/tests/unit/test_speechManager/__init__.py` 785 and 821).
- **Two announcements.** A second one that comes while the first is spoken or waits does not cut it. It is spoken next, and then the interrupted speech.
- **What cancels.** `cancelSpeech` ends every queue and stops say-all (`speech/speech.py` 217 to 233). Speech at any priority, said while speech is paused, first calls it (the same file, 1159 to 1160). So an announcement during a pause ends say-all, and is heard alone.
- **Stale focus speech** is checked for the queue being spoken, and again for each utterance as it comes up (`_checkForCancellations`). Interrupted focus speech that went stale during the announcement is therefore not resumed.
- **Say-all.** Its callback stands at the start of each line's text, and moves the caret and asks for the next line (`speech/sayAll.py`, `nextLine` and `lineReached`). An interruption runs no callback, so the caret stays at the start of the line being read, and no more lines are asked for until it is resumed.
- **Say-all's profile** is entered as say-all starts and left as it stops, by its reader and not by speech (`trigger.enter` in `_TextReader.__init__`, `trigger.exit` in `stop`). An announcement is therefore spoken with say-all's profile active. The manager's own profile switching around an interruption serves `ConfigProfileTriggerCommand`, which nothing in NVDA's source makes but the manager itself.
- **Who asks.** A UI Automation notification processed as "most recent" or "important most recent" is said at `NOW` while say-all runs. Otherwise it calls `cancelSpeech` and is said at `NORMAL` (`NVDAObjects/UIA/__init__.py` 2528 to 2557). An MSAA alert speaks itself, then some of its descendants, each at `NOW`, whether say-all runs or not (`NVDAObjects/IAccessible/__init__.py` 2025 to 2066).

## Verbatim's model

There is still one queue. Each utterance the reducer holds gains its priority, `Now` or `Queued`, and one rule orders them:

**In what is handed on, followed by what waits, every announcement comes before all ordinary speech.**

`say` in `reducer.rs` keeps the rule. After its two present checks, an older key's speech ended unspoken and a pause's speech stopped, it does this:

- **Ordinary speech** goes to the back of the queue, as now.
- **An announcement** first takes back what is handed on from the first ordinary utterance, by `drop_from`, if there is one. It then goes into the queue behind the last announcement there, ahead of the first ordinary utterance.

`hand_on` runs at the end of the same step, as now. NVDA's behaviour follows with no further case:

- Ordinary speech playing is cut, since it is the first handed on.
- An announcement playing is not cut. Only the ordinary speech handed on behind it is taken back.
- `drop_from` puts what it takes back at the front of the queue, in order. So the rule holds after a stale drop, a host's crash and a failed part, none of which changes.

**Where it resumes.** At the utterance's last place reached, which `drop_from` and `Utterance::piece` give already: its start, a mark, or the end of a piece. The pitch in force there is put back.

**What is heard twice.** The words between that place and the cut. In say-all each line's text has a mark at its start, so the line is heard again from its beginning. Where the utterance begins with the end of the line before it and the cut falls there, it is heard from the utterance's start. A mark is told once: one that had played, but had not reached the reducer, belongs to a part no longer held and is ignored, and it is told as it plays again.

**Three queues are not needed.** The roadmap's item expects two queues in front of the reducer's one. An utterance taken back must know which queue it returns to, so the field is needed either way, and with it one ordered queue does the work.

**`Next` waits.** Nothing built or in this phase uses it. In NVDA's source what does is an assertive live region (`NVDAObjects/__init__.py` 1238 to 1254), a second path for live regions (`NVDAHelper/__init__.py` 314), a program that asks for it by NVDA's controller interface, and the add-on store, which is out of scope. The first on the roadmap is `event_liveRegionChange` in Focus and announcements (`docs/roadmap/focus.md`), with the live regions of browse mode (`docs/roadmap/browse.md`) after it. It comes as a third value with that item, by the same taking back: from the first ordinary utterance behind the one being heard. The rule above then gains that one exception.

## From the event to the words

**The events reach Core today.** The listener registers for notifications on the whole desktop, and Core parses one into `Notification`, with its text, kind, processing and activity (`machinery/what/carrying.rs`). The list of what runs for it, `NOTIFICATION` in `features/events.rs`, holds only extensions' rules and hooks, so nothing is said. An MSAA alert arrives as `Alert`, and `ALERT` is as empty.

**A notification.** A default handler ports `event_UIA_notification`:

1. It says nothing unless the notification's program is the committed focus's.
2. It says nothing for an empty text.
3. For the two "most recent" kinds it asks say-all's record whether it reads (`SayAll::reads`, true also while it finishes). If it does, the text is said at `Now`. If not, `stop_all_speech` runs and the text is said as ordinary speech.
4. For every other kind the text is ordinary speech.

Core decides, in its one job, from facts it owns. It sends no wish such as "interrupt if say-all reads", and learns nothing of what was interrupted. It sees only that the next mark comes later.

**An alert.** Its speech is said at `Now` by the same call. What it says needs the object read, its dialog text, and a walk over its descendants, which the item for `IAccessible.event_alert` in Events and objects (`docs/roadmap/events-objects.md`) holds. This design settles only the priority: each spoken object is an announcement of its own, so all are heard in order before the interrupted speech.

**"Secure Desktop"** is said at `NOW` in NVDA. Core stops all speech just before it, so nothing audible changes. It moves to `Now` in this build, which removes a `TODO(port)` in `machinery/desktop.rs` and a line of the focus events' parity entry (Claude, 2026-12-27).

**The way to speech.** No message, request or thread is added:

- `Cx::say_now` sits beside `Cx::say`. Core's internal `Effect::Say` gains the priority in its `Saying`, and `Renderer::say` puts it in the utterance.
- `Utterance.priority` already crosses in each `Say` and is in each recorded line, always as `Queued`. The reducer does not read it today. It will.
- `SpeechPriority` becomes `Now` and `Queued`. `Interrupt`, which meant "cut everything, then speak", and `Next` are deleted, since no speech uses either. Cutting everything is `StopAllSpeech`. The theme page's preview builds an utterance with `Interrupt` that is only presented, and takes `Queued`.

## What is heard in each sequence

NVDA does the same unless it is said.

- **Before say-all's first word.** Say-all's first line is handed on and has not begun. The announcement is heard, then the line, once and whole.
- **During a line.** The line stops, the announcement is heard, and the line is heard again from its start. The caret does not move in between.
- **Between two lines.** If the first line's end has reached the reducer, only the next line is taken back. If not, the first line's last stretch is heard again; NVDA has the same gap, between an index and its handling.
- **At say-all's last line.** Say-all is finishing, which counts as reading. The line is interrupted and heard again, and then say-all ends.
- **Say-all has stopped.** The announcement cuts whatever plays, and nothing comes back.
- **The next line said during the announcement.** A mark reached just before the cut can still bring it. It is ordinary, so it waits behind the interrupted line.
- **Two announcements.** Both are heard, in order and whole, then the line. The line is taken back a second time if it had been handed on behind the first.
- **One after another.** An announcement that comes once the first has ended cuts the line again. A program that announces faster than a line is read keeps say-all on that line.
- **Speech is paused.** The announcement ends everything held and is heard at once, alone. Say-all is over.
- **Shift during the announcement.** The announcement is held. Shift again goes on with it, and then the line is heard. New speech in between ends all of it.
- **The first synthesizer is still starting.** The announcement waits at the front and is heard first, then what waited.
- **The host crashes during the announcement.** What the host gave of it is heard, it ends as failed, and the line is then said by the next host. None of the announcement is given to a synthesizer again (Dickson, 2026-12-28).
- **A key during the announcement.** Everything ends, the interrupted line with it, and say-all stops.
- **A key just before it.** An announcement whose event arrived before the key ends unspoken, by the present rule of the latest key.
- **A focus change during the announcement.** What the focus says is ordinary, so it waits behind the interrupted speech. A change of window cuts everything, as now.
- **Focus speech goes stale during the announcement.** Core names it. It ends, whether it waits after being interrupted or is handed on behind the announcement, which plays on untouched. An announcement has no subject, so no focus change makes it stale. NVDA attaches its check to an alert's speech too, but a control that never had the focus is always valid.
- **An announcement with sound alone.** It takes the same way. The line is cut, the sound starts, and the line starts again under it, since a sound does not delay its part's end (`part_lane.rs`, `sound`). It is not given to the host.
- **The device is lost.** Everything held ends, as now.

**What a user hears otherwise than in NVDA:** in a line of more than 1,000 characters, less is repeated. NVDA goes back to the last index, which can be the line's start; Verbatim goes back to the last piece's end, at most about 1,000 characters. This goes in the parity entry "A long text is synthesized in pieces" as pending. One small difference follows from sounds not being places: a sound inside the repeated words plays again, where NVDA's beep for a capital in a spelled word does not. Say-all's text has no sounds, so only spelling interrupted by an alert could show it.

## The tables

### Facts

- **An utterance's priority.** Owner: the reducer's record of the utterance. Writer: Core's job, once, as it says it. Readers: the reducer's `say`. The copy in the recorded `Say` is the message, not a second record.
- **Whether say-all reads.** Owner, unchanged: Core's `SayAll`. New reader: the notification's handler.
- **What was interrupted, and where it resumes.** No new fact. It is the utterance's place in the queue and its last place reached.

### Decisions

There is one decision outside Core's running job, the reducer's: what an announcement goes ahead of and what it takes back. It depends on what is handed on, what waits, their priorities, the pause and the latest key. All are the reducer's own, or came to it through its one port in order.

Core's choice between `Now` and a cut depends on say-all's record and the focus, which Core owns. Core can be behind the ear by one message: say-all may have spoken its last word as Core still counts it as reading. The announcement then finds nothing to interrupt and is simply said.

### Mechanisms

None is added to save time. An interruption costs one cancel to the host, one synthesis thrown away and one made again. The resumed line is synthesized while the announcement plays, by the present handing on ahead. The time from the event to the cut goes the way a key's cut goes in the reducer and the audio thread, a control read at the next pass, so no new measurement is needed.

### States

One field of two values is added, and no lifecycle state. The rule in each:

| What is held | An announcement comes | Ordinary speech comes |
| --- | --- | --- |
| Nothing | handed on | handed on |
| Ordinary speech, waiting or playing | cuts it and goes ahead | goes to the back |
| An announcement alone | goes behind it | goes to the back |
| An announcement, then ordinary speech | taken back: the ordinary speech. It goes between | goes to the back |
| Anything, paused | everything held ends first | everything held ends first |

The value a type cannot rule out is an ordinary utterance ahead of an announcement in the queue or in what is handed on. A pair of queues would rule it out for what waits, but not for what is handed on, and would need a third check to route what is taken back. It is checked instead by the reducer's test bench, after every step of every test.

### Order

- **Before:** what is taken back is dropped before the announcement is registered. Kept by the shape of a step: `take` runs before `hand_on`. The bench's `in_order` checks it.
- **Exactly once:** every utterance ends once, interrupted or not. Kept by `UtteranceEnd`, a consumed value.
- **Exactly once:** each mark is told once. Kept by the generation: a part taken back is held no longer, so its late mark finds nothing.
- **Never after:** no ordinary part registered before an announcement plays after it is taken. Kept by the lowest live generation or the dropped range, as for stale speech.

### Threads and lifetimes

Nothing is added or changed. The field lives and ends with its utterance.

### Failures

- **The host dies, hangs or fails a part:** as now, by `synthesis_failed`, `drop_from` for a part the host had not come to, and `fail_front`. A host that cannot be started again fails the front of the queue, which is the announcement if one came meanwhile. The next start is then for the line.
- **Core says `Now` for a say-all that has just ended:** plain speech.
- **An utterance of say-all's ends with marks not reached,** by a pause that new speech ended, a lost device, or a failed synthesis whose line is taken back, as an announcement does. A line that failed and plays to its end has its last mark told first, so say-all goes on. Today Core forgets the utterance and `SayAll` still reads, so a later notification would interrupt instead of cutting. Say-all's reading is not built, so nobody hears this yet. The rule its build must keep: such an end stops say-all. The reducer already tells every end.

### Test tools

The reducer's bench steps real inputs. A new test may use only orders the audio thread can give: `Started`, marks and `Finished` of a part that was registered and is live or was dropped after it played. No stand-in is written.

## Recording and replay

- **Compared, with nothing new to record:** Core's choice of the priority, as part of the `Say` it hands to speech; and the reducer's taking back and handing on, as its controls, its cancel and its next request to the host. Both already run in the replay.
- **Kept for debugging:** nothing is added. What the audio thread did stays an input.
- **The reducer's saved state** gains the field. A dump or a mid-run recording made before the change cannot be restored, and gets no fallback.
- **None of the 13 committed recordings changes.** Every priority in them is `Queued`, they hold no saved reducer state, no UI Automation notification and no switch to the secure desktop. I searched each file's texts for these. All 13 must pass unchanged, which is the check of this paragraph.
- **One holds an MSAA alert:** `web_page_lines`, from a window of the class `Chrome_RenderWidgetHostHWND` that is not visible, object 1, as Edge opens the page. This design does nothing with it. The alert's handler will, if it reads the object, and that build must expect the recording to change.

**A scenario against a real application** needs say-all, which is built in Review, navigation and say-all (`docs/roadmap/review.md`). None can show the feature before that, since a notification interrupts only while say-all reads.

- **The named case is Edge's "Loading complete"** (`nvda/user_docs/en/changes.md` 1114, NVDA's issue 17986). The harness opens Edge with a page of its own already (`crates/verbatim-e2e/src/scenarios/web_page.rs`).
- **It is not yet shown to work.** The recording of `web_page_lines`, which starts as Edge opens its page, holds no notification. So Edge does not raise it for every page, or raised it before the recording began. The first step is a capture with NVDA alone, `cargo xtask nvda capture`, of a say-all in Edge as a page finishes loading.
- **The snapshot** then holds Verbatim's speech beside NVDA's: the line, the announcement, the line again.
- **For an MSAA alert no application is known** (`docs/parity/alerts.md`). An `alert` role on a page in Firefox or Chrome is where to look first; nothing here shows that either raises the event for it.

Until then the evidence is the reducer's tests, Core's, and one with a real synthesizer's host.

## Tests

Each is shown failing once on a case broken on purpose.

**The reducer,** in a new `reducer/tests/announcements.rs`:

- An announcement cuts the line that plays, and the line is said again from its last mark, or from its start with none reached.
- A second announcement does not cut the first. The line behind it is taken back and said once.
- A third one while the first plays: the range in force already covers the second, which has not begun, so `drop_from` widens over it and it is handed on again. All three are heard in order and once. This is the case most likely to break.
- One during a long line is followed by the line from its last piece. One longer than a piece is not split by a second.
- A mark played but not yet taken when the line is cut is told once.
- Paused, the announcement ends what was held. A pause during it holds both.
- A key ends the announcement and the interrupted line. One caused by an older key is not said.
- Interrupted focus speech that goes stale is not resumed, and the announcement is not touched.
- The host crashes during it. The synthesizer is still starting. It has sound alone.

**NVDA's own cases,** in `reducer/tests/nvda.rs`: `test_7_SPRI`, `test_8_SPRI` and both `test_13_SPRI`, with marks where NVDA has beeps. `test_6_SPRI` and `test_9_SPRI` need `Next` and wait for it. The module's note is corrected.

**The old pipeline's test,** `next_lane_jumps_ahead_of_queued_and_each_completes_once_played` (`7045f3abe:crates/verbatim-speech/tests/pipeline/main.rs`), checks two things. That a later utterance goes ahead of one that waits and that each completes once comes back now, as `an_announcement_goes_ahead_of_what_waits_and_each_completes_once`. That it does not cut what plays is `Next`'s own, and comes with `Next`. Its neighbour `interrupt_cancels_current_and_queued_each_exactly_once` is covered by `a_key_stops_everything_in_its_step`, since cutting everything is now a message of its own.

**Core:** a notification of each kind of processing, with say-all reading, finishing and idle; from another program than the focus's; with no text. Say-all's record can be started by a test today (`tests/say_all.rs`). One test that the priority reaches the `Say`.

**With a real host,** in `crates/verbatim-synth-host/tests/speaking.rs`: a line interrupted by an announcement ends completed, after it.

## What the old product did

- A "most recent" notification during say-all was said at `Next`, after the line (`legacy:crates/deterministic/verbatim-core/src/announcements/notification.rs`), a difference recorded because there was no priority that resumes. This replaces it with NVDA's behaviour.
- With no say-all it cut speech, which stays.
- One for File Explorer's snap results was queued and said from any program. NVDA does that in its module for File Explorer, and it stays an item of the Windows built-ins (`docs/roadmap/windows-builtins.md`).

One point is left for the handler's build. `docs/parity/alerts.md` says a notification let in by an extension's `allow-any-source` rule, as Voice access's is, will be said as any other. The handler's test of the focus's program would silence it, so the build must either let a rule's acceptance pass that test or correct the entry.

## Size

NVDA's lines for this are roughly 90, a count by eye: `priorities.py`, `_queueSpeechSequence`, `_getNextPriority`, and the interrupting and resuming parts of `speak` and `_pushNextSpeech` without profiles. By estimate, Verbatim's reducer gains about 25 and Core about 60, the notification's handler among them, with about 350 of tests.

## Documents to change with the build

`speech.md` ("The queue", and the sequences above that a change must not break), `docs/porting/idioms-state.md` ("Speech priority queues", which expects a value with `preempted` points), the two roadmap items here and `UIA.event_UIA_notification` in Events and objects, and the parity entries named above.
