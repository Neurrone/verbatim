//! The rig: a reducer whose every effect a test reads, its steps, and the checks
//! at its end.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use verbatim_input::RaisedGesture;
use verbatim_model::objects::FollowGroup;
use verbatim_model::{KeySeq, Pid, TraceId, TraceIds, WindowHandle};
use verbatim_protocol::cause::SeenKey;
use verbatim_protocol::peer::ProgramOf;
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::fixtures::{self, Of, Side, focus_subject};
use verbatim_protocol::peer::step::{self, Found};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppName, FromListener, FromOutpost, Id, ListenerTell, PeerGeneration, ProcessKey, ProcessRun,
    Program, ReaderOutpostTell, RequestNumber, Time,
};
use verbatim_rule_types::{Module, ModuleName, Origin, RulesGeneration};
use verbatim_settings::SpeechConfig;

use super::effects::{Said, at, decision, outpost_ended};
use super::inputs::{node_found, vitals};
use super::names::Names;
use super::{APP, OWN, WATCHES_OWN};
use crate::machinery::jobs::tickets::{Wake, after};
use crate::machinery::jobs::work::FocusWindowRead;
use crate::machinery::reducer::SILENT_FOR;
use crate::probe::{self, Nothing};
use crate::{
    AppOutpost, BuiltInModules, Decision, Defect, Exit, GoodModule, InUse, Input, LaunchTicket,
    Peer, ReadModule, Reducer, ReducerStart,
};

/// The run of process `pid`, created first: every run a test names but
/// where two runs of one process are told apart.
pub(super) const fn run(pid: u32) -> ProcessRun {
    ProcessRun {
        pid: Pid::known(pid).expect("a process"),
        created: 1,
    }
}

/// Core's ask for its synthesizers with no speech settings.
pub(super) const ASKS_SPEECH: &str = "apply speech espeak, onecore";

/// What the shell does of Core's ask for its synthesizers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Synthesizer {
    /// Answers at once that the first asked for runs.
    RunsAtOnce,
    /// Leaves the answer to the test.
    Awaited,
}

