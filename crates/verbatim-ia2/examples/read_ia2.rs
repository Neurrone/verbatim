//! Reads `IAccessible2` of a running browser's objects from this process,
//! by `verbatim-ia2` as an outpost does: the role, the states, the
//! attributes, the group position and the unique id of each object of one
//! name, with the time of each call.
//!
//! This is a developer aid, not a test, since a browser is needed. Open a
//! page in the browser, then give its window's handle, the object's name
//! and how often to read each:
//!
//! ```text
//! cargo run -p verbatim-ia2 --example read_ia2 -- 0x1234 Save 20
//! ```
//!
//! A browser makes its objects once a client asks, so the walk is made
//! again until it finds the object, for ten seconds.

// An example is a developer's tool, never shipped, held to the test
// code's rules.
#![allow(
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
    clippy::unwrap_used
)]

use std::fmt::Debug;
use std::time::{Duration, Instant};

use verbatim_ia2::{Accessible, CHILDID_SELF, Ia2, Reached, TextField};
use verbatim_win32::threads::Mta;
use verbatim_windows_calls::failure::Call;

/// `OBJID_CLIENT`, a window's client object.
const OBJID_CLIENT: i32 = -4;

/// The most objects one walk visits.
const MAX_OBJECTS: usize = 2_000;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [window, name, times] = arguments.as_slice() else {
        eprintln!("usage: read_ia2 <window handle> <name> <times>");
        std::process::exit(2);
    };
    let digits = window.trim_start_matches("0x");
    let radix = if digits.len() < window.len() { 16 } else { 10 };
    let window = isize::from_str_radix(digits, radix).expect("a window handle");
    let times: usize = times.parse().expect("a count");
    let _apartment = Mta::join().expect("the multithreaded apartment");

    let started = Instant::now();
    let mut found = Vec::new();
    while found.is_empty() && started.elapsed() < Duration::from_secs(10) {
        let walked;
        (found, walked) = named(window, name);
        println!(
            "at {} ms: {walked} objects walked, {} named {name}",
            started.elapsed().as_millis(),
            found.len()
        );
        if found.is_empty() {
            #[expect(
                clippy::disallowed_methods,
                reason = "a browser raises nothing that says its objects are ready to a client that hears no event"
            )]
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    for (object, ia2) in &found {
        timed("IAccessible2 itself", times, || {
            object.ia2().map(|ia2| ia2.is_some())
        });
        timed("role", times, || ia2.role());
        timed("states", times, || ia2.states());
        timed("attributes", times, || ia2.attributes());
        timed("group position", times, || ia2.group_position());
        timed("unique id", times, || ia2.unique_id());
        timed("MSAA role, to compare", times, || {
            object.role_value().map(|_| ())
        });
    }
    if found.is_empty() {
        std::process::exit(1);
    }
}

/// The objects under `window`'s client object of that name that have
/// `IAccessible2`, and how many objects were walked. A call that failed is printed, and
/// its object passed over.
fn named(window: isize, name: &str) -> (Vec<(Accessible, Ia2)>, usize) {
    let mut found = Vec::new();
    let mut walked = 0;
    let mut waiting: Vec<Accessible> = said(
        "the client object",
        Accessible::of_event(window, OBJID_CLIENT, CHILDID_SELF),
    )
    .into_iter()
    .collect();
    while let Some(object) = waiting.pop() {
        walked += 1;
        if walked > MAX_OBJECTS {
            println!("stopped at {MAX_OBJECTS} objects");
            break;
        }
        // Every object's states are read, as an outpost reads each: Chrome
        // makes its page's objects once a client reads a value through
        // `IAccessible2`, and not for one that only asks for the interface.
        if let Some(Some(ia2)) = said("IAccessible2", object.ia2())
            && said("states", ia2.states()).is_some()
            && object
                .text_field(TextField::Name)
                .is_ok_and(|text| text.as_deref() == Some(name))
        {
            found.push((object.clone(), ia2));
        }
        let count = usize::try_from(object.child_count().unwrap_or(0)).unwrap_or(0);
        if count > 0 {
            let children = said("children", object.children_reached(0, count));
            for child in children.into_iter().flatten().rev() {
                if let Reached::Object(child) = child {
                    waiting.push(child);
                }
            }
        }
    }
    (found, walked)
}

/// What a call answered, its failure printed.
fn said<T>(what: &str, answer: Call<T>) -> Option<T> {
    answer
        .inspect_err(|error| println!("{what} failed: {error}"))
        .ok()
}

/// Prints what `read` answers, and its first, median and longest time over
/// `times` calls.
fn timed<T: Debug>(what: &str, times: usize, read: impl Fn() -> Call<T>) {
    let mut spent = Vec::new();
    let mut answer = None;
    for _ in 0..times {
        let started = Instant::now();
        answer = Some(read());
        spent.push(started.elapsed().as_micros());
    }
    let first = spent.first().copied().unwrap_or(0);
    spent.sort_unstable();
    println!(
        "  {what}: {answer:?}; first {first} us, median {} us, longest {} us",
        spent.get(spent.len() / 2).copied().unwrap_or(0),
        spent.last().copied().unwrap_or(0)
    );
}
