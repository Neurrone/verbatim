use std::collections::BTreeMap;

use verbatim_model::class::Class;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::peer::fixtures::raw_window;
use verbatim_windows_calls::api::{Ancestor, ThreadWindows};

use super::acceptance;
use crate::window::{PlainRead, Style, WindowNow, Windows};

/// Windows whose answers change with every read, which counts the reads of
/// each window: `child`, a child of `top`, its own root owner and in front.
struct Changing {
    reads: BTreeMap<WindowHandle, usize>,
}

const TOP: WindowHandle = WindowHandle::of::<0x10>();
const CHILD: WindowHandle = WindowHandle::of::<0x20>();

impl Windows for Changing {
    type Miss = std::convert::Infallible;

    fn window(&mut self, window: WindowHandle) -> Result<Option<WindowNow>, Self::Miss> {
        let read = self.reads.entry(window).or_default();
        *read += 1;
        Ok(Some(WindowNow {
            raw: raw_window(&format!("read {read}")),
            process: ServingProcess::Process(Pid::of::<8120>()),
            program: Pid::of::<8120>(),
            thread: ThreadId::new(7).unwrap(),
            visible: true,
            topmost: false,
            style: Style(0),
        }))
    }

    fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
    ) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(match which {
            Ancestor::Parent => (window == CHILD).then_some(TOP),
            Ancestor::Root | Ancestor::RootOwner => Some(TOP),
        })
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(None)
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(Some(TOP))
    }

    fn foreground_thread(&mut self) -> Result<Option<ThreadWindows>, Self::Miss> {
        Ok(None)
    }

    fn plain(&mut self, _: WindowHandle) -> Result<PlainRead, Self::Miss> {
        panic!("an acceptance reads no plain window")
    }
}

/// One acceptance reads each window once, so every place a window has in it
/// is of one moment: a top-level window in front, and a child of one.
#[test]
fn an_acceptance_reads_each_window_once() {
    for window in [TOP, CHILD] {
        let mut windows = Changing {
            reads: BTreeMap::new(),
        };
        let Ok(facts) = acceptance(&mut windows, window);
        let facts = facts.expect("a window that exists");
        assert!(
            windows.reads.values().all(|reads| *reads == 1),
            "{:?}",
            windows.reads
        );
        let first = Class::of("read 1");
        let front = facts.foreground.expect("a window in front");
        assert_eq!(
            [
                facts.window.raw.class,
                facts.root.raw.class,
                facts.root_owner.raw.class,
                front.class
            ],
            [first.clone(), first.clone(), first.clone(), first]
        );
    }
}