/// Core with its shell and its peers scripted.
pub(super) struct Rig {
    pub(super) reducer: Reducer,
    pub(super) now: Time,
    pub(super) peers: BTreeMap<PeerGeneration, Side>,
    /// Every request sent, in order.
    pub(super) asked: Vec<(PeerGeneration, RequestNumber)>,
    /// The name of each child and request.
    pub(super) names: Names,
    /// What the step under way has done so far.
    did: Vec<String>,
    /// The steps whose effects went unasserted, which the rig's end fails.
    unasserted: Ledger,
    /// The decisions logged and not yet read, which the rig's end fails
    /// on: every one but a list's run.
    pub(super) decisions: Vec<Decision>,
    /// Each program whose outpost Core said ended, with why, in order, not
    /// yet read, which the rig's end fails on.
    pub(super) outposts_ended: Vec<(ProcessRun, ChildEnd)>,
    /// What the events' lists ran, in order.
    pub(super) ran: Vec<Decision>,
    /// The defects a test expects, the next last, which the rig's end fails
    /// on if any never came.
    pub(super) defects: Vec<Defect>,
    /// How many reports are to come that a job carried what it read across a
    /// commit made ahead of the queue, which the rig's end fails on if any
    /// never came.
    pub(super) carried: usize,
    /// Whether the next message a peer sends answers or follows a request
    /// that has ended, as a test says ([`Rig::late`]).
    late: bool,
    /// The peers that answer no ping by themselves.
    pub(super) silent: BTreeSet<PeerGeneration>,
    /// The listeners that do not answer by themselves the `Barrier` that
    /// follows their desktop registration, which is shown.
    pub(super) deaf: BTreeSet<PeerGeneration>,
    /// The listeners asked that `Barrier` already: every later one is the
    /// harness's.
    pub(super) registering: BTreeSet<PeerGeneration>,
    /// The generation of the rules each listener and outpost was last told.
    pub(super) rules: BTreeMap<PeerGeneration, RulesGeneration>,
    /// The ticket of the modules a reload has read, until the test answers.
    pub(super) modules_read: Option<crate::ModulesTicket>,
    /// What the others have yet to answer.
    pub(super) owed: Vec<(PeerGeneration, Said)>,
    /// What Core's shell has yet to step, the first first.
    pub(super) shell: VecDeque<Input>,
    /// The programs whose opening the shell finds gone.
    pub(super) unopenable: BTreeSet<u32>,
    /// The programs whose opening the shell leaves for the test to answer.
    pub(super) held_opens: BTreeSet<u32>,
    /// The integrity level the shell reads of a program as it opens it, by
    /// its id, where it is not [`INTEGRITY`](super::INTEGRITY).
    pub(super) levels: BTreeMap<u32, crate::Integrity>,
    /// The children whose exit the shell does not step by itself once their
    /// pipe is closed.
    pub(super) lingering: BTreeSet<PeerGeneration>,
    /// The outposts launched with no program, whose launch the shell steps
    /// by itself unless `hold_pool`.
    pub(super) pooled: BTreeSet<PeerGeneration>,
    /// The launches the shell has not stepped, by their generations.
    pub(super) launches: BTreeMap<PeerGeneration, LaunchTicket>,
    /// Whether the shell leaves the pool's launches unstepped.
    pub(super) hold_pool: bool,
    /// What the last batch sent names, and the window it is judged by.
    pub(super) named: Vec<Id>,
    pub(super) judged: Option<WindowHandle>,
    /// Of each request of steps, whether each step reads what is asked of a
    /// focus alone ([`crate::features::FocusAloneRead`]), and of the batch whose
    /// request is being noted.
    pub(super) focus_reads: BTreeMap<RequestNumber, Vec<bool>>,
    pub(super) focus_reads_of: Vec<bool>,
    /// The ids each request listed as held, in the order sent.
    pub(super) listed: Vec<Vec<Id>>,
    /// Each request's deadline, in the order sent.
    pub(super) deadlines: Vec<Option<Time>>,
    /// Where the last walk up the tree asked for stops.
    pub(super) until: Option<String>,
    /// The steps of the last request that has any, as Core wrote them.
    pub(super) steps_asked: Vec<String>,
    /// The last walk down the tree asked: its subject and its walk.
    pub(super) descended: Option<String>,
    /// What the last walk up goes by, the node it ends at and its most nodes,
    /// as Core wrote them.
    pub(super) ends_at: Option<String>,
    /// The verdicts the last walk sent was given.
    pub(super) verdicts: Option<String>,
    /// The last read step asked, or the path of the last step along one, as it shows, or whether the last comparison
    /// of selections asks for the whole of the new one.
    pub(super) read: Option<String>,
    /// Where the last step asked that reads units of text reads from, as it shows.
    pub(super) text_at: Option<String>,
    /// The requests each check asked about.
    pub(super) checked: Vec<Vec<RequestNumber>>,
    /// The check the shell has yet to answer.
    pub(super) asked_of: Option<Vec<(RequestNumber, WindowHandle)>>,
    /// The windows that are hung.
    pub(super) hung: Vec<WindowHandle>,
    /// The last blocking work.
    pub(super) work: Option<RequestNumber>,
    /// Whether the shell answers no check by itself.
    pub(super) stalled: bool,
    /// The last utterance's `latest_key`.
    pub(super) latest_key: KeySeq,
    /// Its last key, as the latency line times it.
    pub(super) last_key: SeenKey,
    /// How each thing said or played was to be heard, in order, the exit sound
    /// last.
    pub(super) renderings: Vec<verbatim_settings::Rendering>,
    /// What each utterance's saying job handed speech, in order.
    pub(super) unsaid: Vec<verbatim_protocol::path::Unsaid>,
    /// Each decision logged with its trace, in order.
    pub(super) logged: Vec<(Option<TraceId>, Decision)>,
    /// The trace of each sound played, in order.
    pub(super) played: Vec<TraceId>,
    /// Each settings file Core had saved, in order.
    pub(super) saved: Vec<verbatim_settings::Settings>,
    /// The rules of each table the keyboard hook was given, in order.
    pub(super) key_rules: Vec<verbatim_input::HookRules>,
    /// What the settings dialog was last told to show.
    pub(super) dialog: Option<verbatim_settings::dialog::Shown>,
    /// Each entry Core said started, in order.
    pub(super) started: Vec<crate::Started>,
    /// Each gesture's line with its trace, in order.
    pub(super) gestures: Vec<(Option<TraceId>, RaisedGesture)>,
    /// The trace of each request sent to a child and each blocking work
    /// begun, in order.
    pub(super) sent_on: Vec<TraceId>,
    /// The ids its readers give the events they tell, and those given, in
    /// order.
    tells: TraceIds,
    pub(super) told: Vec<TraceId>,
    /// The last step's time, which the next may not precede, as no clock's
    /// can.
    stepped: Time,
    /// What the shell does of Core's ask for its synthesizers.
    pub(super) synthesizer: Synthesizer,
    /// The number of the last ask for an audio device.
    pub(super) device_asked: Option<RequestNumber>,
    /// The number of the last ask for a synthesizer or its values.
    pub(super) speech_asked: Option<RequestNumber>,
    /// What is in use.
    pub(super) front: Option<InUse>,
    /// What the shell answers the foreground steps' read of the window in
    /// front with, at once; `None` leaves the work begun for the test to
    /// answer.
    pub(super) in_front: Option<crate::machinery::jobs::work::FocusWindowRead>,
    /// Each foreground steps' read that gave no object, in order.
    pub(super) no_foreground: Vec<crate::machinery::reducer::NoObject>,
}

