//! Scenarios as files: the scenario
//! file parsed into types that hold only a valid scenario ([`scenario`]),
//! the speech files written beside it ([`speech`]), the snapshot written
//! from what Verbatim said ([`accept`]), the comparison of what a run or its
//! recording said with that snapshot ([`held`]), the walk that finds every
//! scenario with the checks on its files ([`files`]). It builds on every
//! host and runs nothing; `verbatim-e2e` runs scenarios.
//!
//! Tier: tool. A scenario file is `<feature>/scenarios/<name>.scenario`, under Core's features or the built-in extensions, and its recordings and speech files are in the folder `<name>` beside it. Start reading at `scenario::Scenario::parse`; `files::check` is a step of `cargo xtask ci`. The end-to-end suite's type for a run's lifecycle is `verbatim-e2e`'s `ScenarioRun`, not this crate's `Scenario`.
//!
//! - A `Scenario` holds only what is valid: every step has its evidence, and `front` names a fixture the scenario has.
//! - An `await-front` names a window by its program and its title, neither of them empty ([`scenario::AwaitedWindow`]). A `key-down` holds one key ([`scenario::Key`]) until a later `key-up`, which every scenario has, and is refused where no fixture opens a window for it to go to.
//! - `start-reader`, `quit-reader` and `until exit` are refused out of their place.
//! - A step `until saved` names a setting and a value of its kind, as the settings' own types read them (`scenario::Saved`), and NVDA saves none as it changes, so its scenario says `reference none`.
//! - A field `setting` has both readers start with a setting, named the same way; in a scenario NVDA runs, NVDA has it too (`verbatim_settings::nvda::given`). A field `settings-file` has Verbatim find a file that nothing can write over ([`scenario::SettingsFile`]).
//! - A `start body` scenario says `reference none` and opens at most one fixture, a text box, the one its reader starts on.
//! - A scenario with a `theme` says `reference none`; the theme is the folder of that name beside it, checked with its files.
//! - What a run said is held to its snapshot by one comparison, `held::Held`, which the live run (`verbatim-e2e`) and a recording of one (`verbatim-scenario-replay`) both use: a step's speech whole, on a world every step before it met too.
//! - A `fault` is a step of its own, ending `until handled`, in a scenario that says `reference none`, starts the reader before the body and opens a fixture (Claude, 2026-12-20). It is a fault in Core or a crash of Verbatim's readers of one kind, `scenario::Fault`. An `unheard` step, in such a scenario too, does a `front` or a `press` while the focus listener is suspended and then crashes the listener, so that no listener tells of it; it ends alone, on the agent's evidence.
//! - A `reload` is a step's first action, in such a scenario too: it gives one of Verbatim's own modules the rules of a file beside the scenario. Its `then` actions come during the reload.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

pub mod accept;
pub mod files;
pub mod held;
pub mod scenario;
pub mod speech;
pub mod text;
