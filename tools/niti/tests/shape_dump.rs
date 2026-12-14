//! `niti shape dump` run against the fixture workspace in `tests/fixture`.
//!
//! Each test edits the shared fixture copy and compares the documents written
//! before and after the edit, or reads one run's documents against the
//! normalisation rules. A shape is compared as JSON, or as its text tree
//! written one level below a `shape:` line.

#[path = "common/digest.rs"]
mod digest;
// Each test binary uses a part of the shared helpers.
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use digest::{canonical_json, sha256_hex};
use fixture::{Fixture, TOOLCHAIN};
use niti::{Declaration, ShapeNode};
use serde_json::{json, Value};

// `<crate>/<kind>/<path>.json`, the crate by its crate name rather than the
// package's `niti-fixture` and `niti-fixture-shared`.
const ACCOUNT_OPENED: &str = "niti_fixture/event/fixture.account.opened.json";
const LEDGER_MOVED: &str = "niti_fixture/event/fixture.ledger.moved.json";
const ENVELOPE: &str = "niti_fixture/event/fixture.Envelope.json";
const BALANCE: &str = "niti_fixture_shared/snapshot/fixture.Balance.json";

const ACCOUNT_RS: &str = "src/account.rs";
const LIB_RS: &str = "src/lib.rs";
const SHARED_LIB_RS: &str = "shared/src/lib.rs";

const ACCOUNT_OPENED_SHAPE: &str = concat!(
    "  struct\n",
    "    field holder\n",
    "      type alloc::string::String\n",
    "    field balance\n",
    "      prim u64\n",
);

const TOP_LEVEL_KEYS: [&str; 7] = [
    "kind",
    "path",
    "revision",
    "content_type",
    "shape_sha256",
    "shape",
    "info",
];

const INFO_KEYS: [&str; 5] = ["type", "codec", "crate", "serialize", "deserialize"];

fn document<'a>(documents: &'a BTreeMap<String, String>, name: &str) -> &'a str {
    documents.get(name).unwrap_or_else(|| {
        panic!(
            "no document {name}; written: {:?}",
            documents.keys().collect::<Vec<_>>()
        )
    })
}

fn parse(document: &str) -> Value {
    serde_json::from_str(document)
        .unwrap_or_else(|error| panic!("a document is JSON: {error}\n{document}"))
}

/// The keys the document's identity is compared by.
fn header(document: &str) -> Value {
    let value = parse(document);
    json!({
        "kind": value["kind"],
        "path": value["path"],
        "revision": value["revision"],
        "content_type": value["content_type"],
    })
}

/// The shape's text tree, each line one level below `shape:`.
fn shape_text(document: &str) -> String {
    let node: ShapeNode = serde_json::from_value(parse(document)["shape"].clone())
        .unwrap_or_else(|error| panic!("the shape is a ShapeNode: {error}\n{document}"));
    node.to_text()
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect()
}

/// Everything but `info`, which is the part compared between two runs.
fn without_info(document: &str) -> Value {
    let mut value = parse(document);
    value
        .as_object_mut()
        .expect("a document is a JSON object")
        .remove("info")
        .expect("a document has info");
    value
}

fn info(document: &str) -> Value {
    parse(document)["info"].clone()
}

/// The keys of the object whose members are indented by `indent` spaces,
/// from its opening line `opening` to its closing brace.
fn keys_of<'a>(document: &'a str, opening: Option<&str>, indent: usize) -> Vec<&'a str> {
    let mut lines = document.lines();
    if let Some(opening) = opening {
        lines
            .by_ref()
            .find(|line| *line == opening)
            .unwrap_or_else(|| panic!("no `{opening}` line in\n{document}"));
    }
    let member = " ".repeat(indent);
    let closing = format!("{}}}", " ".repeat(indent - 2));
    lines
        .take_while(|line| !line.starts_with(&closing))
        .filter_map(|line| line.strip_prefix(&member))
        .filter_map(|line| line.strip_prefix('"'))
        .map(|line| line.split('"').next().expect("a key ends with a quote"))
        .collect()
}

