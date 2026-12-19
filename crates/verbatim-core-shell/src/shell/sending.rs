//! The keys Core's shell sends for Core, each `SendInput` through the
//! `ShellApi` act that records it: the unsent keys each step names, the
//! releases at its exit, and what is left unsent at its end
//! (`books/dev/src/reference/adr/0010-the-guardian.md`, "Decisions").

use std::convert::Infallible;

use verbatim_core_rewrite::{Reducer, Spent};
use verbatim_log::Category;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_windows_calls::api::{Injected, ShellApi};

/// Sends `keys`, in order, with one `SendInput`, logging any Windows did
/// not take, which are lost.
pub(super) fn send_keys<A: ShellApi<Miss = Infallible>>(acts: &mut A, keys: &Vec<SentTransition>) {
    let Ok(injected) = acts.send_keys(keys);
    if let Injected::Short { taken, of, code } = injected {
        verbatim_log::warning!(
            Category::Keyboard,
            taken,
            of,
            code,
            "keys held back could not be passed on in full"
        );
    }
}

/// Releases each of `strokes` that Windows still has down, at Core's exit.
pub(super) fn release_at_exit<A: ShellApi<Miss = Infallible>>(acts: &mut A, strokes: &Vec<Stroke>) {
    let Ok(injected) = acts.release_at_exit(strokes);
    match injected {
        Injected::All(released) => verbatim_log::info!(
            Category::Keyboard,
            named = strokes.len(),
            released,
            "keys released at exit"
        ),
        Injected::Short { taken, of, code } => verbatim_log::warning!(
            Category::Keyboard,
            named = strokes.len(),
            taken,
            of,
            code,
            "keys released at exit could not be sent in full"
        ),
    }
}

/// Core's end's first part: its unsent keys sent, in order, with one
/// `SendInput`, none when a panic tore them; its records given back, to be
/// held until the process ends.
pub(super) fn send_unsent<A: ShellApi<Miss = Infallible>>(acts: &mut A, reducer: Reducer) -> Spent {
    let (keys, spent) = reducer.into_unsent_keys();
    if !keys.is_empty() {
        verbatim_log::info!(
            Category::Keyboard,
            keys = keys.len(),
            "Core's end sends its unsent keys"
        );
        send_keys(acts, &keys);
    }
    spent
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::num::NonZeroU32;

    use verbatim_core_rewrite::commands::Resolved;
    use verbatim_core_rewrite::{Input, KeySpeech, Press, Reducer, probe};
    use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
    use verbatim_model::{KeySeq, Pid, ReaderSettings};
    use verbatim_protocol::peer::{ProcessRun, Time};
    use verbatim_recording::utf16::Utf16;
    use verbatim_windows_calls::api::{Injected, Objects, ShellApi, Signalled, TestFault};

    /// A `ShellApi` that keeps the keys each act is given, and makes no
    /// other act.
    #[derive(Default)]
    struct Kept {
        sent: Vec<Vec<SentTransition>>,
    }

    impl Objects for Kept {
        type Element = Infallible;
        type Range = Infallible;
        type Object = Infallible;
        type Ia2 = Infallible;
        type Process = Infallible;
        type Request = Infallible;
        type Walker = Infallible;
        type Condition = Infallible;
        type Pattern = Infallible;
        type Ending = Infallible;
        type Blob = Vec<u8>;
        type Miss = Infallible;
    }

    impl ShellApi for Kept {
        fn ready(&mut self, _: &Utf16) -> Result<Signalled, Infallible> {
            panic!("the end sets no ready event")
        }

        fn fault(&mut self, _: &TestFault) -> Result<(), Infallible> {
            panic!("the end acts no fault")
        }

        fn send_keys(&mut self, keys: &Vec<SentTransition>) -> Result<Injected, Infallible> {
            self.sent.push(keys.clone());
            Ok(Injected::All(u32::try_from(keys.len()).unwrap()))
        }

        fn release_at_exit(&mut self, _: &Vec<Stroke>) -> Result<Injected, Infallible> {
            panic!("the end releases nothing at an exit")
        }
    }

    fn stroke(vk: u16, sequence: u32) -> Stroke {
        Stroke {
            vk,
            scan_code: 0,
            extended: false,
            sequence,
        }
    }

    fn reducer() -> Reducer {
        let own = ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        };
        Reducer::new(
            Time(1_000),
            &ReaderSettings::default(),
            own,
            NonZeroU32::MIN,
            verbatim_core_rewrite::Integrity::Level(0x2000),
        )
    }

    /// Core's end sends its unsent keys, a held Down with Control's press
    /// and release behind it, in order, with one `SendKeys` act.
    #[test]
    fn the_end_sends_the_unsent_keys_through_one_act() {
        let mut reducer = reducer();
        let down = HeldStroke {
            stroke: stroke(0x28, 1),
            modifiers: Vec::new(),
        };
        let waits = probe::Job::new("waits", |mut cx| async move {
            cx.sleep(std::time::Duration::from_secs(60)).await;
            Ok(())
        });
        let press = Press::new(
            KeySeq::new(1),
            Some(down.clone()),
            Time(1_000),
            KeySpeech::Untouched,
            false,
        );
        let control = |pressed, sequence| Input::Deferred {
            stroke: stroke(0x11, sequence),
            pressed,
        };
        for input in [
            Input::Time,
            Input::Pressed(press, Resolved::Runs(waits.into())),
            control(true, 2),
            control(false, 3),
        ] {
            let _ = reducer.step(input, Time(1_000));
        }
        let mut kept = Kept::default();
        let _held = super::send_unsent(&mut kept, reducer);
        let control = |pressed, sequence| SentTransition::Deferred {
            stroke: stroke(0x11, sequence),
            pressed,
        };
        assert_eq!(
            kept.sent,
            [vec![
                SentTransition::Held(down),
                control(true, 2),
                control(false, 3)
            ]]
        );
    }

    /// An end with no unsent keys makes no act.
    #[test]
    fn an_end_with_no_unsent_keys_sends_nothing() {
        let mut kept = Kept::default();
        let _held = super::send_unsent(&mut kept, reducer());
        assert_eq!(kept.sent, Vec::<Vec<SentTransition>>::new());
    }
}
