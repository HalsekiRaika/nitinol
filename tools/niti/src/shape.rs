//! The shape of a declaration's type as a tree of nodes, the form it is
//! written in as JSON, drawn as a text tree and hashed in.

use std::fmt;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One node of a shape. Its JSON form is an object tagged by `node`, with the
/// node's keys in the order declared here; an empty `attrs` or `args` is left
/// out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "node", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeNode {
    Struct {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attrs: Vec<String>,
        fields: Vec<Field>,
    },
    Enum {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attrs: Vec<String>,
        variants: Vec<Variant>,
    },
    Union {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attrs: Vec<String>,
        fields: Vec<Field>,
    },
    /// A type from outside the workspace, by the path its defining crate
    /// gives it, with its generic arguments other than lifetimes.
    Type {
        path: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<ShapeNode>,
    },
    Prim {
        name: String,
    },
    Array {
        len: ArrayLen,
        elem: Box<ShapeNode>,
    },
    Slice {
        elem: Box<ShapeNode>,
    },
    Tuple {
        elems: Vec<ShapeNode>,
    },
    /// A generic parameter of the declaring impl, by its position among the
    /// parameters that are not lifetimes.
    Param {
        index: usize,
    },
    /// The ADT `levels` levels up the tree, which this node would expand
    /// again.
    Recursive {
        levels: usize,
    },
    /// Any other type, as the compiler writes it.
    Other {
        text: String,
    },
}

/// A field of a struct, a union or an enum variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: FieldName,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<String>,
    #[serde(rename = "type")]
    pub ty: ShapeNode,
}

/// A variant of an enum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<String>,
    pub fields: Vec<Field>,
}

/// A field's name, or its index in a tuple struct or tuple variant, written
/// as a JSON number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FieldName {
    Index(usize),
    Name(String),
}

/// The length of an array: its value when the compiler can evaluate it, and
/// otherwise its text, such as `param 0` for a const parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArrayLen {
    Value(u64),
    Text(String),
}

impl fmt::Display for FieldName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FieldName::Index(index) => write!(f, "{index}"),
            FieldName::Name(name) => f.write_str(name),
        }
    }
}

impl fmt::Display for ArrayLen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArrayLen::Value(len) => write!(f, "{len}"),
            ArrayLen::Text(text) => f.write_str(text),
        }
    }
}

impl ShapeNode {
    /// The text tree: one LF-terminated line per node, field, variant,
    /// attribute (as `@<attribute>`) and generic argument (as `arg <i>`), two
    /// spaces deeper per level, the root at no indentation.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        self.write_text(&mut text, 0);
        text
    }

    /// The lowercase hex SHA-256 of the node as compact JSON with every
    /// object's keys sorted, which no layout of a file changes.
    pub fn sha256(&self) -> String {
        let mut value =
            serde_json::to_value(self).expect("a shape has string keys only, so it serializes");
        value.sort_all_objects();
        let json = serde_json::to_vec(&value).expect("a JSON value serializes");
        let mut hex = String::with_capacity(64);
        for byte in Sha256::digest(&json) {
            write!(hex, "{byte:02x}").expect("writing to a String does not fail");
        }
        hex
    }

    fn write_text(&self, text: &mut String, depth: usize) {
        match self {
            ShapeNode::Struct { attrs, fields } => {
                push_line(text, depth, "struct");
                push_attrs(text, depth + 1, attrs);
                push_fields(text, depth + 1, fields);
            }
            ShapeNode::Enum { attrs, variants } => {
                push_line(text, depth, "enum");
                push_attrs(text, depth + 1, attrs);
                for variant in variants {
                    push_line(text, depth + 1, &format!("variant {}", variant.name));
                    push_attrs(text, depth + 2, &variant.attrs);
                    push_fields(text, depth + 2, &variant.fields);
                }
            }
            ShapeNode::Union { attrs, fields } => {
                push_line(text, depth, "union");
                push_attrs(text, depth + 1, attrs);
                push_fields(text, depth + 1, fields);
            }
            ShapeNode::Type { path, args } => {
                push_line(text, depth, &format!("type {path}"));
                for (position, arg) in args.iter().enumerate() {
                    push_line(text, depth + 1, &format!("arg {position}"));
                    arg.write_text(text, depth + 2);
                }
            }
            ShapeNode::Prim { name } => push_line(text, depth, &format!("prim {name}")),
            ShapeNode::Array { len, elem } => {
                push_line(text, depth, &format!("array {len}"));
                elem.write_text(text, depth + 1);
            }
            ShapeNode::Slice { elem } => {
                push_line(text, depth, "slice");
                elem.write_text(text, depth + 1);
            }
            ShapeNode::Tuple { elems } => {
                push_line(text, depth, &format!("tuple {}", elems.len()));
                for elem in elems {
                    elem.write_text(text, depth + 1);
                }
            }
            ShapeNode::Param { index } => push_line(text, depth, &format!("param {index}")),
            ShapeNode::Recursive { levels } => {
                push_line(text, depth, &format!("recursive {levels}"));
            }
            ShapeNode::Other { text: other } => push_line(text, depth, &format!("other {other}")),
        }
    }
}

/// `text` with each run of whitespace written as one space and none at either
/// end, so that it stays on one line of the text tree and does not end it in
/// whitespace.
pub fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn push_attrs(text: &mut String, depth: usize, attrs: &[String]) {
    for attr in attrs {
        push_line(text, depth, &format!("@{attr}"));
    }
}

fn push_fields(text: &mut String, depth: usize, fields: &[Field]) {
    for field in fields {
        push_line(text, depth, &format!("field {}", field.name));
        push_attrs(text, depth + 1, &field.attrs);
        field.ty.write_text(text, depth + 1);
    }
}

fn push_line(text: &mut String, depth: usize, line: &str) {
    for _ in 0..depth {
        text.push_str("  ");
    }
    text.push_str(line);
    text.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_is_collapsed_and_trimmed() {
        assert_eq!(
            single_line(" serde(rename =\n\t \"a\")  "),
            "serde(rename = \"a\")"
        );
    }
}