/// Given the fixture's two members, one with a library and a binary of the
/// same crate name, When the shapes are dumped, Then there is one file per
/// declaration of a member, at `<crate>/<kind>/<path>.json`, and none for the
/// declarations of the crates the members depend on.
#[test]
fn writes_one_document_per_member_declaration_under_its_crate_and_kind() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    assert_eq!(
        documents.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![ENVELOPE, ACCOUNT_OPENED, LEDGER_MOVED, BALANCE],
    );
}

/// The document states the kind and path, the revision the impl resolves to
/// (the trait default when the impl omits it), and the content type of the
/// declaration's own codec.
#[test]
fn header_states_kind_path_revision_and_codec_content_type() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    assert_eq!(
        header(document(&documents, ACCOUNT_OPENED)),
        json!({
            "kind": "event",
            "path": "fixture.account.opened",
            "revision": 1,
            "content_type": "application/x-niti-fixture",
        }),
    );
    assert_eq!(
        header(document(&documents, LEDGER_MOVED)),
        json!({
            "kind": "event",
            "path": "fixture.ledger.moved",
            "revision": 2,
            "content_type": "text/plain",
        }),
    );
    assert_eq!(
        header(document(&documents, BALANCE)),
        json!({
            "kind": "snapshot",
            "path": "fixture.Balance",
            "revision": 1,
            "content_type": "application/x-niti-shared",
        }),
    );
}

/// A struct is written without its name, its fields in declaration order, and
/// a type from outside the workspace by its defining crate's path.
#[test]
fn struct_shape_lists_fields_in_declaration_order() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    assert_eq!(
        shape_text(document(&documents, ACCOUNT_OPENED)),
        ACCOUNT_OPENED_SHAPE
    );
}

/// A type of another workspace member is expanded like a local one; a type
/// from outside the workspace is named, with its generic arguments beneath it.
#[test]
fn member_type_is_expanded_and_outside_type_is_named_with_its_arguments() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    assert_eq!(
        shape_text(document(&documents, LEDGER_MOVED)),
        concat!(
            "  struct\n",
            "    field amount\n",
            "      struct\n",
            "        field 0\n",
            "          prim u64\n",
            "    field memo\n",
            "      type core::option::Option\n",
            "        arg 0\n",
            "          prim u64\n",
        ),
    );
}

/// A generic declaration's type parameter is written by position.
#[test]
fn generic_parameter_is_written_by_position() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    assert_eq!(
        shape_text(document(&documents, ENVELOPE)),
        concat!("  struct\n", "    field body\n", "      param 0\n"),
    );
}

/// `shape_sha256` is the SHA-256 of `shape` written as compact JSON with
/// every object's keys sorted, whatever the layout of the file.
#[test]
fn shape_sha256_is_the_digest_of_the_key_sorted_compact_shape() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    for (name, document) in &documents {
        let value = parse(document);
        let expected = sha256_hex(canonical_json(&value["shape"]).as_bytes());
        let stated = value["shape_sha256"]
            .as_str()
            .unwrap_or_else(|| panic!("{name} has no shape_sha256 string"));
        assert!(
            stated.eq_ignore_ascii_case(&expected),
            "{name}: stated {stated}, computed {expected}"
        );
    }
}

/// Every document is serde_json's pretty print of the declaration followed by
/// one LF: two spaces per level, the top-level keys and those of `info` in
/// their fixed order.
#[test]
fn documents_are_pretty_printed_json_with_keys_in_their_fixed_order() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    for (name, document) in &documents {
        assert!(!document.contains('\r'), "{name} contains a CR");
        let declaration: Declaration = serde_json::from_str(document)
            .unwrap_or_else(|error| panic!("{name} is a declaration: {error}"));
        let pretty = serde_json::to_string_pretty(&declaration).expect("serialize a declaration");
        assert_eq!(document, &format!("{pretty}\n"), "{name}");
        assert_eq!(keys_of(document, None, 2), TOP_LEVEL_KEYS, "{name}");
        assert_eq!(
            keys_of(document, Some("  \"info\": {"), 4),
            INFO_KEYS,
            "{name}"
        );
    }
}

