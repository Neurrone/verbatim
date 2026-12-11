# verbatim-recording-db

The sealed run recording: the SQLite database `recording.sqlite` that sealing writes from a folder's finalized logs, and the reader that reads it back. Its design is section 6.5 of [the recording's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/recording.md). It is platform-neutral, of original code, and depends on `rusqlite` with SQLite compiled in (`bundled`). Only the recording process (`verbatim-recorder`) and the tools that read a sealed recording link it: the scenario replay, the end-to-end harness and its `print` binary. Core, the readers and the guardian never open a database, so they do not carry SQLite.

## Public API

- `seal_folder(folder)`: seals a folder whose logs are all finalized, and gives the database's path.
- `load(path)`: reads a database back into the same `verbatim_recording::load::Folder` the live loader gives.
- `video_of(folder)`: the one reader of a folder's video lines, from the database once the folder is sealed, from `video.jsonl` while it is not.
- `print_lines(path, out)`: writes the view `lines` as JSON Lines. `cargo xtask recording print <path>` runs it through the crate's binary.
- `DATABASE` and `DATABASE_PART`: the file's name, and the name it is written under until it is whole.

## Sealing

`seal_folder` loads the folder, merges its logs by `verbatim_recording::seal::seal`, the order of section 3.12, and refuses a folder with a log not finalized. It also refuses a folder holding `markers.jsonl`: no runner writes markers yet, so the database has no table for them, and the folder is kept rather than lose them. It deletes a `recording.sqlite.part` a crashed seal left, then writes the database under that name in one transaction, with no journal (`journal_mode = OFF`, `synchronous = OFF`), closes the connection, since Windows renames no open file, and renames it. Only then does it delete the logs' segments, `video.jsonl` and the `blobs` folder, whose contents the database now holds, so the sealed folder keeps `recording.sqlite`, `video.mp4` and `recorder.jsonl`. A run that finds the database already written deletes those files if they are left. A seal that fails keeps every file but the part file, which the next seal deletes.

## The tables

The database is normalized: a value that repeats is stored once, in a table of distinct values, and each row that uses one names it. The writer finds each distinct value through its own map while it writes, so the distinct tables carry no unique index, which would store each value twice.

- `header`: the header line, with the video's start.
- `log`: each log's id and name.
- `kind`: each distinct kind name, of a line or of a call, such as `typed` or `uia focused`.
- `shape`: each distinct call, its kind and its arguments as a JSON array.
- `answer`: each distinct answer.
- `body`: each distinct payload: a hand-off's item, a `pass` line's inputs, any other line's content.
- `line`: every line of every log: its log, its number, its thread (null for the finalizing's lines), its time, its kind, its body, its inputs for a `pass` line, and its `place` in the merged order. A call's body is its `call` row's shape; an answer whose call is in the same log is held by that call's row, and its own row has no body.
- `call`: every call made, by its log and line, with its shape and, once answered, its answer's line number and answer.
- `video` and `video_cut`: the video's whole lines, and the length of a torn last line.
- `blob`: each stored content, its hash and its bytes.

The view `lines` joins them back into whole lines in the merged order. Its indexes are those its and the reader's queries need: `line` by log and number and by place, and `call` by log and number and by its answer's number.

## Reading

`load` rebuilds each line's live text from its row, parses it with the line types, and checks each log by the loader's own rules (`load_sealed_log`), its blobs from the `blob` table; a line's stored number that is not the number the loader gives fails the load, as does any row that does not parse, naming the table and row. The replay therefore replays from the same `Folder` it would from the logs.
