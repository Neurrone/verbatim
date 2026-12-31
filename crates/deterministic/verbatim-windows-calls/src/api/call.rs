//! A call of any API, as its line in a recording holds it.

use std::fmt::Debug;

use serde::de::{self, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::WindowsCall;
use super::callback::Registration;
use super::msaa::{Ia2Call, MsaaCall};
use super::others::{ClipboardCall, FilesCall, MenuCall, ProcessCall, ProgramCall, ShellCall};
use super::passed::Passed;
#[cfg(test)]
use super::tests;
use super::uia::{UiaCacheCall, UiaCall};
use crate::blob::Hash;
use crate::json::Json;
use crate::object::ObjectId;

/// The first word of the kind of every call that the replay passes over.
const OUTSIDE: &str = "outside";

/// A call of any API, as its `typed` line holds it: `[kind, args...]`,
/// the kind its API's name and its method's, such as `"uia focused"`, and
/// the arguments in the method's order.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// A call of [`WindowsApi`](super::WindowsApi).
    Windows(WindowsCall),
    /// A call of [`UiaApi`](super::UiaApi).
    Uia(UiaCall),
    /// A call of [`UiaCacheApi`](super::UiaCacheApi).
    UiaCache(UiaCacheCall),
    /// A call of [`MsaaApi`](super::MsaaApi).
    Msaa(MsaaCall),
    /// A call of [`Ia2Api`](super::Ia2Api).
    Ia2(Ia2Call),
    /// A call of [`ProcessApi`](super::ProcessApi).
    Process(ProcessCall),
    /// A call of [`ProgramApi`](super::ProgramApi).
    Program(ProgramCall),
    /// A call of [`FilesApi`](super::FilesApi).
    Files(FilesCall),
    /// A call of [`MenuApi`](super::MenuApi).
    Menu(MenuCall),
    /// A call of [`ShellApi`](super::ShellApi).
    Shell(ShellCall),
    /// A call of [`ClipboardApi`](super::ClipboardApi).
    Clipboard(ClipboardCall),
    /// A registration, which takes a sink for its callbacks.
    Registration(Registration),
    /// A call that no replayed code makes, of whatever list.
    Outside(Passed),
    /// A call of the test API.
    #[cfg(test)]
    Test(tests::TestCall),
}

impl Call {
    /// Its kind: its API's name and its method's, as its line writes it.
    #[must_use]
    pub fn kind(&self) -> String {
        let (api, method) = match self {
            Self::Windows(call) => ("windows", call.method()),
            Self::Uia(call) => ("uia", call.method()),
            Self::UiaCache(call) => ("uia_cache", call.method()),
            Self::Msaa(call) => ("msaa", call.method()),
            Self::Ia2(call) => ("ia2", call.method()),
            Self::Process(call) => ("process", call.method()),
            Self::Program(call) => ("program", call.method()),
            Self::Files(call) => ("files", call.method()),
            Self::Menu(call) => ("menu", call.method()),
            Self::Shell(call) => ("shell", call.method()),
            Self::Clipboard(call) => ("clipboard", call.method()),
            Self::Registration(call) => ("registration", call.method()),
            Self::Outside(call) => (OUTSIDE, call.name()),
            #[cfg(test)]
            Self::Test(call) => ("test", call.method()),
        };
        format!("{api} {method}")
    }

    /// Whether it acts, so that a replay must make it where the run made it:
    /// what the recording holds after it reacted to it. Each API's list
    /// declares it of its methods.
    #[must_use]
    pub fn acts(&self) -> bool {
        match self {
            Self::Windows(call) => call.acts(),
            Self::Uia(call) => call.acts(),
            Self::UiaCache(call) => call.acts(),
            Self::Msaa(call) => call.acts(),
            Self::Ia2(call) => call.acts(),
            Self::Process(call) => call.acts(),
            Self::Program(call) => call.acts(),
            Self::Files(call) => call.acts(),
            Self::Menu(call) => call.acts(),
            Self::Shell(call) => call.acts(),
            Self::Clipboard(call) => call.acts(),
            Self::Registration(call) => call.acts(),
            Self::Outside(_) => false,
            #[cfg(test)]
            Self::Test(call) => call.acts(),
        }
    }

