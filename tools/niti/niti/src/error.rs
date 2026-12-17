//! Every way a `niti` command can fail. Each one ends the run with exit code
//! 2: the environment, `cargo` or a file `niti` reads failed, as opposed to a
//! check that found a mismatch.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

use crate::toolchain::ToolchainError;
use niti_internal::{CrateArtifact, Kind, ShapesError};

#[derive(Debug)]
pub enum NitiError {
    /// The toolchain niti runs on is missing, or niti-driver cannot run on
    /// it.
    Toolchain(ToolchainError),
    CargoSpawn(io::Error),
    /// A `cargo` command exited unsuccessfully; it has written its own
    /// diagnostics to stderr already.
    Cargo {
        command: &'static str,
        status: ExitStatus,
    },
    Metadata(serde_json::Error),
    /// The stdout of `cargo check` could not be read.
    CargoOutput(io::Error),
    /// A message `cargo check` wrote as JSON is not of the form `niti` reads.
    CargoMessage(serde_json::Error),
    /// No package of the workspace's dependency graph is nitinol-contract,
    /// whose traits make the declarations niti reads.
    NoContractDependency,
    /// The settings handed to niti-driver could not be written as JSON.
    Settings(serde_json::Error),
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Shapes(ShapesError),
    /// A declaration whose crate name or path cannot name the directory and
    /// file it is written to.
    UnwritableDeclaration {
        kind: Kind,
        path: String,
        crate_name: String,
    },
    /// `niti.toml` is not TOML, or does not state what `niti` reads from it
    /// in the form it is read.
    Config {
        path: PathBuf,
        source: toml::de::Error,
    },
    /// `[lock]`, which a package's `niti.toml` states, naming anything in the
    /// one at the root of a workspace whose root is not a package.
    MisplacedKey {
        file: PathBuf,
    },
    /// `[workspace]`, which only the `niti.toml` at the workspace root
    /// states, in that of another package.
    MisplacedWorkspace {
        file: PathBuf,
    },
    /// Paths of `[lock] unlocked` that are not declarations of the package
    /// whose `niti.toml` names them, one line each.
    Unlocked(Vec<NotDeclared>),
    /// A file or directory where the lock directory has a place for neither.
    UnexpectedLockEntry(PathBuf),
    /// A lock file that is not a declaration's document.
    LockFile {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// A lock file holding the document of a declaration other than the one
    /// its kind's directory and its name state.
    LockFileMismatch {
        path: PathBuf,
        holds: String,
    },
    /// Two lock files, in the directories of two crates, holding the
    /// documents of one kind and path.
    DuplicateLockFile {
        identity: String,
        first: PathBuf,
        second: PathBuf,
    },
    /// `niti shape show` of a path that no lock file holds.
    NotLocked(String),
    /// Declared functions that cannot be hashed, one line each.
    Functions(Vec<FunctionProblem>),
    /// A function lock file that is not one JSON object from path to hash.
    FunctionsLock {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// A crates' lock file that is not one JSON object from crate name to a
    /// list of its versions, each with its declarations.
    CratesLock {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// Crates of the leaves of locked declarations read from an artifact of
    /// no package `cargo check` names, one line each: their version is not
    /// known.
    UnresolvedCrateArtifacts(Vec<CrateArtifact>),
}

/// Why a path of `[lock] functions` names no function whose body `niti` can
/// hash.
#[derive(Debug)]
pub enum FunctionProblem {
    Malformed {
        path: String,
        reason: String,
    },
    /// In no crate of the package whose `niti.toml` names it.
    NotOfPackage {
        path: String,
        file: PathBuf,
        package: String,
    },
    Unresolved(String),
    /// Found in the workspace more than once.
    Ambiguous {
        path: String,
        found: usize,
    },
}

impl fmt::Display for FunctionProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FunctionProblem::Malformed { path, reason } => write!(
                f,
                "`{path}` cannot be resolved: {reason}; a function is named as \
                 `crate::module::function`, `crate::module::Type::method` or \
                 `crate::module::<impl Trait for Type>::method`"
            ),
            FunctionProblem::NotOfPackage {
                path,
                file,
                package,
            } => write!(
                f,
                "`{path}` in {} is not a function of package `{package}`",
                file.display()
            ),
            FunctionProblem::Unresolved(path) => {
                write!(
                    f,
                    "`{path}` cannot be resolved to a function of the workspace"
                )
            }
            FunctionProblem::Ambiguous { path, found } => write!(
                f,
                "`{path}` resolves to {found} functions of the workspace, not one"
            ),
        }
    }
}

/// A path of `[lock] unlocked` that no target of the package whose
/// `niti.toml` names it declares.
#[derive(Debug)]
pub struct NotDeclared {
    pub path: String,
    pub file: PathBuf,
    pub package: String,
}

