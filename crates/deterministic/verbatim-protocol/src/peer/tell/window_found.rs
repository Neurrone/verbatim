//! The form of a window that an event's element was found in: `{"Ok": …}`, as the
//! recordings hold it, from when a tell could say that there was none.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::peer::failure::NoAnswer;
use crate::peer::window::WindowFacts;

pub(super) fn serialize<S: Serializer>(
    window: &WindowFacts,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    Ok::<_, NoAnswer>(window).serialize(serializer)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<WindowFacts>, D::Error> {
    let found = Result::<Box<WindowFacts>, NoAnswer>::deserialize(deserializer)?;
    found.map_err(|why| serde::de::Error::custom(format!("an event's window is not one: {why:?}")))
}