/// `info` names the Rust type, the codec type and the declaring crate.
#[test]
fn info_names_the_rust_type_the_codec_and_the_crate() {
    let fixture = Fixture::acquire();

    let documents = fixture.dump_to_files();

    let info = info(document(&documents, ACCOUNT_OPENED));
    assert_eq!(info["type"], "niti_fixture::account::AccountOpened");
    assert_eq!(info["codec"], "niti_fixture::FixtureCodec");
    assert_eq!(info["crate"], "niti_fixture");
}

/// (1) A doc comment on a field does not change the document.
#[test]
fn doc_comment_on_a_field_leaves_the_document_unchanged() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(
        ACCOUNT_RS,
        "    pub holder: String,\n",
        "    /// Who the account was opened for.\n    pub holder: String,\n",
    );
    let after = fixture.dump_to_files();

    assert_eq!(
        document(&before, ACCOUNT_OPENED),
        document(&after, ACCOUNT_OPENED)
    );
    assert_eq!(
        shape_text(document(&after, ACCOUNT_OPENED)),
        ACCOUNT_OPENED_SHAPE
    );
}

/// (2) Renaming the type leaves everything but `info` unchanged.
#[test]
fn renaming_the_type_leaves_the_document_but_info_unchanged() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(
        ACCOUNT_RS,
        "pub struct AccountOpened {",
        "pub struct AccountStarted {",
    );
    fixture.edit(
        ACCOUNT_RS,
        "impl Event for AccountOpened {",
        "impl Event for AccountStarted {",
    );
    let after = fixture.dump_to_files();

    let after_document = document(&after, ACCOUNT_OPENED);
    assert_eq!(
        info(after_document)["type"],
        "niti_fixture::account::AccountStarted",
        "the second run must have read the renamed type:\n{after_document}"
    );
    assert_eq!(
        without_info(document(&before, ACCOUNT_OPENED)),
        without_info(after_document)
    );
}

/// (2) Moving the type to another module leaves everything but `info`
/// unchanged.
#[test]
fn moving_the_type_to_another_module_leaves_the_document_but_info_unchanged() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(
        LIB_RS,
        "pub mod account;",
        "pub mod books {\n    pub mod account;\n}",
    );
    fixture.move_file(ACCOUNT_RS, "src/books/account.rs");
    let after = fixture.dump_to_files();

    let after_document = document(&after, ACCOUNT_OPENED);
    assert_eq!(
        info(after_document)["type"],
        "niti_fixture::books::account::AccountOpened",
        "the second run must have read the moved type:\n{after_document}"
    );
    assert_eq!(
        without_info(document(&before, ACCOUNT_OPENED)),
        without_info(after_document)
    );
}

/// (3) Renaming a field changes the shape, by the field's name only.
#[test]
fn renaming_a_field_changes_the_shape() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(
        ACCOUNT_RS,
        "    pub holder: String,\n",
        "    pub owner: String,\n",
    );
    let after = fixture.dump_to_files();

    assert_ne!(
        without_info(document(&before, ACCOUNT_OPENED)),
        without_info(document(&after, ACCOUNT_OPENED))
    );
    assert_eq!(
        shape_text(document(&after, ACCOUNT_OPENED)),
        ACCOUNT_OPENED_SHAPE.replace("field holder", "field owner"),
    );
}

/// (4) Adding `#[serde(rename = "…")]` to a field adds exactly one
/// `@serde(rename = "…")` line to the shape.
#[test]
fn serde_rename_adds_one_attribute_line() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(
        ACCOUNT_RS,
        "    pub holder: String,\n",
        "    #[serde(rename = \"owner\")]\n    pub holder: String,\n",
    );
    let after = fixture.dump_to_files();

    let before_text = shape_text(document(&before, ACCOUNT_OPENED));
    let after_text = shape_text(document(&after, ACCOUNT_OPENED));
    let before_shape: Vec<&str> = before_text.lines().collect();
    let mut after_shape: Vec<&str> = after_text.lines().collect();
    let attribute_lines: Vec<usize> = after_shape
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim_start() == r#"@serde(rename = "owner")"#)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        attribute_lines.len(),
        1,
        "one `@serde(rename = \"owner\")` line in {after_shape:#?}"
    );
    after_shape.remove(attribute_lines[0]);
    assert_eq!(before_shape, after_shape);
}

