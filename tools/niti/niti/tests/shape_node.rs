//! `niti_internal::ShapeNode`, the tree a declaration's shape is held, locked and
//! hashed as: its JSON form, its text tree and its digest.
//!
//! The samples are read from JSON rather than built, so that the JSON form is
//! what each test states; between them they use every kind of node.

#[path = "common/digest.rs"]
mod digest;

use digest::{canonical_json, sha256_hex};
use niti_internal::ShapeNode;
use serde_json::Value;

/// A struct with attributes of its own and of a field, and a type from
/// outside the workspace with a generic argument.
const STRUCT_JSON: &str = r#"{
  "node": "struct",
  "attrs": [
    "serde(rename = \"Renamed\")"
  ],
  "fields": [
    {
      "name": "holder",
      "attrs": [
        "serde(rename = \"owner\")"
      ],
      "type": {
        "node": "type",
        "path": "alloc::string::String"
      }
    },
    {
      "name": "memo",
      "type": {
        "node": "type",
        "path": "core::option::Option",
        "args": [
          {
            "node": "prim",
            "name": "u64"
          }
        ]
      }
    }
  ]
}"#;

const STRUCT_TEXT: &str = r#"struct
  @serde(rename = "Renamed")
  field holder
    @serde(rename = "owner")
    type alloc::string::String
  field memo
    type core::option::Option
      arg 0
        prim u64
"#;

/// An enum with a `repr`, a variant with an attribute and no fields, and a
/// variant whose one field is a tuple field named by its index.
const ENUM_JSON: &str = r#"{
  "node": "enum",
  "attrs": [
    "repr(u8)"
  ],
  "variants": [
    {
      "name": "In",
      "attrs": [
        "serde(rename = \"in\")"
      ],
      "fields": []
    },
    {
      "name": "Out",
      "fields": [
        {
          "name": 0,
          "type": {
            "node": "recursive",
            "levels": 1
          }
        }
      ]
    }
  ]
}"#;

const ENUM_TEXT: &str = r#"enum
  @repr(u8)
  variant In
    @serde(rename = "in")
  variant Out
    field 0
      recursive 1
"#;

/// A union of the container nodes, a type parameter and a type written as
/// the compiler writes it.
const UNION_JSON: &str = r#"{
  "node": "union",
  "fields": [
    {
      "name": "tags",
      "type": {
        "node": "array",
        "len": 4,
        "elem": {
          "node": "prim",
          "name": "u8"
        }
      }
    },
    {
      "name": "refs",
      "type": {
        "node": "slice",
        "elem": {
          "node": "param",
          "index": 0
        }
      }
    },
    {
      "name": "pair",
      "type": {
        "node": "tuple",
        "elems": [
          {
            "node": "prim",
            "name": "bool"
          },
          {
            "node": "other",
            "text": "fn(u8) -> u8"
          }
        ]
      }
    }
  ]
}"#;

const UNION_TEXT: &str = r#"union
  field tags
    array 4
      prim u8
  field refs
    slice
      param 0
  field pair
    tuple 2
      prim bool
      other fn(u8) -> u8
"#;

const SAMPLES: [(&str, &str, &str); 3] = [
    ("struct", STRUCT_JSON, STRUCT_TEXT),
    ("enum", ENUM_JSON, ENUM_TEXT),
    ("union", UNION_JSON, UNION_TEXT),
];

fn read(name: &str, json: &str) -> ShapeNode {
    serde_json::from_str(json).unwrap_or_else(|error| panic!("{name} sample: {error}"))
}

/// Given a node read from its JSON form, When it is pretty-printed, Then the
/// same text comes back: the tag `node` first, each node's keys in their
/// fixed order, and no `attrs` or `args` key where there are none.
#[test]
fn every_node_is_written_back_with_its_keys_in_order_and_empty_optionals_left_out() {
    for (name, json, _) in SAMPLES {
        let node = read(name, json);

        let written = serde_json::to_string_pretty(&node).expect("serialize a ShapeNode");

        assert_eq!(written, json, "{name} sample");
    }
}

/// The text tree has one LF-terminated line per node, field, variant,
/// attribute and generic argument, two spaces deeper per level, the root at
/// no indentation.
#[test]
fn text_tree_writes_one_line_per_entry_two_spaces_per_level() {
    for (name, json, text) in SAMPLES {
        let node = read(name, json);

        assert_eq!(node.to_text(), text, "{name} sample");
    }
}

/// The digest is the SHA-256 of the shape as compact JSON with its keys
/// sorted, not in the order they are written in.
#[test]
fn digest_is_sha256_of_the_key_sorted_compact_json() {
    let node = read(
        "array",
        r#"{"node": "array", "len": 4, "elem": {"node": "prim", "name": "u8"}}"#,
    );

    assert_eq!(
        node.sha256(),
        sha256_hex(br#"{"elem":{"name":"u8","node":"prim"},"len":4,"node":"array"}"#)
    );
}

/// The digest of every sample agrees with the key-sorted compact JSON
/// computed from the sample's JSON text.
#[test]
fn digest_of_every_sample_is_that_of_its_key_sorted_compact_json() {
    for (name, json, _) in SAMPLES {
        let node = read(name, json);
        let value: Value = serde_json::from_str(json).expect("a sample is JSON");

        assert_eq!(
            node.sha256(),
            sha256_hex(canonical_json(&value).as_bytes()),
            "{name} sample"
        );
    }
}

/// A node outside the fixed list is not read as a shape.
#[test]
fn a_node_outside_the_list_is_refused() {
    let read = serde_json::from_str::<ShapeNode>(
        r#"{"node": "pointer", "elem": {"node": "prim", "name": "u8"}}"#,
    );

    assert!(read.is_err(), "a `pointer` node was read");
}
