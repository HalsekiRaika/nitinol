//! `Settings`, everything `niti` hands `niti-driver` as one JSON value in
//! `NITI_SETTINGS`: what `niti` writes, `niti-driver` reads back as it was.

use std::path::PathBuf;

use niti_internal::protocol::Settings;
use niti_internal::FunctionPath;

fn function(path: &str) -> FunctionPath {
    FunctionPath::parse(path).expect("a path of one of the two forms")
}

fn settings(functions: Vec<FunctionPath>) -> Settings {
    Settings {
        shapes_dir: PathBuf::from("/work/target/niti/shapes"),
        functions_dir: PathBuf::from("/work/target/niti/functions"),
        crates_dir: PathBuf::from("/work/target/niti/crates"),
        workspace_crates: vec!["niti_fixture".to_owned(), "niti_fixture_shared".to_owned()],
        functions,
    }
}

fn round_trip(settings: &Settings) -> Settings {
    let json = serde_json::to_string(settings).expect("encode the settings");
    serde_json::from_str(&json).expect("decode the settings")
}

#[test]
fn settings_with_both_forms_of_function_path_read_back_as_written() {
    let written = settings(vec![
        function("niti_fixture::wire::encode_amount"),
        function(
            "niti_fixture::wire::<impl nitinol::contract::Codec for niti_fixture::Ledger>::encode",
        ),
    ]);

    assert_eq!(round_trip(&written), written);
}

#[test]
fn settings_of_a_run_that_hashes_nothing_read_back_with_no_function() {
    let written = settings(Vec::new());

    assert_eq!(round_trip(&written), written);
}

#[test]
fn a_function_path_is_written_as_the_path_niti_toml_names() {
    let path =
        "niti_fixture::wire::<impl nitinol::contract::Codec for niti_fixture::Ledger>::encode";
    let written = settings(vec![function(path)]);

    let json: serde_json::Value =
        serde_json::to_value(&written).expect("encode the settings as a JSON value");

    assert_eq!(json["functions"], serde_json::json!([path]), "{json}");
}

#[test]
fn a_function_path_in_neither_form_is_refused_when_read() {
    let mut json: serde_json::Value = serde_json::to_value(settings(vec![function(
        "niti_fixture::wire::encode_amount",
    )]))
    .expect("encode the settings as a JSON value");
    json["functions"] = serde_json::json!(["encode_amount"]);

    let read = serde_json::from_value::<Settings>(json);

    let error = read.expect_err("a path of one segment is in neither form");
    assert!(
        error.is_data(),
        "the JSON is well formed; the path is what is refused: {error}"
    );
}
