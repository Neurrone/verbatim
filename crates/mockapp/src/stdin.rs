//! Stdin command parsing and the reader thread.
//!
//! Commands are one per line: `set-name <id> <text>`, `set-description <id> <text>`, `set-text <id> <JSON string>`,
//! `set-value <id> <text>`,
//! `caret <id> <start> [<end> [end]]`, `select <id> <start> [<end> [end]]`,
//! `focus <id>`, `raise <id> <event or property id>`, `focus-edit`,
//! `focus-control <hwnd>`, `focus-item <row>`, `select-item <row|all> <on|off>`, `disconnect <id> [<method>]`,
//! `unlink <id>`,
//! `client-identity`, `slow <ms>`,
//! `answer-property <property id> <fail|empty|usual>`,
//! `answer-acc-role <fail|empty|usual>`,
//! `answer-acc-navigate <fail|usual|child id>`, `answer-acc-parent <hwnd>`, `thread-window`,
//! `close-thread-window <hwnd>`, `host-caret <lines|hidden>`, `edit-text <JSON string>`, `hold`, `release`, `hang`,
//! `while-hung <command>`,
//! `popup-menu <JSON array of strings>`, and `quit`.
//! Parsing runs on a dedicated thread (reading stdin blocks, and the window
//! thread must keep pumping its message loop); the commands the window
//! thread applies are handed to it over a channel, woken by a lightweight
//! posted message. The window thread acknowledges each command on stdout
//! once it has taken effect: `applied`, or `rejected: <reason>`; `quit` not
//! at all. `release` is applied and acknowledged by the reading thread
//! itself, since the window thread is the one a `hold` or a `hang` holds, and
//! `while-hung` is handed to a hung window thread by it.

use std::io::BufRead;
use std::sync::mpsc::Sender;

use crate::hits::Method;
use crate::tree::Fault;

/// How every UIA provider answers `GetPropertyValue` for the property
/// `answer-property` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PropertyAnswer {
    /// The call fails with `E_FAIL`.
    Fail,
    /// The call answers `VT_EMPTY`.
    Empty,
    /// The call answers as usual.
    Usual,
}

/// How every object answers `accNavigate` (`answer-acc-navigate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavigateAnswer {
    /// The call fails with `E_FAIL`.
    Fail,
    /// The call answers this number (`VT_I4`).
    Child(i32),
    /// The call answers as usual.
    Usual,
}

/// One parsed stdin line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// A command the window thread applies.
    Window(Command),
    /// `release`: lets the call `hold` held go on, or ends a `hang`. Applied and
    /// acknowledged on the stdin thread, since the window thread is the
    /// one held.
    Release,
    /// `while-hung <command>`: the window thread that `hang` holds applies this
    /// change to the tree and acknowledges it, and still handles no message, as
    /// an application busy on its window's thread goes on raising events.
    /// Rejected when it does not hang.
    WhileHung(TreeCommand),
}

