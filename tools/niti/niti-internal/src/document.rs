//! The document of one declaration: what `niti shape dump` writes and a lock
//! file holds.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::shape::ShapeNode;

/// The extension of a document's file name.
pub const FILE_EXTENSION: &str = ".json";

/// Which trait a declaration implements, named as the directory its
/// document is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Event,
    Snapshot,
    SystemEvent,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Event, Kind::Snapshot, Kind::SystemEvent];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Event => "event",
            Kind::Snapshot => "snapshot",
            Kind::SystemEvent => "system_event",
        }
    }

    /// The kind `as_str` names `name`, or `None` for a name of no kind.
    pub fn named(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Everything a declaration's document states. Its JSON form also states
/// `shape_sha256`, the digest of `shape`, which is checked when the document
/// is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "DocumentJson", into = "DocumentJson")]
pub struct Declaration {
    kind: Kind,
    path: String,
    revision: u32,
    content_type: String,
    shape: ShapeNode,
    info: Info,
}

/// What a document states for a reviewer to tell which Rust type a path is,
/// and which no comparison of documents looks at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    #[serde(rename = "type")]
    pub type_path: String,
    pub codec: String,
    #[serde(rename = "crate")]
    pub crate_name: String,
    /// `derived`, `manual` or `absent`: how the declaring crate implements
    /// serde's `Serialize` for the type.
    pub serialize: String,
    /// As `serialize`, for `Deserialize`.
    pub deserialize: String,
}

/// The JSON form of a document, its keys in the order they are written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DocumentJson {
    kind: Kind,
    path: String,
    revision: u32,
    content_type: String,
    shape_sha256: String,
    shape: ShapeNode,
    info: Info,
}

impl From<Declaration> for DocumentJson {
    fn from(declaration: Declaration) -> DocumentJson {
        DocumentJson {
            kind: declaration.kind,
            path: declaration.path,
            revision: declaration.revision,
            content_type: declaration.content_type,
            shape_sha256: declaration.shape.sha256(),
            shape: declaration.shape,
            info: declaration.info,
        }
    }
}

impl TryFrom<DocumentJson> for Declaration {
    type Error = String;

    fn try_from(json: DocumentJson) -> Result<Declaration, String> {
        let digest = json.shape.sha256();
        if json.shape_sha256 != digest {
            return Err(format!(
                "shape_sha256 {} is not the digest of shape, {digest}",
                json.shape_sha256
            ));
        }
        Ok(Declaration {
            kind: json.kind,
            path: json.path,
            revision: json.revision,
            content_type: json.content_type,
            shape: json.shape,
            info: json.info,
        })
    }
}

impl Declaration {
    pub fn new(
        kind: Kind,
        path: String,
        revision: u32,
        content_type: String,
        shape: ShapeNode,
        info: Info,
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

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    pub fn shape(&self) -> &ShapeNode {
        &self.shape
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// `<path>.json`, the name of the document in the directory of its kind.
    pub fn file_name(&self) -> String {
        format!("{}{FILE_EXTENSION}", self.path)
    }

    /// The document as serde_json pretty-prints it, two spaces per level,
    /// followed by one LF.
    pub fn to_json(&self) -> String {
        let mut json = serde_json::to_string_pretty(self)
            .expect("a document has string keys only, so it serializes");
        json.push('\n');
        json
    }
}

/// Why `path` or `content_type` cannot stand in a document as it is: a
/// control character would break a line of the text a reviewer reads, and
/// whitespace at either end would hide a difference between two identifiers.
/// Neither is rewritten, as two identifiers must not be written as one.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(kind: Kind, path: &str) -> Declaration {
        Declaration::new(
            kind,
            path.to_owned(),
            3,
            "application/json".to_owned(),
            ShapeNode::Prim {
                name: "u8".to_owned(),
            },
            Info {
                type_path: "x::Y".to_owned(),
                codec: "x::C".to_owned(),
                crate_name: "x".to_owned(),
                serialize: "absent".to_owned(),
                deserialize: "absent".to_owned(),
            },
        )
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
    fn file_name_is_the_path_whatever_the_kind() {
        for kind in Kind::ALL {
            assert_eq!(declaration(kind, "a.b.c").file_name(), "a.b.c.json");
        }
    }

    #[test]
    fn each_kind_is_named_back_by_its_name_and_no_other_name_is_a_kind() {
        for kind in Kind::ALL {
            assert_eq!(Kind::named(kind.as_str()), Some(kind));
        }
        for name in ["", "events", "Event", "system-event", "snapshot.json"] {
            assert_eq!(Kind::named(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_document_stating_another_digest_than_its_shape_s_is_refused() {
        let json = declaration(Kind::Event, "a.b.c").to_json();
        let digest = ShapeNode::Prim {
            name: "u8".to_owned(),
        }
        .sha256();
        let tampered = json.replace(&digest, &"0".repeat(64));

        let read = serde_json::from_str::<Declaration>(&tampered);

        assert!(
            read.is_err_and(|error| error.to_string().contains("shape_sha256")),
            "{tampered}"
        );
        assert!(serde_json::from_str::<Declaration>(&json).is_ok());
    }
}
