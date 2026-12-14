//! `niti` on a workspace whose nitinol-contract it cannot read, run on a copy
//! of `tests/fixture_unknown_contract` or `tests/fixture_no_contract`: it
//! stops with exit code 2 rather than find no declaration and pass.

// Each test binary uses a part of the shared helpers.
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::process::Output;

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("niti writes UTF-8 on stderr")
}

/// A crate whose dependency graph has a `nitinol_contract` with no trait
/// `Event` fails the check with exit code 2, naming that crate and that trait
/// on one line.
#[test]
fn a_nitinol_contract_without_event_exits_2_naming_the_crate_and_the_trait() {
    let copy = fixture::copy_fixture("fixture_unknown_contract");

    let output = fixture::niti(&copy.join("workspace/Cargo.toml"), &["lock", "check"])
        .output()
        .expect("start niti");

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(
        stderr.lines().any(|line| {
            line.contains("nitinol_contract")
                && line
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|word| word == "Event")
        }),
        "no line names both nitinol_contract and Event:\n{stderr}"
    );
}

/// Every command that reads declarations refuses a workspace that no member
/// of depends on nitinol-contract, with exit code 2.
#[test]
fn a_workspace_without_nitinol_contract_exits_2() {
    let copy = fixture::copy_fixture("fixture_no_contract");

    for words in [
        &["shape", "dump"][..],
        &["lock", "update"][..],
        &["lock", "check"][..],
    ] {
        let output = fixture::niti(&copy.join("Cargo.toml"), words)
            .output()
            .expect("start niti");

        let stderr = stderr(&output);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{words:?}; stderr:\n{stderr}"
        );
        assert!(
            stderr.lines().any(|line| line.starts_with("niti: ")
                && line.contains("no workspace member depends on nitinol-contract")),
            "{words:?}; stderr:\n{stderr}"
        );
    }
}