/// A command the window thread applies.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// A change to the scripted tree, which its backend applies.
    Tree(TreeCommand),
    /// `slow <ms>`: every provider call from now on is answered that many
    /// milliseconds late, as by an application busy building a window; 0
    /// answers at once again. Applied on the window thread, so the calls
    /// before it are answered at the old pace.
    Slow(u64),
    /// `answer-property <property id> fail`, `... empty` or `... usual`:
    /// from now on every provider's `GetPropertyValue` for that UIA
    /// property, by its numeric id, fails (`E_FAIL`), answers an empty
    /// value (`VT_EMPTY`), as a provider that does not support it does, or
    /// answers as usual again; one property at a time, the last named. A
    /// pattern's property is refused.
    /// UIA-only.
    AnswerProperty(i32, PropertyAnswer),
    /// `answer-acc-role fail`, `... empty` or `... usual`: from now on
    /// every object's `accRole` fails (`E_FAIL`), answers an empty value
    /// (`VT_EMPTY`), as an object with no role does, or answers as usual
    /// again: `answer-property`'s counterpart for MSAA's role. MSAA-only.
    AnswerAccRole(PropertyAnswer),
    /// `answer-acc-navigate fail`, `... usual` or `... <child id>`: from now
    /// on every object's `accNavigate` fails (`E_FAIL`), answers as usual
    /// again, or answers that number (`VT_I4`). MSAA-only.
    AnswerAccNavigate(NavigateAnswer),
    /// `answer-acc-parent <hwnd>`: from now on the root's `accParent` answers
    /// that window's client object, as an application's does whose tree
    /// leaves out its window's own object. MSAA-only.
    AnswerAccParent(isize),
    /// `thread-window`: makes a hidden top-level window on a UI thread of
    /// its own, which runs its message loop for as long as mockapp runs,
    /// and answers `thread-window <hwnd>`, the window's decimal handle: a
    /// window of the application on another thread than the host's.
    ThreadWindow,
    /// `close-thread-window <hwnd>`: asks the window `thread-window` made,
    /// by its decimal handle, to close, as its close button does, which
    /// destroys it on its own thread, and acknowledges once it is gone.
    CloseThreadWindow(isize),
    /// `host-caret <lines>`: makes a caret in the host window, which blinks, and
    /// has the window answer `EM_GETLINECOUNT` with that many lines from now on,
    /// as an edit field of a class of its own does, 0 as a window that draws its
    /// own text does. `host-caret hidden`, `None`, hides it.
    HostCaret(Option<u32>),
    /// `edit-text <JSON string>`: replaces the edit control's text with
    /// the string, exactly, by `WM_SETTEXT`, raising no event, so that a
    /// bare line feed stays one; written as a JSON string so its line
    /// breaks are escapes on the one line. MSAA-only.
    EditText(String),
    /// `hold`: the next provider call, whichever client makes it, or the
    /// next message a client sends the edit control, whichever comes
    /// first, prints `held <method>` (`held EM_GETSEL` for a message) on
    /// stdout as it begins and then waits until `release`, so a test knows
    /// a call is in progress and decides when it finishes. Applied on the
    /// window thread, so the calls before it are not held.
    Hold,
    /// `focus-edit`: gives the edit control the keyboard focus (`SetFocus`),
    /// as an application does when its window opens, so that the control
    /// makes its caret; Windows and the control raise what they raise.
    /// MSAA-only.
    FocusEdit,
    /// `focus-control <hwnd>`: gives a real control, or the host window
    /// itself, by its decimal handle, the keyboard focus (`SetFocus`), as an
    /// application or the Tab key does; Windows and the control raise what
    /// they raise.
    FocusControl(isize),
    /// `focus-item <row>`: moves the focus of the first list view to that
    /// row, the first being 0, its selection left as it is, as Control with
    /// an arrow key does.
    FocusItem(usize),
    /// `select-item <row> <on|off>`: selects or clears that row of the first
    /// list view, its other rows left as they are, as Control with Space or a
    /// click does; with `all`, `None`, every row, as Select All does. A
    /// client cannot send either message itself, since its item is a pointer.
    SelectItem(Option<usize>, bool),
    /// `popup-menu <JSON array of strings>`: acknowledged, and then a real
    /// popup menu of those items is open over the window until a key posted to
    /// it or the user closes it; later commands are applied meanwhile.
    PopupMenu(Vec<String>),
    /// `hang`: acknowledged, and then the window thread handles no message
    /// until `release`, as a hung application's does.
    Hang,
    /// `quit`.
    Quit,
    /// A line that is no command, rejected on the window thread, so its
    /// acknowledgement keeps its place among the others'.
    Unrecognized(String),
}

