//! The `cargo` processes `niti` runs, all of the toolchain it selected.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use niti_internal::env::{NITI_SETTINGS, RUSTC_WORKSPACE_WRAPPER, RUSTC_WRAPPER};
use niti_internal::protocol::Settings;
use serde::Deserialize;

use crate::error::NitiError;
use crate::toolchain::Selection;
use crate::workspace::{Dependency, Member, Workspace};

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

/// The workspace members, and every other package of the dependency graph,
/// read with `cargo metadata`, which resolves the graph.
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
    let dependencies = packages
        .into_iter()
        .map(|(id, package)| {
            (
                id,
                Dependency {
                    name: package.name,
                    version: package.version,
                },
            )
        })
        .collect();
    Ok(Workspace {
        root: metadata.workspace_root,
        members,
        dependencies,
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

/// A message `cargo` writes on stdout under `--message-format=json-…`, of
/// which only the files of each unit it compiled, or found fresh, are read.
#[derive(Deserialize)]
#[serde(tag = "reason", rename_all = "kebab-case")]
enum Message {
    CompilerArtifact {
        package_id: String,
        filenames: Vec<PathBuf>,
    },
    #[serde(other)]
    Other,
}

/// `cargo check --workspace` with `niti-driver` in place of the compiler for
/// the workspace members, handed the settings in `NITI_SETTINGS`. Returns the
/// id of the package each file of the units it compiled, or found fresh, is
/// of, by the file's canonical path.
///
/// `cargo` writes its messages as JSON on stdout, which `niti` reads rather
/// than prints, and renders the compiler's diagnostics on stderr itself.
/// `RUSTC_WRAPPER` is emptied: a wrapper such as sccache would run the
/// compiler itself rather than the workspace wrapper.
pub fn check(
    selection: &Selection,
    run: &DriverRun<'_>,
) -> Result<BTreeMap<PathBuf, String>, NitiError> {
    let settings = run.settings.to_json().map_err(NitiError::Settings)?;
    let mut command = selection.cargo("check");
    command
        .args(["--workspace", "--message-format=json-render-diagnostics"])
        .arg("--target-dir")
        .arg(run.target_dir);
    with_manifest_path(&mut command, run.manifest_path);
    let mut child = command
        .env(RUSTC_WORKSPACE_WRAPPER, run.driver)
        .env(RUSTC_WRAPPER, "")
        .env(NITI_SETTINGS, settings)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(spawn_error)?;
    let stdout = child
        .stdout
        .take()
        .expect("the stdout of `cargo check` is piped");
    // Read to the end before waiting, as `cargo` blocks on a full pipe.
    let artifacts = read_messages(BufReader::new(stdout));
    let status = child.wait().map_err(spawn_error)?;
    if !status.success() {
        return Err(NitiError::Cargo {
            command: "check",
            status,
        });
    }
    artifacts
}

/// The package id of each file of the `compiler-artifact` messages of
/// `stdout`, by the file's canonical path. A line that is not JSON is passed
/// on to stderr. Every line is read, so that `cargo` can write to its end
/// whatever fails first.
fn read_messages(stdout: impl BufRead) -> Result<BTreeMap<PathBuf, String>, NitiError> {
    let mut artifacts = BTreeMap::new();
    let mut failure = None;
    for line in stdout.lines() {
        let line = match line {
            Ok(line) => line,
            Err(source) => {
                failure.get_or_insert(NitiError::CargoOutput(source));
                break;
            }
        };
        if failure.is_some() {
            continue;
        }
        let message = match serde_json::from_str::<Message>(&line) {
            Ok(message) => message,
            Err(error) if error.is_syntax() || error.is_eof() => {
                eprintln!("{line}");
                continue;
            }
            Err(error) => {
                failure.get_or_insert(NitiError::CargoMessage(error));
                continue;
            }
        };
        if let Message::CompilerArtifact {
            package_id,
            filenames,
        } = message
        {
            for file in filenames {
                match fs::canonicalize(&file) {
                    Ok(canonical) => {
                        artifacts.insert(canonical, package_id.clone());
                    }
                    Err(source) => {
                        failure.get_or_insert(NitiError::Io { path: file, source });
                    }
                }
            }
        }
    }
    match failure {
        Some(failure) => Err(failure),
        None => Ok(artifacts),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of two empty files, `a.rmeta` and `b.rmeta`, by the name
    /// `cargo` would give it with `/./` and by its canonical path.
    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("niti-cargo-{}-{name}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("remove a previous scratch directory");
        }
        fs::create_dir_all(&dir).expect("create a scratch directory");
        for file in ["a.rmeta", "b.rmeta"] {
            fs::write(dir.join(file), "").expect("write a scratch artifact");
        }
        let canonical = fs::canonicalize(&dir).expect("canonicalize the scratch directory");
        (dir.join("."), canonical)
    }

    #[test]
    fn files_of_compiled_and_fresh_units_are_read_by_canonical_path() {
        let (dir, canonical) = scratch("artifacts");
        let a = dir.join("a.rmeta");
        let b = dir.join("b.rmeta");
        let stdout = format!(
            r#"{{"reason":"compiler-artifact","package_id":"path+file:///a#a@1.0.0","filenames":[{a:?}],"fresh":false}}
{{"reason":"build-script-executed","package_id":"path+file:///c#c@1.0.0"}}
{{"reason":"compiler-artifact","package_id":"path+file:///b#a@2.0.0","filenames":[{b:?}],"fresh":true}}
{{"reason":"build-finished","success":true}}
"#
        );

        let artifacts = read_messages(stdout.as_bytes()).expect("read the messages");

        assert_eq!(
            artifacts,
            BTreeMap::from([
                (
                    canonical.join("a.rmeta"),
                    "path+file:///a#a@1.0.0".to_owned()
                ),
                (
                    canonical.join("b.rmeta"),
                    "path+file:///b#a@2.0.0".to_owned()
                ),
            ])
        );
        fs::remove_dir_all(&canonical).expect("remove the scratch directory");
    }

    #[test]
    fn a_line_that_is_not_json_is_passed_over() {
        let artifacts =
            read_messages("warning: not a message\n".as_bytes()).expect("read the messages");

        assert_eq!(artifacts, BTreeMap::new());
    }

    #[test]
    fn a_compiler_artifact_of_another_form_fails() {
        let read = read_messages(
            r#"{"reason":"compiler-artifact","package_id":"a","filenames":"a.rmeta"}
"#
            .as_bytes(),
        );

        assert!(matches!(read, Err(NitiError::CargoMessage(_))));
    }

    #[test]
    fn a_file_that_is_not_there_fails_naming_it() {
        let read = read_messages(
            r#"{"reason":"compiler-artifact","package_id":"a","filenames":["/niti/no/such.rmeta"]}
"#
            .as_bytes(),
        );

        assert!(matches!(
            read,
            Err(NitiError::Io { path, .. }) if path == Path::new("/niti/no/such.rmeta")
        ));
    }
}
