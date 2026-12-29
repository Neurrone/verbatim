//! Whose a node is that the listener answered, as its worker's calls are
//! freed.

use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::{CoreRef, NodeRef, Plan, SubjectSeal, UiaNode, step};

use super::{asks_of, hears, in_window};
use crate::machinery::reducer::CHECK;
use crate::probe::{self, Nothing};
use crate::tests::requests::{act, found};
use crate::{Cx, Peer};

/// The listener serves no one program, so a question that names only a node
/// it answered is about the program its read was about.
#[test]
fn a_node_the_listener_answered_is_of_the_program_it_was_asked_about() {
    for (newer, stopped) in [
        (60, &["cancel Listener ForegroundStop"] as &[&str]),
        (70, &[]),
    ] {
        let mut rig = in_window(3);
        rig.listening();
        hears(&mut rig, 60, 1);
        hears(&mut rig, newer, 3);
        assert_eq!(
            rig.probe(|mut cx: Cx| async move {
                let elements = cx.read(|core| core.features.probe.elements().to_vec());
                let element = &elements[0].0;
                let subject: Subject<NodeRef> =
                    Subject::<CoreRef<UiaNode>>::token(element, SubjectSeal::fixture()).into();
                let read = step::Read::<Nothing>::of(subject).with_node();
                let node = cx.ask(element, read).await.expect("read").node;
                let mut plan = Plan::new();
                plan.add(act(&node));
                cx.call(&node, plan, probe::answered)
                    .keep(|core, call| core.features.probe.keep_call(Some(call)));
                Ok(())
            }),
            ["ask Listener Read"]
        );
        assert_eq!(
            rig.answer(Peer::Listener, found(1)),
            ["ask Listener Activate"]
        );
        asks_of(&mut rig, 1);
        assert_eq!(rig.pass(CHECK), stopped, "{newer}");
        let left: &[&str] = if newer == 60 {
            &["left request 2 of Listener.1"]
        } else {
            &[]
        };
        assert_eq!(rig.decided(), left);
    }
}