/// A change to the scripted tree, applied by the window's backend.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TreeCommand {
    /// `set-name <id> <text>`, raising the backend's name change; `None`
    /// clears the name (`set-name <id>` with nothing after the id).
    SetName(String, Option<String>),
    /// `set-description <id> <text>`, raising `EVENT_OBJECT_DESCRIPTIONCHANGE`.
    /// MSAA-only.
    SetDescription(String, String),
    /// `set-text <id> <JSON string>`: replaces a node's text, raising
    /// nothing. A range a client holds past the text's new end is at that
    /// end, as Notepad and a WPF text box put it. UIA-only; `edit-text` is
    /// the edit control's.
    SetText(String, String),
    /// `set-value <id> <text>`: gives a node another value, raising nothing.
    /// UIA-only.
    SetValue(String, String),
    /// `caret <id> <start> [<end> [end]]`: selects a text node's text from
    /// `start` to `end` (UTF-16 offsets; the caret alone at `start` when
    /// `end` is left out), raising no event, as an application's caret
    /// moves before the client asks where it is. Refused for a node
    /// without text, a start after the end, or an end past the text's; on
    /// MSAA the node is the one the edit control holds, and the offsets
    /// are the control's own, each line break two. `TextPattern2`'s caret is
    /// the selection's start, or its end with the word `end` after the
    /// offsets, as Windows 11 Notepad's is after Shift+Right Arrow (UIA
    /// only).
    Caret(String, usize, usize, bool),
    /// `select <id> <start> [<end> [end]]`: `caret`, and then the node
    /// raises UI Automation's text selection change, as an application
    /// does once its caret has moved: Notepad's document raises one after
    /// each caret key in the recording of the scenario `notepad_keys`.
    /// UIA-only.
    Select(String, usize, usize, bool),
    /// `focus <id>`: node `id` takes the focus from the node that had it,
    /// and raises the backend's focus change: UI Automation's, or an
    /// `EVENT_OBJECT_FOCUS` naming the node by an object id of its own and
    /// child 0. File Explorer raises both, one after another as the focus
    /// moves over its items, in the recording of the scenario
    /// `explorer_items`.
    Focus(String),
    /// `raise <id> <event or property id>`: node `id` raises UI
    /// Automation's event of that number, or its event of a change of the
    /// property of that number, with nothing else changed: a notification
    /// (20035) of an added item, `Raised`, with the activity `mockapp`, and
    /// an active text position's change (20036) with no range.
    /// `raise <id> <property id> <value>`, a JSON string, number, Boolean or
    /// array of nodes' ids, for a property whose value is elements, gives the
    /// change that new value whatever the node's own is; without one it
    /// carries none. On MSAA the number is a `WinEvent`'s, raised for
    /// the node as `focus` raises its own, and there is no value to give.
    Raise(String, i32, Option<serde_json::Value>),
    /// `disconnect <id>`: node `id` dies where it stands: its parent
    /// still lists it, but every call on it fails as on an object that is
    /// gone, `UIA_E_ELEMENTNOTAVAILABLE` on UIA and `RPC_E_DISCONNECTED`
    /// on MSAA, as an element of a menu that closed after its parent named
    /// it does. Raises no event. `disconnect <id> <method>`, such as
    /// `disconnect news RangeGetText`, has it die in the next provider call
    /// to that method ([`Method`]), before the call answers, and so in the
    /// middle of a remote program's run. UIA-only with a method.
    Disconnect(String, Option<Method>),
    /// `unlink <id>`: node `id` leaves its parent, which no longer lists it, as
    /// a link that a page takes away while its text stays. Raises no event.
    /// UIA-only.
    Unlink(String),
    /// `fault <id> <fault>`: node `id` gives that one answer at fault from now on
    /// ([`Fault`], such as `null_selection`). Raises no event. UIA-only.
    Fault(String, Fault),
    /// `loop <id> <to>`: node `id` gives node `to` as its last child too,
    /// so that with a node above it, or itself, the tree loops, as a broken
    /// application's does. Raises no event.
    Loop(String, String),
    /// `client-identity`: the window's client area, the root node, answers
    /// as the object Windows provides for a window's client area does from
    /// then on: `IAccIdentity` with its address, the window's
    /// `OBJID_CLIENT`, so a client finds it again at that address however
    /// it reached it, and `accParent` with the window's own window object.
    /// MSAA-only.
    ClientIdentity,
}

