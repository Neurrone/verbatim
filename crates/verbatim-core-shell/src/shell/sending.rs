//! What Core's shell says of the keys it sends for Core, and what is left
//! unsent at its end, sent through the `ShellApi` act that records it
//! (ADR 0010, "The guardian"). A step's own keys are sent by the shared body
//! of Core's effects (`verbatim_core_shell_logic::effects`).

use std::convert::Infallible;

use verbatim_core_rewrite::{Reducer, Spent};
use verbatim_core_shell_logic::serve;
use verbatim_log::Category;
use verbatim_windows_calls::api::{Injected, ShellApi, Witnessed};

/// Logs any keys sent that Windows did not take, which are lost.
pub(super) fn log_sent(sent: Injected) {
    if let Injected::Short { taken, of, code } = sent {
        verbatim_log::warning!(
            Category::Keyboard,
            taken,
            of,
            code,
            "keys held back could not be passed on in full"
        );
    }
}

/// Logs what Windows took of the releases of `named` strokes, those of them
/// it still had down, at Core's exit.
pub(super) fn log_released(named: usize, released: Injected) {
    match released {
        Injected::All(released) => {
            verbatim_log::info!(Category::Keyboard, named, released, "keys released at exit");
        }
        Injected::Short { taken, of, code } => verbatim_log::warning!(
            Category::Keyboard,
            named,
            taken,
            of,
            code,
            "keys released at exit could not be sent in full"
        ),
    }
}

/// Core's end's first part ([`serve::send_unsent`]), logged; its records given
/// back, to be held until the process ends.
pub(super) fn send_unsent<A: ShellApi<Miss = Infallible> + Witnessed>(
    acts: &mut A,
    reducer: Reducer,
) -> Spent {
    let (keys_sent, spent) = serve::send_unsent(acts, reducer, |keys| {
        verbatim_log::info!(Category::Keyboard, keys, "Core's end sends its unsent keys");
    });
    if let Some(Ok(injected)) = keys_sent {
        log_sent(injected);
    }
    spent
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use verbatim_core_rewrite::{Input, Reducer, ReducerStart, sim};
    use verbatim_model::stroke::{SentTransition, Stroke};
    use verbatim_protocol::peer::Time;
    use verbatim_recording::recorder::unrecorded;
    use verbatim_recording::utf16::Utf16;
    use verbatim_windows_calls::api::{Injected, Misses, Recorded, ShellApi, Signalled, TestFault};

    /// A `ShellApi` that keeps the keys each act is given, and makes no
    /// other act.
    #[derive(Default)]
    struct Kept {
        sent: Vec<Vec<SentTransition>>,
    }

    impl Misses for Kept {
        type Miss = Infallible;
    }

    impl verbatim_windows_calls::api::Live for Kept {}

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

    fn reducer() -> Reducer {
        Reducer::new(Time(1_000), ReducerStart::of_test())
    }

    /// Core's end sends its unsent keys, a held Down with Control's press
    /// and release behind it, in order, with one `SendKeys` act.
    #[test]
    fn the_end_sends_the_unsent_keys_through_one_act() {
        let mut reducer = reducer();
        let (inputs, keys) = sim::unsent_keys(Time(1_000));
        for input in std::iter::once(Input::Time).chain(inputs) {
            let _ = reducer.step(input, Time(1_000));
        }
        let mut kept = Recorded::new(Kept::default(), unrecorded());
        let _held = super::send_unsent(&mut kept, reducer);
        assert_eq!(kept.into_api().sent, [keys.to_vec()]);
    }

    /// An end with no unsent keys makes no act.
    #[test]
    fn an_end_with_no_unsent_keys_sends_nothing() {
        let mut kept = Recorded::new(Kept::default(), unrecorded());
        let _held = super::send_unsent(&mut kept, reducer());
        assert_eq!(kept.into_api().sent, Vec::<Vec<SentTransition>>::new());
    }
}
