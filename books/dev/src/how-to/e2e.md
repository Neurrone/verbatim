# The end-to-end suite

How to run the end-to-end suite and read what a run leaves. [The end-to-end suite](../explanation/design/e2e.md) explains how scenarios, runs and their checks work; the code is described in [the verbatim-e2e guide](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-e2e/src/lib.rs).

## Before a run

- Exit NVDA and Verbatim: a run of Verbatim refuses to start while NVDA runs in the agent's session, or a Verbatim that is not an earlier run's, which the run would end. An earlier run's is known by its folder, `target/e2e-stage`.
- Install ffmpeg on `PATH` (`winget install ffmpeg`, then a new terminal), or set `VERBATIM_E2E_RECORD=off`.
- Keep the session unlocked, with a real foreground window and no screensaver, inactivity lock or sleep. A run takes over the desktop while it lasts. Nothing else may open windows meanwhile: the API matrix, another worktree's scenarios or a person at the machine takes the foreground from the run's window. On 2026-12-25 a matrix window opened in the middle of a File Explorer Options run and its controls were said in it, and a page in Edge never got the focus while the matrix ran.
- On a VM reached over Remote Desktop, park the session before disconnecting: register the task once from an elevated PowerShell with `vm\scripts\Register-VerbatimParkTask.ps1`, then run `cargo xtask park`. It moves the session to the console, still unlocked, and fails naming the check that did not pass. Reconnecting takes the session back. While parked, the session is unlocked for anyone at the machine's console.

## Running scenarios

```
cargo xtask e2e <scenario>... --runs <n>
```

This builds the agent, the test binary and Verbatim's executables, so the first run's time holds no build, starts the agent, runs each scenario once per round, prints a line per run (`pass`, `fail` with its first error, or `no snapshot`) and ends the agent. Each run's log is `target/e2e-runs/<scenario>-<run>.log` and its artifacts `target/e2e-runs/<scenario>-<run>`; the folder is emptied as the command starts. The command refuses to start while another one runs scenarios in the same checkout. Stopping the command by any means ends the agent, Verbatim and what they launched. Scripts use this command rather than starting an agent, which would outlive them.

`cargo xtask e2e --local-only` runs every local-only scenario that has a snapshot, once each, with any others named beside it. It prints the name of each that has none, as while a scenario uses features not built yet; run such a one by its name.

After a run, `cargo xtask scenario accept <name>` writes the scenario's snapshot from what Verbatim said. It prints the run it took with that run's result, each step that has changed, the old speech beside the new, each that is new or gone, and each that differs from NVDA's; review them all. A run that failed by anything but its speech is refused. A changed step loses the parity entry it cited, which was given for its old speech, so `cargo xtask ci` fails until the step cites one again or says what NVDA does. A run stops at the first step whose speech is not the snapshot's, or that the snapshot does not have, so accept and run again until it passes. After a change of the scenario's steps, each step that does what it did keeps its speech and its entry, whatever its number is now; one put in is new, and one renamed is new under its new words and gone under its old. `cargo xtask scenario nvda <name>...` makes NVDA's reference runs ([the NVDA transcript](nvda.md)).

### Running a scenario with a theme

