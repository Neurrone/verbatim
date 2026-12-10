//! Verbatim's own program's two rules, NVDA's own app module
//! (`appModules/nvda.py`; `docs/design/live-focus.md`, section 6.11): an
//! invisible control of unknown role in its windows says nothing at its
//! focus, and its popup menu is named "Verbatim".

use verbatim_model::peer::batch::{Done, NodeRead, StepOutcome, WalkEnd};
use verbatim_model::peer::{AppName, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet};

use super::{APP, Did, OWN, Rig, control_of, finds, focuses, has, identified};
use crate::Peer;

/// Control 1, focused in window 1 of process `run`, read as `role` with
/// `states`.
fn in_process(run: ProcessRun, role: Role, states: StateSet) -> NodeRead {
    let given = [
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ];
    let mut read = identified(1, 1, control_of(1, given));
    let key = ProcessKey::Run(run);
    read.window.process = ServedBy::Process(key);
    read.window.program = ProgramOf::Owner(Program {
        key,
        name: AppName::of("program"),
    });
    read
}

/// The focus on control 1, read as `read`, committed: what Core did once
/// the application reports it focused.
fn commits(read: NodeRead) -> Did {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::walk(Vec::new(), WalkEnd::Top)),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::answered(steps)),
        ["ask 40 Read"]
    );
    finds(&mut rig, 1, 1)
}

/// The commit's requests and cut, then `said`.
fn committed(said: &[&str]) -> Vec<String> {
    let did = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
    ];
    did.iter().chain(said).map(|it| (*it).to_owned()).collect()
}

/// `event_gainFocus` (`appModules/nvda.py` 204 to 207): the focus on an
/// invisible control of unknown role says nothing in Verbatim's own
/// process, and is said in another's or when it is visible.
#[test]
fn an_invisible_control_of_unknown_role_is_silent_only_in_verbatims_own_program() {
    let invisible = StateSet::new().with(State::Invisible);
    let silent = commits(in_process(OWN, Role::Unknown, invisible));
    assert_eq!(silent, committed(&[]));
    let other = commits(in_process(super::run(50), Role::Unknown, invisible));
    assert_eq!(other, committed(&["say c1"]));
    let visible = commits(in_process(OWN, Role::Unknown, StateSet::new()));
    assert_eq!(visible, committed(&["say c1"]));
}

/// `event_NVDAObject_init` (198 to 202): a popup menu of Verbatim's own
/// program is named "Verbatim"; another program's keeps its own name.
#[test]
fn a_popup_menu_of_verbatims_own_program_is_named_verbatim() {
    let own = commits(in_process(OWN, Role::Menu, StateSet::new()));
    assert_eq!(own, committed(&["say Verbatim Menu"]));
    let other = commits(in_process(super::run(50), Role::Menu, StateSet::new()));
    assert_eq!(other, committed(&["say c1 Menu"]));
}
