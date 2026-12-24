# Performance: Core and input

What a key, a caret key's wait and the audio cost. What counts as a call is in [Performance](../performance.md).

## A key through the keyboard hook

No call into an application. Every key but one Verbatim passes on makes one lock-free load of Core's `ForegroundView`. Nothing on the hook thread waits on another thread or takes a lock of Verbatim's: it posts each key Core takes something from to Core's completion port, and before it the key's cut or pause of speech to speech's, each post one system call and one allocation ([verbatim-input-windows](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs), "The never-block constraint"; `cargo xtask ci` checks the hook thread's modules).

The key that posts the most, a held caret key's press, takes 6.0 us in the hook's procedure at the median and 28 us at the 99.9th percentile, over 17 runs of 5,000 presses, and as long at the median while another thread of the process allocates without a pause; the longest press of all was 1.7 ms, with that thread running, against Windows' limit of at most 1 second (`measure_a_key_on_the_hook_thread`, `crates/verbatim-input-windows/src/hook/measure.rs`).

## A caret key's starting read and caret wait

A caret key pressed while the focus has text is held by the hook until its turn and its starting read, then waited for, pass by pass, until its effect shows or its bound passes ([holding caret keys](../../explanation/design/key-holding.md)).

- The starting read and each pass are one request to the outpost. Through UI Automation a pass is one program; in a classic edit control each reads the caret's line by itself, with the sends [classic edit text](../../explanation/design/classic-edit.md) gives, and no whole text, so its time does not grow with the text (`a_caret_pass_reads_no_whole_text`).
- A key that moves nothing pays every pass to its bound. The measured figures, the pipe's round trip among them, in Notepad and in the Windows Forms text box at 32,000 and 1,000,000 UTF-16 units, are in "The measurements" of [Core's pump, drain and waits](../../explanation/design/pump.md).

## The audio pass

Each pass of the mixer's audio thread must fit one 10 ms device period. Its worst case, the mixer's one format with a full device queue (`DEVICE_QUEUE_MS`) and speech source, and a cut that empties the speech reducer's full ring in one pass, are measured in release by `the_audio_pass_fits_a_device_period_at_its_worst` (`crates/verbatim-audio/src/mixer/measure.rs`), which pins the budget.

## A line of a process's log

Core and every reader write a line for each call, hand-off and message, into their own ring, recording or not ([recording and replay](../../explanation/design/recording.md), "Where a line is written"). Release builds, 2026-12-22.

- **A line costs the thread that writes it the same whether or not the run records**: at the median 0.31 us for a short line and 0.73 us for a hand-off of a reader's message, over 3 runs on a product-sized ring (`measure_a_line_while_it_is_copied`, `crates/verbatim-process/src/recording/trace_measure.rs`).
- **The copier's own thread** costs a process that records its share of a processor. For a console window retitled about 2,400 times a second, recording raises the listener's processor time for each title from 106 to 118 us, and Core's from 69 to 73, at the median of 6 runs of 12 s. A page that changes 300 controls as fast as Edge allows has the listener write up to 24 MiB a second, for which its copier takes at most 8 per cent of one processor.
- **A line's writer waits only for another writer of the same process, as long recording as not**: in 45 s of that page, the longest wait was 2.0 and 2.7 ms in two runs not recording and 3.1 ms in one recording: in the first two Windows had taken the processor from the lock's holder or from the thread waiting, and in the third the holder ran throughout. The listener's 500,000 or so waits came to 0.34 to 0.38 s in all, and 1.2 s when a line's text was made under the lock.
