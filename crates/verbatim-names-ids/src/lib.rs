//! `#[derive(NamesIds)]`: the one implementation of
//! `verbatim_model::peer::NamesIds`, which visits every id a value names.
//!
//! The derive visits every field, so each field's type must itself say
//! whether it names ids, and a type that does not say so fails to compile.
//! That is what keeps a held view complete: no field or variant can be
//! forgotten. It reads the declaration's tokens itself, since it needs no
//! more of one than its fields' names.

#![forbid(unsafe_code)]

use std::fmt::Write as _;

use proc_macro::{Delimiter, Group, TokenStream, TokenTree};

/// Implements `NamesIds` for a struct or an enum with no generic
/// parameters, visiting every field in order.
#[proc_macro_derive(NamesIds)]
pub fn names_ids(input: TokenStream) -> TokenStream {
    let code = match implement(input) {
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
fn implement(input: TokenStream) -> Result<String, String> {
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
        return Err("NamesIds is derived for a struct or an enum".to_owned());
    };
    let body = match tokens.next() {
        Some(TokenTree::Group(body)) => Some(body),
        Some(TokenTree::Punct(end)) if end.as_char() == ';' => None,
        _ => return Err(format!("NamesIds: `{name}` has generic parameters")),
    };
    let arms = if kind == "enum" {
        let variants = body.map_or_default(|body| parts(&body));
        variants
            .iter()
            .map(|variant| variant_arm(variant))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![arm("Self", body.as_ref())?]
    };
    // A match on no variants needs the value itself.
    let value = if arms.is_empty() { "*self" } else { "self" };
    Ok(format!(
        "#[automatically_derived]\n\
         impl ::verbatim_model::peer::NamesIds for {name} {{\n\
             fn names_ids(&self, seen: &mut dyn FnMut(::verbatim_model::peer::Seen)) {{\n\
                 let _ = &seen;\n\
                 match {value} {{ {} }}\n\
             }}\n\
         }}",
        arms.join("\n")
    ))
}

/// One variant's match arm.
fn variant_arm(variant: &[TokenTree]) -> Result<String, String> {
    let mut rest = variant;
    while let [TokenTree::Punct(mark), TokenTree::Group(_), after @ ..] = rest
        && mark.as_char() == '#'
    {
        rest = after;
    }
    match rest {
        [TokenTree::Ident(name), TokenTree::Group(fields), ..] => {
            arm(&format!("Self::{name}"), Some(fields))
        }
        [TokenTree::Ident(name), ..] => arm(&format!("Self::{name}"), None),
        _ => Err("NamesIds: a variant has no name".to_owned()),
    }
}

/// The match arm for `path` with its `fields`, each visited in order.
fn arm(path: &str, fields: Option<&Group>) -> Result<String, String> {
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
            let _ = write!(pattern, "{}: ", field_name(part)?);
        }
        let _ = write!(pattern, "{binding}, ");
        let _ = write!(
            visits,
            "::verbatim_model::peer::NamesIds::names_ids({binding}, seen); "
        );
    }
    let (open, close) = if named { ("{", "}") } else { ("(", ")") };
    Ok(format!("{path} {open} {pattern} {close} => {{ {visits} }}"))
}

/// The name of a field with one: the word before its first single colon.
fn field_name(field: &[TokenTree]) -> Result<String, String> {
    field
        .windows(2)
        .find_map(|pair| match pair {
            [TokenTree::Ident(name), TokenTree::Punct(colon)] if colon.as_char() == ':' => {
                Some(name.to_string())
            }
            _ => None,
        })
        .ok_or_else(|| "NamesIds: a field has no name".to_owned())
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
