# Performance: Core and input

What a key, a caret key's wait and the audio cost, and what a user waits for from a key to its speech. What counts as a call is in [Performance](../performance.md).

## From a key to its speech

Release build of 1fadab9e8, 2026-12-26, on Windows 11 26H2, build 26300, with nothing else running, by scenarios that are not committed, so nothing in the tree pins these figures. Each is from the key's arrival at the keyboard hook to Core's request to speech, in milliseconds; the first sound follows 0.6 ms later at the median. With fewer than 100 keys, P99 is the maximum.

| Key | Keys | Min | P50 | P95 | P99 | Max |
|---|---|---|---|---|---|---|
| Down Arrow in Notepad | 80 | 6.1 | 9.7 | 12.8 | 21.1 | 21.1 |
| Down Arrow in the Windows Forms text box | 40 | 5.3 | 7.5 | 9.9 | 10.8 | 10.8 |
| Down Arrow to a plain line of a page in Edge | 60 | 9.2 | 11.7 | 24.1 | 48.9 | 48.9 |
| Down Arrow to a line with one link in Edge | 60 | 9.9 | 13.1 | 23.9 | 26.0 | 26.0 |
| Down Arrow to a line with 30 links in Edge | 60 | 34.9 | 42.5 | 54.2 | 61.5 | 61.5 |
| Up and Down Arrow in a File Explorer folder | 40 | 23.0 | 27.8 | 35.6 | 53.4 | 53.4 |
| Tab and Shift+Tab in File Explorer Options | 42 | 9.0 | 11.4 | 13.9 | 15.5 | 15.5 |
| Control while speech plays, to the cut | 40 | 0.0 | 0.1 | 0.4 | 0.4 | 0.4 |

- A caret key's largest part is the wait for its effect, about 4 ms in Notepad and in Edge; the line's read is 1.5 ms in Notepad, 2 to 3 ms for a plain line in Edge and 22 ms for 30 links, all in one remote program.
- Reading a line [with its controls and formatting](../../explanation/design/text-with-formatting.md) costs, in the outpost alone, 2.2 ms in Edge against 0.5 for the plain text, 3.0 against 0.6 with one link, and 21 against 2.5 with 30 links, where NVDA took 170 ms. Each control takes about 0.2 ms. In Notepad a plain line was asked of speech 8.9 ms after the key, against 8.1. Release build, medians of 20, 2026-12-25; nothing in the tree pins them.
- In File Explorer the focus stands in the listener's queue 7 ms at the median, behind the item's selection event, whose walk to its window File Explorer answers first; refusing that event gains nothing, since the focus's own check then waits instead (key to speech 26.6 ms with it and 26.4 without, 60 keys a side).
- Notepad's Open dialog is the longest wait seen for a key: 697, 759 and 799 ms from Control+O to its first speech, in 3 runs. The reads wait for the dialog's thread while it builds the dialog, one walk through UI Automation alone for up to 0.3 s.
- A window's opening makes its first reads slow. In a File Explorer folder's opening, the request that reads its first item's focus took 218 to 273 ms in five recordings, 38 to 65 ms of it UI Automation and the rest MSAA; a CPU trace shows the thread of the folder's window running throughout, filling the folder.
- A program's name is read with `PROCESS_NAME_NATIVE`, the path Windows kept as the process started. The other form asks the file system for the file's present name, and so can wait for the antivirus: once, as Edge opened, it held Core's thread for 244 ms until Microsoft Defender's process woke it. A test in `crates/verbatim-win32/src/process.rs` shows which form asks the file. On the running processes of one desktop the native form took 1.4 microseconds against 22 (medians of 1,120 calls, 2026-12-26).

## What the rules of extensions cost

Release build of 72e4c514b with its 183 shipped rules, against the same build with no built-in module, 2026-12-31; nothing in the tree pins these.

- **The start.** Core reads and parses the rules' files before its thread starts, in 7.5 ms at the median (20 runs), and the step that holds it took 10.9 ms at the median of 16 starts against 2.8 of 15 without rules. A reader parses the rules it is sent, 8 KB for the listener and 6 KB for an outpost, in 0.05 ms, and in 0.11 the first time. From the start of `verbatim-guardian.exe` to the first focus given to speech took 240 ms with the rules and 216 without, at the median, with runs from 200 to 300 ms on each side and a first start of 500.
- **An ordinary focus** pays nothing that shows, and the rules add no call into the application. From the key to speech, median and worst of 38 or 40 keys a side: Tab in a Win32 dialog 6.3 and 11.4 ms with the rules, 7.2 and 10.1 without; Tab in a WPF window 15.1 and 20.3, against 14.6 and 26.6; an arrow in a File Explorer folder 21.1 and 31.1, against 20.8 and 33.1.

## Wake-ups and processor time

The same build, by CPU traces, all of Verbatim's processes together. With Down Arrow pressed in Notepad about every half second and its line spoken, 8 s: 4,194 wake-ups and 355 ms of processor time, about 4 per cent of one processor, of which Core's process has 2,057 and 161 ms. The audio thread wakes the most, 874 times. Idle, about 30 s: 321 wake-ups and 32 ms, about 10 a second and a thousandth of one processor; the audio thread does not wake.

## A key through the keyboard hook

No call into an application. Every key but one Verbatim passes on makes two lock-free loads of what Core publishes: the table of keys (`TableInForce`) and Core's view of the window in front (`ForegroundView`). Nothing on the hook thread waits on another thread or takes a lock of Verbatim's: it posts each key Core takes something from to Core's completion port, and before it the key's cut or pause of speech to speech's, each post one system call and one allocation ([verbatim-input-windows](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs), "The never-block constraint"; `cargo xtask ci` checks the hook thread's modules).