    /// Whether no replayed code makes it, so that a replay passes over it.
    #[must_use]
    pub const fn is_outside(&self) -> bool {
        matches!(self, Self::Outside(_))
    }

    /// The objects its arguments name.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Windows(call) => call.objects(),
            Self::Uia(call) => call.objects(),
            Self::UiaCache(call) => call.objects(),
            Self::Msaa(call) => call.objects(),
            Self::Ia2(call) => call.objects(),
            Self::Process(call) => call.objects(),
            Self::Program(call) => call.objects(),
            Self::Files(call) => call.objects(),
            Self::Menu(call) => call.objects(),
            Self::Shell(call) => call.objects(),
            Self::Clipboard(call) => call.objects(),
            Self::Registration(registration) => registration.objects(),
            Self::Outside(_) => Vec::new(),
            #[cfg(test)]
            Self::Test(call) => call.objects(),
        }
    }

    /// The object its own line gives ([`Registration::gives`]); none for any
    /// other call, whose answer gives what it gives.
    #[must_use]
    pub const fn gives(&self) -> Option<ObjectId> {
        match self {
            Self::Registration(registration) => registration.gives(),
            Self::Windows(_)
            | Self::Uia(_)
            | Self::UiaCache(_)
            | Self::Msaa(_)
            | Self::Ia2(_)
            | Self::Process(_)
            | Self::Program(_)
            | Self::Files(_)
            | Self::Menu(_)
            | Self::Shell(_)
            | Self::Clipboard(_)
            | Self::Outside(_) => None,
            #[cfg(test)]
            Self::Test(_) => None,
        }
    }

    /// Changes each object its arguments name by `change`.
    pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut ObjectId)) {
        match self {
            Self::Windows(call) => call.objects_mut(change),
            Self::Uia(call) => call.objects_mut(change),
            Self::UiaCache(call) => call.objects_mut(change),
            Self::Msaa(call) => call.objects_mut(change),
            Self::Ia2(call) => call.objects_mut(change),
            Self::Process(call) => call.objects_mut(change),
            Self::Program(call) => call.objects_mut(change),
            Self::Files(call) => call.objects_mut(change),
            Self::Menu(call) => call.objects_mut(change),
            Self::Shell(call) => call.objects_mut(change),
            Self::Clipboard(call) => call.objects_mut(change),
            Self::Registration(registration) => registration.objects_mut(change),
            Self::Outside(_) => {}
            #[cfg(test)]
            Self::Test(call) => call.objects_mut(change),
        }
    }

    /// The objects `answer`, its recorded answer, gives.
    ///
    /// # Errors
    ///
    /// The answer is not of the call's answer type.
    pub fn answered(&self, answer: &Json) -> Result<Vec<ObjectId>, serde_json::Error> {
        match self {
            Self::Windows(call) => call.answered(answer),
            Self::Uia(call) => call.answered(answer),
            Self::UiaCache(call) => call.answered(answer),
            Self::Msaa(call) => call.answered(answer),
            Self::Ia2(call) => call.answered(answer),
            Self::Process(call) => call.answered(answer),
            Self::Program(call) => call.answered(answer),
            Self::Files(call) => call.answered(answer),
            Self::Menu(call) => call.answered(answer),
            Self::Shell(call) => call.answered(answer),
            Self::Clipboard(call) => call.answered(answer),
            Self::Registration(registration) => registration.answered(answer),
            Self::Outside(_) => Ok(Vec::new()),
            #[cfg(test)]
            Self::Test(call) => call.answered(answer),
        }
    }

    /// The blobs `answer`, its recorded answer, names: the loader's
    /// enumerator. A registration's answer names none, nor does a [`Passed`] one's.
    ///
    /// # Errors
    ///
    /// The answer is not of the call's answer type.
    pub fn answered_blobs(&self, answer: &Json) -> Result<Vec<Hash>, serde_json::Error> {
        match self {
            Self::Windows(call) => call.answered_blobs(answer),
            Self::Uia(call) => call.answered_blobs(answer),
            Self::UiaCache(call) => call.answered_blobs(answer),
            Self::Msaa(call) => call.answered_blobs(answer),
            Self::Ia2(call) => call.answered_blobs(answer),
            Self::Process(call) => call.answered_blobs(answer),
            Self::Program(call) => call.answered_blobs(answer),
            Self::Files(call) => call.answered_blobs(answer),
            Self::Menu(call) => call.answered_blobs(answer),
            Self::Shell(call) => call.answered_blobs(answer),
            Self::Clipboard(call) => call.answered_blobs(answer),
            Self::Registration(_) | Self::Outside(_) => Ok(Vec::new()),
            #[cfg(test)]
            Self::Test(call) => call.answered_blobs(answer),
        }
    }
}

