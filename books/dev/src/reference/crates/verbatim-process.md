# verbatim-process

Contained child processes (`books/dev/src/explanation/architecture.md`, "The processes and what each owns"): what Core launches
outposts, the focus listener, and synthesizer hosts (decision D18) with,
so every kind of child is launched and contained the same way. It also
reads the calling process's
session, which Verbatim and the test agent check at startup. And it holds
what every end of Core's children shares: the message layer over the
transport, the launch arguments, the processes held open by handle, a
child's start and end, and the alarm a thread waits on. It is a
Windows-specific crate and depends on `verbatim-model`, `serde`,
`serde_json`, `simdutf8`, `tracing`, `tracing-subscriber` and the Windows
bindings.

Public API:

- `ChildSpec` — what to launch: `exe`, the executable; `arguments`, a
  closure given the raw values of the child's two inherited pipe handles
  (the one it reads commands from, then the one it writes messages to)
  that returns the rest of the command line; `log_stem`, which names the
  child's log file `<log_stem>.log`; and `memory_cap`, an optional
  per-process memory limit.
- `launch_with_ends(spec, ends)` — launches the child over pipes the
  caller made, typically with `overlapped::pipe`: `ChildEnds` holds the
  child's two ends (`commands`, the one it reads, and `messages`, the one
  it writes), which the child inherits and which are closed in Core once
  it has, whether or not the spawn succeeded; the caller keeps its own
  ends, overlapped or synchronous as it made them, with the buffers it
  gave them. Returns the `Contained`, or the error of whichever step
  failed (creating the job or spawning). It is the only way this crate
  launches a child. The supervisor launches outposts and the listener
  with it, over `overlapped::pipe`s whose child ends are overlapped too;
  `verbatim-synth-hosted` launches the synthesizer host with it over
  `overlapped::pipe`s.
- `launch_kept(spec, ends)` — launches as `launch_with_ends` does, but in a
  job that does not kill on close, and returns a `Kept`: the `job`, the
  `process` handle and the `pid`, whose drop lets the child run.
  `terminate(code)` ends everything in the job with `code` without
  waiting. Core's shell reads a child's exit code through its recorded
  process calls, not on the `Kept`.
  Core's shell launches the rewrite's readers with it
  ([verbatim-core-shell](verbatim-core-shell.md)), ending a child by
  closing its pipe or by `terminate`.
