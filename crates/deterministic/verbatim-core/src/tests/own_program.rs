//! The popup menu of Verbatim's own program is named "Verbatim", as NVDA's own app
//! module (`appModules/nvda.py`) names NVDA's.

use crate::tests::inputs::NodeRead;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, StateSet};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy};

use super::inputs::windowed;
use super::inputs::{control_of, finds, focuses, has, identified};
use super::rig::{Did, Rig};
use super::{APP, OWN};
use crate::Peer;
use crate::machinery::pump::PUMP_MAX_DELAY;

/// Control 1, focused in window 1 of process `run`, read as `role` with
/// `states`.
fn in_process(run: ProcessRun, role: Role, states: StateSet) -> NodeRead {
    let given = [
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ];
    served(run, identified(1, 1, control_of(1, given)))
}

/// `read`, served by process `run`.
fn served(run: ProcessRun, read: NodeRead) -> NodeRead {
    let key = ProcessKey::Run(run);
    windowed(read, |window| {
        window.process = ServedBy::Process(key);
        window.program = ProgramOf::Owner(Program {
            key,
            name: AppName::of("program"),
        });
    })
}

/// The focus on control 1, read as `read`, committed: what Core did once
/// the application reports it focused.
fn commits(read: NodeRead) -> Did {
    commits_in(&mut Rig::listening_with(&[APP]), read)
}

/// The same, in `rig`.
fn commits_in(rig: &mut Rig, read: NodeRead) -> Did {
    assert_eq!(focuses(rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::inputs::walk(
            Vec::new(),
            ReaderCrossingWalkEnd::Exhausted,
        )),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::answered(steps)),
        ["ask 40 Read"]
    );
    let found = finds(rig, 1, 1);
    if found.lines == ["ask 40 Read"] {
        // Its window's element, asked for next, is no more the event's.
        return found.and(finds(rig, 1, 1));
    }
    found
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

/// `event_NVDAObject_init` (198 to 202): a popup menu of Verbatim's own
/// program is named "Verbatim"; another program's keeps its own name. The
/// record keeps the name the application gave.
#[test]
fn a_popup_menu_of_verbatims_own_program_is_named_verbatim() {
    let mut rig = Rig::listening_with(&[APP]);
    let own = commits_in(&mut rig, in_process(OWN, Role::Menu, StateSet::new()));
    assert_eq!(own, committed(&["say Verbatim Menu"]));
    let read = &super::focus::held(&mut rig).ancestry[0].read;
    assert!(read.contains(r#"name: Ok(Some("c1"))"#), "{read}");
    let other = commits(in_process(super::rig::run(50), Role::Menu, StateSet::new()));
    assert_eq!(other, committed(&["say c1 Menu"]));
}

/// A read made for an event names the popup menu as the commit's read did,
/// as NVDA names each object it makes: a change of its name says nothing new.
#[test]
fn a_popup_menu_read_for_an_event_is_named_verbatim() {
    let menu = |run| in_process(run, Role::Menu, StateSet::new());
    let changed = |run, said| {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(commits_in(&mut rig, menu(run)), committed(&[said]));
        rig.does(|cx| {
            let focus = cx.focus().expect("a focus");
            cx.raise::<crate::NameChange>(focus);
        })
        .nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
        let mut read = menu(run);
        for value in &mut read.values.0 {
            if value.id == PropertyId::Name {
                value.value = Ok(Some(PropertyValue::Text("new".to_owned())));
            }
        }
        let read = super::inputs::with_only(read, &[PropertyId::Name]);
        let steps = vec![StepOutcome::Done(Done::Read(read))];
        rig.answer(APP, super::inputs::answered(steps))
    };
    changed(OWN, "say Verbatim Menu").nothing();
    let other = changed(super::rig::run(50), "say c1 Menu");
    assert_eq!(other, ["say new"]);
}

/// So does a UI Automation change of its name, which is read as the change is
/// handled: the menu keeps the name it was said by.
#[test]
fn a_popup_menu_whose_name_changes_keeps_the_name_verbatim() {
    let renamed = |run| {
        let mut rig = Rig::listening_with(&[APP]);
        commits_in(&mut rig, in_process(run, Role::Menu, StateSet::new())).said();
        let watch = rig.last(APP);
        let name = PropertyValue::Text("new".to_owned());
        super::events::property_now(&mut rig, watch, PropertyId::Name, name)
    };
    renamed(OWN).nothing();
    assert_eq!(renamed(super::rig::run(50)), ["say new"]);
}
