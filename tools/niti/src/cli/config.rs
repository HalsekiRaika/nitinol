//! `niti.toml` next to the `Cargo.toml` of a package, whose `[lock]` names
//! the declarations of the package left out of the lock and the functions of
//! the package whose bodies the lock hashes:
//!
//! ```toml
//! [lock]
//! unlocked = ["<path>", …]
//! functions = ["<crate>::<module>::<function>", …]
//! ```
//!
//! Without the file, every declaration of the package is locked and no
//! function of it is hashed.
//!
//! The `niti.toml` at the workspace root also states, under `[workspace]`,
//! how `niti lock check` reports a change of each crate from outside the
//! workspace that the locked declarations depend on:
//!
//! ```toml
//! [workspace.lock.crates]
//! <crate> = "warn" | "error" | "ignore"
//! ```
//!
//! A crate it does not name is `warn`.
//!
//! As with `[workspace]` and `[package]` in `Cargo.toml`, the tables of the
//! file split what it states: `[workspace]` is the workspace's and belongs
//! only in the `niti.toml` at the workspace root, and `[lock]` is a
//! package's, so the root's states it only when the root is a package.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Declaration;
use serde::Deserialize;

use crate::cli::error::{NitiError, NotDeclared};
use crate::cli::workspace::{Member, Workspace};

const CONFIG_FILE: &str = "niti.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NitiToml {
    /// Some when the file states `[workspace]`, even an empty one.
    workspace: Option<WorkspaceTable>,
    #[serde(default)]
    lock: LockTable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceTable {
    #[serde(default)]
    lock: WorkspaceLock,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceLock {
    #[serde(default)]
    crates: CratePolicies,
}

/// How `niti lock check` takes a change of a crate from outside the
/// workspace: its version differing from the lock, its version unknown, or
/// the crate being in only one of the lock and the leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    /// Reported, and counted as changed; the check does not fail for it.
    #[default]
    Warn,
    /// Reported and counted as changed, and the check fails for it.
    Error,
    /// Neither reported nor counted; the crate is locked all the same.
    Ignore,
}

/// The policy of each crate `[workspace.lock.crates]` names, by crate name.
pub type CratePolicies = BTreeMap<String, Policy>;

/// What the `niti.toml` files of the workspace state.
pub struct Configs<'a> {
    /// The `niti.toml` of every package that has one.
    pub packages: Vec<PackageConfig<'a>>,
    /// `[workspace.lock.crates]` of the `niti.toml` at the workspace root.
    pub crate_policies: CratePolicies,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockTable {
    #[serde(default)]
    unlocked: Vec<String>,
    #[serde(default)]
    functions: Vec<String>,
}

/// What the `niti.toml` of a package states, as it is written.
pub struct PackageConfig<'a> {
    /// The file, by its path under the workspace root.
    pub file: PathBuf,
    pub package: &'a Member,
    /// The paths of the declarations opted out of the lock.
    pub unlocked: BTreeSet<String>,
    /// The paths of the functions whose bodies are hashed.
    pub functions: BTreeSet<String>,
}

/// The `niti.toml` of every package that has one, and the crate policies of
/// the workspace's. The workspace's is read first, which is the root
/// package's when the root is a package, then the other packages' in the
/// order of the workspace; the first of those that states `[workspace]`
/// fails.
pub fn read(workspace: &Workspace) -> Result<Configs<'_>, NitiError> {
    let mut crate_policies = virtual_root_crate_policies(workspace)?;
    let (root, others): (Vec<&Member>, Vec<&Member>) = workspace
        .members
        .iter()
        .partition(|member| member.dir == workspace.root);
    let mut packages = Vec::new();
    for member in root.into_iter().chain(others) {
        let file = config_file(&member.dir);
        let Some(config) = read_config(&file)? else {
            continue;
        };
        let file = under_root(&workspace.root, &file);
        if let Some(table) = config.workspace {
            if member.dir != workspace.root {
                return Err(NitiError::MisplacedWorkspace { file });
            }
            crate_policies = table.lock.crates;
        }
        packages.push(PackageConfig {
            file,
            package: member,
            unlocked: config.lock.unlocked.into_iter().collect(),
            functions: config.lock.functions.into_iter().collect(),
        });
    }
    Ok(Configs {
        packages,
        crate_policies,
    })
}

/// The paths every package opts out of the lock, each of which must be that
/// of a declaration of a target of its package; every path that is not is
/// reported at once.
pub fn unlocked(
    configs: &[PackageConfig<'_>],
    declarations: &[Declaration],
) -> Result<BTreeSet<String>, NitiError> {
    let mut unlocked = BTreeSet::new();
    let mut problems = Vec::new();
    for config in configs {
        for path in &config.unlocked {
            let declared = declarations.iter().any(|declaration| {
                declaration.path() == path
                    && config
                        .package
                        .crate_names
                        .contains(&declaration.info().crate_name)
            });
            if declared {
                unlocked.insert(path.clone());
            } else {
                problems.push(NotDeclared {
                    path: path.clone(),
                    file: config.file.clone(),
                    package: config.package.name.clone(),
                });
            }
        }
    }
    if problems.is_empty() {
        Ok(unlocked)
    } else {
        Err(NitiError::Unlocked(problems))
    }
}

/// The crate policies of the `niti.toml` at the root of the workspace when
/// the root is not a package, none when it is. Fails when the `[lock]` of
/// that file names anything, which only a package's can.
fn virtual_root_crate_policies(workspace: &Workspace) -> Result<CratePolicies, NitiError> {
    if workspace
        .members
        .iter()
        .any(|member| member.dir == workspace.root)
    {
        // The root package's config is read with the packages'.
        return Ok(CratePolicies::new());
    }
    let file = config_file(&workspace.root);
    let Some(config) = read_config(&file)? else {
        return Ok(CratePolicies::new());
    };
    if !(config.lock.unlocked.is_empty() && config.lock.functions.is_empty()) {
        return Err(NitiError::MisplacedKey {
            file: under_root(&workspace.root, &file),
        });
    }
    Ok(config
        .workspace
        .map(|table| table.lock.crates)
        .unwrap_or_default())
}

fn config_file(dir: &Path) -> PathBuf {
    dir.join(CONFIG_FILE)
}

/// What `file` states, none without the file.
fn read_config(file: &Path) -> Result<Option<NitiToml>, NitiError> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(NitiError::Io {
                path: file.to_path_buf(),
                source,
            })
        }
    };
    let config: NitiToml = toml::from_str(&text).map_err(|source| NitiError::Config {
        path: file.to_path_buf(),
        source,
    })?;
    Ok(Some(config))
}

/// `file` by its path under `root`, or in full for a package outside the
/// root, where its manifest's `package.workspace` can place it.
fn under_root(root: &Path, file: &Path) -> PathBuf {
    file.strip_prefix(root).unwrap_or(file).to_path_buf()
}
