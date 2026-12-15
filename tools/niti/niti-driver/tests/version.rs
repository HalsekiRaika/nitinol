//! `niti-driver -V`, the one line by which `niti` learns which version of
//! niti the driver is of and which compiler it links:
//! `niti-driver <version> <toolchain> <compiler>`.
//!
//! The driver is otherwise run by `cargo` for `niti`, and is tested through
//! `niti`. This test also has `cargo test --workspace` build the driver that
//! `niti`'s tests find next to `niti`.

use std::process::{Command, Output};

const DRIVER: &str = env!("CARGO_BIN_EXE_niti-driver");

/// `niti-driver -V`, run with nothing `niti` would hand it.
fn driver_version() -> Output {
    Command::new(DRIVER)
        .arg("-V")
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .env_remove("NITI_SETTINGS")
        .env_remove("LD_LIBRARY_PATH")
        .output()
        .expect("start niti-driver")
}

/// What `rustc --version` says of the toolchain the driver is built with,
/// without its leading `rustc `.
fn compiler() -> String {
    let output = Command::new("rustc")
        .arg("--version")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("start rustc");
    assert!(
        output.status.success(),
        "rustc --version failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let version = String::from_utf8(output.stdout).expect("rustc writes UTF-8");
    version
        .trim()
        .strip_prefix("rustc ")
        .unwrap_or_else(|| panic!("rustc --version starts with `rustc `: {version}"))
        .to_owned()
}

/// The line `-V` printed, which must be its only one, with exit code 0.
fn version_line(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr:\n{stderr}");
    let stdout = String::from_utf8(output.stdout.clone()).expect("niti-driver writes UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "one line on stdout:\n{stdout}");
    lines[0].to_owned()
}

#[test]
fn version_names_the_driver_its_package_version_and_toolchain() {
    let line = version_line(&driver_version());

    let words: Vec<&str> = line.splitn(4, ' ').collect();
    assert_eq!(words.len(), 4, "four fields: {line}");
    assert_eq!(words[0], "niti-driver", "{line}");
    assert_eq!(words[1], env!("CARGO_PKG_VERSION"), "{line}");
    assert_eq!(
        words[2],
        option_env!("RUSTUP_TOOLCHAIN").unwrap_or("-"),
        "the toolchain rustup built the driver with: {line}"
    );
}

#[test]
fn version_ends_with_the_compiler_rustc_version_names() {
    let line = version_line(&driver_version());

    let compiler_field = line
        .splitn(4, ' ')
        .nth(3)
        .unwrap_or_else(|| panic!("a fourth field: {line}"));
    assert_eq!(compiler_field, compiler(), "{line}");
}
