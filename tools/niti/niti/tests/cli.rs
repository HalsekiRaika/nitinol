//! The command line of `niti` itself: its help, its version and how it turns
//! down a command line it cannot run.
//!
//! None of these command lines gets as far as a workspace, so the tests start
//! `niti` with no fixture and no toolchain.

use std::process::{Command, Output};

/// `niti <args…>`, run to its end with colours off.
fn niti(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_niti"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1")
        .output()
        .expect("start niti")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("niti writes UTF-8 on stdout")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("niti writes UTF-8 on stderr")
}

/// Whether `help` has a line that starts with the subcommand `name`, as the
/// list of subcommands has.
fn lists_subcommand(help: &str, name: &str) -> bool {
    help.lines().any(|line| {
        line.trim_start()
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    })
}

/// Help printed on stdout with exit code 0.
fn assert_help(output: &Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(0),
        "help exits with 0; stderr:\n{}",
        stderr(output)
    );
    stdout(output)
}

/// A command line turned down before anything runs: exit code 2, and the
/// usage on stderr rather than a `niti:` failure.
fn assert_usage_error(output: &Output) -> String {
    let stderr = stderr(output);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a usage error exits with 2; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("Usage:"),
        "a usage error shows the usage on stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("niti: "),
        "a usage error is not reported as a failure of a run:\n{stderr}"
    );
    stderr
}

#[test]
fn help_lists_the_subcommands() {
    let output = niti(&["--help"]);

    let help = assert_help(&output);
    for name in ["shape", "lock"] {
        assert!(lists_subcommand(&help, name), "`{name}` is listed:\n{help}");
    }
}

#[test]
fn shape_help_lists_dump_and_show() {
    let output = niti(&["shape", "--help"]);

    let help = assert_help(&output);
    for name in ["dump", "show"] {
        assert!(lists_subcommand(&help, name), "`{name}` is listed:\n{help}");
    }
}

#[test]
fn lock_help_lists_update_and_check() {
    let output = niti(&["lock", "--help"]);

    let help = assert_help(&output);
    for name in ["update", "check"] {
        assert!(lists_subcommand(&help, name), "`{name}` is listed:\n{help}");
    }
}

#[test]
fn shape_dump_help_shows_its_options() {
    let output = niti(&["shape", "dump", "--help"]);

    let help = assert_help(&output);
    for option in ["--manifest-path", "--out"] {
        assert!(help.contains(option), "`{option}` is shown:\n{help}");
    }
}

#[test]
fn shape_show_help_shows_manifest_path() {
    let output = niti(&["shape", "show", "--help"]);

    let help = assert_help(&output);
    assert!(help.contains("--manifest-path"), "{help}");
}

#[test]
fn lock_update_help_shows_manifest_path() {
    let output = niti(&["lock", "update", "--help"]);

    let help = assert_help(&output);
    assert!(help.contains("--manifest-path"), "{help}");
}

#[test]
fn lock_check_help_shows_manifest_path() {
    let output = niti(&["lock", "check", "--help"]);

    let help = assert_help(&output);
    assert!(help.contains("--manifest-path"), "{help}");
}

#[test]
fn version_is_the_package_version() {
    let output = niti(&["--version"]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        stderr(&output)
    );
    let stdout = stdout(&output);
    assert!(
        stdout
            .split_whitespace()
            .any(|word| word == env!("CARGO_PKG_VERSION")),
        "the version is {}:\n{stdout}",
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn an_unknown_subcommand_is_a_usage_error() {
    let output = niti(&["frobnicate"]);

    let stderr = assert_usage_error(&output);
    assert!(stderr.contains("frobnicate"), "{stderr}");
    assert!(output.stdout.is_empty(), "nothing is written on stdout");
}

#[test]
fn an_unknown_shape_subcommand_is_a_usage_error() {
    let output = niti(&["shape", "frobnicate"]);

    let stderr = assert_usage_error(&output);
    assert!(stderr.contains("frobnicate"), "{stderr}");
}

#[test]
fn shape_show_without_a_path_is_a_usage_error() {
    let output = niti(&["shape", "show"]);

    assert_usage_error(&output);
}

#[test]
fn out_is_a_usage_error_outside_shape_dump() {
    let output = niti(&["lock", "check", "--out", "documents"]);

    let stderr = assert_usage_error(&output);
    assert!(stderr.contains("--out"), "{stderr}");
}

#[test]
fn manifest_path_before_the_subcommand_is_a_usage_error() {
    let output = niti(&[
        "--manifest-path",
        "/nonexistent/Cargo.toml",
        "lock",
        "check",
    ]);

    let stderr = assert_usage_error(&output);
    assert!(stderr.contains("--manifest-path"), "{stderr}");
}
