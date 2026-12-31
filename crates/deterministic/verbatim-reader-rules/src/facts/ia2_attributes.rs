// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Babbage B.V., Leonard de Ruijter, Wang Chong
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! `IAccessible2`'s attributes, taken apart from the one text an application
//! writes them as, by NVDA's `splitIA2Attribs`
//! (`IAccessibleHandler/__init__.py` 1226 to 1299).

use super::OfIa2;
use crate::platform::{Apis, Call};
use crate::values::Msaa;
use std::collections::BTreeMap;
use verbatim_model::property::{Attribute, Attributes, props};

impl OfIa2 for props::Ia2Attributes {
    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<Attributes>> {
        from.attributes().map(Some)
    }
}

impl<P: Apis> Msaa<'_, P> {
    /// `IAccessible2`'s attributes, read once per read of the object, none for
    /// an object without it.
    pub(crate) fn attributes(&mut self) -> Call<Attributes> {
        if let Some(read) = &self.attributes {
            return read.clone();
        }
        let read = match self.object.ia2() {
            Some(ia2) => self.platform.ia2_attributes(ia2).map(|text| split(&text)),
            None => Ok(Attributes::default()),
        };
        self.attributes = Some(read.clone());
        read
    }
}

/// As long as this, a text has its images' data left out
/// (`ATTRIBS_STRING_BASE64_THRESHOLD`, 1222).
const LONG: usize = 4096;

/// The attributes `written`: `name:value;` each, or `name:part=value,...;` for
/// one with parts, a backslash before a character that stands for itself. A
/// text that breaks these rules is no failure, but its attributes may be
/// strange.
fn split(written: &str) -> Attributes {
    let long = written.chars().count() >= LONG;
    let mut attributes = BTreeMap::new();
    let mut one = Reading::default();
    let mut escaped = false;
    for character in written.chars() {
        match character {
            _ if escaped => {
                one.text.push(character);
                escaped = false;
            }
            '\\' => escaped = true,
            ':' => one.name = std::mem::take(&mut one.text),
            '=' => one.part = std::mem::take(&mut one.text),
            ',' => {
                // One with no part to end is dropped, but its text goes on.
                one.end_part();
            }
            ';' => std::mem::take(&mut one).end(&mut attributes, long),
            _ => one.text.push(character),
        }
    }
    one.end(&mut attributes, long);
    Attributes(attributes)
}

/// The attribute being read.
#[derive(Default)]
struct Reading {
    name: String,
    /// The name of the part being read, empty for none.
    part: String,
    parts: BTreeMap<String, String>,
    /// What is read of a name or a value.
    text: String,
}

impl Reading {
    fn end_part(&mut self) {
        if !self.part.is_empty() {
            let text = std::mem::take(&mut self.text);
            self.parts.insert(std::mem::take(&mut self.part), text);
        }
    }

    /// Adds it to `attributes`: nothing for one with neither a name nor parts.
    fn end(mut self, attributes: &mut BTreeMap<String, Attribute>, long: bool) {
        self.end_part();
        if !self.parts.is_empty() {
            attributes.insert(self.name, Attribute::Parts(self.parts));
        } else if !self.name.is_empty() {
            let text = if long && self.name == "src" {
                without_data(self.text)
            } else {
                self.text
            };
            attributes.insert(self.name, Attribute::Text(text));
        }
    }
}

/// An image's address with its data left out, as NVDA leaves it out so that a
/// large one does not hold it up (`ATTRIBS_STRING_BASE64_PATTERN`, 1218).
fn without_data(address: String) -> String {
    match address.split_once(";base64,") {
        Some((kind, _)) if kind.starts_with("data:") => format!("{kind};base64,<truncated>"),
        Some(_) | None => address,
    }
}

#[cfg(test)]
mod tests {
    use super::split;
    use verbatim_model::property::Attribute;

    fn texts(written: &str) -> Vec<(String, String)> {
        let attributes = split(written).0.into_iter();
        let text = |value| match value {
            Attribute::Text(text) => text,
            Attribute::Parts(parts) => format!("{parts:?}"),
        };
        attributes
            .map(|(name, value)| (name, text(value)))
            .collect()
    }

    fn pairs(given: &[(&str, &str)]) -> Vec<(String, String)> {
        let given = given.iter();
        given
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// One attribute, several, none after the last, a character that stands for
    /// itself, and a text that breaks the rules.
    #[test]
    fn a_written_text_is_taken_apart_as_nvda_does() {
        assert_eq!(texts(""), []);
        assert_eq!(texts("tag:div;"), pairs(&[("tag", "div")]));
        let several = pairs(&[("level", "2"), ("tag", "h2")]);
        assert_eq!(texts("tag:h2;level:2"), several);
        assert_eq!(
            texts(r"src:http\://a\;b;id:"),
            pairs(&[("id", ""), ("src", "http://a;b")])
        );
        // A comma where no part was begun ends nothing: what is before it stays.
        assert_eq!(texts("tag:a,b;"), pairs(&[("tag", "ab")]));
        assert_eq!(texts("noname;"), []);
        assert_eq!(texts(":value;"), []);
    }

    #[test]
    fn an_attribute_with_parts_holds_each() {
        let parts = pairs(&[("margin", r#"{"left": "3", "right": "4"}"#), ("tag", "p")]);
        assert_eq!(texts("margin:left=3,right=4;tag:p;"), parts);
        assert_eq!(
            texts("margin:left=3"),
            pairs(&[("margin", r#"{"left": "3"}"#)])
        );
    }

    /// The data of an image in a long text is left out, its address kept.
    #[test]
    fn a_long_texts_image_data_is_left_out() {
        let data = "A".repeat(5000);
        let written = format!(r"tag:img;src:data\:image/png\;base64\,{data};id:one;");
        let expected = pairs(&[
            ("id", "one"),
            ("src", "data:image/png;base64,<truncated>"),
            ("tag", "img"),
        ]);
        assert_eq!(texts(&written), expected);
        assert_eq!(texts(&format!("id:{data};")), pairs(&[("id", &data)]));
        // A text is long from the 4,096th character on, as it is written.
        let before = r"tag:img;src:data\:image/png\;base64\,";
        for (length, cut) in [(4095, None), (4096, Some("<truncated>"))] {
            let data = "A".repeat(length - before.len());
            let source = format!("data:image/png;base64,{}", cut.unwrap_or(&data));
            let expected = pairs(&[("src", &source), ("tag", "img")]);
            assert_eq!(texts(&format!("{before}{data}")), expected, "{length}");
        }
    }
}

#[cfg(test)]
mod read_tests;
