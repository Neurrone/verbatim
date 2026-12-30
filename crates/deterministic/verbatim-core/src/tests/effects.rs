//! What a test reads of an effect and of a decision: its name.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::mpsc::channel;
use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_model::stroke::SentTransition;
use verbatim_model::synth::{RunningSynth, SynthId, SynthRequest, Wanted};
use verbatim_model::{SegmentContent, UtteranceId, WindowHandle};
use verbatim_protocol::peer::batch::{Activate, Batch, Done, Op, Results, StepOutcome, Vitals};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures::{self, focus_subject};
use verbatim_protocol::peer::walk::{Ancestors, PathFrom};
use verbatim_protocol::peer::{
    Ask, FromListener, FromOutpost, HeldView, ListenerAsk, ListenerResult, NamesIds, NodeRef,
    NodeWindow, Outcome, OutpostAsk, OutpostResult, PeerGeneration, Plan, ProcessKey, ProcessRun,
    ProgramOf, PropertySet as _, RequestNumber, ServedBy, ToAssignedOutpost, ToListener,
    ToUnassignedOutpost, ToUnstartedListener,
};
use verbatim_protocol::speech::{SpeechAnswer, SpeechAsk};
use verbatim_rule_types::{ListenerRules, WindowRules};

use verbatim_settings::dialog::{ChangeNumber, Problem, ToDialog, WaitingKeep};
use verbatim_settings::gui::ToGui;

use super::inputs::{reasons, vitals, watched};
use super::names::Names;
use super::rig::{Did, Rig, Synthesizer, stray};
use super::{APP, INTEGRITY, OTHER, OWN, child_of};
use crate::probe::{self, Job};
use crate::{
    AppOutpost, ChildKind, Core, Cx, Decision, Defect, Effect, FocusWindow, GaveUp, Input,
    Integrity, LaunchTicket, Open, Peer, ShellAct, Speech, StartWindow, Tell, Teller, ToAudio,
    ToChild,
};

/// The rules on windows a reader is given, but for the rig's own, by name.
fn by(rules: &WindowRules) -> String {
    let ids = rules.rules.iter().map(|rule| rule.rule.id.as_str());
    let ids = ids.filter(|id| !id.starts_with(super::rig::IS_THE_RIGS));
    let ids: Vec<_> = ids.collect();
    if ids.is_empty() {
        String::new()
    } else {
        format!(" by {}", ids.join(", "))
    }
}