- `Contained` — the launched child: `job`, the kill-on-close job handle,
  whose closing kills the process; `process`, the process handle (closing
  it only releases the reference); and `pid`, for logs. Dropping a
  `Contained` ends the child. In a build instrumented for coverage the
  job does not kill on close and dropping a `Contained` terminates the
  job instead, with exit code 0 as closing a kill-on-close job gives, so a child left running when Verbatim exits ends when its
  pipes close and writes its coverage profile
  (`books/dev/src/how-to/coverage.md`). `end_when_pipes_close()` lets a child go
  that exits by itself once its command pipe closes: in a build
  instrumented for coverage nothing kills it, so it exits once the
  caller's pipe ends are closed and writes its profile, and in every
  other build it is a drop. `has_exited()` says whether the process is
  known to have exited, once the system has finished ending it, and
  `exit()` reads its `ExitRead`, both by the one rule for "ended" over its
  `QueryHandle` (`verbatim-win32`'s `process::exit`); `wait(timeout)` waits
  up to `timeout` for it to and says whether it exited or the time ran
  out (`Waited`), or returns the error when the wait itself fails, and
  `wait_for_exit(timeout)` says only whether it exited; `exit_code()` reads its exit code once
  it has; and `kill(&MayBlock)` ends everything in its job with
  `KILLED_EXIT_CODE` and returns once the child has ended, however long
  that takes, so it is made only on a thread where blocking is allowed
  (`verbatim_win32::threads::MayBlock`); a kill made
  on purpose, the supervisor's fallback when a child does not shut down in
  time, says so in the exit code, apart from a clean exit (0) or a crash
  (an exception code).
- `launch_log_dir(exe_dir)` — this Verbatim launch's child log directory,
  `logs\<Verbatim's pid>` next to the executables.
- `make_launch_logs(exe_dir)` — makes that directory and prunes the older
  launches (see Logs below), answering the directory or the error of one
  that could not be made; the guardian calls it once at its start.
  `prepare_launch_logs(exe_dir)` does the same best effort, with a
  warning, for verbatim.exe.
- `inherited_pipe_handles(pipe_in, pipe_out)` — the child side: turns
  the two handle values its command line carried into the `OwnedHandle`s
  it reads commands from and writes messages to, whether its ends are
  synchronous or overlapped (`launch_with_ends` over `overlapped::pipe`).
  It checks that the two values differ and that each names an open pipe
  handle, answering an error otherwise, so a malformed command line fails
  the start. It is still `unsafe` because each value must be an inherited
  pipe handle the process owns and nothing else uses, which no check can
  prove. It makes both handles non-inheritable, as they arrive
  inheritable, so no process the child creates, or a library inside it
  creates, can hold Core's pipes open after the child exits. The outpost,
  the focus listener and the synthesizer host use it.
- `take_inherited_pipes(pipes)` — the same take, safe, for the rewrite's
  readers: `pipes` is an `InheritedPipes`, which only the parse of a
  reader's line makes (`arguments::rewrite`) and which is neither `Clone`
  nor `Copy`, so the take consumes the one value naming the handles and
  no second owner can be made through it.
- `recording` — a run recording's arguments and its writers' start
  (`docs/design/recording.md`, sections 3.10 and 8.2). `args`: the
  guardian's `--record <detailed|video>` and absolute `--record-folder`
  (`Record`), the folder's check (`check_folder`, which refuses a folder
  that is not empty), Core's `--recording`, `--recording-folder` and
  `--recording-generation` (`CoreRecording`, with what was recorded,
  `Recorded`: `detailed`, `video`, `video-failed` or `recorder-failed`)
  and a reader's, with its peer generation (`ChildRecording`).
  `segments`: `Segments`, the recorder's sink over a process's log
  segments, with the segment thread `verbatim-segments` that makes the
  next segment at half use and retires a full one. `start`: a process's
  recorder made and installed, its first segment created new, its header
  and `process` line written, or a warning and no recording. `store`:
  `BlobFolder`, the recorder's blob store in the recording's `blobs`
  folder (`docs/design/recording.md`, section 6.6), which writes each
  content once under a part file's name and renames it to its hash
  without replacing, on the calling thread with no lock. `link`: the
  guardian's end of the recording process, its three inherited handles
  (the guardian's process, `ready`, `video_running`) and that process's
  command line, `RecorderCommand`.
- `KillOnClose` — a job that ends every process in it once its handle
  closes, for the recording process's ffmpeg.
- `clock` — the clock every
  process of a run stamps the times it compares across processes with:
  `now_us()`, the performance counter in microseconds plus one offset to
  the Unix epoch. `offset()` is the offset the launching process handed on
  in `VERBATIM_CLOCK_OFFSET_US`, or, in the first process, the system's
  clock less the counter, taken once; `hand_on()`, called first thing in
  verbatim.exe's `main`, puts it in the environment every child inherits,
  and `start()`, called first thing in each child's `main`, fails the
  child's start with an `OffsetError` when the variable is set but is not
  a count of microseconds, rather than let it stamp times on a clock of
  its own. `at_us(instant)` places an `Instant` on the run's clock, and
  refuses one later than now or before the clock's first value
  (`Unplaced`).
  The counter is monotonic and the same in every process, so a key's
  press, an outpost's read and Core's receipt compare on one clock however
  the system's clock is set meanwhile. `Clock` and `ObservationClock`
  are the clocks a test may replace: `Instant::now`, and the shared
  clock's `now_us`, as `Arc`'d closures.
- `overlapped` —
  `pipe(flow, buffer, other)` makes a pipe with no name, as the standard
  library makes its child pipes (`NtCreateNamedPipeFile` on the named
  pipe file system's root with an empty name, the other end opened
  relative to the first with `NtOpenFile`): Verbatim's end overlapped,
  the other end overlapped or synchronous as `End` says, neither
  inheritable. `Port` is an I/O completion port: `associate(handle,
  key)` joins a handle and skips the port for operations that complete at
  once, `post(key)` wakes the waiting thread, and `wait` takes
  completions into `Completions`. `PipeIo` is one operation slot with
  nothing in flight, whose `OVERLAPPED` and buffer stay put. Starting an
  operation consumes it: a read (`read`, of its read size, or
  `read_up_to` a size given) or a write (`write`, or `write_with`, which
  puts the bytes in the slot's buffer and, when it puts none, writes
  nothing and is done at once; when `put` fails it gives the slot back
  with the error) answers `Started`: `Done` with the slot and the bytes
  moved, `Failed` with the slot and the error, or `Pending` with an
  `InFlight<F, W>`, the operation in flight on file `F` moving bytes the
  way `W` says (`Reads` or `Writes`, or `Connects` for a named pipe's
  server end waiting for a client, `connect`, which a client already
  connected answers `Done` at once). An `InFlight` holds only the
  slot's address: it has no buffer to read (`data` is the slot's) and
  starts nothing, so a second operation or a look at the buffer in
  flight does not compile, and dropped it leaks the slot's memory rather
  than free it under the kernel. It ends only by its own end, which gives
  the slot back with the bytes moved or the error: `complete(file,
  completion)` on a `PortFile`, whose operations that wait finish through
  its port, which gives the operation back when the completion is not
  its own (`owns`); and on an `EventFile` (`EventFile::new(handle)`),
  whose operations set its event as they finish, for a thread that waits
  on events rather than on a port, `poll`, which asks with a zero wait
  and gives the operation back while it runs, and `wait`. Only a read or
  a connect is ever cancelled (`InFlight<F, Reads>::cancel` and
  `InFlight<F, Connects>::cancel`, which ask it to end without waiting);
  a write has no cancel. `PortFile::duplicate` gives a second handle to
  the same file under the same key, so that a connection's read and its
  writes, each in its own slot, are in flight at once, their completions
  reaching the same port, and either handle may cancel the other's
  operation. The buffer is reused from one
  operation to the next; once a write is done, a buffer larger than
  `WRITE_KEPT_BYTES` (64 KiB) is given back down to it, so a large
  message, such as a terminal's whole document, is not held until the
  next. `transport` and `link` use it, each owner keeping its slot in a
  state enum of its own (idle, in flight, and its end).