/// The settings file with `speech` and all else at its default.
pub(super) fn file_with(speech: SpeechConfig) -> verbatim_settings::Settings {
    let mut file = verbatim_settings::Settings::default();
    file.per_profile.speech = speech;
    file
}

/// The program `key` with the name the tests' readers read with it: `app` and
/// its id, and none for one no one can open.
pub(super) fn named(key: ProcessKey) -> Program {
    let name = match key {
        ProcessKey::Run(run) => AppName::of(&format!("app{}", run.pid.get())),
        ProcessKey::Unopenable(_) => AppName::NotRead,
    };
    Program { key, name }
}

/// The rules a rig starts with, unless its test gives others: a window class
/// read through each API with no question, and two seen as others. What tells of an outpost's rules
/// leaves these out ([`IS_THE_RIGS`]).
pub(super) const RULES: &str = r#"
applications = "any"
[[window-rules]]
id = "rig-edit"
[window-rules.match]
unwrapped-window-class = "TEdit"
[window-rules.action]
read-class-as = "Edit"
[[window-rules]]
id = "rig-tree"
[window-rules.match]
unwrapped-window-class = "TTreeView"
[window-rules.action]
read-class-as = "SysTreeView32"
[[window-rules]]
id = "rig-uia"
[window-rules.match]
window-class = ["RAIL_WINDOW", "RichEditD2DPT"]
[window-rules.action]
read-with = "uia"
[[window-rules]]
id = "rig-msaa"
[window-rules.match]
window-class = ["Edit", "SysTreeView32", "Button", "MozillaWindowClass", "msctls_progress32"]
[window-rules.action]
read-with = "msaa"
"#;

/// How the name of each of the rig's own rules begins.
pub(super) const IS_THE_RIGS: &str = "rig-";

/// The module `name`, of the file `text`, as Core starts with it.
pub(super) fn module_of(name: &str, text: &str) -> BTreeMap<ModuleName, Arc<Module>> {
    let origin = Origin::BuiltIn;
    let loaded = verbatim_extension_rules::load(text, origin, &crate::Core::supported());
    let (module, _) = loaded.expect("a good file").held();
    let name = ModuleName::new(name).expect("a module's name");
    BTreeMap::from([(name, Arc::new(module))])
}

/// The module of the rig's own [`RULES`], as its file is read, at the start and
/// at a reload.
pub(super) fn rigs_module() -> ReadModule {
    let module = module_of("rig", RULES).pop_first();
    let (name, module) = module.expect("the rig's module");
    let good = GoodModule::new(name, Arc::unwrap_or_clone(module), Vec::new());
    ReadModule::new("rig".to_owned(), Ok(good))
}

/// A window of `facts`, as Core's shell reads one that `program` both serves and
/// owns.
pub(super) fn found(facts: Box<WindowFacts>, program: Program) -> crate::WindowRead {
    crate::WindowRead::Found {
        facts,
        owner: ProgramOf::Owner(program.clone()),
        program,
    }
}

