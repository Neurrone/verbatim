//! What an announcement fetches and caches, and when a change was
//! already heard.

use verbatim_model::property::{Attribute, Attributes};
use verbatim_model::{Landmark, Role, State, StateSet};

use super::Values;
use super::speech::allowed;
use super::{
    Heard, LastReported, Name, Presented, Reason, Reported, TextContent, description_heard,
    name_heard, states_changed, value_heard,
};
use crate::features::announcement::Allowed;
use crate::features::announcement::Said;
use crate::features::{FocusRead, FocusReadFields, Placed};

fn set(states: &[State]) -> StateSet {
    states.iter().copied().collect()
}

/// A text read empty is presented as a missing one, so that neither counts as
/// a change from the other.
#[test]
fn a_text_read_empty_is_presented_as_a_missing_one() {
    let read = |text: Option<&str>| {
        let text = || Ok(text.map(str::to_owned));
        let read = FocusRead::new(FocusReadFields {
            name: text(),
            role: Ok(Some(Role::Slider)),
            value: text(),
            states: Ok(None),
            description: text(),
            position_in_set: Ok(None),
            set_size: Ok(None),
            is_content: Ok(None),
            system_menu: Ok(None),
            automation_id: Ok(None),
            ia2_attributes: Ok(None),
        });
        Presented::read(&read, &Placed::TOLD)
    };
    assert_eq!(read(Some("")), read(None));
    // Spaces are a text, which speech and layout judge themselves.
    assert_ne!(read(Some(" ")), read(None));
}

/// A page's ARIA roles make a landmark by the first of them that names one,
/// which must be the first of them all but for a landmark by its role
/// (`NVDAObjects/IAccessible/ia2Web.py` 226 to 234).
#[test]
fn a_landmark_is_told_by_the_pages_own_roles() {
    let of = |role, roles: &str| {
        let roles = ("xml-roles".to_owned(), Attribute::Text(roles.to_owned()));
        super::landmark(Some(role), &Attributes([roles].into()))
    };
    assert_eq!(of(Role::Section, "main"), Some(Landmark::Main));
    assert_eq!(of(Role::Section, "group search"), None);
    assert_eq!(of(Role::Landmark, "group search"), Some(Landmark::Search));
    assert_eq!(of(Role::Landmark, "region"), None);
    let none = Attributes::default();
    assert_eq!(super::landmark(Some(Role::Landmark), &none), None);
}

#[test]
fn the_states_gained_and_lost_are_against_those_last_said() {
    let reported = Reported {
        states: LastReported::Was(set(&[State::Checked, State::Focusable])),
        ..Reported::default()
    };
    let now = set(&[State::Focusable, State::Selected]);
    let diff = (set(&[State::Selected]), set(&[State::Checked]));
    assert_eq!(states_changed(Some(&reported), now), diff);
}

#[test]
fn a_control_never_reported_gains_every_state_and_hears_every_value() {
    let now = set(&[State::Checked]);
    let gained = (now, StateSet::new());
    let never = Reported::default();
    assert_eq!(states_changed(Some(&never), now), gained);
    assert_eq!(states_changed(None, now), gained);
    let save = Presented {
        name: Some(Name::read("Save".to_owned())),
        ..Presented::default()
    };
    assert_eq!(name_heard(Some(&never), &save), Heard::New);
    assert_eq!(name_heard(None, &save), Heard::New);
    let heard = Reported {
        name: LastReported::Was(save.name.clone()),
        ..Reported::default()
    };
    assert_eq!(name_heard(Some(&heard), &save), Heard::Already);
    assert_eq!(name_heard(Some(&heard), &Presented::default()), Heard::New);
}

/// A button named and described "Save", with the value "on".
fn save() -> Presented {
    Presented {
        name: Some(Name::read("Save".to_owned())),
        value: Some("on".to_owned()),
        description: Some("Save".to_owned()),
        ..Presented::default()
    }
}

/// Caches what an announcement for `reason` saying `said` of
/// `presented` fetches, with text read or not.
fn remember(
    reported: &mut Reported,
    presented: &Presented,
    reason: Reason,
    said: Said,
    text: TextContent,
) {
    let allows = match said {
        Said::Object | Said::ObjectSelectedAlone => allowed(reason, text, presented.role),
        Said::Name | Said::Value | Said::States | Said::Description => Allowed::only(said),
    };
    reported.remember(&Values::fetch(presented, allows, reason));
}

/// NVDA's `getObjectPropertiesSpeech` drops a description equal to the
/// name for any reason but a change, before it updates its cache, so the
/// cache keeps what it held (`speech/speech.py` 752 to 757 and 770 to
/// 773); a change caches it.
#[test]
fn a_focus_caches_no_description_that_is_its_name_and_a_change_does() {
    let mut reported = Reported::default();
    let (focus, object, plain) = (Reason::Focus, Said::Object, TextContent::NotRead);
    remember(&mut reported, &save(), focus, object, plain);
    assert_eq!(description_heard(Some(&reported), &save()), Heard::New);
    assert_eq!(name_heard(Some(&reported), &save()), Heard::Already);
    let other = Presented {
        description: Some("Keep".to_owned()),
        ..save()
    };
    remember(&mut reported, &other, focus, object, plain);
    remember(&mut reported, &save(), focus, object, plain);
    assert_eq!(description_heard(Some(&reported), &other), Heard::Already);
    remember(
        &mut reported,
        &save(),
        Reason::Change,
        Said::Description,
        plain,
    );
    assert_eq!(description_heard(Some(&reported), &save()), Heard::Already);
}

/// NVDA allows no value for a control whose text is read
/// (`speech/speech.py` 1020 to 1021), so its focus caches none; a value
/// change caches it.
#[test]
fn a_focus_whose_text_is_read_caches_no_value_and_a_change_does() {
    let mut reported = Reported::default();
    remember(
        &mut reported,
        &save(),
        Reason::Focus,
        Said::Object,
        TextContent::Read,
    );
    assert_eq!(value_heard(Some(&reported), &save()), Heard::New);
    remember(
        &mut reported,
        &save(),
        Reason::Change,
        Said::Value,
        TextContent::Read,
    );
    assert_eq!(value_heard(Some(&reported), &save()), Heard::Already);
    let mut plain = Reported::default();
    remember(
        &mut plain,
        &save(),
        Reason::Focus,
        Said::Object,
        TextContent::NotRead,
    );
    assert_eq!(value_heard(Some(&plain), &save()), Heard::Already);
}
