# How a recording is replayed

The replay runs Verbatim's own code again over the lines of a [recording](recording.md) or a [dump](dumps.md), on one thread, with no Windows. It is only worth running if it can neither drift from the live code nor hide what a recording lacks. This page has the two rules that see to that, what each thread keeps out of the replay, what adding to Verbatim asks of a developer, and what nothing protects. [Recording and replay](recording.md) has the terms, what is compared and when recordings are replayed; [the ring, checkpoints and dumps](dumps.md) has where a replay may start.

The mechanisms are in the docs of [`verbatim-windows-calls`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-windows-calls/src/lib.rs) for turns, carriers and routes, [`verbatim-recording`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording/src/lib.rs) for the loader, and [`verbatim-scenario-replay`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/lib.rs) for the replay.

## The two rules

**Live and replayed, a thread runs the same functions, and only what wakes it differs.** Each thread that is replayed has its work in a logic crate: what it does at its start, for each input, and at its end. The live loop waits, then calls the function for one input. The replay calls the same function in the recording's order. Where a body has to reach outside its thread, it does so through a trait with no default method, so that neither side can leave something out in silence.

The loop itself is not shared. The replay interleaves every thread of every process on one thread, so a shared loop would have to be suspended at its wait, which needs coroutines or hand-written hand-overs between threads.

**Whatever the replay needs and does not compute is read from one named line.** That is the thread's next line, or one that a line names by its number or by its place on a pipe. A line that is absent is never an answer: it is a miss, or a note where the thread's log ends there. What the replay does compute is held against its line. The reason is the rule that [a recording is made complete and never guessed around](recording.md).

Neither rule may slow the live run: no line is added that makes Core, speech or another thread on the event path wait, wake or lock more than a line already does.

## Turns and time

A thread's inputs are opened one at a time through its one `Turns` value. Opening an input writes its line and lends a `Turn`, by which the thread steps, reads the clock and hands things on. So:

- **An input's line comes before its step,** and a second input cannot be opened while a turn is open.
- **A turn's time is its line's own time.** The recorder reads it as it writes the line, so the time has one owner. Only a later step of the same turn reads the clock, which has its own line.
- **A due that has come is stepped before the input**, and has its own line, so the replay never works out whether it was.
- **No other time reaches a reducer.** Core's shell, `verbatim-speech-shell`, `verbatim-core-live`, `verbatim-reader-live` and `verbatim-reader-shell` may not call `Instant::now` or `SystemTime::now` without a stated reason, by a lint. What Core's shell needs of the clock outside a turn comes as types that no reducer takes: the time left until a due, and `ToldAt`.
- **A read inside a job or a callback is a call,** not a step's time, since a job may need the time in its middle.

## What only the live run has