/// The same, as the window in front.
pub(super) fn in_front(facts: Box<WindowFacts>, program: Program) -> FocusWindowRead {
    FocusWindowRead::Program {
        facts,
        owner: ProgramOf::Owner(program.clone()),
        program,
    }
}

impl Rig {
    /// Core as it starts, whose shell finds its own program gone as it
    /// opens it, so that no outpost of its own runs and it keeps no outposts
    /// with no program: the tests of anything but the pool and readiness
    /// see only the children they run.
    pub(super) fn new() -> Self {
        Self::at_level(crate::Integrity::Level(super::INTEGRITY))
    }

    /// The same, Core's shell having read Core's own integrity level as
    /// `own` at its start.
    pub(super) fn at_level(own: crate::Integrity) -> Self {
        Self::speaking_at(own, SpeechConfig::default())
    }

    /// The same, with speech's settings `speech`.
    fn speaking_at(own: crate::Integrity, speech: SpeechConfig) -> Self {
        let mut rig = Self::starting(ReducerStart {
            settings: file_with(speech),
            own_integrity: own,
            ..ReducerStart::of_test()
        });
        rig.unopenable.insert(OWN.pid.get());
        let did = [
            ASKS_SPEECH,
            "play Start",
            "launch Listener",
            "open 7",
            WATCHES_OWN,
        ];
        assert_eq!(rig.step(Input::Time), did);
        assert_eq!(rig.decided(), ["not opened 7.1 Gone"]);
        rig
    }

    /// The same, with each of `apps`' outposts up, in order.
    #[track_caller]
    pub(super) fn with(apps: &[AppOutpost]) -> Self {
        let mut rig = Self::new();
        for app in apps {
            rig.up(*app);
        }
        rig
    }

    /// The same, with the listener up before the outposts.
    #[track_caller]
    pub(super) fn listening_with(apps: &[AppOutpost]) -> Self {
        Self::speaking_with(SpeechConfig::default(), apps)
    }

    /// The same, with speech's settings `speech`.
    #[track_caller]
    pub(super) fn speaking_with(speech: SpeechConfig, apps: &[AppOutpost]) -> Self {
        let mut rig = Self::speaking_at(crate::Integrity::Level(super::INTEGRITY), speech);
        rig.listening();
        for app in apps {
            rig.records(*app);
            rig.up(*app);
        }
        rig
    }

    /// The same, with Core's own level read as `own`, and `app`'s outpost
    /// up with its program's level read as `level`.
    #[track_caller]
    pub(super) fn listening_at(
        own: crate::Integrity,
        app: AppOutpost,
        level: crate::Integrity,
    ) -> Self {
        let mut rig = Self::at_level(own);
        rig.levels.insert(app.run().pid.get(), level);
        rig.listening();
        rig.records(app);
        rig.up(app);
        rig
    }

    /// Core records `app`'s program, as the listener's `Process` or the
    /// drain's read of one of its windows records it, and has its exit
    /// watched.
    #[track_caller]
    fn records(&mut self, app: AppOutpost) {
        let process = FromListener::Process(ProcessKey::Run(app.run()));
        let watched = format!(
            "watch {} created {}",
            app.run().pid.get(),
            app.run().created
        );
        assert_eq!(self.tells(process), [watched]);
    }

    /// Core as it starts, its own outpost and its two outposts with no
    /// program up, each ready as it is launched.
    pub(super) fn pooled() -> Self {
        Self::starting_pooled(SpeechConfig::default()).pool_up(ASKS_SPEECH)
    }

    /// Core before its first step, with speech's settings `speech`.
    pub(super) fn starting_pooled(speech: SpeechConfig) -> Self {
        Self::starting_from(file_with(speech))
    }

    /// Core before its first step, with the settings file `file`.
    pub(super) fn starting_from(file: verbatim_settings::Settings) -> Self {
        Self::starting(ReducerStart {
            settings: file,
            ..ReducerStart::of_test()
        })
    }