impl Rig {
    pub(super) fn effect(&mut self, effect: Effect) -> Option<String> {
        Some(match effect {
            Effect::Send(sending) => {
                let (to, message, judged) = sending.into_parts();
                return self.sent(to, message, judged);
            }
            Effect::ClosePipe(open) => self.close_pipe(open),
            Effect::Act(ShellAct::Launch { ticket, kind }) => self.launch(ticket, kind),
            Effect::Open(generation, run) => self.open(generation, run),
            Effect::Act(ShellAct::EndChild { generation, why }) => {
                format!("end {} {why:?}", self.name(generation))
            }
            Effect::Act(ShellAct::Watch(run)) => format!("watch {}", watched(run)),
            Effect::Speech(SpeechAsk::StopAllSpeech) => "stop all speech".to_owned(),
            Effect::Ready => "ready".to_owned(),
            Effect::Answer(answer) => {
                let said = format!("answer {}", answer.shown());
                answer.give();
                said
            }
            Effect::Reminded => "reminded".to_owned(),
            Effect::Play(sounded) => {
                self.played.push(sounded.trace());
                self.renderings.push(sounded.rendering());
                format!("play {:?}", sounded.earcon())
            }
            Effect::Tell(Tell::Gesture(trace, gesture)) => {
                self.gestures.push((trace, gesture));
                return None;
            }
            Effect::KeyTable(rules) => {
                self.key_rules.push(*rules);
                "key table".to_owned()
            }
            Effect::Act(ShellAct::Save(save)) => {
                let (settings, keep) = save.into_parts();
                self.saved.push(*settings);
                match keep {
                    None => "save".to_owned(),
                    Some(WaitingKeep::Whole(ChangeNumber(number))) => format!("save for {number}"),
                    Some(WaitingKeep::ButDevice {
                        number: ChangeNumber(number),
                        device,
                    }) => format!("save for {number}, {}", problem(&device)),
                    Some(WaitingKeep::Command(command)) => format!("save for {command:?}"),
                }
            }
            Effect::Act(ShellAct::ReadModules(ticket)) => {
                let before = self.modules_read.replace(ticket);
                assert!(before.is_none(), "one read at a time");
                "read modules".to_owned()
            }
            Effect::Act(ShellAct::Work(work)) => {
                let (number, _, work) = work.into_parts();
                self.names.works("work", number);
                self.work = Some(number);
                format!("held {work:?}")
            }
            Effect::Act(ShellAct::Audio(ToAudio::OpenDevice { request, device })) => {
                self.device_asked = Some(request);
                self.names.works("device", request);
                format!("open device {device:?}")
            }
            // Any other is shown as it is, so that a new act has no arm here.
            Effect::Act(act) => format!("{act:?}"),
            Effect::Gui(ToGui::Dialog(told)) => {
                let told = match *told {
                    ToDialog::Show { page, shown } => {
                        self.dialog = Some(shown);
                        format!("show {}", page.name)
                    }
                    ToDialog::Answer {
                        number: ChangeNumber(number),
                        shown,
                        problems,
                    } => {
                        self.dialog = Some(shown);
                        let problems = problems.iter().map(problem);
                        let told = std::iter::once(format!("answer {number}")).chain(problems);
                        told.collect::<Vec<_>>().join(", ")
                    }
                    ToDialog::Notice(notice) => format!("notice {notice:?}"),
                };
                format!("dialog {told}")
            }
            Effect::Gui(told) => format!("{told:?}"),
            Effect::Tell(Tell::OutpostEnded(run, end)) => {
                self.outposts_ended.push((run, end));
                return None;
            }
            Effect::Tell(Tell::Started(started)) => {
                self.started.push(started);
                return None;
            }
            Effect::Speech(SpeechAsk::DropStaleSpeech(utterances)) => dropped_stale(&utterances),
            Effect::Speech(SpeechAsk::ApplySpeech { request, asked }) => {
                self.speech_asked = Some(request);
                self.names.works("speech", request);
                let (applied, first) = applied(asked);
                if self.synthesizer == Synthesizer::RunsAtOnce {
                    self.shell.push_back(runs(request, &first.synthesizer.0));
                }
                applied
            }
            Effect::Say(saying) => {
                self.renderings.push(saying.rendering());
                self.latest_key = saying.key();
                self.last_key = saying.last_key();
                self.unsaid.push(saying.unsaid());
                format!("say {}", text(saying.speech()))
            }
            Effect::Press(chord) => format!("press {chord:?}"),
            Effect::SendKeys(keys) => {
                let keys = keys.iter().map(|key| match key {
                    SentTransition::Held(held) => {
                        format!("held {}", held.stroke.vk)
                    }
                    SentTransition::Deferred { stroke, pressed } => {
                        format!("{} {}", if *pressed { "down" } else { "up" }, stroke.vk)
                    }
                });
                format!("keys {}", keys.collect::<Vec<_>>().join(", "))
            }
            Effect::ReleaseAtExit(strokes) => {
                let strokes = strokes.iter().map(|stroke| stroke.vk.to_string());
                format!("release at exit {}", strokes.collect::<Vec<_>>().join(", "))
            }
            Effect::Check(windows) => {
                let checked = windows.iter().map(|(number, _)| *number);
                self.checked.push(checked.collect());
                let unanswered = self.asked_of.replace(windows);
                assert_eq!(unanswered, None, "the last check is answered");
                return None;
            }
            Effect::Work(work) => {
                let number = work.number();
                self.sent_on.push(work.trace());
                self.names.works("work", number);
                let work = work.asked();
                let foreground = matches!(
                    work,
                    crate::Asked::FocusWindow(FocusWindow(StartWindow::Foreground), _)
                );
                if let (true, Some(read)) = (foreground, self.in_front.clone()) {
                    let done = crate::WorkDone::FocusWindow(read);
                    self.shell.push_back(Input::worked(number, Ok(done)));
                } else {
                    self.work = Some(number);
                }
                format!("work {work:?}")
            }
            Effect::Tell(Tell::Decided(trace, decision)) => {
                self.logged.push((trace, decision.clone()));
                // A chain's link is in `logged` alone. A list's run, a defect and a missing foreground each go to
                // their own record; every other decision is a line a test reads.
                if let Decision::Defect(defect) = decision {
                    match self.carried.checked_sub(1) {
                        Some(left) if matches!(defect, Defect::Carried(..)) => self.carried = left,
                        _ => assert_eq!(self.defects.pop(), Some(defect)),
                    }
                } else if let Decision::NoForeground(why) = decision {
                    self.no_foreground.push(why);
                } else if matches!(
                    decision,
                    Decision::Entry { .. }
                        | Decision::Runs { .. }
                        | Decision::Unmade { .. }
                        | Decision::Refocused(_)
                ) {
                    self.ran.push(decision);
                } else if !matches!(decision, Decision::Joined(_)) {
                    self.decisions.push(decision);
                }
                return None;
            }
        })
    }

