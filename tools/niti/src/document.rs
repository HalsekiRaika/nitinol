//! The shape document of one declaration.

use std::fmt;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::shapes::ShapeFile;

/// Which trait a declaration implements, named as its document's first word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Event,
    Snapshot,
    SystemEvent,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Event => "event",
            Kind::Snapshot => "snapshot",
            Kind::SystemEvent => "system_event",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One line of a `shape:` block, `depth` levels below `shape:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeLine {
    depth: usize,
    text: String,
}

impl ShapeLine {
    /// A line whose runs of whitespace are each written as one space, with
    /// none at either end, so that a line never spans two lines of the
    /// document nor ends in whitespace.
    pub fn new(depth: usize, text: &str) -> ShapeLine {
        ShapeLine {
            depth,
            text: collapse_whitespace(text),
        }
    }
}

/// Everything a declaration's document states.
#[derive(Debug, Clone)]
pub struct Declaration {
    kind: Kind,
    path: String,
    revision: u32,
    content_type: String,
    shape: Vec<ShapeLine>,
    info: Vec<(&'static str, String)>,
}

impl Declaration {
    /// `info` is written in the order given, one `<key>: <value>` line each.
    pub fn new(
        kind: Kind,
        path: String,
        revision: u32,
        content_type: String,
        shape: Vec<ShapeLine>,
        info: Vec<(&'static str, String)>,
    ) -> Declaration {
        Declaration {
            kind,
            path,
            revision,
            content_type,
            shape,
            info,
        }
    }

    /// The document, laid out as a header, the `shape:` block and the `info:`
    /// block: UTF-8, lines separated by LF, two spaces per indentation level.
    ///
    /// `shape_sha256` is the SHA-256 of the `shape:` block's body, from the
    /// line after `shape:` up to the `info:` line, line feeds included.
    pub fn render(&self) -> String {
        let mut body = String::new();
        for line in &self.shape {
            push_line(&mut body, line.depth + 1, &line.text);
        }

        let mut document = String::new();
        push_line(&mut document, 0, &format!("{} {}", self.kind, self.path));
        push_line(&mut document, 0, &format!("revision: {}", self.revision));
        push_line(
            &mut document,
            0,
            &format!("content_type: {}", self.content_type),
        );
        push_line(
            &mut document,
            0,
            &format!("shape_sha256: {}", sha256_hex(body.as_bytes())),
        );
        push_line(&mut document, 0, "shape:");
        document.push_str(&body);
        push_line(&mut document, 0, "info:");
        for (key, value) in &self.info {
            push_line(
                &mut document,
                1,
                &format!("{key}: {}", collapse_whitespace(value)),
            );
        }
        document
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    pub fn shape_file(&self) -> ShapeFile {
        ShapeFile {
            kind: self.kind,
            path: self.path.clone(),
            document: self.render(),
        }
    }
}

/// Why `path` or `content_type` cannot stand in the document's header as it
/// is: a control character would break the line, and whitespace at either end
/// would be a line ending in whitespace. Neither is rewritten, as two
/// identifiers must not be written as one.
pub fn check_identity(path: &str, content_type: &str) -> Result<(), String> {
    for (name, value) in [("path", path), ("content_type", content_type)] {
        if value.chars().any(|c| c.is_ascii_control()) {
            return Err(format!("{name} contains a control character"));
        }
        if value.trim() != value {
            return Err(format!("{name} has leading or trailing whitespace"));
        }
    }
    Ok(())
}

fn push_line(document: &mut String, depth: usize, text: &str) {
    for _ in 0..depth {
        document.push_str("  ");
    }
    document.push_str(text);
    document.push('\n');
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").expect("writing to a String does not fail");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(shape: Vec<ShapeLine>) -> Declaration {
        Declaration::new(
            Kind::SystemEvent,
            "a.b.c".to_owned(),
            3,
            "application/json".to_owned(),
            shape,
            vec![("type", "x::Y".to_owned()), ("crate", "x".to_owned())],
        )
    }

    #[test]
    fn document_is_header_shape_and_info_with_the_digest_of_the_shape_body() {
        let document = declaration(vec![
            ShapeLine::new(0, "struct"),
            ShapeLine::new(1, "field a"),
            ShapeLine::new(2, "prim u8"),
        ])
        .render();

        let body = "  struct\n    field a\n      prim u8\n";
        assert_eq!(
            document,
            format!(
                "system_event a.b.c\nrevision: 3\ncontent_type: application/json\n\
                 shape_sha256: {}\nshape:\n{body}info:\n  type: x::Y\n  crate: x\n",
                sha256_hex(body.as_bytes())
            )
        );
    }

    #[test]
    fn digest_is_lowercase_hex_sha256() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn whitespace_in_a_line_is_collapsed_and_trimmed() {
        let line = ShapeLine::new(0, " @serde(rename =\n\t \"a\")  ");

        assert_eq!(line.text, "@serde(rename = \"a\")");
    }

    #[test]
    fn identity_with_a_control_character_or_edge_whitespace_is_refused() {
        assert_eq!(check_identity("a.b.c", "text/plain; profile=x"), Ok(()));
        for path in ["a.b.c\n", "a.\r\nb", "a.b\u{0}", "a.b\u{7f}"] {
            assert_eq!(
                check_identity(path, "text/plain"),
                Err("path contains a control character".to_owned()),
                "{path:?}"
            );
        }
        for path in [" a.b.c", "a.b.c ", "a.b.c\u{a0}"] {
            assert_eq!(
                check_identity(path, "text/plain"),
                Err("path has leading or trailing whitespace".to_owned()),
                "{path:?}"
            );
        }
        assert_eq!(
            check_identity("a.b.c", "text/plain\r\n"),
            Err("content_type contains a control character".to_owned())
        );
        assert_eq!(
            check_identity("a.b.c", "text/plain; profile=x "),
            Err("content_type has leading or trailing whitespace".to_owned())
        );
    }

    #[test]
    fn file_is_named_by_kind_and_path() {
        assert_eq!(
            declaration(Vec::new()).shape_file().file_name(),
            "system_event.a.b.c.shape"
        );
    }
}