    /// Core's first step, which asks speech for its synthesizers as `asks`
    /// says before all else, and once.
    #[track_caller]
    pub(super) fn pool_up(self, asks: &str) -> Self {
        let mut rig = self;
        let did = [
            asks,
            "play Start",
            "launch Listener",
            "open 7",
            WATCHES_OWN,
            "launch Outpost",
            "assign 7",
            "launch Outpost",
            "launch Outpost",
        ];
        assert_eq!(rig.step(Input::Time), did);
        assert_eq!(rig.reducer.pool(), (2, 2));
        rig
    }

    /// Core before its first step, started from `start`, its own process
    /// [`OWN`].
    pub(super) fn starting(start: ReducerStart) -> Self {
        let modules = if start.modules == BuiltInModules::none() {
            BuiltInModules::Listed(vec![rigs_module()])
        } else {
            start.modules
        };
        let start = ReducerStart {
            own: OWN,
            modules,
            ..start
        };
        Self {
            reducer: Reducer::new(Time(0), start),
            now: Time(0),
            peers: BTreeMap::new(),
            asked: Vec::new(),
            focus_reads: BTreeMap::new(),
            focus_reads_of: Vec::new(),
            names: Names::default(),
            did: Vec::new(),
            unasserted: Ledger::default(),
            decisions: Vec::new(),
            outposts_ended: Vec::new(),
            ran: Vec::new(),
            defects: Vec::new(),
            carried: 0,
            late: false,
            silent: BTreeSet::new(),
            deaf: BTreeSet::new(),
            registering: BTreeSet::new(),
            rules: BTreeMap::new(),
            modules_read: None,
            owed: Vec::new(),
            shell: VecDeque::new(),
            unopenable: BTreeSet::new(),
            held_opens: BTreeSet::new(),
            levels: BTreeMap::new(),
            lingering: BTreeSet::new(),
            pooled: BTreeSet::new(),
            launches: BTreeMap::new(),
            hold_pool: false,
            named: Vec::new(),
            judged: None,
            deadlines: Vec::new(),
            until: None,
            steps_asked: Vec::new(),
            listed: Vec::new(),
            descended: None,
            ends_at: None,
            verdicts: None,
            read: None,
            text_at: None,
            checked: Vec::new(),
            asked_of: None,
            hung: Vec::new(),
            work: None,
            stalled: false,
            latest_key: KeySeq::NONE_YET,
            last_key: SeenKey::NoneYet,
            renderings: Vec::new(),
            unsaid: Vec::new(),
            logged: Vec::new(),
            played: Vec::new(),
            saved: Vec::new(),
            key_rules: Vec::new(),
            dialog: None,
            started: Vec::new(),
            gestures: Vec::new(),
            sent_on: Vec::new(),
            tells: TraceIds::new(fixtures::TRACE.origin()),
            told: Vec::new(),
            stepped: Time(0),
            synthesizer: Synthesizer::RunsAtOnce,
            device_asked: None,
            speech_asked: None,
            front: None,
            in_front: Some(crate::machinery::jobs::work::FocusWindowRead::Gone),
            no_foreground: Vec::new(),
        }
    }

    /// What the step under way did.
    #[track_caller]
    pub(super) fn done(&mut self) -> Did {
        Did {
            lines: std::mem::take(&mut self.did),
            asserted: Cell::new(false),
            at: Location::caller(),
            unasserted: Rc::clone(&self.unasserted.0),
        }
    }

    /// Hands Core `input`.
    #[track_caller]
    pub(super) fn step(&mut self, input: Input) -> Did {
        self.run(input);
        self.done()
    }

    /// Hands Core `input`, as part of the step under way.
    ///
    /// # Panics
    ///
    /// When the step dropped a launched child's open pipe undischarged
    /// ([`stray`]).
    pub(super) fn run(&mut self, input: Input) {
        assert!(self.now >= self.stepped, "a step earlier than the last");
        self.stepped = self.now;
        let strayed = STRAYED.get();
        let (effects, end) = self.reducer.step(input, self.now).into_parts();
        for effect in effects {
            if let Some(line) = self.effect(effect) {
                self.did.push(line);
            }
        }
        let exits = end.map(|exit| match exit {
            Exit::Quit(sounded) => {
                assert_eq!(sounded.earcon(), verbatim_model::Earcon::Exit);
                self.renderings.push(sounded.rendering());
                "exit with the exit sound"
            }
            Exit::QuitUnsounded(_) => "quit with no sound",
            Exit::Replaced(_) => "exit silently",
        });
        self.did.extend(exits.map(str::to_owned));
        // The count is modular by intent: only its change is read.
        let dropped = STRAYED.get().wrapping_sub(strayed);
        assert_eq!(
            dropped, 0,
            "Core dropped a launched child's open pipe undischarged"
        );
        while let Some((peer, said)) = self.owed.pop() {
            self.sending(peer, said);
        }
        while let Some(input) = self.shell.pop_front() {
            self.run(input);
        }
        if !self.stalled {
            self.answer_check();
        }
    }