impl fmt::Display for NotDeclared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` in {} is not declared by package `{}`",
            self.path,
            self.file.display(),
            self.package
        )
    }
}

impl fmt::Display for NitiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NitiError::Toolchain(source) => write!(f, "{source}"),
            NitiError::CargoSpawn(source) => write!(f, "could not run cargo: {source}"),
            NitiError::Cargo { command, status } => write!(f, "`cargo {command}` failed: {status}"),
            NitiError::Metadata(source) => {
                write!(f, "could not read the output of `cargo metadata`: {source}")
            }
            NitiError::CargoOutput(source) => {
                write!(f, "could not read the output of `cargo check`: {source}")
            }
            NitiError::CargoMessage(source) => {
                write!(f, "could not read a message of `cargo check`: {source}")
            }
            NitiError::NoContractDependency => {
                write!(f, "no workspace member depends on nitinol-contract")
            }
            NitiError::Settings(source) => {
                write!(f, "could not write the settings of niti-driver: {source}")
            }
            NitiError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            NitiError::Shapes(source) => write!(f, "{source}"),
            NitiError::UnwritableDeclaration {
                kind,
                path,
                crate_name,
            } => write!(
                f,
                "{kind} {path:?} of crate {crate_name:?} cannot be written to a file: a crate \
                 name and each `.`-separated segment of a path must be non-empty and hold \
                 no `/`, `\\` or NUL, and a crate name must not be `.` or `..`"
            ),
            NitiError::Config { path, source } => write!(f, "{}: {source}", path.display()),
            NitiError::MisplacedKey { file } => write!(
                f,
                "`lock` in {} belongs in a package's niti.toml",
                file.display()
            ),
            NitiError::MisplacedWorkspace { file } => write!(
                f,
                "`workspace` in {} belongs in the workspace root's niti.toml",
                file.display()
            ),
            NitiError::Unlocked(problems) => {
                write!(f, "opted-out paths are not declarations of their package:")?;
                for problem in problems {
                    write!(f, "\n  {problem}")?;
                }
                Ok(())
            }
            NitiError::UnexpectedLockEntry(path) => write!(
                f,
                "unexpected entry in the lock directory: {}; it holds crates.json and a \
                 directory per crate, which holds functions.json and a directory per kind \
                 (event, snapshot, system_event) of <path>.json files",
                path.display()
            ),
            NitiError::LockFile { path, source } => {
                write!(f, "{}: not a lock file: {source}", path.display())
            }
            NitiError::LockFileMismatch { path, holds } => write!(
                f,
                "{}: holds the document of {holds}, which is not the declaration its \
                 directory and name state",
                path.display()
            ),
            NitiError::DuplicateLockFile {
                identity,
                first,
                second,
            } => write!(
                f,
                "{identity} is locked twice, in {} and in {}",
                first.display(),
                second.display()
            ),
            NitiError::NotLocked(path) => write!(f, "no lock file holds {path}"),
            NitiError::Functions(problems) => {
                write!(f, "declared functions cannot be hashed:")?;
                for problem in problems {
                    write!(f, "\n  {problem}")?;
                }
                Ok(())
            }
            NitiError::FunctionsLock { path, source } => write!(
                f,
                "{}: not an object from function path to hash: {source}",
                path.display()
            ),
            NitiError::CratesLock { path, source } => write!(
                f,
                "{}: not an object from crate name to a list of its versions, each with its \
                 declarations: {source}; `niti lock update` rewrites it",
                path.display()
            ),
            NitiError::UnresolvedCrateArtifacts(crates) => {
                write!(
                    f,
                    "the version of crates the locked declarations depend on is not known, as \
                     no package `cargo check` names has the artifact the compiler read each from:"
                )?;
                for crate_artifact in crates {
                    write!(
                        f,
                        "\n  `{}` at {}",
                        crate_artifact.name,
                        crate_artifact.artifact.display()
                    )?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for NitiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            NitiError::CargoSpawn(source)
            | NitiError::CargoOutput(source)
            | NitiError::Io { source, .. } => Some(source),
            NitiError::Metadata(source)
            | NitiError::CargoMessage(source)
            | NitiError::Settings(source)
            | NitiError::LockFile { source, .. }
            | NitiError::FunctionsLock { source, .. }
            | NitiError::CratesLock { source, .. } => Some(source),
            NitiError::Shapes(source) => Some(source),
            NitiError::Toolchain(source) => Some(source),
            NitiError::Config { source, .. } => Some(source),
            NitiError::NoContractDependency
            | NitiError::Cargo { .. }
            | NitiError::UnwritableDeclaration { .. }
            | NitiError::MisplacedKey { .. }
            | NitiError::MisplacedWorkspace { .. }
            | NitiError::Unlocked(_)
            | NitiError::UnexpectedLockEntry(_)
            | NitiError::LockFileMismatch { .. }
            | NitiError::DuplicateLockFile { .. }
            | NitiError::NotLocked(_)
            | NitiError::Functions(_)
            | NitiError::UnresolvedCrateArtifacts(_) => None,
        }
    }
}

impl NitiError {
    pub fn stdout(source: io::Error) -> NitiError {
        NitiError::Io {
            path: PathBuf::from("<stdout>"),
            source,
        }
    }
}

impl From<ToolchainError> for NitiError {
    fn from(source: ToolchainError) -> NitiError {
        NitiError::Toolchain(source)
    }
}

impl From<ShapesError> for NitiError {
    fn from(source: ShapesError) -> NitiError {
        NitiError::Shapes(source)
    }
}
