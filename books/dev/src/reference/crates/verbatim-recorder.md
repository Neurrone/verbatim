# verbatim-recorder

The recording process, `verbatim-recorder.exe`
([the recording's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/recording.md),
sections 7.3 and 7.5). The guardian starts it, only when a run records,
outside every job of its own, so that it outlives the guardian, and hands
it three inherited handles: the guardian's process, the `ready` event it
sets once it holds the folder, and `video_running`, which it sets while
its video runs. It is a Windows-specific crate and depends on
`verbatim-process`, `verbatim-recording`, `verbatim-win32`, `serde_json`
and `tracing`. Its code is safe but for taking the inherited handles at
the start of `main`.

## The modules

- `main`: makes a panic on any thread end the process, starts the run's
  clock, parses its command line (`verbatim_process::recording::link`,
  `RecorderCommand`), starts its log, runs the command, and writes what
  the log has queued.
- `record`: the run under a guardian. It takes the folder's token,
  `recorder.jsonl.part`, opened with no sharing
  (`verbatim_win32::token`); at `video` starts the frame thread and waits
  up to 30 s for its first frame; sets `ready`; waits for the guardian's
  end; then, in one path for every end, stops the video, finalizes the
  logs within 5 s of the processes' ends, seals the folder, joins the
  video, and writes its account into the token and renames it
  `recorder.jsonl` through the handle held since the start. Its bound,
  from the guardian's end, is 250 s at `video` and 105 s at `detailed`;
  a join that would start past it is not started.
- `finish`: each log read on its own, so that one that cannot be read is
  named in the account as refused and leaves the others to be finalized,
  and one that holds nothing is deleted; each log's process parsed from
  its `process` line as ended, running or unknown, by an open of its id
  and its creation time; the running waited for until the deadline, and
  sealing skipped once the bound has passed; each ended log finalized
  (`verbatim_recording::finalize`) with its exit code, the guardian's
  from its handle and every other from the `exit` lines of the guardian's
  log and of Core's, which writes its readers' (an `exit` line whose code
  or creation time was unread, `line::Got::Failed`, leaves its end
  unknown); and
  the folder sealed (`verbatim_recording::seal::seal_folder`) once every
  log is. `--finalize <folder>` takes the token, refuses a folder that is
  done or still written, and finishes it without waiting.
- `video`: the frame thread. It duplicates the screen
  (`verbatim_win32::duplication`), takes the first frame with a present
  time as the video start, placed on the run's clock
  (`verbatim_process::clock::placed`), starts ffmpeg with the harness's
  encoder arguments, writes one frame a slot at 15 a second on
  a high-resolution waitable timer (`verbatim_win32::timer`), the newest
  presented or the last again, and writes `video.jsonl`: `video_start`,
  each slot written more than an interval late, and `video_end`. It sets
  `video_running` once the first frame is in ffmpeg and resets it first
  whenever the video stops. Stopping closes ffmpeg's input and waits 15 s
  for its exit, then ends it with 10 s more. Each slot is due at its
  number's time from the start, so a late frame delays no later one.
- `join`: reads each `speech-core-<pid>-<generation>.wav`'s start from
  its `vbst` chunk, skipping a file whose header is not valid or that
  holds no audio, and runs ffmpeg once within 120 s: each sound delayed by
  its start less the video start, mixed without scaling, AAC at 128 kb/s,
  the video copied, into `video.mp4.part`, renamed `video.mp4`; the
  capture and the sound files are then deleted. Its arguments are a
  function of the sounds alone (`join_arguments`).
- `ffmpeg`: ffmpeg as both the encoder and the join run it, started in a
  kill-on-close job of its own (`verbatim_process::KillOnClose`) with its
  standard error in its log, and waited for within a bound, then ended.

`recorder.jsonl` is one `verbatim_recording::account::Account`, which
the end-to-end harness reads through the same type
(`crates/verbatim-e2e/src/run_recording.rs`).