    /// The shell answers the check asked of it.
    pub(super) fn answer_check(&mut self) {
        if let Some(windows) = self.asked_of.take() {
            let hung = windows.into_iter();
            let hung = hung.filter(|(_, window)| self.hung.contains(window));
            let hung = hung.map(|(number, _)| number).collect();
            self.run(Input::Checked(hung, self.front));
        }
    }

    /// Lets time pass, waking Core when it asked. Only a peer run again at
    /// once, after the wake that ended it, wakes it twice at one time.
    #[track_caller]
    pub(super) fn pass(&mut self, time: Duration) -> Did {
        self.passing(time);
        self.done()
    }

    /// Lets time pass, as part of the step under way.
    fn passing(&mut self, time: Duration) {
        let end = after(self.now, time);
        let mut woken = None;
        while let Some(at) = self
            .reducer
            .next_due()
            .map(Wake::at)
            .filter(|at| *at <= end)
        {
            assert!(at >= self.now, "a wake in the past");
            self.now = at;
            let did = self.did.len();
            self.run(Input::Time);
            if woken.replace(at) == Some(at) {
                let mut did = self.did[did..].iter();
                let served = did.any(|it| it.starts_with("open ") || it.starts_with("launch "));
                // A due's job asks for a pump, whose timer is later.
                let later = self.reducer.next_due().is_none_or(|due| due.at() > at);
                assert!(served || later, "a needless wake");
            }
        }
        self.now = end;
    }

    /// `from` sends `said`, as part of the step under way: of a request
    /// still open unless the test said it is late ([`Self::late`]).
    #[track_caller]
    pub(super) fn sending(&mut self, from: PeerGeneration, said: Said) {
        let said = self.begun(said);
        let side = self.peers.entry(from).or_default();
        let late = std::mem::take(&mut self.late);
        let (open, input) = match said {
            Said::Listener(mut message) => {
                let of = Of::listener(&message);
                (side.send(&mut message, of), Input::Listener(from, message))
            }
            Said::Outpost(mut message) => {
                let of = Of::outpost(&message);
                (side.send(&mut message, of), Input::Outpost(from, message))
            }
        };
        assert_eq!(
            open, !late,
            "a message of a request open only when the test does not call it late"
        );
        self.run(input);
    }

    /// `said`, whose event, if it tells one, begins a trace of its own, as
    /// each does in its reader.
    fn begun(&mut self, mut said: Said) -> Said {
        let trace = match &mut said {
            Said::Listener(FromListener::Event { tell, .. }) => match &mut **tell {
                ListenerTell::WinEvent(tell) => &mut tell.stamp.trace,
                ListenerTell::UiaFocus(tell) => &mut tell.stamp.trace,
                ListenerTell::Uia { tell, .. } => &mut tell.stamp.trace,
                ListenerTell::UiaInNoWindow(tell) => &mut tell.stamp.trace,
                ListenerTell::Hung(tell) => &mut tell.stamp.trace,
            },
            Said::Outpost(FromOutpost::Event { tell, .. }) => match &mut **tell {
                ReaderOutpostTell::Uia(tell) => &mut tell.stamp.trace,
                ReaderOutpostTell::Terminal(tell) => &mut tell.stamp.trace,
                ReaderOutpostTell::Hung(tell) => &mut tell.stamp.trace,
            },
            Said::Listener(
                FromListener::Answer(_) | FromListener::Process(_) | FromListener::RulesInUse(_),
            )
            | Said::Outpost(FromOutpost::Answer(_)) => return said,
        };
        *trace = self.tells.next();
        self.told.push(*trace);
        said
    }