/// (4) Adding `#[serde(rename = "…")]` to the struct itself adds exactly one
/// `@serde(rename = "…")` line, beneath `struct` and ahead of the fields.
#[test]
fn serde_rename_on_a_struct_adds_one_attribute_line() {
    let fixture = Fixture::acquire();

    fixture.edit(
        ACCOUNT_RS,
        "pub struct AccountOpened {",
        "#[serde(rename = \"Renamed\")]\npub struct AccountOpened {",
    );
    let after = fixture.dump_to_files();

    assert_eq!(
        shape_text(document(&after, ACCOUNT_OPENED)),
        ACCOUNT_OPENED_SHAPE.replace("  struct\n", "  struct\n    @serde(rename = \"Renamed\")\n"),
    );
}

const AMOUNT_NEWTYPE: &str =
    "#[derive(Clone, Serialize, Deserialize)]\npub struct Amount(pub u64);\n\nimpl Event for AccountOpened {";

/// (5) Giving a field a newtype in place of its type changes the shape, and
/// the newtype is expanded.
#[test]
fn wrapping_a_field_in_a_newtype_changes_the_shape() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(ACCOUNT_RS, "impl Event for AccountOpened {", AMOUNT_NEWTYPE);
    fixture.edit(
        ACCOUNT_RS,
        "    pub balance: u64,\n",
        "    pub balance: Amount,\n",
    );
    let after = fixture.dump_to_files();

    assert_ne!(
        without_info(document(&before, ACCOUNT_OPENED)),
        without_info(document(&after, ACCOUNT_OPENED))
    );
    assert_eq!(
        shape_text(document(&after, ACCOUNT_OPENED)),
        concat!(
            "  struct\n",
            "    field holder\n",
            "      type alloc::string::String\n",
            "    field balance\n",
            "      struct\n",
            "        field 0\n",
            "          prim u64\n",
        ),
    );
}

/// (5) Changing the type inside the newtype changes the declaration's shape
/// although the declaration itself is untouched.
#[test]
fn changing_the_type_inside_a_newtype_changes_the_declaration_shape() {
    let fixture = Fixture::acquire();
    fixture.edit(ACCOUNT_RS, "impl Event for AccountOpened {", AMOUNT_NEWTYPE);
    fixture.edit(
        ACCOUNT_RS,
        "    pub balance: u64,\n",
        "    pub balance: Amount,\n",
    );
    let before = fixture.dump_to_files();

    fixture.edit(
        ACCOUNT_RS,
        "pub struct Amount(pub u64);",
        "pub struct Amount(pub u32);",
    );
    let after = fixture.dump_to_files();

    assert_ne!(
        without_info(document(&before, ACCOUNT_OPENED)),
        without_info(document(&after, ACCOUNT_OPENED))
    );
    assert_eq!(
        shape_text(document(&after, ACCOUNT_OPENED)),
        concat!(
            "  struct\n",
            "    field holder\n",
            "      type alloc::string::String\n",
            "    field balance\n",
            "      struct\n",
            "        field 0\n",
            "          prim u32\n",
        ),
    );
}

const WRAPPED_AMOUNT: &str = "#[derive(Clone, Serialize, Deserialize)]\npub struct Wrap<T>(pub T);\n\npub type Amount = Wrap<Wrap<u64>>;\n\nimpl Event for AccountOpened {";

