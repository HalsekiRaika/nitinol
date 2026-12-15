//! How `niti` finds `niti-driver` and what it does when that driver cannot
//! run for it: the driver is taken from `NITI_DRIVER`, else from beside
//! `niti`, and its `-V` is read before `cargo` runs it. A driver that is
//! missing, cannot be loaded or is of another version stops the run with
//! exit code 2 before any crate is checked.
//!
//! Every test holds the fixture, which also keeps one test at a time writing
//! and starting the scripts that stand in for a driver.

#![cfg(unix)]

// Each test binary uses a part of the shared helpers.
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fixture::{assert_succeeded, Fixture};

/// A directory of `CARGO_TARGET_TMPDIR` of its own, empty.
fn empty_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove the previous directory");
    }
    fs::create_dir_all(&dir).expect("create the directory");
    dir
}

/// A copy of `niti` alone in a directory, with no `niti-driver` beside it.
fn niti_alone() -> PathBuf {
    let niti = empty_dir("niti-alone").join("niti");
    fs::copy(env!("CARGO_BIN_EXE_niti"), &niti).expect("copy niti");
    niti
}

/// `<niti> <words…> --manifest-path <fixture>`, with no `NITI_DRIVER`, not
/// yet run.
fn run_niti(niti: &Path, fixture: &Fixture, words: &[&str]) -> Command {
    let mut command = Command::new(niti);
    command
        .args(words)
        .arg("--manifest-path")
        .arg(fixture.manifest_path())
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .env_remove("NITI_DRIVER")
        .env_remove("LD_LIBRARY_PATH");
    command
}

/// Writes an executable shell script `name` in `dir`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}")).expect("write the script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
        .expect("make the script executable");
    path
}

/// What `niti-driver -V` of the driver built beside `niti` says.
fn real_version_line() -> String {
    let output = Command::new(fixture::driver())
        .arg("-V")
        .env_remove("LD_LIBRARY_PATH")
        .output()
        .expect("start niti-driver");
    assert_succeeded(&output);
    String::from_utf8(output.stdout)
        .expect("niti-driver writes UTF-8")
        .trim_end()
        .to_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("niti writes UTF-8 on stdout")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("niti writes UTF-8 on stderr")
}

/// The run says to install `niti-driver` again, on a line of its own.
fn assert_install_hint(stderr: &str) {
    assert!(
        stderr
            .lines()
            .any(|line| line.contains("cargo") && line.contains("install niti-driver")),
        "no `cargo … install niti-driver` line in:\n{stderr}"
    );
}

/// The run stopped before `cargo` compiled or checked any crate.
fn assert_nothing_checked(stderr: &str) {
    for line in stderr.lines() {
        let line = line.trim_start();
        assert!(
            !line.starts_with("Checking ") && !line.starts_with("Compiling "),
            "cargo checked a crate: `{line}` in:\n{stderr}"
        );
    }
}

fn lock_committed(fixture: &Fixture) {
    let output = fixture
        .niti(&["lock", "update"])
        .output()
        .expect("start niti");
    assert_succeeded(&output);
}

#[test]
fn niti_with_no_driver_beside_it_exits_2_with_the_install_command() {
    let fixture = Fixture::acquire();
    let niti = niti_alone();

    let output = run_niti(&niti, &fixture, &["lock", "check"])
        .output()
        .expect("start niti");

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert_install_hint(&stderr);
}

#[test]
fn niti_driver_names_the_driver_niti_runs() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    let niti = niti_alone();

    let beside = fixture
        .niti(&["lock", "check"])
        .output()
        .expect("start niti");
    let named = run_niti(&niti, &fixture, &["lock", "check"])
        .env("NITI_DRIVER", fixture::driver())
        .output()
        .expect("start niti");

    assert_eq!(
        beside.status.code(),
        Some(0),
        "stderr:\n{}",
        stderr(&beside)
    );
    assert_eq!(named.status.code(), Some(0), "stderr:\n{}", stderr(&named));
    assert_eq!(stdout(&named), stdout(&beside));
}

#[test]
fn niti_driver_naming_no_file_exits_2_with_the_install_command() {
    let fixture = Fixture::acquire();
    let missing = empty_dir("niti-driver-missing").join("niti-driver");

    let output = fixture
        .niti(&["lock", "check"])
        .env("NITI_DRIVER", &missing)
        .output()
        .expect("start niti");

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert_install_hint(&stderr);
    assert_nothing_checked(&stderr);
}

/// A driver of another version of niti is refused on its `-V`, though it
/// links the same compiler, and is never run on a crate.
#[test]
fn a_driver_of_another_version_exits_2_naming_both_versions() {
    let fixture = Fixture::acquire();
    let real = real_version_line();
    let mut words: Vec<&str> = real.splitn(4, ' ').collect();
    assert_eq!(words.len(), 4, "niti-driver -V has four fields: {real}");
    words[1] = "0.0.0";
    let other_version = words.join(" ");
    let dir = empty_dir("niti-driver-other-version");
    let runs = dir.join("runs");
    let driver = script(
        &dir,
        "niti-driver",
        &format!(
            r#"if [ "$1" = "-V" ]; then
    echo '{other_version}'
    exit 0
fi
echo "$@" >> '{runs}'
exit 1
"#,
            runs = runs.display()
        ),
    );

    let output = fixture
        .niti(&["lock", "check"])
        .env("NITI_DRIVER", &driver)
        .output()
        .expect("start niti");

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("0.0.0"), "the driver's version:\n{stderr}");
    assert!(
        stderr.contains(env!("CARGO_PKG_VERSION")),
        "niti's version:\n{stderr}"
    );
    assert!(
        !runs.exists(),
        "the driver was run on a crate:\n{}",
        fs::read_to_string(&runs).unwrap_or_default()
    );
    assert_nothing_checked(&stderr);
}

/// A driver the loader cannot start, as when the toolchain it was built
/// with was reinstalled, stops the run on its `-V` with what the loader said
/// and the command that installs the driver again.
#[test]
fn a_driver_that_cannot_be_loaded_exits_2_with_the_loader_message() {
    let fixture = Fixture::acquire();
    let loader = "niti-driver: error while loading shared libraries: \
                  librustc_driver-0123456789abcdef.so: cannot open shared object file: \
                  No such file or directory";
    let dir = empty_dir("niti-driver-unloadable");
    let driver = script(
        &dir,
        "niti-driver",
        &format!("echo '{loader}' >&2\nexit 127\n"),
    );

    let output = fixture
        .niti(&["lock", "check"])
        .env("NITI_DRIVER", &driver)
        .output()
        .expect("start niti");

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains(loader), "the loader's message:\n{stderr}");
    assert_install_hint(&stderr);
    assert_nothing_checked(&stderr);
}