impl Serialize for Call {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        seq.serialize_element(&self.kind())?;
        match self {
            Self::Windows(call) => call.write_args(&mut seq)?,
            Self::Uia(call) => call.write_args(&mut seq)?,
            Self::UiaCache(call) => call.write_args(&mut seq)?,
            Self::Msaa(call) => call.write_args(&mut seq)?,
            Self::Ia2(call) => call.write_args(&mut seq)?,
            Self::Process(call) => call.write_args(&mut seq)?,
            Self::Program(call) => call.write_args(&mut seq)?,
            Self::Files(call) => call.write_args(&mut seq)?,
            Self::Menu(call) => call.write_args(&mut seq)?,
            Self::Shell(call) => call.write_args(&mut seq)?,
            Self::Clipboard(call) => call.write_args(&mut seq)?,
            Self::Registration(call) => call.write_args(&mut seq)?,
            Self::Outside(call) => {
                for arg in call.args() {
                    seq.serialize_element(arg)?;
                }
            }
            #[cfg(test)]
            Self::Test(call) => call.write_args(&mut seq)?,
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Call {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(CallVisitor)
    }
}

/// Reads a call's kind, then its arguments by the method the kind names.
struct CallVisitor;

impl<'de> Visitor<'de> for CallVisitor {
    type Value = Call;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a call: its kind, then its arguments")
    }

    fn visit_seq<Q: SeqAccess<'de>>(self, mut seq: Q) -> Result<Call, Q::Error> {
        let kind: String = seq
            .next_element()?
            .ok_or_else(|| de::Error::custom("a call names no kind"))?;
        let Some((api, method)) = kind.split_once(' ') else {
            return Err(de::Error::custom(format!(
                "{kind:?} names no API and method"
            )));
        };
        let call = match api {
            "windows" => WindowsCall::read_args(method, &mut seq)?.map(Call::Windows),
            "uia" => UiaCall::read_args(method, &mut seq)?.map(Call::Uia),
            "uia_cache" => UiaCacheCall::read_args(method, &mut seq)?.map(Call::UiaCache),
            "msaa" => MsaaCall::read_args(method, &mut seq)?.map(Call::Msaa),
            "ia2" => Ia2Call::read_args(method, &mut seq)?.map(Call::Ia2),
            "process" => ProcessCall::read_args(method, &mut seq)?.map(Call::Process),
            "program" => ProgramCall::read_args(method, &mut seq)?.map(Call::Program),
            "files" => FilesCall::read_args(method, &mut seq)?.map(Call::Files),
            "menu" => MenuCall::read_args(method, &mut seq)?.map(Call::Menu),
            "shell" => ShellCall::read_args(method, &mut seq)?.map(Call::Shell),
            "clipboard" => ClipboardCall::read_args(method, &mut seq)?.map(Call::Clipboard),
            "registration" => Registration::read_args(method, &mut seq)?.map(Call::Registration),
            OUTSIDE => {
                let mut args = Vec::new();
                while let Some(arg) = seq.next_element()? {
                    args.push(arg);
                }
                Some(Call::Outside(Passed::read(method.to_owned(), args)))
            }
            #[cfg(test)]
            "test" => tests::TestCall::read_args(method, &mut seq)?.map(Call::Test),
            _ => None,
        };
        // `serde_json` refuses an element left unread, so a call with more
        // arguments than its method takes.
        call.ok_or_else(|| de::Error::custom(format!("{kind:?} is no call's kind")))
    }
}
