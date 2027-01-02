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

/// A client that has gone by its connection's first read, whether it wrote or not,
/// leaves no record: that read ends at once, so no completion follows it.
#[test]
fn a_client_gone_by_its_first_read_leaves_no_record() {
    for wrote in [false, true] {
        let name = pipe_name();
        let security = build_owner_only_security_descriptor().expect("a descriptor");
        let recorder = verbatim_recording::recorder::unrecorded();
        let first = first_instance(&name, &security, recorder).expect("the pipe is made");
        let mut port = RootPort::new().expect("a port");
        let file = port.associate(first).expect("the port takes the pipe");
        let (core, _forwarded) = core();
        let mut plane = Plane::new(port, name.clone(), security, Keyboard::Hooked, core);
        let mut client = Client::open(&name);
        if wrote {
            let protocol_version = PROTOCOL_VERSION;
            client.send(1, Request::Hello { protocol_version });
        }
        drop(client);
        plane.connected(file);
        assert!(plane.connections.is_empty(), "wrote: {wrote}");
    }
}
