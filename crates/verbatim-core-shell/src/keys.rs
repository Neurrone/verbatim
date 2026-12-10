//! The keyboard hook in Core's process: `verbatim-input-windows`' hook
//! thread, deciding every key against the gesture table and telling Core
//! each key it takes something from through Core's ring, behind the key's
//! effect on speech, which it posts to the speech queue's port itself
//! (`books/dev/src/reference/crates/verbatim-input-windows.md`, "Core's
//! ports"). Core resolves each key as it takes it
//! ([`crate::Steps::key`]).

use std::sync::Arc;

use verbatim_config::Settings;
use verbatim_core_rewrite::features::gui::SHOW_GUI;
use verbatim_input::{DecisionConfig, FromHook, Tables};
use verbatim_input_windows::{ForegroundView, InputHook, KeyPorts, KeyRecords, LastKey};
use verbatim_model::GestureId;
use verbatim_process::link::RingPoster;
use verbatim_process::port_queue::Poster;
use verbatim_recording::recorder::Stamped;
use verbatim_speech::QueueItem;

/// How many keys Core's ring holds before the hook keeps the rest on its
/// own thread for the next key: far more than a hand can press while
/// Core's thread is busy.
pub const RING_KEYS: usize = 1024;

/// What the hook is started with, read from the settings at start.
#[derive(Debug)]
pub struct KeysStart {
    config: DecisionConfig,
    tables: Tables,
}

impl KeysStart {
    /// The hook as `settings` configure it: the Verbatim modifier keys,
    /// NVDA's two speech interrupt settings and the keyboard layout.
    ///
    /// # Errors
    ///
    /// The error of a gesture name that does not parse, a defect.
    pub fn new(settings: &Settings) -> std::io::Result<Self> {
        let keyboard = &settings.keyboard;
        // The menu's gesture, which the hook swallows, is Core's command's.
        let menu = GestureId::parse(SHOW_GUI).map_err(std::io::Error::other)?;
        Ok(Self {
            config: DecisionConfig {
                keys: settings.verbatim_keys,
                interrupt_for_characters: keyboard.speech_interrupt_for_characters,
                interrupt_for_enter: keyboard.speech_interrupt_for_enter,
                ..DecisionConfig::default()
            },
            tables: Tables::for_layout(keyboard.layout, menu),
        })
    }
}

/// Installs the keyboard hook on its own thread, which runs at `Highest`
/// priority, telling Core through `core` and speech through `speech`, and
/// noting each key in `last_key`, which the latency ledger reads. No
/// hook view is published yet, so no key is held or deferred: Core's
/// foreground record comes with live focus.
///
/// # Errors
///
/// The error of a hook that could not be installed.
pub fn start(
    start: KeysStart,
    core: RingPoster<Stamped<FromHook>>,
    speech: Poster<QueueItem>,
    last_key: Arc<LastKey>,
) -> std::io::Result<(InputHook, Option<KeyRecords>)> {
    let KeysStart { config, tables } = start;
    InputHook::start_recorded(
        config,
        tables.gesture_map(),
        (
            KeyPorts::to_core(core, speech, last_key),
            Arc::new(ForegroundView::new()),
        ),
        verbatim_recording::recorder::get(),
    )
}