    /// What Core's shell does of a message to a child: the child reads it
    /// by its side of the protocol, a ping or a listener's first `Barrier`
    /// it answers by itself unless it is silent or deaf, and the rest is a
    /// line.
    fn sent(
        &mut self,
        to: PeerGeneration,
        message: ToChild,
        judged: Option<WindowHandle>,
    ) -> Option<String> {
        let peer = self.name(to);
        if let Some(trace) = message.trace() {
            self.sent_on.push(trace);
        }
        // A listener takes nothing before its rules, which are then its first
        // message, and takes them once.
        if let ToChild::Listener(_) = &message {
            assert!(self.rules.contains_key(&to), "{peer} was told no rules");
        }
        let side = self.peers.entry(to).or_default();
        let read = match &message {
            ToChild::Listener(ToListener::Cancel(cancel))
            | ToChild::Assigned(ToAssignedOutpost::Cancel(cancel)) => {
                let cancelled: Vec<_> =
                    cancel.cancelled.iter().map(|(number, _)| *number).collect();
                side.read(&cancel.held, None, &cancelled)
            }
            ToChild::Listener(ToListener::HeldView(held))
            | ToChild::Assigned(ToAssignedOutpost::HeldView(held)) => side.read(held, None, &[]),
            ToChild::Unassigned(ToUnassignedOutpost::Handled(handled)) => {
                side.handled(*handled);
                Ok(())
            }
            ToChild::UnstartedListener(ToUnstartedListener::Rules(_))
            | ToChild::Listener(
                ToListener::Ask(_) | ToListener::Exited(_) | ToListener::Rules(_),
            )
            | ToChild::Unassigned(
                ToUnassignedOutpost::Assign(_) | ToUnassignedOutpost::Ping { .. },
            )
            | ToChild::Assigned(ToAssignedOutpost::Ask(_) | ToAssignedOutpost::Rules(_)) => Ok(()),
            ToChild::UnstartedListener(ToUnstartedListener::Recording(_))
            | ToChild::Listener(ToListener::Recording(_))
            | ToChild::Unassigned(ToUnassignedOutpost::Recording(_))
            | ToChild::Assigned(ToAssignedOutpost::Recording(_))
            | ToChild::Recording(_) => panic!("no step of Core's sends one"),
        };
        read.expect("the protocol's rules are kept");
        Some(match message {
            ToChild::Listener(ToListener::Ask(mut ask)) => {
                let asked = match &ask.ask {
                    ListenerAsk::Steps(batch) => self.steps(batch.as_batch()),
                    ListenerAsk::Ping => Asked::Ping,
                    ListenerAsk::Barrier if self.registering.insert(to) => Asked::Registration,
                    ListenerAsk::Barrier => Asked::Barrier,
                };
                return self.ask(to, &peer, &mut ask, listener_names, &asked, judged);
            }
            ToChild::Assigned(ToAssignedOutpost::Ask(mut ask)) => {
                let asked = match &ask.ask {
                    OutpostAsk::Steps(batch) => self.steps(batch.as_question()),
                    OutpostAsk::Follow(_) => Asked::Follow,
                    OutpostAsk::Ping => Asked::Ping,
                    OutpostAsk::Barrier => Asked::Barrier,
                };
                return self.ask(to, &peer, &mut ask, outpost_names, &asked, judged);
            }
            ToChild::Unassigned(ref message @ ToUnassignedOutpost::Ping { handled, .. }) => {
                let head = message.head().expect("a ping is a request");
                let ids = BTreeSet::new();
                let mut ping = Ask::new(head, HeldView { handled, ids }, ());
                return self.ask(to, &peer, &mut ping, |unit| unit, &Asked::Ping, judged);
            }
            ToChild::Listener(ToListener::Cancel(cancel))
            | ToChild::Assigned(ToAssignedOutpost::Cancel(cancel)) => {
                format!("cancel {peer} {}", reasons(&cancel))
            }
            ToChild::Listener(ToListener::HeldView(_))
            | ToChild::Assigned(ToAssignedOutpost::HeldView(_))
            | ToChild::Unassigned(ToUnassignedOutpost::Handled(_)) => format!("held view {peer}"),
            ToChild::Unassigned(ToUnassignedOutpost::Assign(assigned)) => {
                self.names.serves(to, Peer::Outpost(assigned.program));
                let program = assigned.program.pid.get();
                format!("assign {program}{}", by(&assigned.rules))
            }
            ToChild::Listener(ToListener::Exited(run)) => {
                format!("exited {peer} {}", run.pid.get())
            }
            ToChild::Listener(ToListener::Rules(ListenerRules { windows, .. })) => {
                self.rules.insert(to, windows.generation);
                format!("rules {} {peer}{}", windows.generation, by(&windows))
            }
            ToChild::Assigned(ToAssignedOutpost::Rules(rules)) => {
                self.rules.insert(to, rules.generation);
                format!("rules {} {peer}{}", rules.generation, by(&rules))
            }
            ToChild::UnstartedListener(ToUnstartedListener::Rules(rules)) => {
                let before = self.rules.insert(to, rules.windows.generation);
                assert_eq!(before, None, "{peer} was told its rules twice");
                return None;
            }
            // Refused above.
            ToChild::UnstartedListener(ToUnstartedListener::Recording(_))
            | ToChild::Listener(ToListener::Recording(_))
            | ToChild::Unassigned(ToUnassignedOutpost::Recording(_))
            | ToChild::Assigned(ToAssignedOutpost::Recording(_))
            | ToChild::Recording(_) => return None,
        })
    }