- `event` —
  `Event`, an unnamed manual-reset event (`new`, `set`, `reset`,
  `is_set`); `set_named(name)`, which sets an existing named event, as
  Core sets the end-to-end harness's ready event; and
  `wait_any(events, timeout)`, which waits until any of
  up to 64 events is set and returns the lowest one's index, or `None`
  when the time runs out, its timeout rounded up to whole milliseconds as
  every wait in the crate rounds it, so a wait never ends before its
  deadline and a caller looping to one never spins: what the synth thread waits on for its host's
  next frame and its utterance's cancel together, and a synthesizer host
  for its write to Core and Core's next command.
- `link` —
  the rewrite's transport between Core and its readers
  (`docs/design/rewrite/design.md`, "Messages"), beside the old message
  layer, which today's product still uses. `RootPort<T>` is one thread's
  completion port with an inbox: `inbox()` gives an `Inbox<T>`, cloned
  for every thread that posts, whose `send(item)` puts the item on a
  channel and then posts a packet with the inbox's key and no pointer;
  `wait(timeout)` answers `Woke::Io(completion)`, one at a time,
  `Woke::Inbox(items)`, everything the channel holds, or `Woke::Due`. A
  wake whose drain finds nothing, its item taken by an earlier drain, is
  not returned. `associate(handle)` joins a file under a key never used
  twice. `ring(capacity)` makes a ring under another such key, for one
  thread that may not block, the keyboard hook's: its `RingPoster`, not
  `Clone`, puts each item in a bounded single-writer ring whose push is
  wait-free (the `rtrb` crate's) and then posts a wake with the ring's key
  and no pointer, giving the item back as `RingRefused::Full` while the
  ring is full or `Gone` once its taker has gone; a refused wake leaves
  the item for the next push's wake, since every drain takes all, and is
  given to the sender as `RingSent::Unwoken` to report, since the
  sender may not log. The
  port's thread's `RingTaker` says which completion is its wake (`woke`)
  and drains the ring (`take`). `PipeWriter` is a writing end owned by one thread, one value for
  its lifecycle (`Idle`, `InFlight` with its queue, `Closing` with its
  queue, `Closed`, `Failed`): it writes every frame it is sent, whole and
  in order, one write in flight, with no merge, rank or drop; `close`
  with a write in flight writes the queue first, and a failed write
  drops the handle and refuses later sends; `queued` counts the frames
  behind its write in flight, which the control plane reads to drop a
  subscriber that reads nothing. `encode` and `decode` frame a
  message as a JSON body with no raw section. `ReadSet` is Core's I/O
  thread's set of message pipes, by peer generation: a
  `ReadControl::Open` reads a pipe with a `PortReader` and the pipe's own
  `Decode`, the function that decodes a frame as its peer's pair's
  message, so that each frame is decoded once, where it is read, and
  handed to Core's inbox as an `Arrived` (`Message`, `Undecoded`) in the
  order read and the pipe's end as `Ended` after its last frame; a
  `ReadControl::Close` cancels the read in flight (`PortReader::cancel`,
  the one operation ever cancelled), keeps the reader until its
  completion (`PortReader::settle`) and hands on nothing more. While
  Core records, `ReadControl::Open` carries the pipe's `Places`, and each
  frame read, decodable or not, is written as a `receive` line at its
  place through the recorder `ReadSet::new` was given; an `Arrived`
  message is `Stamped` by that line.
  `RootPort::sleep_timer()` gives a `SleepTimer`, the high-resolution
  timer behind Core's `cx.sleep`, and `wait_for_sleep` waits for it:
  Windows gives such a timer no completion routine, so a thread-pool wait
  on the timer posts the port's wake under the timer's key. The wait's
  callback is handed a raw pointer to the timer's boxed `SleepWakes` (the
  port and the key) as its context, the one pointer the crate hands
  Windows for a callback: the box never moves while the wait is open, and
  the timer's drop disarms the wait, waits out any running callback
  (`WaitForThreadpoolWaitCallbacks`) and closes it before the box is
  freed, so no callback reads a freed context.
- `port_queue` —
  how verbatim.exe's reducer takes its inputs: `port_queue()` gives a
  `Poster<T>`, cloned for every thread that posts, and a `PortQueue<T>`,
  the one taker, on a completion port of their own. `Poster::send(item)`
  posts the item as one packet, its box's address carried as the
  packet's `OVERLAPPED` pointer, with one `PostQueuedCompletionStatus`
  that never waits, and gives the item back when the taker has gone or
  the port refuses the packet; `Poster::is_open()` tells the two apart,
  true while the taker is there, so a refused item may be sent again.
  `PortQueue::recv`, `recv_timeout` and `try_recv` (a zero-timeout
  dequeue) take the items in the order the port received them, which is
  first in, first out across every poster, up to 64 per wait; `recv`
  answers `None` once every poster has gone and every item is taken,
  and `recv_timeout` answers a `Received`: `Item`, `TimedOut` while
  posters remain, or `Closed` at that end, so a caller with a deadline of
  its own never takes a wait that ran out for the queue's end.
  Items still on the port when everything is dropped are
  dropped with it.
