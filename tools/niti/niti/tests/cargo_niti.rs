//! `niti` run as `cargo niti`: cargo starts the `cargo-niti` binary with the
//! subcommand's name as its first argument, `cargo-niti niti lock check`, and
//! it runs as `niti lock check` does.

// Each test binary uses a part of the shared helpers.
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::path::Path;
use std::process::{Command, Output};

use fixture::{assert_succeeded, Fixture, TOOLCHAIN};

const CARGO_NITI: &str = env!("CARGO_BIN_EXE_cargo-niti");

/// `cargo-niti niti <args…>` as cargo starts it, run to its end with colours
/// off, with no fixture and no toolchain.
fn cargo_niti(args: &[&str]) -> Output {
    Command::new(CARGO_NITI)
        .arg("niti")
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1")
        .output()
        .expect("start cargo-niti")
}

/// `cargo-niti niti <words…> --manifest-path <fixture>` as cargo starts it,
/// not yet run.
fn cargo_niti_on(fixture: &Fixture, words: &[&str]) -> Command {
    let mut command = Command::new(CARGO_NITI);
    command
        .arg("niti")
        .args(words)
        .arg("--manifest-path")
        .arg(fixture.manifest_path())
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .env_remove("NITI_DRIVER")
        .env_remove("LD_LIBRARY_PATH");
    command
}

/// `cargo [+<toolchain>] niti <words…> --manifest-path <fixture>`, with the
/// directory of the built `cargo-niti` first on `PATH`, not yet run.
fn cargo_subcommand(fixture: &Fixture, toolchain: Option<&str>, words: &[&str]) -> Command {
    let bin_dir = Path::new(CARGO_NITI)
        .parent()
        .expect("cargo-niti is in a directory");
    let path = std::env::var_os("PATH").expect("PATH is set");
    let path = std::env::join_paths(
        std::iter::once(bin_dir.to_path_buf()).chain(std::env::split_paths(&path)),
    )
    .expect("join PATH");

    let mut command = Command::new("cargo");
    if let Some(toolchain) = toolchain {
        command.arg(format!("+{toolchain}"));
    }
    command
        .arg("niti")
        .args(words)
        .arg("--manifest-path")
        .arg(fixture.manifest_path())
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .env("PATH", path)
        .env_remove("NITI_DRIVER")
        .env_remove("LD_LIBRARY_PATH");
    command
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

/// Locks the committed fixture with `niti`, which must succeed.
fn lock_committed(fixture: &Fixture) {
    let output = fixture
        .niti(&["lock", "update"])
        .output()
        .expect("start niti");
    assert_succeeded(&output);
}

#[test]
fn help_lists_the_subcommands() {
    let output = cargo_niti(&["--help"]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "help exits with 0; stderr:\n{}",
        stderr(&output)
    );
    let help = stdout(&output);
    for name in ["shape", "lock"] {
        assert!(lists_subcommand(&help, name), "`{name}` is listed:\n{help}");
    }
}

#[test]
fn version_is_the_package_version() {
    let output = cargo_niti(&["--version"]);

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

/// `niti lock check`, `cargo-niti niti lock check` as cargo starts it,
/// `cargo niti lock check` and `cargo +<toolchain> niti lock check` of a
/// locked workspace all exit 0 and report the same.
#[test]
fn every_way_of_running_lock_check_exits_0_with_the_same_report() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    let words = ["lock", "check"];

    let niti = fixture.niti(&words).output().expect("start niti");
    assert_eq!(niti.status.code(), Some(0), "niti:\n{}", stderr(&niti));
    let report = stdout(&niti);
    assert!(
        report.lines().any(|line| line.starts_with("locked: ")),
        "niti printed no summary:\n{report}"
    );

    for (name, mut command) in [
        ("cargo-niti niti", cargo_niti_on(&fixture, &words)),
        ("cargo niti", cargo_subcommand(&fixture, None, &words)),
        (
            "cargo +<toolchain> niti",
            cargo_subcommand(&fixture, Some(TOOLCHAIN), &words),
        ),
    ] {
        let output = command.output().expect("start the command");

        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}:\n{}",
            stderr(&output)
        );
        assert_eq!(stdout(&output), report, "{name} reports otherwise");
    }
}