    /// A request asked of `to`, its `asked`, which names `names`: its side
    /// opens it; a ping or a listener's first `Barrier` it answers by itself
    /// unless it is silent or deaf, and the rest is a line.
    fn ask<A>(
        &mut self,
        to: PeerGeneration,
        peer: &str,
        ask: &mut Ask<A>,
        names: fn(&mut A) -> &mut dyn NamesIds,
        asked: &Asked,
        judged: Option<WindowHandle>,
    ) -> Option<String> {
        let side = self.peers.entry(to).or_default();
        side.read(&ask.held, Some((ask.number, names(&mut ask.ask))), &[])
            .expect("the protocol's rules are kept");
        let answered = match asked {
            Asked::Registration if !self.deaf.contains(&to) => Some(Reply::Idle),
            Asked::Ping if !self.silent.contains(&to) => Some(vitals(0)),
            Asked::Steps(_)
            | Asked::Registration
            | Asked::Ping
            | Asked::Follow
            | Asked::Barrier => None,
        };
        if let Some(answered) = answered {
            self.names.works("request the rig answered", ask.number);
            let said = reply(to, self, ask.number, answered);
            self.owed.push((to, said));
            return None;
        }
        self.named.clear();
        names(&mut ask.ask).names_ids(&mut |named| self.named.push(named.id()));
        self.judged = judged;
        self.deadlines.push(ask.deadline);
        self.asked.push((to, ask.number));
        self.names.asks(ask.number, to);
        let focus_reads = std::mem::take(&mut self.focus_reads_of);
        self.focus_reads.insert(ask.number, focus_reads);
        Some(format!("ask {peer} {asked}"))
    }

    /// Steps asked, as the rig shows them; the last walks up and down the
    /// tree are noted.
    fn steps(&mut self, batch: &Batch) -> Asked {
        let steps = batch.steps();
        let alone = crate::features::FocusAloneRead::PROPERTIES;
        let of_focus = |step: &Op| {
            let Op::Read(read) = step else {
                return false;
            };
            let asked = read.step.set.of_uia();
            asked.into_iter().any(|it| alone.contains(&it.id()))
        };
        self.focus_reads_of = steps.iter().map(of_focus).collect();
        self.steps_asked = steps.iter().map(|step| format!("{step:?}")).collect();
        for step in steps {
            if matches!(step, Op::Ancestors(_) | Op::Subtree(_) | Op::Resume(_)) {
                self.verdicts = Some(format!("{:?}", batch.verdicts()));
            }
            if let Op::Ancestors(walk) = step {
                let Ancestors::Raw { up, stop, .. } = &walk.step;
                self.until = Some(format!("{:?}", stop.before));
                self.ends_at = Some(format!("{up:?} {:?} {:?}", stop.at, stop.most));
            }
            if let Op::Read(read) = step {
                self.read = Some(format!("{read:?}"));
            }
            if let Op::PathFrom(path) = step
                && let PathFrom::Raw { path, .. } = &path.step
            {
                self.read = Some(format!("{path:?}"));
            }
            if let Op::CompareSelection(compare) = step {
                self.read = Some(format!("whole: {}", compare.whole));
            }
            if let Op::ReadText(text) = step {
                self.text_at = Some(format!("{:?}", text.at));
            }
            if let Op::ReadTextWithFormatting(text) = step {
                self.text_at = Some(format!("{:?}", text.at));
                self.read = Some(format!("{:?} {:?}", text.unit, text.formats));
            }
            if let Op::Subtree(walk) = step {
                self.descended = Some(format!("{:?}", walk.step));
            }
        }
        let kinds = steps.iter().map(Op::kind);
        let kinds: Vec<_> = kinds.map(|kind| format!("{kind:?}")).collect();
        Asked::Steps(kinds.join(" "))
    }

