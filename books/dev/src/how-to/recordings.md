# Look inside a recording

A recording is one SQLite database, `recording.sqlite`: every call Verbatim made, every message between its processes, every key and every utterance, in order. [Recording and replay](../explanation/design/recording.md) explains what it holds and how it is made.

## Opening one

- `cargo xtask recording print <recording>` writes every line, by time, as JSON Lines. `cargo xtask recording open <recording>` replays it. Both first say which other files belong to it.
- Any SQLite program opens it for questions. SQLite's own is installed by `winget install SQLite.SQLite`; then `sqlite3 -readonly -json recording.sqlite "<query>"` gives each row as JSON.

Every time is in microseconds since 1970, and every length of time in microseconds. A recording of another version of the format is refused by Verbatim's tools, which say its version; use those of the commit its header names.

- `cargo xtask recording batches <recording>...` lists the ten batches of UI Automation calls, over all the recordings given, that a remote program would have shortened most. A batch is what an outpost called for one input. [When a program is worth it](https://github.com/Neurrone/verbatim/blob/main/experiments/when-a-program-is-worth-it/readme.md) has the rule and its measurements.

## The three views

Ask the views, not the tables. Each begins with a comment that says what its columns hold, with an example, which `.schema lines` shows in `sqlite3`.

- **`lines`**: every line of every process. `content` is JSON, whose parts `->>` takes out by their path.
- **`calls`**: every Windows call that was answered, with its arguments, its answer and how long it took.
- **`unanswered`**: every Windows call with no answer, since its process or the recording ended during it.

What Verbatim said between 2 and 5 seconds after the recording's start:

```sql
SELECT t, (
    SELECT group_concat(value ->> '$.Text', '')
    FROM json_each(content, '$.hand.item.Say.sequence.items')
) AS said
FROM lines
WHERE kind = 'send' AND content -> '$.hand.item.Say' IS NOT NULL
    AND t - (SELECT MIN(t) FROM line) BETWEEN 2000000 AND 5000000;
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
