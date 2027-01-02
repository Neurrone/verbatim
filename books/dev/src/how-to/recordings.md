# Look inside a recording

A recording is one SQLite database, `recording.sqlite`: every call Verbatim made, every message between its processes, every key and every utterance, in order. [Recording and replay](../explanation/design/recording.md) explains what it holds and how it is made.

## Opening one

- `cargo xtask recording print <recording>` writes every line, by time, as JSON Lines. `cargo xtask recording open <recording>` replays it. Both first say which other files belong to it.
- `open` then lists what the recording holds for debugging, which [no replay compares](../explanation/design/recording.md#what-is-compared-and-what-is-not): sounds not played and audio dropped, the audio device running dry, keys that Windows took only some of or that the keyboard hook could not record, synthesizer hosts started and ended, children Windows would not end, requests for a recording, and each Core's exit code. Each line gives the time after the recording's first line, and those alike are one line with their count. Each log that is cut before its process's end, or is missing though its process was started, is then named with why: what is there is replayed and judged all the same.
- Any SQLite program opens it for questions. SQLite's own is installed by `winget install SQLite.SQLite`; then `sqlite3 -readonly -json recording.sqlite "<query>"` gives each row as JSON.

Every time is in microseconds since 1970, and every length of time in microseconds. A recording of another version of the format is refused by Verbatim's tools, which say its version; use those of the commit its header names.

- `cargo xtask recording batches <recording>...` lists the ten batches of UI Automation calls, over all the recordings given, that a remote program would have shortened most. A batch is what an outpost called for one input. [When a program is worth it](https://github.com/Neurrone/verbatim/blob/main/experiments/when-a-program-is-worth-it/readme.md) has the rule and its measurements.
- `cargo xtask recording focus <recording>...` lists the focus events and foreground changes that the listener told Core of, in order: how long after the recording's start each reached the listener, which kind it is, the program and the window. A UI Automation event holds its element's name and role. An event of MSAA or IAccessible2, which Windows reports alike, holds only its window and numbers for its object, so its line has neither, and its process and window class are the answers about that window nearest to it in time. Where Verbatim never asked which program a process runs, the line says so.

## Finishing one that was not sealed

A folder with a `logs` folder and no `recording.sqlite` was not sealed, as when the session ended or the disk was full. Once the cause is gone, delete `recorder.jsonl` if it is there, which says why, and run `verbatim-recorder.exe --finalize <folder>`.

## Comparing what two say

`cargo xtask recording compare <old> <new>` prints where what two recordings say differs, with what both say next to it and the times in milliseconds from each recording's start. Given two folders, it compares the recordings at the same paths below them, and one that only one side has differs. It ends with how many are alike, and fails where any differ. Where a recording lost lines, or a log of it is cut or missing, `compare` says so and never counts the pair as alike, since what was said there is not known. So a branch's recordings, made again, are compared with the main checkout's by this, in the branch's worktree:

```
cargo xtask recording compare F:/projects/verbatim/crates crates
```

It compares what Core gave speech to say, and the sounds: text, characters, pauses, pitch and language, and each sound with its loudness. A sound's file is compared by its whole hash and printed by the first 8 digits. It leaves out what differs in every run: times, the numbers of utterances and marks, and what a snapshot writes as `{run}` and `{stage}`, the token in a scenario's names and the folder of its pages. How each utterance ended, cut off or whole, is not compared. It replays nothing; `cargo xtask scenario replay` does, and ends with how many recordings were alike.

## The four views

Ask the views, not the tables, but for a scenario's steps, which only the table `marker` holds. Each begins with a comment that says what its columns hold, with an example, which `.schema lines` shows in `sqlite3`.

- **`lines`**: every line of every process. `content` is JSON, whose parts `->>` takes out by their path.
- **`calls`**: every Windows call that was answered, with its arguments, its answer and how long it took. The release of an object is one, the call `release`, with the object as its argument.
- **`unanswered`**: every Windows call with no answer, since its process or the recording ended during it, or its thread panicked in it.
- **`events`**: every event that Windows delivered to the listener or a reader, with the process id and name of the program it came from. Both are empty where no call in the recording tells them, as for a window that had closed before anything asked whose it was.

What Verbatim said between 2 and 5 seconds after the recording's start, each with the trace of what caused it, such as a key or an event:

```sql
SELECT t, content ->> '$.hand.item.Say.sequence.trace_id' AS trace, (
    SELECT group_concat(COALESCE(value ->> '$.Text', value ->> '$.Character'), '')
    FROM json_each(content, '$.hand.item.Say.sequence.items')
) AS said
FROM lines
WHERE kind = 'send' AND content -> '$.hand.item.Say' IS NOT NULL
    AND t - (SELECT MIN(t) FROM line) BETWEEN 2000000 AND 5000000;
```

Every line that names a trace, which is how a wrong utterance is followed back: the event, the messages and questions it led to with their answers, and what was said. The quotation marks keep out a longer number. The one here, in the recording of the scenario `text_box_keys`, is the focus event that had the text box said. A Windows call names no trace, so look for those made on the way in `calls`, by the process and the time of the lines around them:

```sql
SELECT t, process, n, kind, content
FROM lines
WHERE instr(content, '"listener-1.2:44"') > 0;
```

When each step of a scenario began and ended, as `t`, to give either query above a step's time. The last row, with no name, is the end of the last step; a scenario that ends with Verbatim's exit has no such row, and its last step no end:

```sql
SELECT json ->> '$.did.step.name' AS step, json ->> '$.did.step.act' AS act,
    t AS began, LEAD(t) OVER (ORDER BY place) AS ended
FROM marker
ORDER BY place;
```

A failed replay names a line by its log and its number, which are `process` and `n` in `lines`.

Which programs the events came from, most first, which `cargo xtask e2e <scenario> --keep-recording` prints of each recording it keeps. Many from a program that the scenario is not about say that something else on the desktop was busy during the run:

```sql
SELECT program, COUNT(*) AS events
FROM events
GROUP BY program
ORDER BY events DESC, program;
```

The slowest calls:

```sql
SELECT took / 1000.0 AS milliseconds, process, thread, call, arguments, answer
FROM calls
ORDER BY took DESC
LIMIT 20;
```

The calls with no answer, the latest first, as after a hang or a crash:

```sql
SELECT process, thread, t, call, arguments
FROM unanswered
ORDER BY t DESC;
```