- `scheduling` (the policy is under "Why the transport is built this way") —
  `prioritize_current_thread(priority)` runs the calling thread at a
  `ThreadPriority` (`BelowNormal`, `Normal`, `AboveNormal`, `Highest`,
  `TimeCritical`), `BelowNormal` for the guardian's dump threads;
  `prioritize_role(role, priority)` does the same and logs a refusal as
  a warning, the thread carrying on as it was. The threads that only move
  messages run at `Highest`: the keyboard hook, verbatim.exe's relay
  thread, the listener's and each
  outpost's I/O thread (and, for an outpost made in a test's process, its
  sender's finishing thread), and the `WinEvent` threads. Each caller
  names its level once per role in a constant of its own. Every other thread keeps
  normal priority: raising the threads that compute made typed echoes
  slower when measured.
  Power throttling is left to Windows, since the same measurement found
  no gain from opting out that would pay for the energy. Timer resolution
  is not raised.
- `transport` — the frames and senders of the pipes between verbatim.exe
  and its outposts, listener and synthesizer hosts. A frame is `Content-Length: ` and the body's length in ten digits;
  for a frame with a raw section, a line break and `Raw-Length: ` with
  the raw section's length in ten digits; a blank line; then the body, a
  JSON message, and after it the raw section, bytes whose places the
  message gives (a terminal's text and colours, a synthesizer host's
  samples). A frame without a raw section has no `Raw-Length` line. The
  body and raw section together take at most `MAX_FRAME_BYTES` (32 MB);
  the fixed width lets a frame be encoded in place. A reader hands a
  frame out as its `Parts`, `body` and `raw` (`None` when the header names
  no raw section, which differs from an empty one); `without_raw()` gives
  the body of a frame whose message may not have one and refuses one
  that does. `put_frame(buffer, put_body)` appends a frame without a raw
  section to a buffer, so several can go in one write, and
  `put_frame_with_raw(buffer, put_body, put_raw)` one with, the raw
  section appended right after the body in the same buffer, so the
  frame is still one write. `read_frame(reader)` reads one whole from a
  `BufRead` as an `OwnedFrame`, whose `parts()` give its body and raw
  section: the header, then the rest at once, returning `None` at the end
  of the stream between frames and an error for one cut short, a header
  that is not one, or lengths over the limit (refused before any body is
  read). `EVENT_PIPE_BUFFER` is the event pipes' 64 KiB.
  `BlockingReader::new(pipe)` is a `Read` over an overlapped end for a
  thread that blocks on each read, as the tests' harnesses and stand-in
  children do; a closed writer reads as the end of the stream.
  `read_within(buffer, timeout)` reads as `read` does but waits at most
  `timeout`, then cancels the read (a read may be cancelled; a write
  never is) and answers `None`; `available()` says how many bytes wait
  unread (`PeekNamedPipe`), which a test that has the writer's word that
  everything is written checks to know nothing more was said.
  `BlockingWriter::new(pipe)` is the matching `Write`, for a child that
  writes one message at a time and has no port, such as the supervisor
  tests' stand-in children.
  `EventReader::new(pipe, read_size)` reads an overlapped end associated
  with no port, for a thread that waits on its `event()` with other
  events: `take(frame)` hands `frame` the parts of every whole frame read
  so far, reading first, never waiting, and returns `Taken::Frames`, with
  no read in flight, so a reader that handles each frame before taking
  more reads no faster than it handles; `Taken::Waiting`, a read in
  flight whose finish sets the event; or `Taken::Ended`, as for
  `PortReader` below. It asks for `read_size` bytes while a frame's
  length is unknown and for the whole rest of a frame once it is.
  `EventWriter::new(pipe)` writes one write at a time: `start(put)`
  writes the frames `put` appends with one `WriteFile`, answering
  whether it completed at once; `poll()` and `finish()` ask, or wait,
  for one in flight, and `write(put)` does both. A write once started is
  never cancelled, and a write that fails fails the writer, which writes
  nothing more. These carry the synthesizer host's pipes, in both
  processes.
  `PortReader::new(file)` reads an end associated with a `Port`, for the
  thread serving the port: `take(completion, port, frame)`, given its
  read's completion or a wake posted with its key, hands `frame` the parts
  of each whole frame in order, and reads on while reads complete at
  once, until one waits (`Reading::Waiting`), sixteen have been made
  (`Reading::Yielded`, its key posted so it goes on after whatever else
  waits on the port), or the reading ends (`Reading::Ended`, `Ok` for the
  writer closing between frames, an error for a pipe that failed, ended
  inside a frame or brought something that is not one, or a frame
  `frame` refused); once its reading has ended, a reader reads no more,
  and a later `take` answers `Reading::Ended` with an error. A read asks for 64 KiB while the next frame's length
  is unknown and for the whole rest of a frame once it is, so a large
  frame is read in one read into a buffer of its size; that buffer is
  given back once the frame is handed out. Every frame's parts are lent
  for the call, and `Parts::into_owned()` copies them into an
  `OwnedFrame` for a caller that keeps the frame. `Sender` writes an
  overlapped end: `send(item)` puts the item in the `Backlog`, a caller's
  policy (`push`, `pop`, `is_empty`, and `encode`, which appends an
  item's frame just before it is written, whichever thread writes it, so
  a stamp taken then is the write's and frames are encoded in the order
  they are written; an item that appends nothing is a marker, reached
  only once every write before it has completed), and writes what waits
  at once when no write is in flight, on the sending thread, so in the
  common case no other thread wakes. Every item passes through the
  backlog, so its policy sees every item in order. `with_backlog(inspect)` runs `inspect` on the
  backlog under the sender's lock. A write that pended is finished by the
  thread serving the sender's port, which writes what waited, in order:
  `Sender::on_port(pipe, backlog, port, key)` shares a port, whose thread
  hands each completion carrying `key` to `complete(completion)`, and
  `is_finished()` says when no completion of the sender's will come again
  (verbatim.exe's relay serves every child's sender this way);
  `Sender::start(pipe, backlog, name, started)` gives the sender a port
  and a finishing thread of its own, named `name`, which first runs
  `started`, wakes only when a write that pended completes, and ends once
  the sender has finished; it is returned with the sender, so joining it
  waits for every write. `close()` takes nothing
  more, writes what waits, then drops the pipe so the reader sees its
  end. A failed write closes the sender (`SendError::Closed`); a backlog's
  refusal is `SendError::Refused`. A started frame is always finished:
  nothing cancels a write.
  `ChildIo` is a child's side of its two pipes. `ChildIo::new(commands, messages, backlog)` takes the child's two
  inherited overlapped ends and gives the I/O side and the `Sender` every
  thread of the child writes its messages through. `serve(sender,
  command)`, on the child's I/O thread, waits only on the port, hands
  `command` the parts of each command frame in order, and finishes the
  sender's writes that pend, until `command` answers `Serving::Stop`
  (`Served::Stopped`) or verbatim.exe closes the command pipe
  (`Served::CommandsEnded`). `finish(sender)`, once the sender is closed,
  serves the port until every write in flight has completed and the pipe
  is closed, so a child never exits with a write in flight, which its
  exit would cancel, cutting the frame.
