//! The proof of the capture's times: a sound played at a known time, looked for
//! where it is.

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, IAudioClient3, IAudioClock,
    IAudioRenderClient,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};

use super::{Heard, Listener, MIX, MS, SPEECH, between, figures, now, output, part_of, wait_until};

/// The sound's length in frames, 50 ms, on a stream that holds as much.
const SOUND: u32 = 2_400;

/// The stream a round plays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    /// One of the device's usual period, which holds 200 ms.
    Usual,
    /// One of the least period the device offers, which holds about two of them.
    Least,
}

/// When a stream is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Started {
    /// Once, for all the sounds.
    Once,
    /// For each sound, soon after the last.
    ForEach,
    /// For each sound, after the audio engine has stopped, as it does with no stream to
    /// play.
    Asleep,
}

/// Plays the sound `count` times on each kind of stream, started in each way, and prints how far the capture has its first frame from the time it was given
/// to Windows and from the time the device's own clock has for it. Every frame of it must
/// be captured, or [`super::judge::Captured::starts`] would hide a hole.
pub(super) fn known(count: usize) {
    let rounds = [On::Usual, On::Least];
    let starts = [Started::Once, Started::ForEach, Started::Asleep];
    for (on, start) in rounds
        .into_iter()
        .flat_map(|on| starts.map(|start| (on, start)))
    {
        let kept = start == Started::Once;
        let mut listener = Listener::start(SPEECH);
        let (mut given, mut played, mut told) = (Vec::new(), Vec::new(), Vec::new());
        let mut not_timed = 0;
        // SAFETY: plain COM calls on this thread; what each is given outlives it, and
        // each buffer is released with the frames it was asked for.
        unsafe {
            let client = opened(on == On::Least);
            // What a stream of a small period holds is less than the sound.
            let sound = client.GetBufferSize().unwrap().min(SOUND + 1) - 1;
            let render: IAudioRenderClient = client.GetService().unwrap();
            let clock: IAudioClock = client.GetService().unwrap();
            let rate = MIX.sample_rate.get();
            let ticks = clock.GetFrequency().unwrap();
            let mut written = 0_u64;
            if kept {
                client.Start().unwrap();
            }
            for _ in 0..count {
                if start == Started::Asleep {
                    listener.stopped();
                }
                listener.quiet(100 * MS);
                let loud = listener.captured.loud;
                wait_until(now() + part_of(20 * MS));
                let at = now();
                write_silent_frame(&render);
                write(&render, sound, 0.025);
                if !kept {
                    client.Start().unwrap();
                }
                let first = written + 1;
                written = first + u64::from(sound);
                // The clock is read while the sound plays, since it stands still after.
                let by_clock = loop {
                    let (mut position, mut read) = (0, 0);
                    clock
                        .GetPosition(&raw mut position, Some(&raw mut read))
                        .unwrap();
                    let frames = position as f64 * f64::from(rate) / ticks as f64;
                    let into = frames - first as f64;
                    if into > 0.0 {
                        break into.mul_add(-10_000_000.0 / f64::from(rate), read as f64);
                    }
                    assert!(now() < at + 1_000 * MS, "the sound was not played");
                    std::hint::spin_loop();
                };
                listener.until(at + 1_000 * MS, |captured| {
                    captured.heard(at, false) != Heard::Nothing
                });
                match listener.captured.heard(at, false) {
                    Heard::At(found) => {
                        listener.quiet(100 * MS);
                        assert_eq!(
                            listener.captured.loud - loud,
                            usize::try_from(sound).unwrap(),
                            "loud frames captured, and those played: fewer are missing, more are another program's"
                        );
                        given.push(between(at, found));
                        told.push((by_clock - at as f64) / MS as f64);
                        played.push((found as f64 - by_clock) / MS as f64);
                    }
                    Heard::NotTimed => not_timed += 1,
                    other @ (Heard::Nothing | Heard::NotApart) => {
                        panic!("the sound was not captured: {other:?}")
                    }
                }
                if !kept {
                    listener.quiet(100 * MS);
                    client.Stop().unwrap();
                    client.Reset().unwrap();
                    written = 0;
                }
            }
        }
        let how = match start {
            Started::Once => "kept started",
            Started::ForEach => "started for it",
            Started::Asleep => "started for it with the engine stopped",
        };
        println!(
            "{on:?}, on a stream {how}, {not_timed} left out after a hole in the capture, {} starts of a stopped engine:",
            listener.captured.starts
        );
        figures("  captured, after it was given to Windows", given);
        figures("  by the device's clock, after it was given", told);
        figures("  captured, after the time of the device's clock", played);
    }
}

/// A stream on the default output device in the engine's own format, stopped: of the
/// least period it offers, or of the usual one.
pub(super) fn opened(least: bool) -> IAudioClient3 {
    // SAFETY: plain COM calls on this thread; the format is freed once, after its last
    // use.
    unsafe {
        let client: IAudioClient3 = output().Activate(CLSCTX_ALL, None).unwrap();
        let format = client.GetMixFormat().unwrap();
        let rate = (*format).nSamplesPerSec;
        assert_eq!(
            (rate, (*format).nBlockAlign),
            (MIX.sample_rate.get(), 8),
            "the sound is written as 32-bit float in two channels, as the engine mixes"
        );
        if least {
            let (mut usual, mut step, mut period, mut most) = (0, 0, 0, 0);
            client
                .GetSharedModeEnginePeriod(
                    format,
                    &raw mut usual,
                    &raw mut step,
                    &raw mut period,
                    &raw mut most,
                )
                .unwrap();
            client
                .InitializeSharedAudioStream(0, period, format, None)
                .unwrap();
        } else {
            let holds = i64::try_from(200 * MS).unwrap();
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, holds, 0, format, None)
                .unwrap();
        }
        CoTaskMemFree(Some(format.cast()));
        client
    }
}

/// Writes `frames` frames of the sound to `render`, `loud` of the loudest there is, as
/// signs that change with no silence between them.
pub(super) fn write(render: &IAudioRenderClient, frames: u32, loud: f32) {
    // SAFETY: the buffer has as many frames as it is asked for, of two float samples
    // each, and is released with as many.
    unsafe {
        let samples = render.GetBuffer(frames).unwrap().cast::<[f32; 2]>();
        for frame in 0..frames {
            let sample = if frame % 7 < 3 { loud } else { -loud };
            samples
                .add(usize::try_from(frame).unwrap())
                .write_unaligned([sample; 2]);
        }
        render.ReleaseBuffer(frames, 0).unwrap();
    }
}

/// Writes one silent frame, which each start of a stream begins with, since Windows
/// fades in one that starts on another.
pub(super) fn write_silent_frame(render: &IAudioRenderClient) {
    // SAFETY: as for the sound.
    unsafe {
        render.GetBuffer(1).unwrap();
        let silent = AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned();
        render.ReleaseBuffer(1, silent).unwrap();
    }
}
