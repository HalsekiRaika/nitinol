//! The `cargo` processes `niti` runs, all of the toolchain it selected.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use niti_internal::env::{NITI_SETTINGS, RUSTC_WORKSPACE_WRAPPER, RUSTC_WRAPPER};
use niti_internal::protocol::Settings;
use serde::Deserialize;

use crate::error::NitiError;
use crate::toolchain::Selection;
use crate::workspace::{Member, Workspace};

#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    /// The ids of the members, in the order of the workspace.
    workspace_members: Vec<String>,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
}

/// The workspace members, and the version of every other package of the
/// dependency graph, read with `cargo metadata`, which resolves the graph.
pub fn workspace(
    selection: &Selection,
    manifest_path: Option<&Path>,
) -> Result<Workspace, NitiError> {
    let mut command = selection.cargo("metadata");
    command.args(["--format-version", "1"]);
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
    let mut packages: HashMap<String, Package> = metadata
        .packages
        .into_iter()
        .map(|package| (package.id.clone(), package))
        .collect();
    let members = metadata
        .workspace_members
        .iter()
        .map(|id| {
            packages.remove(id).map(member).ok_or_else(|| {
                NitiError::Metadata(serde::de::Error::custom(format!(
                    "workspace member `{id}` is not among the packages"
                )))
            })
        })
        .collect::<Result<_, _>>()?;
    let mut dependency_versions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in packages.into_values() {
        dependency_versions
            .entry(package.name)
            .or_default()
            .push(package.version);
    }
    Ok(Workspace {
        root: metadata.workspace_root,
        members,
        dependency_versions,
    })
}

fn member(package: Package) -> Member {
    let dir = package
        .manifest_path
        .parent()
        .expect("cargo metadata names each manifest by its absolute path")
        .to_path_buf();
    Member {
        crate_names: package
            .targets
            .iter()
            .map(|target| target.name.replace('-', "_"))
            .collect(),
        name: package.name,
        dir,
    }
}

/// Removes the members' artifacts from `target_dir`, so that the next check
/// compiles every member again: `cargo` does not run the compiler, and so not
/// `niti-driver` either, for a crate whose artifacts are up to date.
pub fn clean_members(
    selection: &Selection,
    workspace: &Workspace,
    target_dir: &Path,
    manifest_path: Option<&Path>,
) -> Result<(), NitiError> {
    let mut command = selection.cargo("clean");
    command.arg("--target-dir").arg(target_dir);
    with_manifest_path(&mut command, manifest_path);
    for member in &workspace.members {
        command.args(["-p", &member.name]);
    }
    run_to_stderr(command, "clean")
}

/// Everything `cargo check` needs to run `niti-driver` on each member.
pub struct DriverRun<'a> {
    pub driver: &'a Path,
    pub settings: &'a Settings,
    pub target_dir: &'a Path,
    pub manifest_path: Option<&'a Path>,
}

/// `cargo check --workspace` with `niti-driver` in place of the compiler for
/// the workspace members, handed the settings in `NITI_SETTINGS`.
///
/// `RUSTC_WRAPPER` is emptied: a wrapper such as sccache would run the
/// compiler itself rather than the workspace wrapper.
pub fn check(selection: &Selection, run: &DriverRun<'_>) -> Result<(), NitiError> {
    let settings = run.settings.to_json().map_err(NitiError::Settings)?;
    let mut command = selection.cargo("check");
    command
        .args(["--workspace", "--target-dir"])
        .arg(run.target_dir);
    with_manifest_path(&mut command, run.manifest_path);
    command
        .env(RUSTC_WORKSPACE_WRAPPER, run.driver)
        .env(RUSTC_WRAPPER, "")
        .env(NITI_SETTINGS, settings);
    run_to_stderr(command, "check")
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

fn spawn_error(source: std::io::Error) -> NitiError {
    NitiError::CargoSpawn(source)
}