/// `caret`'s and `select`'s arguments, a node's id, a start, and an
/// optional end, as the command `of` makes of them.
fn caret(rest: &str, of: fn(String, usize, usize, bool) -> TreeCommand) -> Option<TreeCommand> {
    let mut parts = rest.split_whitespace();
    let id = parts.next()?;
    let start: usize = parts.next()?.parse().ok()?;
    let end = match parts.next() {
        Some(end) => end.parse().ok()?,
        None => start,
    };
    let at_end = match parts.next() {
        Some("end") => true,
        Some(_) => return None,
        None => false,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(of(id.to_owned(), start, end, at_end))
}

/// `answer-property`'s arguments, a property's numeric id and how it is
/// answered.
fn answer_property(rest: &str) -> Option<Command> {
    let (property, answer) = rest.split_once(' ')?;
    let answer = property_answer(answer)?;
    Some(Command::AnswerProperty(property.parse().ok()?, answer))
}

/// `select-item`'s arguments, a row or every row, and whether it is selected.
fn select_item(rest: &str) -> Option<Command> {
    let (row, on) = rest.split_once(' ')?;
    let row = match row {
        "all" => None,
        row => Some(row.parse().ok()?),
    };
    let on = match on.trim() {
        "on" => true,
        "off" => false,
        _ => return None,
    };
    Some(Command::SelectItem(row, on))
}

/// How a property is answered: `fail`, `empty` or `usual`.
fn property_answer(word: &str) -> Option<PropertyAnswer> {
    match word.trim() {
        "fail" => Some(PropertyAnswer::Fail),
        "empty" => Some(PropertyAnswer::Empty),
        "usual" => Some(PropertyAnswer::Usual),
        _ => None,
    }
}

/// How `accNavigate` is answered: `fail`, `usual` or a child id.
fn navigate_answer(word: &str) -> Option<NavigateAnswer> {
    Some(match word {
        "fail" => NavigateAnswer::Fail,
        "usual" => NavigateAnswer::Usual,
        id => NavigateAnswer::Child(id.parse().ok()?),
    })
}

/// What one stdin line is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// A command.
    Line(Line),
    /// A blank line, ignored.
    Blank,
    /// A line that is no command, handed on as
    /// [`Command::Unrecognized`] to be rejected.
    Unrecognized(String),
}

/// Parses one stdin line.
pub(crate) fn parse_line(line: &str) -> Parsed {
    let line = line.trim();
    if line.is_empty() {
        return Parsed::Blank;
    }
    match command(line) {
        Some(parsed) => Parsed::Line(parsed),
        None => Parsed::Unrecognized(line.to_owned()),
    }
}