The replay makes no call of an `api!` list marked `passed`, whose lines start with `outside` ([What is a call](recording.md#what-is-a-call)): starting and ending processes, a thread's apartment and client, devices, the hook, dumps, the settings' writes and the GUI's windows among them. A list with the word gives the replay no trait, so replayed code that makes such a call does not compile. The replay runs none of these either:

- **Every wait**, which is the source of wake-ups, and what became of Core's writes. A reader's write that failed is an input, with its line.
- **The carrying out of an effect**: writing to a pipe, giving the keyboard hook its view, playing a sound. That it was asked for is a line, and is compared.
- **On Core's thread**: writing checkpoints and the hook's records between turns, and what the thread that starts Core hands it.
- **On the keyboard hook's thread**: everything but the decision of a key.
- **The threads that only bring something in**: Core's pipe reads, control requests and waits for exits, the synthesizers' hosts, the threads that play audio, and Windows' delivery of a callback.
- **On a reader's main thread**: cancelling an abandoned worker's calls, whose answers are recorded, and reading Core's pipe to its end once the root steps no more.
- **A worker's failure to start**, which is Windows' and is recorded as its one word, and its end as a reader ends cleanly. Nothing asks it to end there, since the drop of its jobs posts only the channel's own end, which has no line, so only its `over` line tells of it.
- **On a worker's thread**: the calls into its own apartment that a waiting worker answers, which have no line.
- **On a callback's thread**: copying a property event's value before its `delivered` line, and joining and leaving the apartment, which exists already. UI Automation owns the value and frees it.
- **The guardian**, which takes no recorded input.

**A new live-only write does not compile.** The recorder's own writes are private. Inside a turn, code writes by the `Turn` it is lent; outside one, only by a `Carrier` of a closed list or, once its thread's loop is over, by what the end of its turns gives. Each kind on the list writes its own lines only, and its docs say who holds it and how the replay treats those lines ([`carrier.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-windows-calls/src/api/carrier.rs)). So whoever adds a kind has to answer that question.

## A thread's log

### Spans

A thread's lines fall into spans: one line opens a span, its steps follow in order, and one thing closes it.

- **What opens one**: an item taken, a message received, a callback delivered inside no call, a write that failed as it completed, or a `halt`, which is an end that no item or message tells of, such as a failed wait. The thread's own first line opens what it does before any input.
- **The next opener closes a turn**, with no line of its own.
- **`over` ends the thread's loop, with why.** Every loop that Verbatim owns writes it, after its last removal of a handler or hook, so that a removal too many or too few is noticed. Core goes on after its own `over`, until the log's `stopped` line: it plays its farewell and takes what is still in its inbox.
- **`ended` closes a callback on a thread that Windows owns**, which has no loop. A callback on the event thread has no such line, so a flood of events adds none.
- **A callback inside a call** names that call. The next callback inside the same call, or the call's answer, closes it.
- **A call holds no other**, but an `outside` one may, since nothing keeps what it runs from making a call, and the recording is not to be lost for that. For the same reason its answer may follow a panic, which was then caught inside it.
- **A release is no part of a span.** Its `released` line names its `release` line, on the same thread; a release may hold others inside it, and needs no end.
- **An event that nothing read** has a `refused` line after it, with why.
- **A panic closes its span** by its `panic` line. Where the panic was inside the recorder's lock there is none, and the line that its catch writes closes it. A callback's catch writes none, so a later callback on that thread has the log refused: the recorder has a defect, which is not to be hidden.
- **A value dropped while its thread unwinds writes no line**, since a second panic there would end the process at once.
- **A span that began before the log**, as in a wrapped ring or a recording begun in mid-run, is taken as it is up to the thread's next opener, and no replay starts inside it.

The loader holds every log to these rules once, and refuses one that breaks them.

### The cursor

A thread's cursor is the only way from replayed code to a recorded line. It stands at the thread's next line and has no way to look further or into another thread. When the replayed thread asks for something or makes something:

- **The next line is it**: the replay goes on.
- **The next line is another**: a miss, and this thread's replay is over.
- **There is no next line**: a note, and this thread's replay is over.

A line that the replay never used is a miss where the thread next asks, at its next turn or at the end. The lines that no replayed code makes are passed over by one `match` with no wildcard, so a new kind of line does not compile until it is classed. On a thread that the replay does not run, only a call that acts has to be used up, which each call's declaration says.

### Where a thread's log ends

Each process is judged by its own log, and a thread's replay stops at its last line. A dump's cut, a kill, a crash, a power loss and a quit under a running callback all look alike there, and nothing asks which it was. A thread that ended its loop wrote `over`, so anything more that its replay does comes before that line, and is a miss.

- **A turn that stops is judged only on what it finished.** The stop drops the reducer with its open pipes and owed replies, which the live process never dropped, so what those drops tell is neither an answer nor a defect.
- **Whether a live turn panicked is the recording's to say.** The panic may have been in code that only the live run has, so what the replay does past it is a note, up to the catch, where the thread goes on. A panic that only the replay has is a miss, or a note past the thread's last line.

## Hand-offs

- **The receiver's log says what it took**. It is given the replayed sender's version where there is one, and else the recorded content. Where a sender's turn was run and made nothing, its unused `send` line is a miss, and so is one that was made and never reached its receiver. What a worker or the registration thread took, and its replayed root never asked, is a miss too, and is not run.
- **A hand-off's route is on its `send` line**, and its type names it, so a type with no route cannot be handed on. One on another route than the next line's is a miss, and one with other content a departure. A job names its worker in its route, so two jobs given the wrong way round are a miss.
- **What Core does outside its thread is a hand-off too**, written just before the act, though no thread takes it. So a launch too many is a miss.
- **A message is matched by its place on its pipe**, and any other hand-off by its line's number. Nothing is searched for by content.
- **Two processes' turns with no message between them** run in the order of their times, and nothing is claimed of that order.

## What a developer writes

- **A new act outside Core's thread**: one variant of `ShellAct`, with the ticket and the trace it has or has not; its route in `act.rs` of `verbatim-core-shell-logic`; and its doing in `verbatim-core-shell`. Its answer is one variant of `Posted`, which names the act's request, and its route is said in `inbox.rs`. The replay holds every act by its line and takes every answer from its own, so it names neither. An act has a method of its own in `Outside` only where the shared body or the replay needs more of it than its line, or where Core's reducer must not be able to make it, as the end of a watch.
- **A new Windows call that replayed code makes**: one line in its `api!` list, which says whether it `reads` or `acts`. Leaving that out does not compile.
- **A new call that no replayed code makes**: three files. A method on a `passed` list in [`passed.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-windows-calls/src/api/passed.rs), its live function in the crate that owns the call, and the caller, which hands its recorder. A function new to Core's shell, speech's, the readers or the guardian is also named in the door it goes through, and a thread that was never given the recorder is given it. A type of its own says what its line holds by `Told`. No recording is made again for it.
- **A new message between processes**: its variant and its arms. No replay code.
- **A new item between threads**: its variant, its route, and its arm in the one shared body. One of Core's inbox that the body only passes on is a variant of `Posted`, with what Core does with it beside it, its route in `inbox.rs`, and no arm there.
- **A new effect** that is no act: its variant and its arm in the one shared body. If it reaches something new outside, a method on the trait, which both sides must implement.
- **A new thread**: a loop over shared functions with its own `Turns`, or a `Carrier` from the closed list. It needs a route for what it sends, and a line above for what only the live run has. The replay knows it by its name, in `role` of [`recording.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/recording.rs): a thread it does not know that takes a hand-off, reads the clock or ends such a loop is a miss.
- **A new field of saved state**: nothing more, where its saved form is derived.
- **A new kind of line**: the cursor's and the loader's matches do not compile until it is classed.

The readers' shared bodies are plain functions on concrete types, with no more sealed traits, since Core holds most of the logic.

## What may go unnoticed

[`removed.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-guardian/tests/guardian/removed.rs) takes lines, one at a time, out of the logs of real runs, as if each had never been written. Each time the log must be refused, or the replay must find something else. The few kinds that may go unnoticed are its list `MAY_GO`, each with why nothing depends on it. The test cannot show a fact that no line ever held, and it tries only the kinds of line that its runs hold. The others, such as a key's `take` and a failed wait, are held by unit tests alone.

## What stays unprotected

- **A wrong order inside a loop's own function**, such as two inputs opened before either is stepped. Core's and the readers' loops each have unit tests of their order.
- **A live-only step that changes a shell's fact with no line.** The list above is reviewed by hand; the replay of a new recording finds it only if it changes an output.
- **A call marked `reads` that acts.**
- **A recorder that writes nothing.** The types say that a call has a line, not that the line is kept.
- **A carrier made by code that was given the recorder.** The types say what a carrier may write, not who holds it.
- **The raw clock** in Core's shell, `verbatim-speech-shell`, `verbatim-core-live`, `verbatim-reader-live` and `verbatim-reader-shell`: a lint, not a type.
- **Raw Windows calls in the crates that Core's shell and speech's use beside `verbatim-core-live`**, for audio, the control pipe, the GUI and the hook, which `DOORS` in `xtask/src/tiers.rs` names.
- **A field that is skipped with a default.** The compiler says nothing. No check holds that every hand-off reads back whole: one reads back what a reader's threads hand its root in a real dump (`items_read_back`), and a unit test most items of Core's inbox, and neither sees a field that was never written.
- **A caller that swallows a miss.** The cursor has listed it already.

## Limits

- **What a thread did after its last line** is unknown in a process that was killed, crashed or cut by a dump or a quit, as is whether a call with no answer took effect. Work that the replay adds past the last line is a note, even where the live thread had finished that turn.
- **A log that lacks its receiver's first message**, with no line lost, is taken to begin at the message it has.
- **A message whose sender's whole log has no `send` of it** is taken all the same in a dump. Nothing lists it if the replayed sender makes none and none follows on its pipe.
- **A reader's frame that Core cannot decode** is recorded as text, so any bytes that are not UTF-8 are replaced.
- **A run under a fault that ends Core as it leaves** (`core:crash-at-exit`, `core:fast-fail-at-exit`) does not replay: the fault's own call is a miss.
- **A log with nothing wrong may be refused**, rarely: a sealed one of a process that another program ended with exit code 0, which reads as a quit with no line of it.
- **A build that adds, drops or changes a call or a clock read** misses on an older recording, and that thread's replay stops there until the scenario is recorded again.