    /// The next message a peer sends answers or follows a request that has
    /// ended, as one crossing Core's cancel does.
    pub(super) fn late(&mut self) -> &mut Self {
        self.late = true;
        self
    }

    /// The decisions logged since this was last asked, every one but a
    /// list's run, each as a line ([`decision`]).
    pub(super) fn decided(&mut self) -> Vec<String> {
        let decisions = std::mem::take(&mut self.decisions);
        self.lines(&decisions)
    }

    /// Decisions a test expects, as [`Self::decided`] gives them.
    pub(super) fn lines(&self, decisions: &[Decision]) -> Vec<String> {
        let last = self.reducer.core().last_minted();
        let line = |it| decision(&self.names, last, it);
        decisions.iter().map(line).collect()
    }

    /// The name of the request `number`, as in a decision's line.
    pub(super) fn request(&self, number: RequestNumber) -> String {
        let last = self.reducer.core().last_minted();
        self.names.request(number, last)
    }

    /// The outposts Core said ended since this was last asked, each as a
    /// line ([`outpost_ended`]).
    pub(super) fn ended(&mut self) -> Vec<String> {
        let ended = std::mem::take(&mut self.outposts_ended);
        ended.iter().map(outpost_ended).collect()
    }

    /// The generation that serves `peer`.
    pub(super) fn generation(&self, peer: impl Into<Peer>) -> PeerGeneration {
        self.reducer.serving(peer.into()).expect("it is served")
    }

    /// The ids `peer` keeps, as of a message sent to it now.
    #[track_caller]
    pub(super) fn kept(&mut self, peer: impl Into<Peer>) -> Vec<Id> {
        let peer = peer.into();
        let to = self.generation(peer);
        self.silent.insert(to);
        self.passing(SILENT_FOR);
        self.answering(peer, vitals(0));
        self.asked.pop();
        self.silent.remove(&to);
        let did = self.done();
        assert_eq!(did, [format!("ask {} Ping", self.name(to))]);
        self.keeps(peer)
    }

    /// The ids `peer` keeps, as of the last message sent to it.
    pub(super) fn keeps(&self, peer: impl Into<Peer>) -> Vec<Id> {
        let kept = &self.peers[&self.generation(peer)].kept;
        kept.keys().copied().collect()
    }

    /// What woke the probe's record, since this was last asked.
    #[track_caller]
    pub(super) fn woke(&mut self) -> Vec<crate::probe::Woke> {
        self.read(|core| core.features.probe.take_woke())
    }

    /// Commits a focus on node 9 of the application, in window 1, found and
    /// watched, through the fixture writer: the focus a caret key acts on.
    /// The tests of the jobs that run after a focus start from it, so that
    /// what they assert does not depend on the focus job's reads and speech;
    /// the tests of the focus job drive it with [`first`](super::inputs::first) and [`gains`](super::inputs::gains).
    pub(super) fn focus_app(&mut self) {
        let asked = self.probe(|mut cx| async move {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
            let found = cx.ask(&at(APP, 1), read.with_node()).await?;
            let Found { node, window, .. } = found;
            cx.watch(&node, FollowGroup::Base, probe::watched)
                .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
            Ok(())
        });
        assert_eq!(asked, ["ask 40 Read"]);
        assert_eq!(self.answer(APP, node_found(9)), ["ask 40 Follow"]);
    }

    /// Whether no job runs or waits.
    pub(super) fn idle(&self) -> bool {
        let dump = self.reducer.dump();
        dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty()
    }
}

impl Drop for Rig {
    /// The test's end: every decision and outpost ending was read, and
    /// every defect expected came.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let decisions = self.lines(&self.decisions);
        let ended: Vec<_> = self.outposts_ended.iter().map(outpost_ended).collect();
        let unread = (decisions, ended, &self.defects);
        assert_eq!(self.carried, 0, "reports of facts carried across a commit");
        assert!(
            unread.0.is_empty() && unread.1.is_empty() && unread.2.is_empty(),
            "decisions, outpost endings and expected defects no test read: {unread:#?}"
        );
    }
}

