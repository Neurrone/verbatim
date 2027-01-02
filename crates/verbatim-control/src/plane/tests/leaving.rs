//! Clients that leave before the plane has taken them.

use super::*;

/// A client that connects to the first instance and leaves before the plane waits on it,
/// whether it wrote or not, does not stop the plane from taking the next.
#[test]
fn a_client_that_leaves_before_the_plane_takes_it_leaves_the_plane_accepting() {
    for wrote in [false, true] {
        let name = pipe_name();
        let security = build_owner_only_security_descriptor().expect("a descriptor");
        let recorder = verbatim_recording::recorder::unrecorded();
        let first = first_instance(&name, &security, recorder).expect("the pipe is made");
        let mut early = Client::open(&name);
        if wrote {
            early.send(1, Request::Status);
        }
        drop(early);
        let (core, forwarded) = core();
        let plane = ControlPlane::start_on(first, &name, security, Keyboard::Hooked, core)
            .expect("the plane starts");
        crate::client::Client::connect_pipe_named(&name).expect("the next client connects");
        drop(plane);
        drop(forwarded);
    }
}