/// (5) One generic ADT nested in itself with other arguments is two levels of
/// expansion, not a recursion: the type at the bottom is written, and changing
/// it changes the shape.
#[test]
fn a_generic_type_nested_in_itself_is_expanded_not_taken_for_recursion() {
    let fixture = Fixture::acquire();
    fixture.edit(ACCOUNT_RS, "impl Event for AccountOpened {", WRAPPED_AMOUNT);
    fixture.edit(
        ACCOUNT_RS,
        "    pub balance: u64,\n",
        "    pub balance: Amount,\n",
    );
    let before = fixture.dump_to_files();

    fixture.edit(ACCOUNT_RS, "Wrap<Wrap<u64>>", "Wrap<Wrap<u32>>");
    let after = fixture.dump_to_files();

    let shape = |bottom: &str| {
        format!(
            concat!(
                "  struct\n",
                "    field holder\n",
                "      type alloc::string::String\n",
                "    field balance\n",
                "      struct\n",
                "        field 0\n",
                "          struct\n",
                "            field 0\n",
                "              prim {}\n",
            ),
            bottom
        )
    };
    assert_eq!(shape_text(document(&before, ACCOUNT_OPENED)), shape("u64"));
    assert_eq!(shape_text(document(&after, ACCOUNT_OPENED)), shape("u32"));
    assert_ne!(
        without_info(document(&before, ACCOUNT_OPENED)),
        without_info(document(&after, ACCOUNT_OPENED))
    );
}

/// A path with a control character fails the declaration's const evaluation,
/// naming the declaration, with exit code 2.
#[test]
fn a_path_with_a_control_character_exits_2_naming_the_declaration() {
    let fixture = Fixture::acquire();
    fixture.edit(
        LIB_RS,
        "EventType::new(\"fixture.ledger.moved\")",
        "EventType::new(\"fixture.ledger.moved\\r\\n\")",
    );

    let output = fixture
        .niti(&["shape", "dump"])
        .output()
        .expect("start niti");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(
        stderr.contains("error[E0080]")
            && stderr.contains("the Event declaration of niti_fixture::LedgerMoved")
            && stderr.contains("EVENT_TYPE could not be evaluated"),
        "stderr:\n{stderr}"
    );
}

/// (7) A field of `Box<T>` is written as a field of `T`.
#[test]
fn boxed_field_is_documented_as_the_unboxed_field() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();

    fixture.edit(
        ACCOUNT_RS,
        "    pub balance: u64,\n",
        "    pub balance: Box<u64>,\n",
    );
    let after = fixture.dump_to_files();

    assert_eq!(
        document(&before, ACCOUNT_OPENED),
        document(&after, ACCOUNT_OPENED)
    );
    assert_eq!(
        shape_text(document(&after, ACCOUNT_OPENED)),
        ACCOUNT_OPENED_SHAPE
    );
}

/// An enum is written by its variants with their `repr`, a type that contains
/// itself as `recursive`, arrays, slices and tuples by their own lines, and
/// references, `Arc` and `Cow` as what they point to. Doc comments and lint
/// attributes are not recorded.
#[test]
fn enums_recursion_and_containers_are_written_by_their_own_rules() {
    let fixture = Fixture::acquire();
    fixture.edit(
        LIB_RS,
        "impl Event for LedgerMoved {",
        concat!(
            "#[derive(Clone)]\n",
            "#[repr(u8)]\n",
            "pub enum Direction {\n",
            "    /// Into the ledger.\n",
            "    In,\n",
            "    Out {\n",
            "        #[allow(dead_code)]\n",
            "        at: u32,\n",
            "    },\n",
            "}\n",
            "\n",
            "#[derive(Clone)]\n",
            "pub struct Chain {\n",
            "    pub next: Option<Box<Chain>>,\n",
            "}\n",
            "\n",
            "impl Event for LedgerMoved {",
        ),
    );
    fixture.edit(
        LIB_RS,
        "    pub memo: Option<u64>,\n",
        concat!(
            "    pub memo: Option<u64>,\n",
            "    pub direction: Direction,\n",
            "    pub chain: Chain,\n",
            "    pub tags: [u8; 4],\n",
            "    pub refs: &'static [u16],\n",
            "    pub pair: (bool, char),\n",
            "    pub shared: std::sync::Arc<str>,\n",
            "    pub text: std::borrow::Cow<'static, str>,\n",
        ),
    );

    let documents = fixture.dump_to_files();

    assert_eq!(
        shape_text(document(&documents, LEDGER_MOVED)),
        concat!(
            "  struct\n",
            "    field amount\n",
            "      struct\n",
            "        field 0\n",
            "          prim u64\n",
            "    field memo\n",
            "      type core::option::Option\n",
            "        arg 0\n",
            "          prim u64\n",
            "    field direction\n",
            "      enum\n",
            "        @repr(u8)\n",
            "        variant In\n",
            "        variant Out\n",
            "          field at\n",
            "            prim u32\n",
            "    field chain\n",
            "      struct\n",
            "        field next\n",
            "          type core::option::Option\n",
            "            arg 0\n",
            "              recursive 1\n",
            "    field tags\n",
            "      array 4\n",
            "        prim u8\n",
            "    field refs\n",
            "      slice\n",
            "        prim u16\n",
            "    field pair\n",
            "      tuple 2\n",
            "        prim bool\n",
            "        prim char\n",
            "    field shared\n",
            "      prim str\n",
            "    field text\n",
            "      prim str\n",
        ),
    );
}

