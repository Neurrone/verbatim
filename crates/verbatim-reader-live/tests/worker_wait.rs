//! A worker's wait for its next job, on its real thread: the messages of its
//! thread's windows are answered while it waits, and a job posted among them is
//! run.
// Test code may panic, index, cast and compute freely.
#![allow(clippy::expect_used, clippy::panic)]
#![expect(
    unsafe_code,
    reason = "the test makes a window on the worker's thread and sends to its windows"
)]

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use verbatim_protocol::peer::FromListener;
use verbatim_protocol::peer::MsaaNodeRef;
use verbatim_protocol::peer::batch::{Batch, Op, Read, ReadSet, Redirect, Subject};
use verbatim_reader_live::Lease;
use verbatim_reader_live::reader::platform::Element;
use verbatim_reader_live::reader::worker::cancel::WorkerThread;
use verbatim_reader_live::reader::worker::jobs::Jobs;
use verbatim_reader_live::reader::worker::{InTurn, Posted, ToWorker, spawn};
use verbatim_reader_rules::arena::Names;
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::platform::Runs;
use verbatim_reader_rules::run::Run;
use verbatim_reader_rules::shell::Item;
use verbatim_reader_rules::worker::Job;
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::unrecorded;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE,
    PostMessageW, RegisterClassW, SMTO_NORMAL, SendMessageTimeoutW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_APP, WM_NULL, WNDCLASSW,
};
use windows::core::w;

/// How long an answer that never comes is waited for.
const LIMIT: Duration = Duration::from_secs(5);

/// A worker, which has answered `ran` jobs, each with its thread's id.
struct Waiting {
    jobs: Jobs<FromListener>,
    thread: WorkerThread,
    ran: Receiver<u32>,
    lease: Lease,
}

impl Waiting {
    /// A worker whose `after` runs on its thread at the end of each job.
    fn start(after: impl Fn() + Send + 'static) -> Self {
        let (lease, leased) = Lease::new();
        let (ends, ran) = mpsc::channel();
        let done = move |_: Item<Element, FromListener>, _: &InTurn<'_>| {
            after();
            // SAFETY: it reads the calling thread's id alone.
            let _ = ends.send(unsafe { GetCurrentThreadId() });
        };
        let (jobs, thread) = spawn(
            WorkerId::mint(1),
            Runs::Listener,
            leased,
            (done, |_, error, _, _: &_| panic!("not started: {error}")),
            unrecorded(),
        )
        .expect("a worker");
        Self {
            jobs,
            thread,
            ran,
            lease,
        }
    }

    /// Posts a job that reads nothing, and gives the thread it ran on.
    fn run(&self) -> u32 {
        let ids = verbatim_model::objects::MsaaIds {
            window: verbatim_win32::window::desktop_window()
                .and_then(verbatim_model::WindowHandle::new)
                .expect("the desktop"),
            object: verbatim_model::objects::objid::CLIENT,
            child: 0,
        };
        let read = Op::from(Read {
            subject: Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
            set: ReadSet::of(&[]),
        });
        let batch = Batch::new(vec![read], Vec::new()).expect("a batch");
        let job = Job::Steps(Run::of_test(1, batch));
        let job = ToWorker::job(WorkerId::mint(1), job, Names::new());
        let job = unrecorded().send(Route::RootToWorker(1), job);
        self.jobs
            .post(Posted::Stamped(Box::new(job)))
            .expect("the worker waits");
        self.ran.recv_timeout(LIMIT).expect("the job ran")
    }

    fn end(self) {
        drop(self.jobs);
        assert!(self.thread.ended_within(LIMIT), "the worker's thread ends");
        self.thread.join().expect("it ends, not unwound");
        drop(self.lease);
    }
}

/// Whether a message sent to `window` is answered within [`LIMIT`].
fn answers(window: HWND) -> bool {
    let limit = u32::try_from(LIMIT.as_millis()).expect("short");
    // SAFETY: a message that carries nothing, sent with a bound.
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL,
            limit,
            None,
        )
    };
    sent.0 != 0
}

/// A message sent to the window COM gave an idle worker's thread is
/// answered. A program's sender of it would wait for as long as the worker
/// were idle.
#[test]
fn a_message_sent_to_an_idle_workers_window_is_answered() {
    let worker = Waiting::start(|| {});
    let thread = worker.run();
    let mut window = None;
    let window = loop {
        // SAFETY: message-only windows of COM's class, looked for by name.
        let next = unsafe {
            FindWindowExW(
                Some(HWND_MESSAGE),
                window,
                w!("OleMainThreadWndClass"),
                None,
            )
        };
        let next = next.expect("the worker's thread has a window of COM's");
        // SAFETY: it reads the window's thread, 0 for one that is gone.
        if unsafe { GetWindowThreadProcessId(next, None) } == thread {
            break next;
        }
        window = Some(next);
    };
    assert!(answers(window), "the idle worker answers no message");
    worker.end();
}

/// Posts itself each message it is given of `WM_APP`, so that one is always
/// waiting.
unsafe extern "system" fn posts_itself(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    if message == WM_APP {
        // SAFETY: the window is this procedure's own.
        unsafe { PostMessageW(Some(window), WM_APP, w, l) }.expect("posted");
        return LRESULT(0);
    }
    // SAFETY: the message as Windows gave it.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// A job posted while the worker's thread always has a message waiting is
/// run: the worker looks in its channel between any two of them.
#[test]
fn a_job_posted_among_messages_without_end_is_run() {
    let worker = Waiting::start(|| {
        let class = WNDCLASSW {
            lpfnWndProc: Some(posts_itself),
            lpszClassName: w!("VerbatimTestPostsItself"),
            ..WNDCLASSW::default()
        };
        // SAFETY: a class of this process's own, whose procedure is above.
        // At the second job it is there already, and the answer is 0.
        unsafe { RegisterClassW(&raw const class) };
        // SAFETY: a message-only window of that class, which ends with its
        // thread.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        };
        let window = window.expect("a window");
        // SAFETY: the window just made.
        unsafe { PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)) }.expect("posted");
    });
    let first = worker.run();
    assert_eq!(worker.run(), first, "the same thread runs both");
    worker.end();
}