The key that posts the most, a held caret key's press, takes 6.0 us in the hook's procedure at the median and 28 us at the 99.9th percentile, over 17 runs of 5,000 presses, and as long at the median while another thread of the process allocates without a pause; the longest press of all was 1.7 ms, with that thread running, against Windows' limit of at most 1 second (`measure_a_key_on_the_hook_thread`, `crates/verbatim-input-windows/src/hook/measure.rs`).

## A caret key's starting read and caret wait

A caret key pressed while the focus has text is held by the hook until its turn and its starting read, then waited for, pass by pass, until its effect shows or its bound passes ([holding caret keys](../../explanation/design/key-holding.md)).

- The starting read and each pass are one request to the outpost. Through UI Automation a pass is one program; in a classic edit control each reads the caret's line by itself, with the sends [classic edit text](../../explanation/design/classic-edit.md) gives, and no whole text, so its time does not grow with the text (`a_caret_pass_reads_no_whole_text`).
- A key that moves nothing pays every pass to its bound. The measured figures, the pipe's round trip among them, in Notepad and in the Windows Forms text box at 32,000 and 1,000,000 UTF-16 units, are in "The measurements" of [Core's pump, drain and waits](../../explanation/design/pump.md).

## The audio pass

Each pass of the mixer's audio thread must fit one 10 ms device period. Its worst case, the mixer's one format with a full device queue (`DEVICE_QUEUE_MS`) and speech source, and a cut that empties the speech reducer's full ring in one pass, are measured in release by `the_audio_pass_fits_a_device_period_at_its_worst` (`crates/verbatim-audio/src/mixer/measure.rs`), which pins the budget.

## Following and sealing a recording

The recording process saves the logs into the database while Verbatim runs ([recording and replay](../../explanation/design/recording.md#following-the-logs)). Release builds, 2026-12-23; no test pins these.

- Finishing a recording that was followed takes 0.2 to 0.5 s, however long it ran. Most of it is Windows' first open of a file after a write to it, about 10 ms each.
- Following takes about 2% of a core at 0.8 MiB of logs a second, 6% to 8% at 3 MiB, and at most about 40 MiB of memory.
- It runs at normal priority, which costs a key nothing that shows at the median. In the Windows Forms text box the first sound came 7.5 ms after the key, against 7.7 with the recording process below normal; at P99 18.6 against 18.2, and at the longest 44.8 against 19.2, 230 keys each (`text_box_keys` recorded with video, release builds, 2026-12-28). The two longest keys, 25.7 and 44.8 ms, were both at normal priority and are not explained.
- A stop in a flood of 20 MiB a second leaves what one look had not read.
- A folder that nobody followed is read whole at its end. Loading a sealed recording holds all its lines, and takes a little over a second for each million.

## A line of a process's log

Core and every reader write a line for each call, hand-off and message, into their own ring, recording or not ([recording and replay](../../explanation/design/recording.md), "Where a line is written"). Release builds, 2026-12-22.

- **A line costs the thread that writes it the same whether or not the run records**: at the median 0.31 us for a short line and 0.73 us for a hand-off of a reader's message, over 3 runs on a product-sized ring (`measure_a_line_while_it_is_copied`, `crates/verbatim-process-record/src/recording/trace_measure.rs`).
- **The copier's own thread** costs a process that records its share of a processor. For a console window retitled about 2,400 times a second, recording raises the listener's processor time for each title from 106 to 118 us, and Core's from 69 to 73, at the median of 6 runs of 12 s. A page that changes 300 controls as fast as Edge allows has the listener write up to 24 MiB a second, for which its copier takes at most 8 per cent of one processor.
- **A line's writer waits only for another writer of the same process, as long recording as not**: in 45 s of that page, the longest wait was 2.0 and 2.7 ms in two runs not recording and 3.1 ms in one recording: in the first two Windows had taken the processor from the lock's holder or from the thread waiting, and in the third the holder ran throughout. The listener's 500,000 or so waits came to 0.34 to 0.38 s in all, and 1.2 s when a line's text was made under the lock.

## Dumps

What [the ring, checkpoints and dumps](../../explanation/design/dumps.md) costs, beside a line's cost above.

- **How long a ring lasts.** With keys pressed in Notepad without a rest, over the 17 s of `notepad_keys`' recording, Core wrote about 60 KiB of text a second, the listener 58 and Notepad's outpost 64; in their busiest second 152, 203 and 260. A ring takes 1.3 to 1.7 times the text, so 64 MiB holds about 10 to 14 minutes of such keys, and a checkpoint falls due after half of that (2026-12-26). In the 6.2 s of `fast_keys_in_notepad` no reader wrote one (a debug build, 2026-12-23).
- **A snapshot of a crashed process** holds up that process and its replacement. For 30 MB of private memory it took 2.6 ms at the median and at most 3.3; for 100 MB, 3.8 and 4.9; for 300 MB, 8.1 and 10.2. Ten at once, on ten threads, were done in 6.8 ms, at most 10.9. Its minidump, of about 90 KB, took 10.5 to 12.1 ms to write, and the snapshot 1.2 to 4.3 to free. These are from a program of its own on an x64 virtual machine, 20 runs each and 5 for the writing; neither ARM64 nor a real reader was measured.
- **A dump with every processor busy** took over 9 s at below normal priority, so it runs at normal, and a process's exit lends it its own (2026-12-22, 2026-12-28).