/// Two runs over unchanged sources write the same bytes, and the second run
/// still sees every declaration although nothing was edited in between.
#[test]
fn two_runs_over_unchanged_sources_write_identical_bytes() {
    let fixture = Fixture::acquire();

    let first = fixture.dump_to_stdout();
    let second = fixture.dump_to_stdout();

    assert!(
        first.contains("\"path\": \"fixture.account.opened\""),
        "the first run wrote:\n{first}"
    );
    assert_eq!(first, second);
}

/// Without `--out` the documents `--out` would write are concatenated on
/// stdout, with nothing else on it.
#[test]
fn stdout_carries_the_documents_out_writes_and_nothing_else() {
    let fixture = Fixture::acquire();

    let files = fixture.dump_to_files();
    let stdout = fixture.dump_to_stdout();

    let mut rest = stdout.clone();
    for (name, document) in &files {
        assert_eq!(
            rest.matches(document.as_str()).count(),
            1,
            "{name} must appear once on stdout:\n{stdout}"
        );
        rest = rest.replacen(document.as_str(), "", 1);
    }
    assert!(
        rest.trim().is_empty(),
        "stdout carries more than the documents: {rest:?}"
    );
}

/// A crate whose last declaration is removed has no document left on the next
/// run, although an earlier run wrote one.
#[test]
fn removing_the_last_declaration_of_a_crate_drops_its_document() {
    let fixture = Fixture::acquire();
    let before = fixture.dump_to_files();
    assert!(before.contains_key(BALANCE), "{:?}", before.keys());

    fixture.edit(
        SHARED_LIB_RS,
        "#[derive(Clone, Snapshot)]\n#[snapshot(family = \"fixture\", codec = SharedCodec)]\npub struct Balance(pub u64);",
        "#[derive(Clone)]\npub struct Balance(pub u64);",
    );
    let after = fixture.dump_to_files();

    assert_eq!(
        after.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![ENVELOPE, ACCOUNT_OPENED, LEDGER_MOVED],
    );
}

/// A workspace that does not compile is reported with rustc's own diagnostic
/// and exit code 2.
#[test]
fn failing_cargo_check_exits_2_with_the_rustc_diagnostic() {
    let fixture = Fixture::acquire();
    fixture.edit(
        LIB_RS,
        "pub mod account;",
        "pub mod account;\n\npub const BROKEN: u32 = \"not a number\";",
    );

    let output = fixture
        .niti(&["shape", "dump"])
        .output()
        .expect("start niti");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("error[E0308]"), "stderr:\n{stderr}");
}

/// Without the toolchain installed, niti names the command that installs it
/// and exits with code 2.
#[test]
fn missing_toolchain_exits_2_with_the_install_command() {
    let fixture = Fixture::acquire();
    let rustup_home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("empty-rustup-home");
    if rustup_home.exists() {
        fs::remove_dir_all(&rustup_home).expect("remove the previous empty rustup home");
    }
    fs::create_dir_all(&rustup_home).expect("create an empty rustup home");

    let output = fixture
        .niti(&["shape", "dump"])
        .env("RUSTUP_HOME", &rustup_home)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .output()
        .expect("start niti");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    let install = format!("rustup toolchain install {TOOLCHAIN}");
    assert!(stderr.contains(&install), "stderr:\n{stderr}");
    assert!(stderr.contains("rustc-dev"), "stderr:\n{stderr}");
    assert!(stderr.contains("llvm-tools"), "stderr:\n{stderr}");
}