A scenario runs with the default theme unless its file says `theme <name>`, above its fixtures: the theme in the folder of that name beside it, `<name>/theme.toml` with any sound files of its own. A sound that the folder lacks is looked for among the shared [sounds](https://github.com/Neurrone/verbatim/blob/main/sounds/readme.md), and one that is nowhere is spoken instead. NVDA has no themes, so such a scenario also says `reference none <reason>`, has no `nvda.txt`, and `cargo xtask scenario nvda` leaves it out. In its snapshot a sound among words stands where it plays, as `sound: role-button`; the file and the volume are held by the replay of its recording, which reads the theme from the recording.

### Running a scenario with a setting

`setting <path> <value>`, above the fixtures, has the reader start with a setting other than a run's own, as `setting reader.delayed_character_descriptions true`: the names in [the settings file](../reference/settings-format.md) with dots between, and its value. NVDA starts with its own setting and value for the same, as the setting's declaration names them (`nvda::given`, `crates/deterministic/verbatim-settings/src/nvda.rs`), and a scenario with a setting NVDA lacks says `reference none <reason>`.

### Running a scenario whose settings cannot be saved

`settings-file unwritable`, above the fixtures and with `reference none <reason>`, has each save of Verbatim's fail. The suite holds the settings file open so that nothing can replace it, and Windows lets go of it however the run ends. It runs only against an agent on this machine.

Every run writes its settings file afresh as it starts.

### Running a scenario of an application

`fixture application vlc playlist=<file>,<file>` opens VLC, at the version that `crates/verbatim-e2e/src/vlc.rs` pins, on files that need not exist, since nothing plays. The run downloads it into `target/e2e-stage` when it is not there, as `cargo xtask vlc` does by itself, and never uses or changes a VLC you have installed. Close your own VLC first: its window has the same title, and the run fails rather than take the wrong one.

No run of the whole suite has such a scenario, and `cargo xtask e2e-group` names each that it leaves out. Run it by its name here; on GitHub the `applications` job runs each that is not local-only. Where VLC cannot be downloaded, the run fails and says that the scenario did not run.

`fixture web-page browser=edge page=<file> focus=<name>` opens the page in the machine's own Edge, whatever its version, and is left out of the whole suite in the same way. It has a profile of the run's own, which reaches no network and whose address bar suggests nothing, so your Edge and its settings are never touched; the list under the bar still opens, with the search for what was typed. A page's address holds the folder of the machine, which the speech files write as `{stage}`.

### Sending keys to a window that no fixture opened

A step's keys go only to a fixture's window, its dialogs and the reader's own windows. `await-front <program>.exe <title>` adds a window that the scenario's keys open, such as Start's search or the list Alt+Tab shows: it waits up to 20 seconds, as other steps do for a window, for one of that program whose title holds the text to be in front, and from then on keys may go to that window until it goes. When another program or title is in front at the end, the run fails and sends nothing more.

`key-down <key>` holds one key until a later step's `key-up <key>`, which the scenario must have. A run that fails between them releases the key at once. Alt+Tab with its list open, in either reader:

```
key-down alt
  until handled
press tab
  then await-front explorer.exe Task Switching
  until handled
press shift+tab
  then key-up alt
  until focus Text
```

- A `then` after a key waits for the reader's speech of that key, which here is the item the key moved to. A `then` after a `key-down` or an `await-front`, and an `await-front` itself, do not wait for speech.
- The agent cannot read the focus inside the shell's own windows: `until focus` fails there, where `until handled` ends on the reader's report.
- Such a scenario is `local-only`, since what those windows hold differs from machine to machine.
- Stopping the command itself while a key is down ends the agent before it can release the key. The next command that starts an agent releases Shift, Control, Alt, the Windows keys, Insert and Caps Lock; until then, and for any other key, such as an arrow that a `hold` step held, press and release that key by hand.

To run against an agent of your own:

```
cargo build -p verbatim-agent
target\debug\verbatim-agent.exe --bind-address 127.0.0.1 --port 44001
```

Then, in a second terminal:

```
$env:VERBATIM_E2E_ENDPOINT = '127.0.0.1:44001'
cargo test -p verbatim-e2e --test e2e -- --ignored --test-threads=1
```

`--test-threads=1` is required: each scenario drives the real desktop. Add `--exact <name>` to run one scenario. Wait for one run's process to exit before starting the next; two worktrees must not run scenarios on one desktop at once.

## Environment variables

Set these in the terminal that runs `cargo test`; any value not listed fails the run, saying what it takes.

- `VERBATIM_E2E_ENDPOINT`: the agent's address. Every live test fails without it.
- `VERBATIM_E2E_VERBATIM_EXE`: a path whose folder the binaries are staged from, by default `target/debug`. Setting it skips the automatic build, but not that of the program a `check dump` scenario's dump is replayed by, which runs here.
- `VERBATIM_E2E_REMOTE=1`: a run against another machine; set by `cargo xtask e2e --endpoint`.
- `VERBATIM_E2E_AUDIBLE=1`: play speech through the real audio device.
- `VERBATIM_E2E_RECORD`: `video` (the default), `detailed` (no video) or `off`. A scenario that ends `check dump` runs Verbatim traced whatever this says, and its dump and any other new entry of Verbatim's dumps folder are in the artifacts' `dumps` folder.
- `VERBATIM_E2E_LOG`: Verbatim's log level as `settings.toml` names it (`disabled`, `info`, `debug_warning`, `input_output`, the default, or `debug`), optionally followed by categories from `with_categories!` in `crates/deterministic/verbatim-log/src/lib.rs`, such as `debug,uia,speech`. Any `RUST_LOG` in the suite's environment is not used.
- `VERBATIM_E2E_SKIP_LOCAL_ONLY=1`: off a Windows 11 desktop, a local-only scenario fails. CI sets it.
- `VERBATIM_E2E_ARTIFACTS_DIR`: the artifacts' root, by default `target/e2e-artifacts`.

## Recording a scenario's video

A run at the `video` level leaves the scenario's video in its artifacts, at `recording/video.mp4`. The [videos' readme](https://github.com/Neurrone/verbatim/blob/main/videos/readme.md) says how one is added to the repository.

## Hearing a run on another machine

Connect to the machine's signed-in session by Remote Desktop as the same user, which redirects its audio, and run with `VERBATIM_E2E_AUDIBLE=1`. If keys stop landing after a disconnect, see [Troubleshooting](troubleshooting.md) on a locked desktop.

## Running against another machine

On the other machine, which needs Windows 11, a signed-in session that does not lock or sleep, the Visual C++ runtime and ffmpeg on `PATH`:

1. Put the network adapter on the Private profile and allow TCP 44001 on it only, once, as an administrator: `New-NetFirewallRule -DisplayName "Verbatim Agent" -Direction Inbound -Protocol TCP -LocalPort 44001 -Action Allow -Profile Private`.
2. Copy into one folder the stage a local run makes, `target/e2e-stage`, and `verbatim-agent.exe`.
3. Start the agent in the signed-in session with `--bind-address` set to the machine's address. The agent has no authentication and injects input, so give it an address other than loopback only on an isolated network such as a VM's private switch (the architecture's D3).
4. Here, run `cargo xtask e2e <scenario>... --endpoint <address>:44001 --verbatim-dir <folder>`.

## Running a scenario repeatedly on GitHub

`gh workflow run ci.yml -f scenario=<name> -f repeat=<n>` runs one scenario n times on GitHub's runner, local-only or not, at most 400 times and for at most five and a half hours, and uploads each run, passed or failed, as an artifact of its own, `e2e-<scenario>-run-<n>`, with its recording and video. Refresh the durations CI plans by with `cargo xtask e2e-durations <runs>` after scenarios' durations change.

## Reading a failure

1. Match it to [the known failures](https://github.com/Neurrone/verbatim/blob/main/docs/flaky-tests.md) first. For a GitHub run, `cargo xtask flaky <run-id>` prints `known`, `new` or `unnamed` for each failure.
2. Read the failure's printout, written where the scenario failed: what failed (for speech, both sequences and the first difference), every line carrying the failing step's trace ID from every log in time order, and the timeline up to the failure. The last line before speech stopped is usually the diagnosis; a `cancelled` utterance's cause is in the lines above it.
3. Read the artifacts in `target/e2e-artifacts/<name>`, or for a GitHub run the `e2e-<scenario>` artifact, which every scenario that ran has, passed or failed (`e2e-group-<group>` holds the test output and agent logs; `e2e-applications` holds all of these for the `applications` job):
   - `summary.txt`: the result, latency counts, outpost crashes.
   - `timeline.txt` and `latency.csv`: inputs and speech, and each utterance's latency.
   - `foreground.txt`: what held the foreground before setup and after teardown, and each window that somebody else opened meanwhile.
   - `verbatim.log`, the children's logs and `stderr.log`: Verbatim's logs, and what its launch met before it had one.
   - `wait-chains.txt` and `not-responding-wait-chains.txt`: what each relevant thread was blocked on.
   - `runner-load.txt` and `runner-load-launched-process-<pid>.txt`: the machine's load as it failed. A processor near 100% names its cause in the top processes (Defender's `MsMpEng.exe`, Windows Update's `TiWorker.exe` or a `svchost.exe` running `wuauserv`, `SearchIndexer.exe`, the recorder's `ffmpeg.exe`); a disks' queue well above 1 with an idle processor points at the disk; little memory available, at paging; an idle machine, back at the window's thread and `dwm.exe`.
   - `verbatim-<pid>.dmp`, `not-responding-process-<pid>.dmp` and `launched-process-<pid>.dmp`, with a `.txt` of each process's state: minidumps. Verbatim's are taken when a wait on it ran out (speech not queued, not started or not ended in time, a pause or a resume not reported, or Verbatim not idle) or, after the application-not-responding sound, a window of its own was not responding or was in front; speech that only differs takes none.
   - `recording/`: the run's recording and video.
   - `cut-short.txt`: there when the run ended before it could collect its recording, as when the suite's time ran out, its test process died or Verbatim did not start; it says whether the recording beside it could be finalized. A run whose Verbatim did not start writes it itself; for the others `cargo xtask e2e-cut-short` does, which GitHub runs after the test process and again after the suite's step.
   - Earlier runs, without video: `target/e2e-artifacts/history/<name>`. Only a failed run has its `recording/` there, with any dump of Verbatim's own processes, or its `dumps/`.

### Reading a minidump

```
cdbX64.exe -lines -z <scenario>\verbatim-<pid>.dmp -y "srv*<repository>\target\symbols*https://msdl.microsoft.com/download/symbols;<build>" -i "<build>" -c "~*k 40; q"
```

- `<build>` holds the dumped process's executable and PDB of the build that ran: `target\debug` for a local run not rebuilt since, or for a GitHub run the `e2e-symbols-<group>` artifact (`gh run download <run> -n e2e-symbols-<group>`). The executable is needed for its unwind tables.
- `-lines` gives each of our frames its file and line.
- Windows' DLLs come from Microsoft's symbol server, so the first read needs network access.
- Use `cdbARM64.exe` for a dump from an ARM64 runner.
- `~~[<thread id in hexadecimal>]k 40` prints one thread's stack; wait chains give ids in decimal. Read down from the top to Verbatim's first frame.

[Debugging other processes with cdb](debugging.md) has more.