    /// The peer that `generation` serves now, of those the tests launch by name.
    pub(super) fn served(&self, generation: PeerGeneration) -> Option<Peer> {
        let peers = [Peer::Listener, APP.peer(), OTHER.peer(), Peer::Outpost(OWN)];
        let serves = |peer: &Peer| self.reducer.serving(*peer) == Some(generation);
        peers.into_iter().find(serves)
    }

    pub(super) fn name(&self, generation: PeerGeneration) -> String {
        match self.served(generation) {
            Some(Peer::Outpost(run)) => run.pid.get().to_string(),
            Some(peer) => format!("{peer:?}"),
            None if self.pooled.contains(&generation) => "unassigned".to_owned(),
            None => "gone".to_owned(),
        }
    }

    /// A child's pipe closed: the child exits, unless it lingers.
    fn close_pipe(&mut self, open: Open) -> String {
        let peer = open.close();
        if !self.lingering.contains(&peer) {
            let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
            self.shell.push_back(Input::Exited(peer, closed));
        }
        format!("close {}", self.name(peer))
    }

    /// A child launched: Verbatim's own and the pool's start at once, unless
    /// the pool is held, and any other as the test says.
    fn launch(&mut self, ticket: LaunchTicket, kind: ChildKind) -> String {
        let generation = ticket.generation();
        let own = self.reducer.serving(Peer::Outpost(OWN)) == Some(generation);
        let pooled = self.reducer.pooled(generation);
        if pooled {
            self.pooled.insert(generation);
        }
        if own {
            self.names.serves(generation, Peer::Outpost(OWN));
        } else if pooled {
            self.names.serves(generation, Peer::UnassignedOutpost);
        } else if matches!(kind, ChildKind::Listener) {
            self.names.serves(generation, Peer::Listener);
        }
        if own || (pooled && !self.hold_pool) {
            let child = child_of(self.served(generation).unwrap_or(Peer::UnassignedOutpost));
            self.shell
                .push_back(Input::Launched(ticket.launched(stray), child));
        } else {
            self.launches.insert(generation, ticket);
        }
        format!("launch {kind:?}")
    }

    /// A program to open for its outpost: it is opened, unless it is to be
    /// found gone.
    fn open(&mut self, generation: PeerGeneration, run: ProcessRun) -> String {
        self.names.serves(generation, Peer::Outpost(run));
        let opened = if self.unopenable.contains(&run.pid.get()) {
            Input::Unopened(generation, crate::Unopened::Gone)
        } else {
            let level = self.levels.get(&run.pid.get());
            let level = level.copied().unwrap_or(Integrity::Level(INTEGRITY));
            Input::Opened(generation, run, level)
        };
        self.shell.push_back(opened);
        format!("open {}", run.pid.get())
    }

    /// Queues a probe that runs `script`.
    #[track_caller]
    pub(super) fn probe<F: Future<Output = Result<(), GaveUp>> + 'static>(
        &mut self,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> Did {
        self.step(Input::Probe(Job::new("probe", script)))
    }

    /// Runs a probe that only changes Core's records.
    #[track_caller]
    pub(super) fn change(&mut self, change: impl FnOnce(&mut Core) + Send + 'static) -> Did {
        self.does(move |cx| cx.change(change))
    }

    /// Runs a probe that only reads Core's records, and does nothing else.
    #[track_caller]
    pub(super) fn read<T: Send + 'static>(
        &mut self,
        read: impl FnOnce(&mut Core) -> T + Send + 'static,
    ) -> T {
        let (made, result) = channel();
        let did = self.does(move |cx| {
            cx.change(move |core| {
                let _ = made.send(read(core));
            });
        });
        did.nothing();
        result.try_recv().expect("the read was made")
    }
}