/// The effects of a step of the [`Rig`], each as a line, in order, which a
/// test asserts. A step dropped with effects no
/// assertion read is noted in the rig's [`Ledger`], which fails the test
/// at the rig's end.
#[must_use = "a step's effects are asserted"]
pub(super) struct Did {
    pub(super) lines: Vec<String>,
    asserted: Cell<bool>,
    /// The test's line that made the step.
    at: &'static Location<'static>,
    unasserted: Rc<RefCell<Vec<String>>>,
}

impl Did {
    /// Asserts the step did nothing.
    #[track_caller]
    pub(super) fn nothing(self) {
        assert_eq!(self, [""; 0]);
    }

    /// What the step said, all that its test asserts of it.
    pub(super) fn said(self) -> Vec<String> {
        self.asserted.set(true);
        let said = self.lines.iter().filter(|line| line.starts_with("say "));
        said.cloned().collect()
    }

    /// All that the step did, for a test that asserts it in parts.
    pub(super) fn all(self) -> Vec<String> {
        self.asserted.set(true);
        self.lines.clone()
    }

    /// This step's effects followed by `then`'s, to be asserted together.
    pub(super) fn and(self, then: Did) -> Did {
        self.asserted.set(true);
        then.asserted.set(true);
        let mut lines = self.lines.clone();
        lines.extend_from_slice(&then.lines);
        drop(then);
        Did {
            lines,
            asserted: Cell::new(false),
            at: self.at,
            unasserted: Rc::clone(&self.unasserted),
        }
    }

    /// Adds `then`'s effects after this step's, to be asserted together.
    pub(super) fn push(&mut self, then: Did) {
        then.asserted.set(true);
        self.lines.extend_from_slice(&then.lines);
        drop(then);
    }

    /// Whether the step did exactly `expected`; it counts as asserted.
    fn is(&self, expected: &[&str]) -> bool {
        self.asserted.set(true);
        self.lines
            .iter()
            .map(String::as_str)
            .eq(expected.iter().copied())
    }
}

thread_local! {
    /// How many launched children's open pipes were dropped undischarged on
    /// this thread ([`stray`]).
    static STRAYED: Cell<u64> = const { Cell::new(0) };
}

/// The rig's [`crate::Open`] drop hook: counts the drop, which the step
/// under way fails on ([`Rig::run`]). A test's end drops what Core holds, as
/// Core's process ends without closing its pipes, and is not checked.
pub(super) fn stray(_: PeerGeneration) {
    // The count is modular by intent: only whether it moved is read.
    STRAYED.set(STRAYED.get().wrapping_add(1));
}

impl Drop for Did {
    fn drop(&mut self) {
        if self.asserted.get() {
            return;
        }
        if self.lines.is_empty() {
            return;
        }
        let line = format!("{}: {:?}", self.at, self.lines);
        self.unasserted.borrow_mut().push(line);
    }
}

impl fmt::Debug for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.lines.fmt(f)
    }
}

impl<const N: usize> PartialEq<[&str; N]> for Did {
    fn eq(&self, expected: &[&str; N]) -> bool {
        self.is(expected)
    }
}

impl<const N: usize> PartialEq<[String; N]> for Did {
    fn eq(&self, expected: &[String; N]) -> bool {
        self.is(&expected.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

impl PartialEq<Vec<String>> for Did {
    fn eq(&self, expected: &Vec<String>) -> bool {
        self.is(&expected.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

impl PartialEq<[&str]> for Did {
    fn eq(&self, expected: &[&str]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<&[&str]> for Did {
    fn eq(&self, expected: &&[&str]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<Vec<&str>> for Did {
    fn eq(&self, expected: &Vec<&str>) -> bool {
        self.is(expected)
    }
}

/// The steps of a rig whose effects no assertion read, which fail the test
/// at the rig's end.
#[derive(Default)]
struct Ledger(Rc<RefCell<Vec<String>>>);

impl Drop for Ledger {
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let unasserted = self.0.borrow();
        assert!(
            std::thread::panicking() || unasserted.is_empty(),
            "steps whose effects no assertion read: {unasserted:#?}"
        );
    }
}

/// A request's number, as a line shows it.
pub(super) fn number(number: RequestNumber) -> u64 {
    number.0.get()
}
