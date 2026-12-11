# verbatim-recording

Verbatim's recording of its own runs, the run recording: the format of its lines, the stamps hand-offs carry, the recorder a process appends through, the loader, finalizing a log once its process ended, and sealing a recording's logs into one file. It is a vocabulary crate of original code, and builds on every host. What it records and why is [the recording's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/recording.md); this guide says how the crate does its part.

## Who writes

Every process of a recorded run writes its own log through its one recorder, which its start installs (`recorder::install`, called by `verbatim_live::Live::start` in Core and the readers, and by the guardian's own start) and hands to every writer as a `&'static Recorder`; no writer reads a process-wide recorder, and only `recorder::quit`, at a deliberate end, reads the installed one. What does not record, an old crate, a tool or a test, is handed `recorder::unrecorded()`, which writes nothing. The Windows side's memory-mapped segments are `verbatim_process::recording`'s `Sink`; the recording process, `verbatim-recorder.exe`, finalizes and seals every log at the end and makes the video. The writers, each where its fact is made:

- Core's shell: the pipes' `send` lines and its I/O thread's `receive` lines, the `take` of each child message, its clock reads, the keyboard hook's `key` records drained from the hook's ring, each child's exit code as the `open`, `created` and `exit_code` process calls that read it, and the speech side's `speech` lines.
- The speech side: the synthesizer link's `synth` lines (an audio chunk by its length and `hash::fnv1a`, never its samples), and the mixer's `device` and `pass` lines, drained from the audio thread's ring by the delivery thread.
- A reader: its pipe's `send` and `receive` lines, its clock reads, the gate's reading as a `gate` call, a `delivered` line for each WinEvent its hooks receive and for each UI Automation handler call as it arrives.
- The guardian: `generation` and `exit` for each Core generation.

- Calls into Windows and applications: the rewrite's Windows platform writes a `call` and `answer` line for each of its calls, with raw arguments and answers, an object by its recording id and a failure by its `HRESULT`; each object's last reference writes its `release`; a UI Automation handler's `delivered` line gives its sender its recording id, which the reader's element takes; a remote program's run writes its bytecode and imports and its answer with every operand read raw; the event registrations write theirs on the reader's registration thread.
- In-process hand-offs: a reader's main-thread inbox and each worker's jobs, Core's inbox (every item but a message the I/O thread read, which its `receive` stamps), Core's start, which the reducer takes before its first step, and the speech queue's inputs are `Stamped` by a `send` line; the keyboard hook's posts to Core's ring and the speech queue by `Stamp::Key`, a key's number and its post's place among that key's posts, Core's `take` writing a key by its number since its `key` line holds the rest.

Not yet written: calls made inside `verbatim-ia2` and `verbatim-win32` below the platform's own methods, which are written as the platform's one call each with the facts read. The extension kinds, `guest`, `import`, `limit` and `guest_end`, come with the extensions phase's hosts, as does the loader's reading of a host's subfolder. Sealing does not yet merge the runner's `markers.jsonl`; that comes with the replay build, which rewrites the runner.

`memory::Memory` is a recorder over a log in memory, for a writer's unit test: `Memory::written` gives each line's kind and content after the log's first lines, as the loader reads them back.

## The format

A recording is a folder holding one log per process, each a sequence of segment files named `<role>-<pid>-<generation>-<segment>.jsonl` (`SegmentName`), beside the files that are no process's log (`load::Entry`, the one rule for what a folder may hold). A log, and a sealed recording, begins with one header line, `{"header":{...}}`. The header holds:

- the format's version (`line::VERSION`);
- the commit and the build's profile (`line::Profile`);
- the Windows build;
- the performance counter's frequency and the run's clock offset, so that the runner's markers, taken on the raw counter, can be put on the run's clock.

Every other line carries `p`, the process's log (`LogId`, written `core-812-1`); `th`, the process's own number for the thread that wrote it, or `"finalizer"` for the lines finalizing writes; `t`, its time on the run's shared clock in microseconds; and one key naming its kind, whose value is the kind's content (`line::Kind`):

- `process`, the log's first line, with the image, the process's creation time, which with the process id in its log's name tells the recording process when the process has ended, and the process's `Start`.
- `thread`, each thread's first line, with its name, role and apartment.
- `call` before a call across Verbatim's boundary, with its kind and raw arguments, and `answer` after it, naming its call's line number, with the raw answer.
- `release` of an object's reference, on whatever thread releases it, written only by `Recorded`'s objects (`mint` and `release` are the crate's own).
- `send`, `take` and `receive` for hand-offs (below), and `clock` for a clock read a reducer is given.
- `panic`; `gap`, the count of lines lost; and `stopped`, with why.
- `cut` and `end`, written by finalizing. `end` holds the exit code (`line::Exit`), or `"unknown"` where the guardian ended before it wrote the code.

Raw values (`raw::Raw`) keep the type they came as:

- integers, and an `HRESULT` as its number;
- a `VARIANT` as `{"vt":n,"v":...}`, with UI Automation's not-supported value its own `not_supported`, apart from `VT_EMPTY`;
- a remote program's operand as `{"type":n,"v":...}`, and a returned object of an interface the writer reads none of as `unrecognized`;
- bytes as base64, and an object by its recording id (`o<thread>.<n>`);
- a float as its IEEE 754 bits, so that a NaN, an infinity and a negative zero, which JSON's numbers cannot hold, come back exactly.

A string from outside is `Utf16`, its UTF-16 code units: written as a JSON string in which an unpaired surrogate is its own `\uD800` to `\uDFFF` escape, and read through `serde_json`'s byte strings, which keep such a surrogate as generalized UTF-8, with a decoder of the crate's own. For that reason no kind's content is decoded through a buffered value, which refuses those surrogates. A line's envelope is read by a visitor that reads the kind's content straight from the text, and no content is an internally tagged, untagged or flattened enum.

A hand-off's item is kept as the JSON text its own `Serialize` wrote (`line::Json`), never as a `serde_json::Value`. `serde_json` writes a float that is not finite as `null`, so an item's type holds such a float as `raw::F64Bits`.

Lines are numbered in their process's log from 1, the header unnumbered. Every line, written or lost, takes the next number. A line lost when a sink's next segment was not ready keeps its number, and the `gap` line written before the next line taken counts the lines lost, which took the numbers before its own.

## The recorder

A process's `Recorder` is fixed at its start. `Recorder::off` writes nothing and takes no lock. `Recorder::start` writes the header, the `process` line and the starting thread's `thread` line before it returns, so nothing of the process comes before them. The `process` line holds the process's `Start` (the `start` module, in `verbatim-protocol`): what it read of its surroundings at its start, once, before any thread but its log's writer. Core's is its reads, raw: its command line, its own folder, the settings file's read and each environment variable it reads, which the live shell and the replay parse alike. A reader's is what it parsed of its command line, whose pipe handles only it can take: the listener's ignored processes and whether an outpost reads by remote programs. A process no replay runs writes `Start::Unreplayed`. A recording recorder is one lock over its log's `Sink`: a line's content is encoded on the thread that writes it, and under the lock its time is read and the line given to the sink, so a process's lines are in time order as well as lock order. The lock takes a poisoned lock as it is, so a panic inside an append does not end recording.

Its life is recording, then stopped, never left. Any of these stops it, and every stop writes a `stopped` line with why, through `Sink::append_last` into the room the sink keeps, so that it is written after a full disk too:

- the sink's failure;
- a line that cannot be encoded;
- a count that runs out (lines, threads, or a thread's object ids);
- the process's quit.

A failure's text in that line is cut to `recorder::WHY_LIMIT` bytes.

When the sink loses a line, the next line written is preceded by a `gap` line. When that `gap` line is lost too, the line after it is counted lost without being offered, since the loader could not number it.

Threads are numbered in the order they first record, in a thread-local list keyed by the log, so that a test's several recorders do not share numbers. A thread names its role with `Recorder::thread`; one that records without, such as a thread of UI Automation's releasing an object, gets an unnamed `thread` line at its first line. A thread whose thread-local values are being destroyed, such as one releasing an object from a thread-local's destructor, has no number to write under: its line is counted lost, `Recorder::thread` answers `Registered::ThreadEnding`, and `Recorder::mint` answers `ObjectRef::Off`. Each thread counts the objects it receives, for `Recorder::mint`'s recording ids, so no id is shared between threads.

`Recorder::call` takes the call as a closure and writes `call` before it and `answer` after it, reading the arguments and the raw answer only when the process records, so a call is never recorded with its answer missing on the success path. `Recorder::now` reads a reducer's time and writes it as a `clock` line. `Recorder::observe_json` writes an observation whose content may fail to encode, stopping the recorder as any encoding failure does. `Recorder::lost` counts lines lost before they reached the recorder, such as records a thread that may not block dropped from a full ring; they take numbers as lines the sink lost do, and the `gap` before the next line counts them. `Recorder::start` abandons its sink, which deletes what it wrote, when the header or the first lines cannot be written, so a failed start leaves no segment. `Recorder::id` names the log a recorder writes, from which a pipe's ends name it (`ids::Places`, each direction's places counted from 1). `Recorder::panic` never waits for the lock, since the panic may have come from inside an append on the same thread; when any thread holds it, nothing is written.

## The API traits

The `api` module, which lives in [verbatim-protocol](verbatim-protocol.md) with the ids, raw values and lines of a recording, which this crate re-exports, holds the API traits at Verbatim's boundary with Windows and applications. It lives apart from the recorder because the readers' deciding layer, on a reducer's path, names it, and so it may reach no file, thread or clock (`books/dev/src/reference/testing.md`, "The crates on a reducer's path"). Each API is declared once by the module's own `api!` macro from one list of its methods, each written as its call enum's variant and its signature in shapes. From that list the macro writes the trait, its call enum, with one variant per method carrying the method's arguments, and the implementations for `Recorded` and `Replayed`, so no method can exist unrecorded or unreplayed.

A method's arguments and answer are shapes (`Shape`): a plain value `P<T>`, an object (`El`, `Rn`, `Ob`, `Pr`), or an `Option`, `Vec`, `Result` or pair of shapes. A shape names one type for each set of `Objects`: the live API's own, `Recorded`'s, which wraps each object in a `Held` with its own recording id, and the recording's, `Ids`, each object its id. An argument is a plain value or one object, handed on to the live API as it is.

- `Recorded<A>` makes each call through `A` and has its writer, a `Writes`, write a `typed` line with the call before it and a `returned` line with the answer after it. The `Recorder` is the writer; each `Writes` method takes an `Only`, which only the `api` module makes, so no other code calls one. A `Held` object's clone takes a new id, written as a `copy` line naming the id it was cloned from, and each reference's drop writes its own `release`.
- `Replayed<S>` answers each call from its `Source`, the recording's lines of the turn being replayed, reading the answer as the method's answer type. A call the source does not answer, or answers with a value its type does not read, is `Missed`, which the source lists, and every method's `Miss` passes it to the caller; a live API's `Miss` is a type with no value.
- A registration, `WinEventApi::set_win_event_hook`, takes a sink for its callbacks rather than a shape, so it is written beside the macro (`api::callback`): its `typed` line holds a `Call::Registration`, and its `returned` line the hook's id, minted before the call, or none when Windows refused it. `Recorded<A>` wraps the sink, so each callback it receives writes a `delivered` line, naming the hook's id and holding the typed callback (`Callback::Msaa(MsaaCallback::WinEvent)`), before it is handed on; `Replayed` gives the sink to its `Source` under the hook's id, so the replay delivers each recorded callback into it. The UI Automation registrations are written the same way (`UiaEventApi`): a group, each handler added to it with what it handles, its cache request and its `Route` (the desktop, or a follow's number and window), the group added to or removed from an element, and the focus handler, each `returned` line holding the made object's id or the failure's `HRESULT`; each handler's invocation writes a `delivered` line with a `Callback::Uia` (focus, event, property with its raw value, structure change, or notification), its sender minted as an object. A handler's id is minted before its call, so Windows may invoke it before the call returns: the loader takes a `delivered` line written before its registration's answer, and refuses one naming an id no line in the log gave. A `delivered` line gives the objects its callback mints, such as a UI Automation sender.
- `Call::by_origin` names each object in a recorded call by the reference it was first received as, following the log's `copy` lines (`Copies`), so a call made on a clone matches the replay's call on the object it was cloned from.

The loader reads each `returned` line as its call's answer type, refusing one that does not read, and counts the objects it gives, so a later call or `copy` on an object no line gave is refused.

`WindowsApi` is the first API declared: Windows' reads of windows that send no application a message. Every API's arguments are typed, so no call takes a value Windows would read otherwise: a window is a `WindowHandle`, a process a `Pid`, an `accNavigate` direction a `NavDir`, a `GetAncestor` flag an `Ancestor`, the thread whose GUI windows are read a `GuiThreadOf` (the foreground's, which Windows takes as thread 0, or a thread's), and a UI Automation property or text attribute a `UiaPropertyId` or `UiaAttributeId`. A window or process Windows answers as 0 is none, parsed by the live implementation, which alone holds Windows' numbers for these types.

`MenuApi` is Core's posts to the GUI's thread, its menu popped, its end asked for, answered as an object of its own (`Objects::Ending`), and the wait, which takes that end, whose answers Core's shell acts on (`verbatim_core_shell::menu::Gui`); the GUI's drawing is not replayed. `ShellApi` is Core's shell's acts that no hand-off line holds: the harness's ready event set, and a test's fault, written before it is acted (`verbatim_live::core_shell::Shell`).

`FilesApi` reads a file whole and lists a folder, for the files a process reads while it runs: the locale folder and a theme's sound files, which feed replayed code. Its live implementation is `files::Disk`, over `std`; Core's shell wraps it in `Recorded`, so each read is a typed line, and `verbatim-i18n` and `verbatim-audio` read through whichever `FilesApi` they are given. The GUI's own reads, its theme page's sound list and preview, go directly to the disk, since the GUI is not replayed. A path is its UTF-16 units (`Utf16::of_path`), so a path that is not valid text on Windows is read exactly.

## Hand-offs and stamps

An item crossing between threads is a `Stamped<T>`, which only this crate makes:

- `Recorder::send` writes the item's content in a `send` line, whose number is its stamp, `Stamp::Line(n)`; the receiver's `Recorder::take` writes a `take` naming it.
- `Recorder::pipe_send` writes a pipe message's place before it is written to the pipe; the receiving end's `Recorder::receive` writes the message's content in a `receive` line, whose number stamps it for its reducer, so the content is written once in the process.
- The keyboard hook's and the audio thread's items, which take no lock, are stamped by their own numbering, `Stamp::Key` and `Stamp::Pass`, and the receiver writes their content in its `take`.
- An item a channel refuses goes back to its sender with `Stamped::refused`; its `send` line stays, with no `take`.
- With recording off the stamp is `Stamp::Off`. A recording receiver that takes an item stamped `Off` writes its content, so no item is taken unrecorded.

## Loading

`load::load_log` reads one log from its segments' bytes, `load::load_folder` every log of a folder, and `load::load_sealed` a sealed file, into `load::Log`s whose lines are numbered as their processes numbered them. Each takes the blob store its lines name (a `BlobSource`: the `blobs` folder, or a map in tests), and each `Log` holds the bytes of every blob its lines name, by hash.

The loader owns the rule for a store file (`docs/design/recording.md`, section 6.6): it is good when it exists and its bytes hash to its name. An unfinalized log ends before its first line naming a blob whose file is not good (`Ending::Unstored`), as at a torn line; in a finalized or sealed log such a line is refused. Finalizing cuts the log there with a `cut` line naming the hash (`line::Cut::Unstored`) and deletes the part files its process left; sealing deletes the store files no line names.

`recorder::Store` is the recorder's blob store, given to `Recorder::start`: `Writes::store` hashes a `Bl` value's bytes (SHA-256, `recorder::hash_of`) and puts them under a part name of the log's own, and a store that fails stops recording with why and answers `BlobRef::Off`, which no line can name. `Recorder::start` stores the `process` line's blobs, Core's settings, before it encodes the line. `memory::MemoryStore` is the tests' store.

The loader owns the rule for a log that ended mid-line. A segment's content ends at its first zero byte, with every byte after it zero, and no line spans two segments. A torn line is accepted only as the last line before the trailing segments that hold no content, which the process prepared ahead and never wrote; that is the log's cut. A torn line anywhere else is refused, and so is an empty segment before one with content. A log whose last line is `end` is finalized; any other is reported unfinalized, with the bytes of a torn line it cut.

It refuses, once, so that a replay sees only loaded types:

- a line of another process;
- a thread's line before its `thread` line, or a thread numbered out of order or twice;
- an `answer` to no call of its thread awaiting one;
- a `take` of a stamp no `send` or `receive` line holds;
- a call on, or a release of, an object no `answer`, `returned` or `delivered` line gave;
- a finalizing line other than `cut` and `end`, or a process line other than the first;
- any line after the `stopped` line but finalizing's, and any line after `end`.

After a `gap`, it accepts what refers to a line lost in it:

- a `take` of a lost stamp;
- an `answer` to a lost call;
- a reference to an object a lost line gave;
- the lines of a thread whose `thread` line was lost.

A `gap` or `stopped` line may come from the thread numbered next, before its `thread` line, since such a line is written by whichever thread writes next. A folder entry that is neither a segment nor another file of a recording's folder is refused too.

## Finalizing

`finalize::finalize` is applied to a log once its process has ended, with its exit code (`line::Exit`):

1. It deletes the trailing segments that hold no content.
2. It cuts the last segment that holds content to its last whole line, by the loader's rule.
3. It writes `cut` with the torn line's length where one was, and appends `end`.

It may run again over a log it finalized: it answers `Finalized::Before` and deletes any empty segment left. A log that cannot be finalized is left as written, which the loader reads as unfinalized.

`finalize::exit_codes` finds the exit codes a folder's logs hold, by process id and creation time: the guardian's `exit` lines, and Core's reads of its readers' exits, each an `open` by the reader's id followed by the `created` and `exit_code` calls on the process it answered. A code or creation time whose read failed keys nothing, so that process's end stays unknown. Only the guardian's log may hold an `exit` line; the loader refuses one in any other.

## Sealing

`seal::seal` merges a folder's logs into one file with one header. Lines of different processes are ordered by the pipes' edges first: a message's `send` line in its sender's log and its `receive` line in its receiver's name the same pipe and place (`PipePlace`: the child at the pipe's far end from Core, the direction, and the place), so a `receive` is written only after its `send`. Within those edges the earlier time comes first, and the process's id breaks a tie; each process's own order is kept, so the sealed file numbers each process's lines as its log did.

A `receive` whose `send` is in no log is refused, unless its sender's log lost lines or stopped recording for a failure. Also refused:

- a pipe line written by neither of its ends;
- two messages sent, or two received, at one place;
- edges that contradict the logs' own orders.

`seal::seal_folder` is finalizing's last step: once every log of a folder is finalized, it writes the folder's `recording.jsonl` under a `.part` name, renames it, and deletes every log's segments. A folder with a log not finalized, or one that cannot be sealed, keeps its logs. A run that finds `recording.jsonl` already written deletes the segments left.

## The account

`account::Account` is `recorder.jsonl`, the recording process's account of a folder, written by the recorder and read by the end-to-end harness through the same type: who finished the folder (`By`, the recording process at its level with the capture's end, or the finalize command), each log's outcome (`Outcome`: finalized with its exit, left or refused with why), the seal's (`Seal`), and the join's (`Join`: joined with the skipped entries, failed, no video, joined before, or none at `detailed`). `Account::problems` names what went wrong in it, for a checker.

`load::Entry::parse` is the one rule for what a folder may hold: a segment, a Core generation's sound file, or one of its named files. The loader refuses any other entry, and the join reads only the sound files it names.
