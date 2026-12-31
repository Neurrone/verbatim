//! The calls that a replay passes over.

use std::marker::PhantomData;

use super::{Fake, Lines, Written};
use crate::api::{Call, Recorded, Replayed, Told};
use crate::json::Json;

/// A passed call is read back whatever its list, its arguments and its answer, so that
/// no such list touches a recording; a call of any other unknown list is refused.
#[test]
fn a_passed_call_loads_whatever_its_list_and_answer() {
    let text = r#"["outside no_list no_call",1,{"b":2,"a":"\ud800"}]"#;
    let call: Call = serde_json::from_str(text).unwrap();
    assert!(call.is_outside());
    assert_eq!(call.kind(), "outside no_list no_call");
    assert_eq!(serde_json::to_string(&call).unwrap(), text);
    let answer = Json::parse(b"7").unwrap();
    assert_eq!(call.answered(&answer).unwrap(), []);
    assert_eq!(call.answered_blobs(&answer).unwrap(), []);
    serde_json::from_str::<Call>(r#"["no_list no_call",1]"#).unwrap_err();
}

api! {
    /// Children, for these tests.
    pub trait TestPassedApi, passed test_passed, live {
        /// A child.
        Child,
    } {
        /// Starts a child.
        fn launch(name: String) -> Result<Self::Child, std::io::Error>;
        /// Ends one.
        fn end(child: Self::Child) -> ();
    }
}

/// A live child, which is neither cloned nor written.
pub struct Child(u32);

impl Told for Child {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.0 })
    }
}

impl TestPassedApi for Fake {
    type Child = Child;

    fn launch(&mut self, name: String) -> Result<Child, std::io::Error> {
        let id = u32::try_from(name.len()).unwrap();
        let refused = || std::io::Error::from_raw_os_error(5);
        (id > 0).then_some(Child(id)).ok_or_else(refused)
    }

    fn end(&mut self, _: Child) {}
}

/// A passed call's lines say what its live values say of themselves.
#[test]
fn a_passed_call_is_written_by_what_its_values_tell() {
    let written = Written::new();
    let mut api = Recorded::new(Fake, written);
    let child = api.launch("reader".to_owned()).unwrap();
    api.end(child);
    assert!(api.launch(String::new()).is_err());
    let refused = serde_json::to_string(&std::io::Error::from_raw_os_error(5).to_string());
    let lines = written.lines();
    let lines: Vec<String> = lines.iter().map(|line| line.content().unwrap()).collect();
    let expected = [
        r#"["outside test_passed launch","reader"]"#.to_owned(),
        r#"[1,{"Ok":{"pid":6}}]"#.to_owned(),
        r#"["outside test_passed end",{"pid":6}]"#.to_owned(),
        "[3,null]".to_owned(),
        r#"["outside test_passed launch",""]"#.to_owned(),
        format!(r#"[5,{{"Err":{{"code":5,"text":{}}}}}]"#, refused.unwrap()),
    ];
    assert_eq!(lines, expected);
}

/// Whether a type has the passed list: [`Asks::HAS`] for one that has, and
/// [`Lacks::HAS`], which it stands before, for any other.
struct Asks<A>(PhantomData<A>);
trait Lacks {
    const HAS: bool = false;
}
impl<A> Lacks for Asks<A> {}
impl<A: TestPassedApi> Asks<A> {
    const HAS: bool = true;
}
const _: () = assert!(
    Asks::<Recorded<Fake>>::HAS,
    "recorded code makes a passed call"
);
const _: () = assert!(!Asks::<Replayed<Lines>>::HAS, "replayed code makes none");