/// Speech's answer to `request`: `synthesizer` runs.
pub(super) fn runs(request: RequestNumber, synthesizer: &str) -> Input {
    let running = RunningSynth {
        synthesizer: SynthId::new(synthesizer),
        settings: Vec::new(),
    };
    Input::Speech(SpeechAnswer::SpeechApplied { request, running })
}

/// The synthesizers asked for, in order, each with its settings, and the first.
fn applied(asked: SynthRequest) -> (String, Wanted) {
    let SynthRequest {
        first,
        fallbacks,
        whole,
    } = asked;
    let one = |wanted: &Wanted| {
        let settings = wanted.settings.iter();
        let settings = settings.map(|(id, value)| format!("{id} {value:?}"));
        let id = wanted.synthesizer.0.clone();
        std::iter::once(id)
            .chain(settings)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let asked: Vec<_> = std::iter::once(&first).chain(&fallbacks).map(one).collect();
    let untrimmed = if whole.trim_leading_silence {
        ""
    } else {
        ", not trimmed"
    };
    (
        format!("apply speech {}{untrimmed}", asked.join(", ")),
        first,
    )
}

/// A decision Core logged, as a line: a child and a request by `names`, where Core
/// minted `last` last, a job that gave up by its name and whether it had waited, with
/// no line of code.
pub(super) fn decision(names: &Names, last: RequestNumber, decision: &Decision) -> String {
    let request = |of: &RequestNumber| names.request(*of, last);
    match decision {
        Decision::RefusedByRule { by, saw } => {
            let saw = match saw {
                crate::machinery::reducer::RuleSaw::Event => "event",
                crate::machinery::reducer::RuleSaw::Object => "object",
            };
            format!("by {by}: refused by its {saw}")
        }
        Decision::LeftOutByRule(by, silence) => {
            let of = match silence {
                crate::machinery::what::Silence::Everywhere => "announcement",
                crate::machinery::what::Silence::InSpeech => "speech",
            };
            format!("by {by}: left out of {of}")
        }
        Decision::InnerWindowByRule(by) => format!("by {by}: inner window"),
        Decision::Late(of) => format!("late {}", request(of)),
        Decision::Malformed(by, why) => format!("malformed {} {why:?}", names.child(*by)),
        Decision::Untaken(of) => format!("untaken {}", request(of)),
        Decision::Replaced(teller) => match teller {
            Teller::Listener(by) => format!("replaced {}", names.child(*by)),
            Teller::Follow(of) => format!("replaced watch by {}", request(of)),
        },
        Decision::WatchEnded(of, end) => format!("watch by {} ended {end:?}", request(of)),
        Decision::Aborted(of) => format!("aborted {}", request(of)),
        Decision::Left(of) => format!("left {}", request(of)),
        Decision::GaveUp(job, waited, why) => {
            let waited = if waited.is_some() {
                " after waiting"
            } else {
                ""
            };
            format!("gave up {job}{waited}: {why:?}")
        }
        Decision::NotFocused(kept) => format!("not focused {kept:?}"),
        Decision::Ended(peer, by) => format!("ended {}", names.of(*peer, *by)),
        Decision::NotOpened(peer, by, why) => {
            format!("not opened {} {why:?}", names.of(*peer, *by))
        }
        Decision::Exited(by, end) => format!("exited {} {end:?}", names.child(*by)),
        Decision::ManyHeld(by, count) => format!("many held {} {count}", names.child(*by)),
        Decision::Refused(why) => format!("refused {why:?}"),
        Decision::RulesUnjudged(why) => format!("rules unjudged {why:?}"),
        Decision::NoObject(why) => format!("no object {why:?}"),
        Decision::NoForeground(why) => format!("no foreground {why:?}"),
        Decision::Dropped(why) => format!("dropped {why:?}"),
        Decision::Capped => "capped".to_owned(),
        Decision::Repeat => "repeat".to_owned(),
        Decision::Skipped => "skipped".to_owned(),
        Decision::Faked => "faked".to_owned(),
        Decision::NoDialogText(why) => format!("no dialog text {why:?}"),
        Decision::NoCellTable(why) => format!("no cell table {why:?}"),
        Decision::NoSelectedCount(why) => format!("no selected count {why:?}"),
        Decision::DialogTextCut(why) => format!("dialog text cut {why:?}"),
        Decision::ChangeRefused(ChangeNumber(number), problems) => {
            let problems: Vec<String> = problems.iter().map(problem).collect();
            format!("refused change {number}: {}", problems.join(", "))
        }
        Decision::MisroutedSetting(setting, how) => format!("misrouted {} {how:?}", setting.name),
        Decision::UnusableSetting(setting, value) => format!("unusable {setting} {value:?}"),
        Decision::SettingNotTaken {
            synthesizer,
            setting,
            asked,
            runs,
        } => format!("not taken {synthesizer} {setting} {asked:?}, runs {runs:?}"),
        Decision::DialogTextTooLong => "dialog text too long".to_owned(),
        Decision::NeverEndingAncestry {
            role, window_class, ..
        } => format!("never ending ancestry {role:?} {window_class:?}"),
        Decision::Entry { .. }
        | Decision::Runs { .. }
        | Decision::Unmade { .. }
        | Decision::Refocused(_)
        | Decision::Joined(_)
        | Decision::Defect(_) => panic!("{decision:?} is a list's run, a chain's link or a defect"),
    }
}

/// An outpost Core said ended, as a line: its program's process and why.
pub(super) fn outpost_ended((run, end): &(ProcessRun, ChildEnd)) -> String {
    format!("{} {end:?}", run.pid.get())
}

/// The longest time shorter than `time`.
pub(super) fn just_under(time: Duration) -> Duration {
    time.saturating_sub(Duration::from_micros(1))
}

/// Dropping stale speech, as a line.
fn dropped_stale(utterances: &[UtteranceId]) -> String {
    let ids = utterances.iter().map(|it| it.0.to_string());
    format!("drop stale {}", ids.collect::<Vec<_>>().join(" "))
}

pub(super) fn text(speech: &Speech) -> String {
    let pieces = speech.segments().iter().filter_map(|segment| {
        let verbatim_model::Piece::Said(content) = &segment.content else {
            return None;
        };
        let piece = match content {
            // Text is said as written, joined to the text beside it.
            SegmentContent::Text(text) => return Some((true, text.clone())),
            SegmentContent::Label(text)
            | SegmentContent::Value(text)
            | SegmentContent::Description(text)
            | SegmentContent::Shortcut(text)
            | SegmentContent::SpelledCapital(text)
            | SegmentContent::Character(text)
            | SegmentContent::CharacterDescription(text) => text.clone(),
            SegmentContent::DelayedDescription(text) => format!("the description of {text}"),
            SegmentContent::ShortcutKey(key) => key.to_string(),
            SegmentContent::Phrase(phrase) => format!("{phrase:?}"),
            SegmentContent::Message(message) => format!("{message:?}"),
            SegmentContent::Role(role) => format!("{role:?}"),
            SegmentContent::State(state) => format!("{state:?}"),
            SegmentContent::NegatedState(state) => format!("not {state:?}"),
            SegmentContent::Position { position, set_size } => match set_size {
                Some(size) => format!("{position} of {size}"),
                None => format!("{position}"),
            },
            SegmentContent::Format(_) => return None,
            // Any other is shown as it is, so that a new kind has no arm here.
            other => format!("{other:?}"),
        };
        Some((false, piece))
    });
    // Each part of the speech but text is a word of its own.
    let mut said = String::new();
    let mut last_text = true;
    for (is_text, piece) in pieces.filter(|(_, piece)| !piece.is_empty()) {
        if !(said.is_empty() || is_text && last_text) {
            said.push(' ');
        }
        said.push_str(&piece);
        last_text = is_text;
    }
    said
}

/// Window `handle` of `app`'s application.
pub(super) fn at(app: AppOutpost, handle: u64) -> NodeWindow {
    let run = app.run();
    NodeWindow {
        process: ServedBy::Process(ProcessKey::Run(run)),
        program: ProgramOf::Owner(fixtures::program(run)),
        ..fixtures::window(handle)
    }
}

/// Watches `node`, of window 1, and commits it as the focus through the
/// fixture writer, as the focus job would.
pub(super) fn commit(cx: &mut Cx, node: NodeRef) {
    cx.watch(&node, FollowGroup::Base, probe::watched)
        .keep(move |core, watch| {
            core.commit_focus_fixture(Some((node, watch)), fixtures::window(1));
        });
}

/// A batch of one step.
pub(super) fn plan() -> (Plan, verbatim_protocol::peer::Handle<Activate>) {
    let mut plan = Plan::new();
    let activate = plan.add(Activate {
        subject: focus_subject(),
    });
    (plan, activate)
}

/// What a scripted child writes, of its pair's.
#[derive(Debug)]
pub(super) enum Said {
    /// The listener's.
    Listener(FromListener),
    /// An outpost's.
    Outpost(FromOutpost),
}

impl From<FromListener> for Said {
    fn from(message: FromListener) -> Self {
        Self::Listener(message)
    }
}

impl From<FromOutpost> for Said {
    fn from(message: FromOutpost) -> Self {
        Self::Outpost(message)
    }
}

/// What a scripted child answers a request with, of whichever pair.
#[derive(Debug)]
pub(super) enum Reply {
    /// The steps' outcome, or the ending of any request.
    Steps(Outcome<Results>),
    /// How it is.
    Pong(Vitals),
    /// It is idle.
    Idle,
}

impl From<Outcome<Results>> for Reply {
    fn from(outcome: Outcome<Results>) -> Self {
        Self::Steps(outcome)
    }
}

/// `reply` to the request `number`, as the child `from` writes it: the
/// listener, if it is the rig's listener, or else an outpost.
pub(super) fn reply(
    from: PeerGeneration,
    rig: &Rig,
    number: RequestNumber,
    mut reply: Reply,
) -> Said {
    let focus_reads = rig.focus_reads.get(&number);
    if let Reply::Steps(Outcome::Result(results)) = &mut reply {
        for (at, step) in results.steps.iter_mut().enumerate() {
            let of_focus = focus_reads.and_then(|reads| reads.get(at)) == Some(&true);
            if let (false, StepOutcome::Done(Done::Read(read))) = (of_focus, step) {
                crate::sim::of_an_event(read);
            }
        }
    }
    let listener = rig.reducer.serving(Peer::Listener) == Some(from);
    match (listener, reply) {
        (true, Reply::Steps(outcome)) => {
            let outcome = fixtures::answered_as_read(outcome);
            fixtures::listener(fixtures::ended(number, outcome)).into()
        }
        (false, Reply::Steps(outcome)) => {
            let outcome = fixtures::answered_as_read(outcome);
            fixtures::outpost(fixtures::ended(number, outcome)).into()
        }
        (true, Reply::Pong(vitals)) => {
            crate::sim::listener_answer(number, ListenerResult::Pong(vitals)).into()
        }
        (false, Reply::Pong(vitals)) => {
            crate::sim::outpost_answer(number, OutpostResult::Pong(vitals)).into()
        }
        (true, Reply::Idle) => crate::sim::listener_answer(number, ListenerResult::Idle).into(),
        (false, Reply::Idle) => crate::sim::outpost_answer(number, OutpostResult::Idle).into(),
    }
}

/// What a listener's ask names.
fn listener_names(ask: &mut ListenerAsk) -> &mut dyn NamesIds {
    match ask {
        ListenerAsk::Steps(batch) => batch,
        // Nothing, a value of no size, which leaks nothing.
        ListenerAsk::Ping | ListenerAsk::Barrier => Box::leak(Box::new(())),
    }
}

/// What an outpost's ask names.
fn outpost_names(ask: &mut OutpostAsk) -> &mut dyn NamesIds {
    match ask {
        OutpostAsk::Steps(batch) => batch,
        OutpostAsk::Follow(follow) => follow,
        OutpostAsk::Ping | OutpostAsk::Barrier => Box::leak(Box::new(())),
    }
}

/// What Core asked, as the rig shows it.
#[derive(Debug)]
enum Asked {
    /// Steps, by their kinds.
    Steps(String),
    /// A follow.
    Follow,
    /// How the child is.
    Ping,
    /// A listener's first `Barrier`, which follows its desktop
    /// registration.
    Registration,
    /// Whether it is idle: a line, which the test answers in its turn
    /// behind what it has that reader say first, as a reader's pipe orders
    /// them.
    Barrier,
}

impl fmt::Display for Asked {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Steps(kinds) => formatter.write_str(kinds),
            Self::Follow => formatter.write_str("Follow"),
            Self::Ping => formatter.write_str("Ping"),
            Self::Registration | Self::Barrier => formatter.write_str("Barrier"),
        }
    }
}

/// What went wrong with a change, and with which setting.
fn problem(problem: &Problem) -> String {
    match problem {
        Problem::NoSuchSetting(at) => format!("no such setting {}", at.name),
        Problem::NotAllowed(at) => format!("not allowed {}", at.name),
        Problem::NotRunning(at) => format!("not running {}", at.name),
        Problem::CouldNotUse(change) => {
            format!("could not use {} {:?}", change.setting.name, change.value)
        }
        Problem::NotSaved => "not saved".to_owned(),
    }
}