- `message` — the message layer of the private protocol between Core and
  its children. The messages themselves, one enum per direction and role,
  their kinds, their merging and the types they carry, are
  `verbatim_model_old::protocol`'s
  ([verbatim-model-old](verbatim-model-old.md), "The wire protocol"); this module re-exports none of them. It holds the
  framing below and `peek`, which reads a frame's kind from its first
  bytes (`message_kind`) as a `Peeked`, the variants the supervisor's
  relay handles itself by name, so its frame handlers match it
  exhaustively and a test pins every variant's name.

  Each message is stamped as its write begins, by whichever thread writes
  it: `written_at_us` on an outpost's or the listener's `Pong`, and
  verbatim.exe's `sent_at_us` on a ping it writes.

  Framing. Each message is one frame of `transport`, a `Content-Length`
  header and compact JSON, through `write_message` and `read_message`,
  for any type that implements `Message` (`put_frame` and `from_parts`):
  the four direction enums, the outpost's with the raw section below.
  `write_message` writes the whole frame in one `WriteFile`,
  `encode_message` gives the bytes, `put_message` appends them to a
  sender's buffer, and `decode_message` parses a frame's `Parts`. An
  answer that carries large texts or colour runs has a raw section (the
  private `message::raw` module): a batch's answer when a step
  answered a trimmed `ReadRange`, a `Visible`, a `FindText` or a
  `ReadColours`. Each text is
  UTF-8 there and a range in the JSON, and colour runs are 16-byte
  records of four little-endian `u32`s (column, length, foreground,
  background), the JSON giving their range and each row's run count. The module converts while encoding, borrowing from the message,
  and back while decoding, validating text with `simdutf8`; the model's
  types know nothing of it. A range outside the section, invalid UTF-8,
  records that do not fill their range, a section longer or shorter than
  its ranges, or a section on any other message is a protocol error. For
  example, a batch of one search with one match whose text is `abc` has
  a header with `Raw-Length: 0000000003`, a body whose outcome is
  `{"Result":{"Steps":[{"FindText":[{"to_end":3,"text":[0,3]}]}]}}`,
  and then the bytes `abc`. `message_kind(body)` reads a frame's variant
  name from its first bytes without parsing the rest; the relay reads it
  on every outpost frame.
