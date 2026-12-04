//! `#[derive(NamesIds)]` and `#[derive(NamesPlaces)]`: the one
//! implementation of each trait of `verbatim_model::peer`, which visits
//! every id a record keeps, or every place a message names.
//!
//! The derives visit every field, so each field's type must itself say
//! what it names, and a type that does not say so fails to compile. That is
//! what keeps a held view complete, and a message's ids out of Core's
//! records: no field or variant can be forgotten. They read the
//! declaration's tokens themselves, since they need no more of one than its
//! fields' names.

#![forbid(unsafe_code)]

use std::fmt::Write as _;

use proc_macro::{Delimiter, Group, TokenStream, TokenTree};

/// A trait to implement: its name, its method, and the type that method
/// tells what it finds.
#[derive(Clone, Copy)]
struct Trait(&'static str, &'static str, &'static str);

/// Implements `NamesIds` for a struct or an enum with no generic
/// parameters, visiting every field in order.
#[proc_macro_derive(NamesIds)]
pub fn names_ids(input: TokenStream) -> TokenStream {
    derive(input, Trait("NamesIds", "names_ids", "SeenId"))
}

/// Implements `NamesPlaces` as `NamesIds` is.
#[proc_macro_derive(NamesPlaces)]
pub fn names_places(input: TokenStream) -> TokenStream {
    derive(input, Trait("NamesPlaces", "names_places", "SeenPlace"))
}

fn derive(input: TokenStream, implemented: Trait) -> TokenStream {
    let code = match implement(input, implemented) {
        Ok(code) => code,
        Err(problem) => format!("::core::compile_error!({problem:?});"),
    };
    match code.parse() {
        Ok(tokens) => tokens,
        Err(error) => format!("::core::compile_error!({:?});", error.to_string())
            .parse()
            .unwrap_or_default(),
    }
}

/// The implementation's code for the declaration `input`.
fn implement(input: TokenStream, implemented: Trait) -> Result<String, String> {
    let Trait(trait_name, method, seen) = implemented;
    let mut tokens = input.into_iter();
    let mut kind = None;
    for token in tokens.by_ref() {
        if let TokenTree::Ident(word) = token {
            let word = word.to_string();
            if word == "struct" || word == "enum" {
                kind = Some(word);
                break;
            }
        }
    }
    let (Some(kind), Some(TokenTree::Ident(name))) = (kind, tokens.next()) else {
        return Err(format!("{trait_name} is derived for a struct or an enum"));
    };
    let body = match tokens.next() {
        Some(TokenTree::Group(body)) => Some(body),
        Some(TokenTree::Punct(end)) if end.as_char() == ';' => None,
        _ => return Err(format!("{trait_name}: `{name}` has generic parameters")),
    };
    let arms = if kind == "enum" {
        let variants = body.map_or_default(|body| parts(&body));
        variants
            .iter()
            .map(|variant| variant_arm(variant, implemented))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![arm("Self", body.as_ref(), implemented)?]
    };
    // A match on no variants needs the value itself.
    let value = if arms.is_empty() { "*self" } else { "self" };
    Ok(format!(
        "#[automatically_derived]\n\
         impl ::verbatim_model::peer::{trait_name} for {name} {{\n\
             fn {method}(&self, seen: &mut ::verbatim_model::peer::{seen}<'_>) {{\n\
                 let _ = &seen;\n\
                 match {value} {{ {} }}\n\
             }}\n\
         }}",
        arms.join("\n")
    ))
}

/// One variant's match arm.
fn variant_arm(variant: &[TokenTree], implemented: Trait) -> Result<String, String> {
    let mut rest = variant;
    while let [TokenTree::Punct(mark), TokenTree::Group(_), after @ ..] = rest
        && mark.as_char() == '#'
    {
        rest = after;
    }
    match rest {
        [TokenTree::Ident(name), TokenTree::Group(fields), ..] => {
            arm(&format!("Self::{name}"), Some(fields), implemented)
        }
        [TokenTree::Ident(name), ..] => arm(&format!("Self::{name}"), None, implemented),
        _ => Err(format!("{}: a variant has no name", implemented.0)),
    }
}

/// The match arm for `path` with its `fields`, each visited in order.
fn arm(path: &str, fields: Option<&Group>, implemented: Trait) -> Result<String, String> {
    let Trait(trait_name, method, _) = implemented;
    let Some(fields) = fields else {
        return Ok(format!("{path} => {{}}"));
    };
    let parts = parts(fields);
    let named = fields.delimiter() == Delimiter::Brace;
    let mut pattern = String::new();
    let mut visits = String::new();
    for (index, part) in parts.iter().enumerate() {
        let binding = format!("field_{index}");
        if named {
            let name = field_name(part).ok_or(format!("{trait_name}: a field has no name"))?;
            let _ = write!(pattern, "{name}: ");
        }
        let _ = write!(pattern, "{binding}, ");
        let _ = write!(
            visits,
            "::verbatim_model::peer::{trait_name}::{method}({binding}, seen); "
        );
    }
    let (open, close) = if named { ("{", "}") } else { ("(", ")") };
    Ok(format!("{path} {open} {pattern} {close} => {{ {visits} }}"))
}

/// The name of a field with one: the word before its first single colon.
fn field_name(field: &[TokenTree]) -> Option<String> {
    field.windows(2).find_map(|pair| match pair {
        [TokenTree::Ident(name), TokenTree::Punct(colon)] if colon.as_char() == ':' => {
            Some(name.to_string())
        }
        _ => None,
    })
}

/// The comma-separated parts of `group`, a comma between angle brackets
/// belonging to its part.
fn parts(group: &Group) -> Vec<Vec<TokenTree>> {
    let mut parts = vec![Vec::new()];
    let mut depth = 0_usize;
    let mut after_dash = false;
    for token in group.stream() {
        let mark = match &token {
            TokenTree::Punct(mark) => Some(mark.as_char()),
            _ => None,
        };
        match mark {
            Some('<') => depth += 1,
            // The end of `->` closes nothing.
            Some('>') if !after_dash => depth = depth.saturating_sub(1),
            _ => {}
        }
        after_dash = mark == Some('-');
        if mark == Some(',') && depth == 0 {
            parts.push(Vec::new());
        } else if let Some(part) = parts.last_mut() {
            part.push(token);
        }
    }
    parts.retain(|part| !part.is_empty());
    parts
}
