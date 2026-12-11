//! The `rustc` and `cargo` processes `niti` runs, all on the pinned toolchain.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use niti::{
    FunctionPath, FUNCTIONS_DIR_ENV, FUNCTIONS_ENV, FUNCTIONS_SEPARATOR, SHAPES_DIR_ENV,
    SYSROOT_ENV, TOOLCHAIN, WORKSPACE_CRATES_ENV, WORKSPACE_CRATES_SEPARATOR,
};

use crate::error::NitiError;

/// The sysroot of the pinned toolchain, which fails when it is not installed.
pub fn sysroot() -> Result<PathBuf, NitiError> {
    let output = Command::new("rustc")
        .arg(format!("+{TOOLCHAIN}"))
        .args(["--print", "sysroot"])
        .stdin(Stdio::null())
        .output()
        .map_err(|source| NitiError::Toolchain {
            detail: format!("could not run rustc: {source}"),
        })?;
    if !output.status.success() {
        return Err(NitiError::Toolchain {
            detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let sysroot = String::from_utf8(output.stdout).map_err(|_| NitiError::Toolchain {
        detail: "rustc printed a sysroot that is not UTF-8".to_owned(),
    })?;
    Ok(PathBuf::from(sysroot.trim()))
}

/// What `niti` needs to know of the workspace before it is checked.
pub struct Workspace {
    pub root: PathBuf,
    /// Package names, for `cargo clean -p`.
    pub packages: Vec<String>,
    /// The crate name of every target of every member.
    pub crate_names: Vec<String>,
}

#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
}

/// The workspace members, read with `cargo metadata --no-deps`, which lists
/// only them.
pub fn workspace(manifest_path: Option<&Path>) -> Result<Workspace, NitiError> {
    let mut command = cargo("metadata");
    command.args(["--format-version", "1", "--no-deps"]);
    with_manifest_path(&mut command, manifest_path);
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(spawn_error)?;
    if !output.status.success() {
        return Err(NitiError::Cargo {
            command: "metadata",
            status: output.status,
        });
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout).map_err(NitiError::Metadata)?;
    let crate_names = metadata
        .packages
        .iter()
        .flat_map(|package| &package.targets)
        .map(|target| target.name.replace('-', "_"))
        .collect();
    Ok(Workspace {
        root: metadata.workspace_root,
        packages: metadata
            .packages
            .into_iter()
            .map(|package| package.name)
            .collect(),
        crate_names,
    })
}

/// Removes the members' artifacts from `target_dir`, so that the next check
/// compiles every member again: `cargo` does not run the compiler, and so not
/// `niti-driver` either, for a crate whose artifacts are up to date.
pub fn clean_members(
    workspace: &Workspace,
    target_dir: &Path,
    manifest_path: Option<&Path>,
) -> Result<(), NitiError> {
    let mut command = cargo("clean");
    command.arg("--target-dir").arg(target_dir);
    with_manifest_path(&mut command, manifest_path);
    for package in &workspace.packages {
        command.args(["-p", package]);
    }
    run_to_stderr(command, "clean")
}

/// Everything `cargo check` needs to run `niti-driver` on each member.
pub struct DriverRun<'a> {
    pub driver: &'a Path,
    pub sysroot: &'a Path,
    pub shapes_dir: &'a Path,
    pub functions_dir: &'a Path,
    /// The functions to hash, none for a run that hashes nothing.
    pub functions: &'a [FunctionPath],
    pub target_dir: &'a Path,
    pub manifest_path: Option<&'a Path>,
}

/// `cargo check --workspace` with `niti-driver` in place of the compiler for
/// the workspace members.
///
/// `RUSTC_WRAPPER` is emptied: a wrapper such as sccache would run the
/// compiler itself rather than the workspace wrapper.
pub fn check(workspace: &Workspace, run: &DriverRun<'_>) -> Result<(), NitiError> {
    let mut command = cargo("check");
    command
        .args(["--workspace", "--target-dir"])
        .arg(run.target_dir);
    with_manifest_path(&mut command, run.manifest_path);
    command
        .env("RUSTC_WORKSPACE_WRAPPER", run.driver)
        .env("RUSTC_WRAPPER", "")
        .env_remove("RUSTC")
        .env("LD_LIBRARY_PATH", library_path(run.sysroot)?)
        .env(SYSROOT_ENV, run.sysroot)
        .env(SHAPES_DIR_ENV, run.shapes_dir)
        .env(FUNCTIONS_DIR_ENV, run.functions_dir)
        .env(
            FUNCTIONS_ENV,
            run.functions
                .iter()
                .map(FunctionPath::as_str)
                .collect::<Vec<_>>()
                .join(&FUNCTIONS_SEPARATOR.to_string()),
        )
        .env(
            WORKSPACE_CRATES_ENV,
            workspace
                .crate_names
                .join(&WORKSPACE_CRATES_SEPARATOR.to_string()),
        );
    run_to_stderr(command, "check")
}

fn cargo(subcommand: &str) -> Command {
    let mut command = Command::new("cargo");
    command.arg(format!("+{TOOLCHAIN}")).arg(subcommand);
    command
}

fn with_manifest_path(command: &mut Command, manifest_path: Option<&Path>) {
    if let Some(manifest_path) = manifest_path {
        command.arg("--manifest-path").arg(manifest_path);
    }
}

/// Runs `command` with both of its outputs on stderr, so that stdout carries
/// the documents alone.
fn run_to_stderr(mut command: Command, name: &'static str) -> Result<(), NitiError> {
    let status = command
        .stdin(Stdio::null())
        .stdout(std::io::stderr())
        .stderr(Stdio::inherit())
        .status()
        .map_err(spawn_error)?;
    if status.success() {
        Ok(())
    } else {
        Err(NitiError::Cargo {
            command: name,
            status,
        })
    }
}

/// `LD_LIBRARY_PATH` with the toolchain's `lib` in front of what is already
/// there: `niti-driver` links the compiler's shared libraries from it.
fn library_path(sysroot: &Path) -> Result<OsString, NitiError> {
    let lib = sysroot.join("lib");
    let mut paths = vec![lib.clone()];
    match std::env::var_os("LD_LIBRARY_PATH") {
        Some(existing) if !existing.is_empty() => paths.extend(std::env::split_paths(&existing)),
        _ => {}
    }
    std::env::join_paths(paths).map_err(|error| NitiError::Io {
        path: lib,
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, error),
    })
}

fn spawn_error(source: std::io::Error) -> NitiError {
    NitiError::CargoSpawn(source)
}