/// The command a trimmed, non-blank line names, if it names one.
fn command(line: &str) -> Option<Line> {
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    let tree = |command| Some(Line::Window(Command::Tree(command)));
    match verb {
        "release" if rest.is_empty() => Some(Line::Release),
        "while-hung" => match command(rest)? {
            Line::Window(Command::Tree(command)) => Some(Line::WhileHung(command)),
            Line::Window(_) | Line::Release | Line::WhileHung(_) => None,
        },
        "set-name" => {
            let (id, text) = match rest.split_once(' ') {
                Some((id, text)) => (id, Some(text.trim().to_owned())),
                None => (rest, None),
            };
            if id.is_empty() {
                return None;
            }
            tree(TreeCommand::SetName(id.to_owned(), text))
        }
        "set-description" => {
            let (id, text) = rest.split_once(' ')?;
            tree(TreeCommand::SetDescription(
                id.to_owned(),
                text.trim().to_owned(),
            ))
        }
        "set-text" => {
            let (id, text) = rest.split_once(' ')?;
            tree(TreeCommand::SetText(
                id.to_owned(),
                serde_json::from_str(text).ok()?,
            ))
        }
        "set-value" => {
            let (id, text) = rest.split_once(' ')?;
            tree(TreeCommand::SetValue(id.to_owned(), text.trim().to_owned()))
        }
        "caret" => tree(caret(rest, TreeCommand::Caret)?),
        "select" => tree(caret(rest, TreeCommand::Select)?),
        "focus" if !rest.is_empty() && !rest.contains(' ') => {
            tree(TreeCommand::Focus(rest.to_owned()))
        }
        "raise" => {
            let (id, rest) = rest.split_once(' ')?;
            let (number, value) = match rest.split_once(' ') {
                Some((number, value)) => (number, Some(serde_json::from_str(value).ok()?)),
                None => (rest, None),
            };
            tree(TreeCommand::Raise(
                id.to_owned(),
                number.parse().ok()?,
                value,
            ))
        }
        "disconnect" if !rest.is_empty() => {
            let (id, method) = match rest.split_once(' ') {
                Some((id, method)) => (id, Some(serde_json::from_value(method.into()).ok()?)),
                None => (rest, None),
            };
            tree(TreeCommand::Disconnect(id.to_owned(), method))
        }
        "unlink" if !rest.is_empty() => tree(TreeCommand::Unlink(rest.to_owned())),
        "fault" => {
            let (id, fault) = rest.split_once(' ')?;
            let fault = serde_json::from_value(fault.into()).ok()?;
            tree(TreeCommand::Fault(id.to_owned(), fault))
        }
        "loop" => {
            let (id, to) = rest.split_once(' ')?;
            let to = to.trim();
            if to.contains(' ') {
                return None;
            }
            tree(TreeCommand::Loop(id.to_owned(), to.to_owned()))
        }
        "client-identity" if rest.is_empty() => tree(TreeCommand::ClientIdentity),
        verb => {
            let command = match verb {
                "quit" if rest.is_empty() => Command::Quit,
                "hold" if rest.is_empty() => Command::Hold,
                "focus-edit" if rest.is_empty() => Command::FocusEdit,
                "focus-control" => Command::FocusControl(rest.parse().ok()?),
                "focus-item" => Command::FocusItem(rest.parse().ok()?),
                "select-item" => select_item(rest)?,
                "popup-menu" => Command::PopupMenu(serde_json::from_str(rest).ok()?),
                "hang" if rest.is_empty() => Command::Hang,
                "slow" => Command::Slow(rest.parse().ok()?),
                "answer-property" => answer_property(rest)?,
                "answer-acc-role" => Command::AnswerAccRole(property_answer(rest)?),
                "answer-acc-navigate" => Command::AnswerAccNavigate(navigate_answer(rest)?),
                "answer-acc-parent" => Command::AnswerAccParent(rest.parse().ok()?),
                "thread-window" if rest.is_empty() => Command::ThreadWindow,
                "close-thread-window" => Command::CloseThreadWindow(rest.parse().ok()?),
                "host-caret" if rest == "hidden" => Command::HostCaret(None),
                "host-caret" => Command::HostCaret(Some(rest.parse().ok()?)),
                "edit-text" => Command::EditText(serde_json::from_str(rest).ok()?),
                _ => return None,
            };
            Some(Line::Window(command))
        }
    }
}

