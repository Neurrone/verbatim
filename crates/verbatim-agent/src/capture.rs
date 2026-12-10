//! The desktop capture the end-to-end recordings take
//! (`verbatim-agent capture-desktop`): DXGI Desktop Duplication of the
//! first output, written to an ffmpeg child as raw frames at a steady
//! frame rate.
//!
//! ffmpeg's own desktop source, `gdigrab`, takes each frame with a GDI blit
//! of the screen, which waits for the compositor to render a GDI copy of
//! the desktop. On a machine whose compositor renders in software, a
//! console host drawing a flood held that blit for 1.7 to 3.3 seconds per
//! 200 lines (measured 2026-10-24 with no Verbatim running), so recordings
//! of the console host's floods stopped short of their scenario's end or
//! could not be stopped in time. Duplication takes the frames the
//! compositor presents and never waits on a GDI copy: through floods of 200
//! and 2,000 lines on that machine, no gap between frames passed 81
//! milliseconds. ffmpeg's duplication sources (`ddagrab`, `gfxcapture`)
//! need a Direct3D 11 device with video support, which the Microsoft Basic
//! Render Driver does not offer, so the agent duplicates the output itself
//! on a plain device and hands ffmpeg raw frames.
//!
//! A frame is written every frame interval, on the agent's high-resolution
//! pacing timer ([`crate::pace::Pacer`]), the newest the compositor
//! presented, or the last one again when nothing changed, so a still
//! screen is still recorded to the end. ffmpeg stamps each frame with the
//! wall-clock time it reads it (`-use_wallclock_as_timestamps`), which it
//! logs for the first as the input's `start:`, as `gdigrab` did. The
//! capture stops as ffmpeg does, on `q` (or the end) of its standard
//! input: it closes ffmpeg's input, ffmpeg encodes every frame it was
//! given and exits, and the capture exits with ffmpeg's code. The mouse
//! pointer is not drawn.

use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::pace::Pacer;

use verbatim_win32::duplication::Duplication;

/// Captures the desktop at `framerate` frames a second into ffmpeg at
/// `ffmpeg`, with `output_args` naming what ffmpeg makes of the frames,
/// until `q` or the end of standard input. Returns ffmpeg's exit code.
///
/// # Errors
///
/// Returns an error if the output cannot be duplicated, or duplicated again
/// once lost, a frame cannot be copied or is not the size the capture
/// began at, ffmpeg cannot be started, or writing to it fails before it was
/// told to stop: a frame is never left stale in silence.
pub fn run(framerate: u32, ffmpeg: &str, output_args: &[String]) -> io::Result<i32> {
    let mut duplication = Duplication::new()?;
    let (width, height) = duplication.size;
    let mut child = start_ffmpeg(ffmpeg, (width, height, framerate), output_args)?;
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("ffmpeg has no standard input"))?;
    let stop = Arc::new(AtomicBool::new(false));
    watch_stdin(Arc::clone(&stop));
    let interval_ms = 1000 / framerate.clamp(1, 1000);
    let mut pacer = Pacer::new(interval_ms)?;
    let started = Instant::now();
    let interval = Duration::from_millis(u64::from(interval_ms));
    let mut frame = vec![0u8; width * height * 4];
    let mut slot = 0usize;
    while !stop.load(Ordering::Relaxed) {
        pacer.wait_for(slot)?;
        // The newest frame the compositor presented since the last slot.
        if let Err(error) = duplication.take_newest(&mut frame).map(drop) {
            let _ = child.kill();
            return Err(error);
        }
        if let Err(error) = input.write_all(&frame) {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let _ = child.kill();
            return Err(io::Error::other(format!(
                "writing a frame to ffmpeg failed: {error}"
            )));
        }
        // The next slot after now: a capture that fell behind goes on from
        // the present rather than writing the slots it missed in a burst.
        let elapsed = started.elapsed().as_millis() / interval.as_millis().max(1);
        slot = (slot + 1).max(usize::try_from(elapsed).unwrap_or(usize::MAX) + 1);
    }
    drop(input);
    exit_code(&mut child)
}

/// Starts ffmpeg reading raw frames of `width` by `height` at `framerate`
/// from its standard input, each stamped with the wall-clock time it reads
/// it, its log on the capture's standard error.
fn start_ffmpeg(
    ffmpeg: &str,
    (width, height, framerate): (usize, usize, u32),
    output_args: &[String],
) -> io::Result<Child> {
    let mut args: Vec<String> = [
        "-hide_banner",
        "-nostats",
        "-y",
        "-use_wallclock_as_timestamps",
        "1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgra",
        "-video_size",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.push(format!("{width}x{height}"));
    args.extend(["-framerate".to_owned(), framerate.to_string()]);
    args.extend(["-i".to_owned(), "pipe:0".to_owned()]);
    args.extend(output_args.iter().cloned());
    Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
}

/// Sets `stop` once `q` arrives on standard input, or it ends.
fn watch_stdin(stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut byte = [0u8; 1];
        let mut stdin = io::stdin();
        loop {
            match stdin.read(&mut byte) {
                Ok(0) | Err(_) => break,
                Ok(_) if byte[0] == b'q' => break,
                Ok(_) => {}
            }
        }
        stop.store(true, Ordering::Relaxed);
    });
}

/// Waits for ffmpeg to exit, and gives its code, -1 when it had none.
fn exit_code(child: &mut Child) -> io::Result<i32> {
    Ok(child.wait()?.code().unwrap_or(-1))
}
