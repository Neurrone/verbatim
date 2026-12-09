# verbatim-recording

Verbatim's recording of its own runs, the run recording: the format of its lines, the stamps hand-offs carry, the recorder a process appends through, the loader, finalizing a log once its process ended, and sealing a recording's logs into one file. It is platform-neutral and of original code, and builds on every host. What it records and why is the recording's design; this guide says how the crate does its part.

No process writes a recording yet: the Windows side's memory-mapped segments, the start of recording from `--record <folder>`, and the writers in each process are not built.

## The format

A recording is a folder holding one log per process, each a sequence of segment files named `<role>-<pid>-<generation>-<segment>.jsonl` (`SegmentName`). A log, and a sealed recording, begins with one header line, `{"header":{...}}`: the format's version (`line::VERSION`), the commit, the build's profile, the Windows build, and the performance counter's frequency and the run's clock offset, so that the runner's markers, taken on the raw counter, can be put on the run's clock.

Every other line carries `p`, the process's log (`LogId`, written `core-812-1`); `th`, the process's own number for the thread that wrote it, or `"finalizer"` for the lines finalizing writes; `t`, its time on the run's shared clock in microseconds; and one key naming its kind, whose value is the kind's content (`line::Kind`):

- `process`, the log's first line; `thread`, each thread's first line, with its name, role and apartment.
- `call` before a call across Verbatim's boundary, with its kind and raw arguments, and `answer` after it, naming its call's line number, with the raw answer; `release` of an object's reference, on whatever thread releases it; `callback` for a world input as it arrived.
- `send`, `take` and `receive` for hand-offs (below); `clock` for a clock read a reducer is given.
- `panic`; `gap`, the count of lines lost; `stopped`, with why; `cut` and `end`, written by finalizing.

Raw values (`raw::Raw`) keep the type they came as: integers, an `HRESULT` as its number, a `VARIANT` as `{"vt":n,"v":...}`, a remote program's operand as `{"type":n,"v":...}`, bytes as base64, an object by its recording id (`o<thread>.<n>`), and a float as its IEEE 754 bits, so that a NaN, an infinity and a negative zero, which JSON's numbers cannot hold, come back exactly. A string from outside is `Utf16`, its UTF-16 code units: written as a JSON string in which an unpaired surrogate is its own `\uD800` to `\uDFFF` escape, and read through `serde_json`'s byte strings, which keep such a surrogate as generalized UTF-8, with a decoder of the crate's own. For that reason no kind's content is decoded through a buffered value, which refuses those surrogates: a line's envelope is read by a visitor that reads the kind's content straight from the text, and no content is an internally tagged, untagged or flattened enum.

Lines are numbered in their process's log from 1, the header unnumbered. A line lost when a sink's next segment was not ready keeps its number, and the `gap` line written before the next line taken counts the lost lines, which took the numbers before its own.

## The recorder

A process's `Recorder` is fixed at its start. `Recorder::off` writes nothing and takes no lock. `Recorder::start` writes the header, the `process` line and the starting thread's `thread` line before it returns, so nothing of the process comes before them. A recording recorder is one lock over its log's `Sink`: a line's content is encoded on the thread that writes it, and under the lock its time is read and the line given to the sink, so a process's lines are in time order as well as lock order. The lock takes a poisoned lock as it is, so a panic inside an append does not end recording.

Its life is recording, then stopped, never left: a sink's failure, a line that cannot be encoded, or the process's quit, which writes a `stopped` line first, stops it.

Threads are numbered in the order they first record, in a thread-local list keyed by the log, so that a test's several recorders do not share numbers. A thread names its role with `Recorder::thread`; one that records without, such as a thread of UI Automation's releasing an object, gets an unnamed `thread` line at its first line. Each thread counts the objects it receives, for `Recorder::mint`'s recording ids, so no id is shared between threads.

`Recorder::call` takes the call as a closure and writes `call` before it and `answer` after it, reading the arguments and the raw answer only when the process records, so a call is never recorded with its answer missing on the success path. `Recorder::panic` never waits for the lock, since the panic may have come from inside an append on the same thread; when any thread holds it, nothing is written.

## Hand-offs and stamps

An item crossing between threads is a `Stamped<T>`, which only this crate makes:

- `Recorder::send` writes the item's content in a `send` line, whose number is its stamp, `Stamp::Line(n)`; the receiver's `Recorder::take` writes a `take` naming it.
- `Recorder::pipe_send` writes a pipe message's place before it is written to the pipe; the receiving end's `Recorder::receive` writes the message's content in a `receive` line, whose number stamps it for its reducer, so the content is written once in the process.
- The keyboard hook's and the audio thread's items, which take no lock, are stamped by their own numbering, `Stamp::Key` and `Stamp::Pass`, and the receiver writes their content in its `take`.
- With recording off the stamp is `Stamp::Off`. A recording receiver that takes an item stamped `Off` writes its content, so no item is taken unrecorded.

## Loading

`load::load_log` reads one log from its segments' bytes, `load::load_folder` every log of a folder, and `load::load_sealed` a sealed file, into `load::Log`s whose lines are numbered as their processes numbered them. The loader owns the rule for a log that ended mid-line: a segment's content ends at its first zero byte, every byte after it zero, and no line spans two segments, so a torn line is accepted only as the last of the last segment, the log's cut, and refused anywhere else. A log whose last line is `end` is finalized; any other is reported unfinalized, with the bytes of a torn line it cut.

It refuses, once, so that a replay sees only loaded types: a line of another process; a thread's line before its `thread` line, or a thread numbered out of order; an `answer` to no call of its thread awaiting one; a `take` of a stamp no `send` or `receive` line holds, unless a `gap` lost it; a call on or a release of an object no `answer` or `callback` gave, unless a `gap` came before it; a finalizing line other than `cut` and `end`, or a process line other than the first; and any line after `end`. A folder entry that is neither a segment nor one of the files a recording holds beside them (`load::OTHER_ENTRIES`) is refused too.

## Finalizing

`finalize::finalize` is applied to a log once its process has ended, with the process's exit code: it cuts the last segment to its last whole line by the loader's rule, writes `cut` with the torn line's length where one was, and appends `end` with the exit code. A log finalized before is refused, and a log that cannot be finalized is left as written, which the loader reads as unfinalized.

## Sealing

`seal::seal` merges a folder's logs into one file with one header. Lines of different processes are ordered by the pipes' edges first: a message's `send` line in its sender's log and its `receive` line in its receiver's name the same pipe and place (`PipePlace`: the child at the pipe's far end from Core, the direction, and the place), so a `receive` is written only after its `send`. Within those edges the earlier time comes first, and the process's id breaks a tie; each process's own order is kept, so the sealed file numbers each process's lines as its log did. A `receive` whose `send` is in no log is refused, unless its sender's log lost lines; a pipe line written by neither of its ends, two messages at one place, and edges that contradict the logs' own orders are refused too. `cargo xtask recording seal <folder>` writes `<folder>/recording.jsonl` and names each log that was not finalized.