/// Reads stdin line by line, sending each command the window thread
/// applies to `sink` and calling `wake` so the window thread's message
/// loop notices. Returns when stdin closes, a `quit` command was sent, or
/// stdin fails, which it reports on stderr; a line that is not UTF-8 is
/// rejected in its place among the acknowledgements, and reading goes on.
pub(crate) fn run(sink: &Sender<Command>, wake: impl Fn()) {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                format!("<a line that is not UTF-8: {error}>")
            }
            Err(error) => {
                eprintln!("mockapp: stdin could not be read, so no command will arrive: {error}");
                break;
            }
        };
        let command = match parse_line(&line) {
            Parsed::Line(Line::Window(command)) => command,
            Parsed::Line(Line::Release) => {
                crate::hits::release();
                crate::window::acknowledge("applied");
                continue;
            }
            Parsed::Line(Line::WhileHung(command)) => {
                if !crate::hits::hand_to_hung(command) {
                    crate::window::acknowledge("rejected: the window thread does not hang");
                }
                continue;
            }
            Parsed::Blank => continue,
            Parsed::Unrecognized(line) => Command::Unrecognized(line),
        };
        let quit = command == Command::Quit;
        if sink.send(command).is_err() {
            break;
        }
        wake();
        if quit {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(line: &str) -> Option<Command> {
        match parse_line(line) {
            Parsed::Line(Line::Window(command)) => Some(command),
            Parsed::Unrecognized(rejected) => {
                assert_eq!(rejected, line.trim());
                None
            }
            other @ (Parsed::Line(_) | Parsed::Blank) => {
                panic!("{line:?} is no window command: {other:?}")
            }
        }
    }

    fn tree(line: &str) -> Option<TreeCommand> {
        match window(line) {
            Some(Command::Tree(command)) => Some(command),
            Some(other) => panic!("{line:?} is no tree command: {other:?}"),
            None => None,
        }
    }

    #[test]
    fn parses_set_name() {
        assert_eq!(
            tree("set-name btn1 New Label"),
            Some(TreeCommand::SetName(
                "btn1".into(),
                Some("New Label".into())
            ))
        );
        assert_eq!(
            tree("set-name btn1"),
            Some(TreeCommand::SetName("btn1".into(), None))
        );
        assert_eq!(tree("set-name"), None);
        assert_eq!(
            tree("set-text notes \"one\\ntwo\""),
            Some(TreeCommand::SetText("notes".into(), "one\ntwo".into()))
        );
        assert_eq!(tree("set-text notes one"), None);
        assert_eq!(
            tree("set-value level 50"),
            Some(TreeCommand::SetValue("level".into(), "50".into()))
        );
        assert_eq!(tree("set-value level"), None);
    }

    #[test]
    fn parses_the_real_controls_commands() {
        assert_eq!(
            tree("set-description level How loud"),
            Some(TreeCommand::SetDescription(
                "level".into(),
                "How loud".into()
            ))
        );
        assert_eq!(tree("set-description level"), None);
        assert_eq!(
            window("focus-control 4660"),
            Some(Command::FocusControl(4660))
        );
        assert_eq!(window("focus-item 2"), Some(Command::FocusItem(2)));
        assert_eq!(
            window("select-item 1 on"),
            Some(Command::SelectItem(Some(1), true))
        );
        assert_eq!(
            window("select-item all off"),
            Some(Command::SelectItem(None, false))
        );
        assert_eq!(
            window(r#"popup-menu ["Open", "Copy path"]"#),
            Some(Command::PopupMenu(vec!["Open".into(), "Copy path".into()]))
        );
        for refused in [
            "popup-menu Open",
            "focus-control",
            "focus-item all",
            "select-item 1",
            "select-item 1 yes",
        ] {
            assert_eq!(window(refused), None, "{refused}");
        }
    }

    #[test]
    fn parses_raise() {
        assert_eq!(
            tree("raise notes 20023"),
            Some(TreeCommand::Raise("notes".into(), 20023, None))
        );
        assert_eq!(
            tree("raise notes 30045 \"two words\""),
            Some(TreeCommand::Raise(
                "notes".into(),
                30045,
                Some("two words".into())
            ))
        );
        assert_eq!(tree("raise notes 30045 two"), None);
        assert_eq!(tree("raise notes"), None);
        assert_eq!(tree("raise notes soon"), None);
    }

    #[test]
    fn parses_caret() {
        assert_eq!(
            tree("caret doc 3"),
            Some(TreeCommand::Caret("doc".into(), 3, 3, false))
        );
        assert_eq!(
            tree("caret doc 3 7"),
            Some(TreeCommand::Caret("doc".into(), 3, 7, false))
        );
        assert_eq!(
            tree("caret doc 3 7 end"),
            Some(TreeCommand::Caret("doc".into(), 3, 7, true))
        );
        assert_eq!(tree("caret doc 3 7 middle"), None);
        assert_eq!(tree("caret doc 3 7 end end"), None);
        assert_eq!(tree("caret doc"), None);
    }

    #[test]
    fn parses_select_and_focus() {
        assert_eq!(
            tree("select doc 3 7"),
            Some(TreeCommand::Select("doc".into(), 3, 7, false))
        );
        assert_eq!(tree("select doc"), None);
        assert_eq!(tree("focus btn1"), Some(TreeCommand::Focus("btn1".into())));
        assert_eq!(tree("focus"), None);
        assert_eq!(tree("focus btn1 btn2"), None);
    }

    #[test]
    fn parses_disconnect_and_client_identity() {
        assert_eq!(
            tree("disconnect notes"),
            Some(TreeCommand::Disconnect("notes".into(), None))
        );
        assert_eq!(tree("disconnect"), None);
        assert_eq!(
            tree("disconnect notes RangeGetText"),
            Some(TreeCommand::Disconnect(
                "notes".into(),
                Some(Method::RangeGetText)
            ))
        );
        assert_eq!(tree("disconnect notes level"), None);
        assert_eq!(
            tree("unlink notes"),
            Some(TreeCommand::Unlink("notes".into()))
        );
        assert_eq!(tree("unlink"), None);
        assert_eq!(tree("client-identity"), Some(TreeCommand::ClientIdentity));
        assert_eq!(tree("client-identity now"), None);
    }

    #[test]
    fn parses_the_trees_shapes() {
        assert_eq!(
            tree("loop box group"),
            Some(TreeCommand::Loop("box".into(), "group".into()))
        );
        assert_eq!(tree("loop box"), None);
        assert_eq!(tree("loop box group pane"), None);
    }

    #[test]
    fn parses_the_window_threads_commands() {
        assert_eq!(window("slow 20"), Some(Command::Slow(20)));
        assert_eq!(window("slow soon"), None);
        assert_eq!(
            window("answer-property 30005 empty"),
            Some(Command::AnswerProperty(30005, PropertyAnswer::Empty))
        );
        assert_eq!(window("answer-property 30005 maybe"), None);
        assert_eq!(
            window("answer-acc-role fail"),
            Some(Command::AnswerAccRole(PropertyAnswer::Fail))
        );
        assert_eq!(
            window("answer-acc-role usual"),
            Some(Command::AnswerAccRole(PropertyAnswer::Usual))
        );
        assert_eq!(
            window("answer-acc-navigate fail"),
            Some(Command::AnswerAccNavigate(NavigateAnswer::Fail))
        );
        assert_eq!(
            window("answer-acc-navigate 2"),
            Some(Command::AnswerAccNavigate(NavigateAnswer::Child(2)))
        );
        assert_eq!(
            window("answer-acc-navigate usual"),
            Some(Command::AnswerAccNavigate(NavigateAnswer::Usual))
        );
        assert_eq!(
            window("answer-acc-parent 1234"),
            Some(Command::AnswerAccParent(1234))
        );
        assert_eq!(window("host-caret 3"), Some(Command::HostCaret(Some(3))));
        assert_eq!(window("host-caret hidden"), Some(Command::HostCaret(None)));
        assert_eq!(window("thread-window"), Some(Command::ThreadWindow));
        assert_eq!(
            window("close-thread-window 1234"),
            Some(Command::CloseThreadWindow(1234))
        );
        assert_eq!(window("close-thread-window"), None);
        assert_eq!(
            window(r#"edit-text "First\nThis""#),
            Some(Command::EditText("First\nThis".to_owned()))
        );
        assert_eq!(window("edit-text First"), None);
        assert_eq!(window("hold"), Some(Command::Hold));
        assert_eq!(window("focus-edit"), Some(Command::FocusEdit));
        assert_eq!(window("hang"), Some(Command::Hang));
        assert_eq!(window("hang 5"), None);
        assert_eq!(window("quit"), Some(Command::Quit));
    }

    #[test]
    fn parses_the_stdin_threads_command() {
        assert_eq!(parse_line("release"), Parsed::Line(Line::Release));
        let focus = TreeCommand::Focus("level".into());
        assert_eq!(
            parse_line("while-hung focus level"),
            Parsed::Line(Line::WhileHung(focus))
        );
        let refused = "while-hung hang";
        assert_eq!(parse_line(refused), Parsed::Unrecognized(refused.into()));
    }

    #[test]
    fn blank_lines_are_blank_and_unknown_ones_unrecognized() {
        assert_eq!(parse_line(""), Parsed::Blank);
        assert_eq!(parse_line("   "), Parsed::Blank);
        assert_eq!(
            parse_line(" frobnicate "),
            Parsed::Unrecognized("frobnicate".into())
        );
        assert_eq!(
            parse_line("press btn1"),
            Parsed::Unrecognized("press btn1".into())
        );
    }
}
