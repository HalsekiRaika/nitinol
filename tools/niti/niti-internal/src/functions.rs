//! The functions `[lock] functions` of `niti.toml` names, whose bodies decide
//! bytes, and the hash of each body the lock records.

use serde::{Deserialize, Serialize};

use crate::digest::sha256_hex;

const SEPARATOR: &str = "::";
const IMPL_START: &str = "::<impl ";
const IMPL_FOR: &str = " for ";
const IMPL_END: &str = ">::";

/// A function as `[lock] functions` names it, in one of two forms. It is
/// serialized as that path, and read back through [`FunctionPath::parse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum FunctionPath {
    /// `crate::module::func` or `crate::module::Type::method`: a free or
    /// associated function, named by the path of its definition.
    Item { path: String },
    /// `crate::module::<impl Trait for Type>::method`: the `method` of the
    /// impl of `Trait` for the type defined at `crate::module::Type`, `Trait`
    /// named from the crate it is reached through.
    TraitImplMethod {
        path: String,
        /// The segments of `Trait`, the first a crate name.
        trait_path: Vec<String>,
        /// `crate::module::Type`.
        self_type: String,
        method: String,
    },
}

impl FunctionPath {
    /// Reads `text` as one of the two forms; a segment is a non-empty run of
    /// ASCII letters, digits and `_`, so generic arguments are not accepted.
    pub fn parse(text: &str) -> Result<FunctionPath, String> {
        if text.is_empty() {
            return Err("the path is empty".to_owned());
        }
        if text.chars().any(|c| c.is_control()) {
            return Err("the path contains a control character".to_owned());
        }
        if text.trim() != text {
            return Err("the path has leading or trailing whitespace".to_owned());
        }
        match text.split_once(IMPL_START) {
            None => {
                segments(text, 2, "the path")?;
                Ok(FunctionPath::Item {
                    path: text.to_owned(),
                })
            }
            Some((module, rest)) => {
                let form = "the path is not `<module>::<impl <Trait> for <Type>>::<method>`";
                let (implementation, method) = rest.rsplit_once(IMPL_END).ok_or(form)?;
                let (trait_path, self_type) = implementation.split_once(IMPL_FOR).ok_or(form)?;
                segments(module, 1, "the module")?;
                let trait_path = segments(trait_path, 2, "the trait")?;
                segments(self_type, 1, "the type")?;
                if !is_segment(method) {
                    return Err(format!(
                        "the method {method:?} is not one name of ASCII letters, digits and `_`"
                    ));
                }
                Ok(FunctionPath::TraitImplMethod {
                    path: text.to_owned(),
                    trait_path,
                    self_type: format!("{module}{SEPARATOR}{self_type}"),
                    method: method.to_owned(),
                })
            }
        }
    }

    /// The path as `[lock] functions` names it.
    pub fn as_str(&self) -> &str {
        match self {
            FunctionPath::Item { path } | FunctionPath::TraitImplMethod { path, .. } => path,
        }
    }

    /// The crate the function is defined in: the path's first segment.
    pub fn crate_name(&self) -> &str {
        let path = self.as_str();
        path.split_once(SEPARATOR).map_or(path, |(first, _)| first)
    }
}

impl TryFrom<String> for FunctionPath {
    type Error = String;

    fn try_from(text: String) -> Result<FunctionPath, String> {
        FunctionPath::parse(&text).map_err(|reason| format!("{text:?}: {reason}"))
    }
}

impl From<FunctionPath> for String {
    fn from(path: FunctionPath) -> String {
        match path {
            FunctionPath::Item { path } | FunctionPath::TraitImplMethod { path, .. } => path,
        }
    }
}

/// The hash of a function's source text, its item from the visibility or
/// `fn` to the end of its body, under the path `[lock] functions` names it
/// by. The doc comment above the item is not part of the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionHash {
    pub path: String,
    /// The lowercase hex SHA-256 of the source text.
    pub sha256: String,
}

impl FunctionHash {
    pub fn of_source(path: String, source: &str) -> FunctionHash {
        FunctionHash {
            path,
            sha256: sha256_hex(source.as_bytes()),
        }
    }
}

/// The `::`-separated segments of `text`, at least `least` of them.
fn segments(text: &str, least: usize, what: &str) -> Result<Vec<String>, String> {
    let segments: Vec<&str> = text.split(SEPARATOR).collect();
    if segments.len() < least {
        return Err(format!(
            "{what} has fewer than {least} `::`-separated segments"
        ));
    }
    if let Some(segment) = segments.iter().find(|segment| !is_segment(segment)) {
        return Err(format!(
            "{what} has the segment {segment:?}, which is not a name of ASCII letters, digits and `_`"
        ));
    }
    Ok(segments.into_iter().map(str::to_owned).collect())
}

fn is_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_or_associated_function_path_is_an_item() {
        for path in ["a::f", "a::m::Type::method", "a_1::b_2::c_3"] {
            assert_eq!(
                FunctionPath::parse(path),
                Ok(FunctionPath::Item {
                    path: path.to_owned()
                })
            );
        }
    }

    #[test]
    fn an_impl_path_names_the_trait_the_type_and_the_method() {
        let path = "shop::money::<impl serde::Serialize for Money>::serialize";

        let parsed = FunctionPath::parse(path).expect("parse");

        assert_eq!(
            parsed,
            FunctionPath::TraitImplMethod {
                path: path.to_owned(),
                trait_path: vec!["serde".to_owned(), "Serialize".to_owned()],
                self_type: "shop::money::Money".to_owned(),
                method: "serialize".to_owned(),
            }
        );
        assert_eq!(parsed.as_str(), path);
        assert_eq!(parsed.crate_name(), "shop");
    }

    #[test]
    fn a_path_in_neither_form_is_refused() {
        for path in [
            "",
            "f",
            "a::",
            "::a",
            "a::::f",
            "a::f<T>",
            "a::Type<u8>::f",
            "a::f()",
            " a::f",
            "a::f ",
            "a::f\n",
            "a::b\u{0}",
            "a::<impl serde::Serialize Money>::serialize",
            "a::<impl Serialize for Money>::serialize",
            "a::<impl serde::Serialize for Money>",
            "a::<impl serde::Serialize for Money>::",
            "a::<impl serde::Serialize for Money<u8>>::serialize",
            "a::<impl serde::Serialize for Money>::serialize::more",
            "<impl serde::Serialize for Money>::serialize",
        ] {
            assert!(FunctionPath::parse(path).is_err(), "{path:?} was accepted");
        }
    }

    #[test]
    fn a_hash_is_the_lowercase_hex_sha256_of_the_source_text() {
        let hash = FunctionHash::of_source("a::f".to_owned(), "fn f() {}");

        assert_eq!(hash.path, "a::f");
        assert_eq!(
            hash.sha256,
            "6a8ff5ba6c1b7bbcf2cbebb9d38c826db877408a94c8478709e72a200a51db81"
        );
        assert_ne!(
            hash.sha256,
            FunctionHash::of_source("a::f".to_owned(), "fn f(){}").sha256
        );
    }
}