- `arguments` — the launch arguments the supervisor gives its children,
  defined once for the end that builds them and the end that parses them,
  each with its command line (`command_line(Pipes)`) and its parse
  (`parse(args)`, the arguments after the program's name), tested by a
  round trip. `OutpostArguments` is an outpost's: `--pipe-in`,
  `--pipe-out`, its `OutpostTarget` (`--target-pid <pid>`, or `--spare
  <launch>` for a spare), and `--classic-uia` when `OutpostOptions`'
  `remote_operations` is off. `ListenerArguments` is the focus listener's,
  `--listener` first (`LISTENER_ARG`), then the pipes, its generation
  (`--generation`, required: the launch's id, which Core's views and
  requests name), and the ignored
  pids (`--ignore-pids`, `IGNORE_PIDS_ARG`).
  Each executable's `main` parses its own and refuses the other's: an
  outpost refuses `--listener`, and the listener refuses an outpost's
  options. `rewrite` holds the rewrite's readers' lines, which Core's shell
  writes: `ListenerLine`, `--pipe-in`, `--pipe-out` and `--ignore-pids`
  when any process is ignored, and `OutpostLine`, the pipes and
  `--classic-uia` when remote operations are off; each executable has one
  role and an outpost starts with no program, so neither line names a
  role, a program or a generation, and each refuses any other argument
  but a run recording's (`recording::args::ChildRecording`). `quote`
  quotes one argument by Windows' rules, a closing backslash doubled,
  for every command line the rewrite writes.
- `held_slot` — `HeldSlot`, the one rule for when a child's writer
  writes the latest list of what Core holds (an outpost's held nodes,
  the listener's held view): a list left replaces one not yet written and
  goes after the frame of the next command written once the commands
  queued before it are written, never with the shutdown message; one
  written at once supersedes it. The supervisor's writer and the tests'
  stand-ins for the listener keep the same slot.
- `instance` — whether a Verbatim runs in this session, by the mutex it
  holds.
- `held` — processes held open by handle, so a pid names one process and
  no other while held. `Target::open(pid)` holds a target application,
  opened to be waited on as the one rule for "ended" needs (`NotHeld`
  when it has exited or cannot be opened so), with `exit` (an `ExitRead`
  by that rule, a wait of zero and the code only once it is signalled:
  `Exited` with its code, `Running`, `Unread` when it exited but its code
  could not be read, or `WaitFailed` when the wait failed),
  `known_exited` (a failed wait is not known to have exited) and
  `image_stem` (`stem_of` reads any process handle's lower-cased
  executable stem). `IgnoredProcesses` (`IGNORE_PIDS_ENV`,
  `VERBATIM_IGNORE_PIDS`; `from_env`, `hold`, `contains`, `list`,
  `parse_pids`) are the processes Verbatim ignores, named by the
  end-to-end harness: its own Windows Terminal. Each is held open; the
  supervisor starts no outpost for one and routes none of its facts, and
  the listener, given `--ignore-pids`, drops them before queuing.
- `run` — what Windows says of a process by its id, by the readers' one
  rule for "ended" (`verbatim_reader_rules_rewrite::answers::windows`) over
  `verbatim_win32::process::Live`'s calls, unrecorded: `read_process(pid)`,
  whether a process runs, with its creation time and executable, refuses
  this one, has ended, or `Failed` with the error of a call that says
  nothing of whether it runs; `run_state(run)`, which opens the process
  once and reads, on that one handle, its creation time and a wait of zero
  (an exited process opens with its creation time while any handle to it
  is held), giving the opened `QueryHandle` while it runs, which the
  readers wait on through `Exiting::from`; `open(pid)`, the opening
  `run_state` makes, with its failure read; and `exit(process)`, the same
  rule for a process held open (`Exit`: a wait of zero, and the exit code
  only once it is signalled), which `Contained`, `Kept`, `Target` and the
  guardian's `ProcessHandle` read.
- `log` — the rewrite's one logging setup, in the guardian, Core, the
  readers and the synthesizer host (`docs/design/logging-latency.md`,
  section 3). `start(handed, chosen)` installs the subscriber and starts
  the writer thread `verbatim-log`, after every change to the
  environment; `Chosen::from_env(settings)` is the filter, the first of
  `RUST_LOG` and Core's settings that parses, else `info`, each one passed
  over logged once. Every thread formats its own line and sends it to the
  writer, the one thread that writes standard error, so no thread blocks
  on a write. A line on the defect or remote-fallback target (`Judged`)
  is always kept; past `CAP` (64 MiB) written or `BOUND` (64 MiB) queued,
  an ordinary line is dropped and counted. The writer writes at most
  `BATCH` (64 KiB) at a time. `finish(quit)`, called on a deliberate end
  alone, with the recorder's `Quit` token, waits
  for what is queued to be written and for the end's line, `the log ends
  dropped=N`; a panic or crash ends with what was written. `on_error(hook)`
  runs `hook` for each error logged (Core plays its error sound from it).
  `write_panic_line(info)` writes the runtime's own panic line straight to
  standard error, for a panic hook, so a panic on the writer is still
  told. A second start says so on standard error and changes nothing.
  `handed`, Core's alone, keeps the launch's log folder, which the
  guardian hands Core in `VERBATIM_LOG_FOLDER` (`FOLDER_VARIABLE`) as
  `folder:<path>` or `unmade` and `LogFolder::parse` refuses otherwise;
  `launch_folder(exe_dir)` answers it for a child's log file, and for a
  process with no guardian `launch_log_dir`.
- `child` — what a child does as it starts and ends: `init_tracing`
  installs the old children's subscriber (`RUST_LOG`, `info` by default),
  `report_error!` writes to standard error without panicking, and
  `end_without_detach(code)` ends the process with `TerminateProcess`, so
  no DLL's detach code runs (`books/dev/src/explanation/architecture.md`, "Containment and ending"),
  after `write_coverage_profile`, which in a build instrumented for
  coverage writes the profile the runtime would write at exit and does
  nothing in any other build (`books/dev/src/how-to/coverage.md`).
- `alarm` — `Alarm`, a high-resolution waitable timer and an event waited
  on together by one thread (`books/dev/src/explanation/design/wake-ups.md`, item 3): `set`,
  `cancel`, `wake`, `wait` (whether the timer ended it) and
  `wait_for_event`. An outpost's mailbox and worker inbox wait on one.
- `session::current()` — the calling process's `Session`: its session
  `id`, whether its window station is interactive
  (`interactive_window_station`), and the input desktop's name when it can
  be opened (`input_desktop_name`). A process in a non-interactive window
  station (the "session 0" that WinRM, PowerShell Direct, and services
  start processes in) can never be a working screen reader; Verbatim exits
  with a diagnosis then, and the agent refuses to bind its socket. A locked
  or secure input desktop is not refused.

## The guardian's calls

`guardian` holds every Windows call of
[verbatim-guardian](verbatim-guardian.md) and of Core's side of its link
([the guardian's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/guardian.md)),
behind safe types, so that neither the guardian's crate nor Core's shell
holds unsafe code.

- `page`: the Core page, a section of the busy stamp and the crash
  record, and the manual-reset events of one Core's run (`CoreLink` on
  the guardian's side, its `argument()` the seven handle values Core is
  started with; `GuardianLink` on Core's, parsed once from `--guardian`
  into `StampWriter`, `Started`, `ExitingSignal` and `Stops`, a value
  that is missing or not a handle of the right kind a `LinkMiss`).
  `crash` holds Core's side of a crash: the crash record claimed once
  (`claim`, a second claimer `Claim::Second`), the snapshot asked for and
  waited up to 2 seconds, the unhandled-exception filter, and the raised
  access violation and park the debug build's faults use.
- `job`: `GenerationJob`, a kill-on-close job that allows a process to
  break away only when it asks, which only the guardian's snapshot does;
  its processes listed (`JobList`), whether a process is in it (`InJob`),
  its end, and Core started inside it, placed there at its creation,
  inheriting only its
  link's handles; `start_outside_jobs`, which starts the recording
  process in no job of the guardian's; and `ProcessHandle`, opened with
  the rights an `Access` names, its id, creation time, image, exit
  (`ExitRead`), end, wait and whether a debugger is attached; and
  `children`, the processes a process started as a snapshot lists them,
  each kept only if created after its parent and before the snapshot,
  since the parent's pid is unique only while its handle is held
  (`Child` names one not opened).
- `pipe`: the instance pipe, `Verbatim-<session id>-<user SID>`, one per
  user and session (`instance_name`): the guardian's server end
  (`InstancePipe`, its overlapped listen, read and answer each a
  `Pending` polled on its event) and a launch's client end (`open`, whose
  `Opened` names a busy, a gone and a refused pipe, `Client::ask` and
  `server_pid`), and `wait_free`.
- `window`: the guardian's hidden window and its one wait
  (`GuardianWindow::wait` over at most `MOST_WAITED` handles and the
  window's messages, `Woken`), the session messages it turns into
  `SessionMessage`, the screen reader flag, the error mode, the
  unbiased clock the guardian judges by, the message box and the console
  close.
- `snapshot`: `Snapshot::capture`, `PssCaptureSnapshot` with Microsoft's
  minidump set and the address space's clone broken away from Core's
  job, freed at its drop, and `write_dump`, the minidump written from it
  with the crash record's exception when there is one.

## Why the transport is built this way

The transport and the thread model it serves were decided by Dickson between 2026-10-11 and 2026-10-15, with the raw section on 2026-10-28. The rewrite replaces them (`docs/roadmap/skeleton.md`); until then, these are the reasons the code keeps.

- Pipes have no name. A named pipe would need a DACL, a mandatory label, the first-instance flag and a rule for the moment between creating it and opening the child's end, in which another process of the same user could connect first. With no name there is no such moment and no access-control surface, so internal channels keep "no named endpoint". `NtCreateNamedPipeFile` is not in the `windows` crate, so it is declared against ntdll, as the standard library declares it.
- Both ends are overlapped, and no end in any process is wrapped in a `std::fs::File`, which aborts on an overlapped handle.
- A named pipe with a zero buffer makes every write wait for its reader, so a buffer is always asked for: 64 KiB on the event pipes, 4 KiB on the host's PCM pipe, whose small buffer is the backpressure that paces synthesis.
- On every end served by a completion port, an operation that completes at once is handled where it was issued (`FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`, `FILE_SKIP_SET_EVENT_ON_HANDLE`), so it costs no wake.
- Frames are JSON behind a text length header, as the Language Server Protocol's. Measured in a release build (2026-10-13), parsing and re-serializing a relayed focus read with 12 ancestors costs about 15 microseconds, too little to justify a second, binary encoding. The two kinds of message that carry far more data than anything else, a terminal's text and colours and a host's samples, put that bulk in the raw section, because as JSON strings it multiplied their size and the reducer's parse time (Dickson, 2026-10-28). In a batch's answer, a raw step is in the body as `{"ReadRange":{"text":[start,length],...}}`, `{"Visible":{...,"text":[start,length],...}}`, `{"FindText":[{"to_end":n,"text":[start,length]}]}` or `{"ReadColours":{"raw":[start,length],"rows":[...]}}`, every other step as `{"Body":...}`; a PCM frame's body is `{"Pcm":{"utterance":7,"sample_rate":22050,"channels":1,"samples":[0,2646]}}`. The ranges must tile the raw section in order.
- One write per frame, so a frame never costs its reader a second wake; at most one write in flight per pipe, so frames never interleave; and the thread that produces a message writes it itself when no write is in flight, so in the common case no writer thread wakes. Producers writing inline has no precedent among the 21 Rust projects with multi-process communication surveyed; it is kept because it removes a wake on every message.
- A started frame is never cancelled, and a child never exits with a write in flight, since exit cancels outstanding I/O. A frame cut part-way would make every later frame on a byte-mode pipe misread, and for a synthesizer host would look like a misbehaving host and cost a restart. A frame cut by the pipe's end is the pipe's end with a fault logged, never a message.
- The order across processes is one arrival order: verbatim.exe's relay thread reads every outpost's pipe and posts each whole frame to the reducer's completion port, where keys, speech marks and commands are posted too. So an outpost's frame written before a key is reduced before that key however busy the reducer is, as NVDA queues UIA events as they come; and the pipes drain continuously, so the outposts' merge rules act only when the relay itself falls behind. The reducer reading the pipes itself would save one wake per outpost message, and was rejected for the order it would lose under load, the merging a busy reducer would cause, and pongs that would wait on the reducer. The cost is that a flood's backlog waits in verbatim.exe's memory, unbounded, in front of the reducer, which every backlog in this design does, the keyboard hook's included.
- The scheduling policy (`scheduling`): a thread that only moves messages, microseconds per wake, runs at `Highest`, because a thread made ready at normal priority waits out a running normal-priority thread's quantum, about 31 ms on client Windows, which matched the measured tails of 2 to 30 ms. Measured on 2026-10-13, raising them took verbatim.exe's own stage's maximum from about 4 ms to under half a millisecond, with no change in wake-ups or processor time per key. Starvation is not a risk, since only threads that run for microseconds per wake are raised. Threads Verbatim does not own, such as UIA's callback threads, keep their priority and do no lasting work. The audio render thread is registered with MMCSS as its "Pro Audio" task, through the same `prioritize_role` (`ThreadPriority::ProAudio`). The power plan stays Balanced: only thread priorities are used (Dickson, 2026-10-11). NVDA sets no thread priority, process priority, power-throttling state or timer resolution.
- Every child is pinged every 3 seconds, idle or not; its I/O thread answers, and the relay reads the pong itself, so a stalled reducer never makes a healthy child look wedged.
- The control plane keeps its own overlapped pipe code, off the path.

Implementation notes, launching. `launch_with_ends` creates the job,
then asks `arguments` for the command line with the child ends' handle
values, and spawns the executable with
`CREATE_NO_WINDOW`, naming the job in a `PROC_THREAD_ATTRIBUTE_JOB_LIST`
attribute, so `CreateProcessW` creates the process already inside the
job. It is contained from its first instruction, and creation and
containment are one step: a Core that dies while launching a child
cannot leave it outside a job, running or suspended, as spawning it
suspended and then assigning it to the job could. Core holds the only job handle, so however Core ends, the kernel closes the
handle and kills every child.

The job. It always carries `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. With a
`memory_cap` it also carries `JOB_OBJECT_LIMIT_PROCESS_MEMORY` with that
limit, past which the child's allocations fail. Outposts pass 200 MB;
synthesizer hosts pass none.

Pipes and inheritance. The caller makes the pipes with every end
non-inheritable, as `overlapped::pipe` does; the child ends are marked
inheritable only for the `CreateProcessW` call. The spawn goes further: `bInheritHandles` is true, but a
`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, in the same attribute list as the
job, names exactly the handles this child
inherits, its two pipe ends and its log file. Without the list, two
launches running at once on different threads could each inherit the
other's pipe ends and keep that pipe open after its own child died, so
Core would never see the end of the stream. The child, in turn, makes
its inherited ends non-inheritable as it takes them
(`inherited_pipe_handles`), so a process it creates cannot keep them
open either: the relay waits for every outpost's pipe to end at exit,
and a write end held open elsewhere would hold that wait. After the spawn, Core closes
its copies of the child ends whether the spawn succeeded or not, so that
the child's exit is seen as the end of the stream on the caller's end.
Each pipe's buffer is whatever the caller gave it; a small one on the
pipe from the child makes a child that streams data block on its writes
when Core stops reading, which is how the synthesizer host is paced.

Logs. Each child's standard output and error (and, harmlessly, standard
input) are a file handle opened for appending in this launch's log
directory, passed with `STARTF_USESTDHANDLES`, so the child's own
`tracing` output lands in `logs\<Verbatim's pid>\<log_stem>.log`. Append
mode means a child that crashed and its replacement share one file, and
appends at the end of file are atomic, so concurrent writers do not
interleave. Opening the log is best effort: if the directory or file
cannot be created, the child is spawned without redirection, never left
unspawned. The directory is per launch so the end-to-end harness collects
exactly one launch's logs, and a reused application pid never appends to
an older application's log. In the rewrite the directory is the
guardian's, `logs\<guardian's pid>`, made once at its start and handed
to each Core generation (`log::launch_folder`); a guardian that could not
make it hands `unmade`, and the children are spawned without a log file.
`make_launch_logs` empties this launch's
directory if an earlier process with the same pid left one, keeps only
the newest ten launch directories (by modification time), and deletes
any `.log` file left directly in `logs`. Removal
is partial for a launch still running, since the files its children hold
open stay until a later launch removes them.

Tests: the message layer's round trips and raw sections, the launch
arguments' round trip, and the held processes are unit-tested here. The
synthesizer host's tests in
`crates/verbatim-synth-host/tests/hosting.rs` launch real children
through it, and every end-to-end run launches outposts, the listener,
and a synthesizer host through it.