/// A check that finds a mismatch exits 1 from `cargo-niti` as from `niti`,
/// with the same report.
#[test]
fn a_mismatch_exits_1_from_cargo_niti_as_from_niti() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    fixture.edit(
        "src/account.rs",
        "    pub balance: u64,\n",
        "    pub balance: u32,\n",
    );
    let words = ["lock", "check"];

    let niti = fixture.niti(&words).output().expect("start niti");
    let cargo_niti = cargo_niti_on(&fixture, &words)
        .output()
        .expect("start cargo-niti");

    assert_eq!(niti.status.code(), Some(1), "niti:\n{}", stderr(&niti));
    assert_eq!(
        cargo_niti.status.code(),
        Some(1),
        "cargo-niti:\n{}",
        stderr(&cargo_niti)
    );
    assert_eq!(stdout(&cargo_niti), stdout(&niti));
}

/// `cargo niti` with no toolchain chosen, where no toolchain file applies,
/// starts `cargo-niti` with `RUSTUP_TOOLCHAIN` set to rustup's default
/// toolchain and `RUSTUP_TOOLCHAIN_SOURCE=default`. That toolchain is not one
/// the user chose: niti runs on the toolchain it was built with, and the
/// check exits 0 as `niti` does, though the default is not even installed.
#[test]
fn rustup_default_toolchain_is_not_the_one_niti_runs_on() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    let words = ["lock", "check"];

    let niti = fixture.niti(&words).output().expect("start niti");
    let defaulted = cargo_niti_on(&fixture, &words)
        .env("RUSTUP_TOOLCHAIN", "niti-no-such-toolchain")
        .env("RUSTUP_TOOLCHAIN_SOURCE", "default")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .output()
        .expect("start cargo-niti");

    assert_eq!(niti.status.code(), Some(0), "niti:\n{}", stderr(&niti));
    assert_eq!(
        defaulted.status.code(),
        Some(0),
        "cargo-niti:\n{}",
        stderr(&defaulted)
    );
    assert_eq!(stdout(&defaulted), stdout(&niti));
}

/// What `rustc +<toolchain> --version` says of the toolchain's compiler,
/// without its leading `rustc `.
fn compiler_of(toolchain: &str) -> String {
    let output = Command::new("rustc")
        .arg(format!("+{toolchain}"))
        .arg("--version")
        .output()
        .expect("start rustc");
    assert_succeeded(&output);
    let version = stdout(&output);
    version
        .trim()
        .strip_prefix("rustc ")
        .unwrap_or_else(|| panic!("rustc --version starts with `rustc `: {version}"))
        .to_owned()
}

/// `cargo +stable niti lock check` runs niti on a compiler other than the
/// one niti-driver links. It exits 2 before cargo checks any crate, naming
/// the toolchain and compiler of each side and the commands that run niti on
/// the driver's toolchain or install it again for this one.
#[test]
fn cargo_stable_niti_exits_2_before_checking_naming_both_compilers() {
    let fixture = Fixture::acquire();
    let driver_compiler = compiler_of(TOOLCHAIN);
    let stable_compiler = compiler_of("stable");
    assert_ne!(
        driver_compiler, stable_compiler,
        "stable is not {TOOLCHAIN}"
    );

    let output = cargo_subcommand(&fixture, Some("stable"), &["lock", "check"])
        .output()
        .expect("start cargo");

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(2), "stderr:\n{stderr}");
    for text in [TOOLCHAIN, "stable", &driver_compiler, &stable_compiler] {
        assert!(stderr.contains(text), "`{text}` is not in:\n{stderr}");
    }
    let run_on_driver_toolchain = format!("cargo +{TOOLCHAIN}");
    assert!(
        stderr
            .lines()
            .any(|line| line.contains(&run_on_driver_toolchain)
                && line.contains(" niti")
                && !line.contains("install")),
        "no `cargo +{TOOLCHAIN}… niti …` line in:\n{stderr}"
    );
    assert!(
        stderr
            .lines()
            .any(|line| line.contains("cargo") && line.contains("install niti")),
        "no `cargo … install niti …` line in:\n{stderr}"
    );
    for line in stderr.lines() {
        let line = line.trim_start();
        assert!(
            !line.starts_with("Checking ") && !line.starts_with("Compiling "),
            "cargo checked a crate: `{line}` in:\n{stderr}"
        );
    }
}
