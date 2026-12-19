//! A call of any API, as its line in a recording holds it.

use std::fmt::Debug;

use serde::de::{self, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::WindowsCall;
use super::callback::Registration;
use super::msaa::MsaaCall;
use super::others::{FilesCall, MenuCall, ProcessCall, ShellCall};
use super::replay::Copies;
#[cfg(test)]
use super::tests;
use super::uia::{UiaCacheCall, UiaCall};
use crate::blob::Hash;
use crate::json::Json;
use crate::object::ObjectId;

/// A call of any API, as its `call` line holds it: `[kind, args...]`,
/// the kind its API's name and its method's, such as `"uia focused"`, and
/// the arguments in the method's order (`books/dev/src/explanation/design/recording.md`,
/// "The format").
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
    /// A call of [`ProcessApi`](super::ProcessApi).
    Process(ProcessCall),
    /// A call of [`FilesApi`](super::FilesApi).
    Files(FilesCall),
    /// A call of [`MenuApi`](super::MenuApi).
    Menu(MenuCall),
    /// A call of [`ShellApi`](super::ShellApi).
    Shell(ShellCall),
    /// A registration, which takes a sink for its callbacks.
    Registration(Registration),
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
            Self::Process(call) => ("process", call.method()),
            Self::Files(call) => ("files", call.method()),
            Self::Menu(call) => ("menu", call.method()),
            Self::Shell(call) => ("shell", call.method()),
            Self::Registration(call) => ("registration", call.method()),
            #[cfg(test)]
            Self::Test(call) => ("test", call.method()),
        };
        format!("{api} {method}")
    }

    /// Whether it is a deed: an act on an application, on the input or on
    /// the harness, which what the recording holds after it reacted to, so
    /// that a replay must make it where the run made it
    /// (`books/dev/src/explanation/design/recording.md`, "Matching a call to its answer"). A remote program
    /// is a deed when one of its steps selects, since its run selects in the
    /// application. Every other call is a read, answered when the replay
    /// asks it: the menu's end and its wait come after Core's last step, and
    /// a test's fault acts on Core's own process, whose end its log holds.
    #[must_use]
    pub fn deed(&self) -> bool {
        match self {
            Self::Uia(UiaCall::Run { shapes, .. }) => shapes
                .iter()
                .any(|shape| matches!(shape, super::program::Shape::Select(_))),
            Self::Uia(call) => matches!(call, UiaCall::SetFocus { .. } | UiaCall::Select { .. }),
            Self::Msaa(call) => matches!(call, MsaaCall::TakeFocus { .. }),
            Self::Shell(call) => match call {
                ShellCall::SendKeys { .. }
                | ShellCall::ReleaseAtExit { .. }
                | ShellCall::Ready { .. } => true,
                ShellCall::Fault { .. } => false,
            },
            Self::Menu(call) => match call {
                MenuCall::Show { .. } => true,
                MenuCall::End { .. } | MenuCall::Ended { .. } => false,
            },
            Self::Windows(_)
            | Self::UiaCache(_)
            | Self::Process(_)
            | Self::Files(_)
            | Self::Registration(_) => false,
            #[cfg(test)]
            Self::Test(_) => false,
        }
    }

    /// The objects its arguments name.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Windows(call) => call.objects(),
            Self::Uia(call) => call.objects(),
            Self::UiaCache(call) => call.objects(),
            Self::Msaa(call) => call.objects(),
            Self::Process(call) => call.objects(),
            Self::Files(call) => call.objects(),
            Self::Menu(call) => call.objects(),
            Self::Shell(call) => call.objects(),
            Self::Registration(registration) => registration.objects(),
            #[cfg(test)]
            Self::Test(call) => call.objects(),
        }
    }

    /// The call with each object named by the reference it was first
    /// received as, following `copies`, so that a call on a clone matches
    /// the replay's call on the object it was cloned from.
    #[must_use]
    pub fn by_origin(&self, copies: &Copies) -> Self {
        let mut call = self.clone();
        call.objects_mut(&mut |id: &mut ObjectId| *id = copies.origin(*id));
        call
    }

    /// Changes each object its arguments name by `change`.
    pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut ObjectId)) {
        match self {
            Self::Windows(call) => call.objects_mut(change),
            Self::Uia(call) => call.objects_mut(change),
            Self::UiaCache(call) => call.objects_mut(change),
            Self::Msaa(call) => call.objects_mut(change),
            Self::Process(call) => call.objects_mut(change),
            Self::Files(call) => call.objects_mut(change),
            Self::Menu(call) => call.objects_mut(change),
            Self::Shell(call) => call.objects_mut(change),
            Self::Registration(registration) => registration.objects_mut(change),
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
            Self::Process(call) => call.answered(answer),
            Self::Files(call) => call.answered(answer),
            Self::Menu(call) => call.answered(answer),
            Self::Shell(call) => call.answered(answer),
            Self::Registration(registration) => registration.answered(answer),
            #[cfg(test)]
            Self::Test(call) => call.answered(answer),
        }
    }

    /// The blobs `answer`, its recorded answer, names: the loader's
    /// enumerator (section 6.6). A registration's answer names none.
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
            Self::Process(call) => call.answered_blobs(answer),
            Self::Files(call) => call.answered_blobs(answer),
            Self::Menu(call) => call.answered_blobs(answer),
            Self::Shell(call) => call.answered_blobs(answer),
            Self::Registration(_) => Ok(Vec::new()),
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
            Self::Process(call) => call.write_args(&mut seq)?,
            Self::Files(call) => call.write_args(&mut seq)?,
            Self::Menu(call) => call.write_args(&mut seq)?,
            Self::Shell(call) => call.write_args(&mut seq)?,
            Self::Registration(call) => call.write_args(&mut seq)?,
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
            "process" => ProcessCall::read_args(method, &mut seq)?.map(Call::Process),
            "files" => FilesCall::read_args(method, &mut seq)?.map(Call::Files),
            "menu" => MenuCall::read_args(method, &mut seq)?.map(Call::Menu),
            "shell" => ShellCall::read_args(method, &mut seq)?.map(Call::Shell),
            "registration" => Registration::read_args(method, &mut seq)?.map(Call::Registration),
            #[cfg(test)]
            "test" => tests::TestCall::read_args(method, &mut seq)?.map(Call::Test),
            _ => None,
        };
        // `serde_json` refuses an element left unread, so a call with more
        // arguments than its method takes.
        call.ok_or_else(|| de::Error::custom(format!("{kind:?} is no call's kind")))
    }
}
