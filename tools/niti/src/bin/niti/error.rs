//! Every way a `niti` command can fail. Each one ends the run with exit code
//! 2: the environment, `cargo` or a file `niti` reads failed, as opposed to a
//! check that found a mismatch.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

use niti::{ShapesError, TOOLCHAIN};

#[derive(Debug)]
pub enum NitiError {
    /// `rustc +<toolchain>` could not be run, so the toolchain is taken to be
    /// missing.
    Toolchain {
        detail: String,
    },
    CargoSpawn(io::Error),
    /// A `cargo` command exited unsuccessfully; it has written its own
    /// diagnostics to stderr already.
    Cargo {
        command: &'static str,
        status: ExitStatus,
    },
    Metadata(serde_json::Error),
    DriverMissing(PathBuf),
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Shapes(ShapesError),
    /// A declaration whose file name would not stay inside the directory it
    /// is written to.
    UnsafeFileName(String),
    /// `niti.toml` is not TOML, or does not state what `niti` reads from it
    /// in the form it is read.
    Config {
        path: PathBuf,
        source: toml::de::Error,
    },
    /// A `.json` file in the lock directory whose name is not
    /// `<kind>.<path>.json`.
    LockFileName(PathBuf),
    /// A lock file that is not a declaration's document.
    LockFile {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// A lock file holding the document of a declaration other than the one
    /// its name states.
    LockFileMismatch {
        path: PathBuf,
        holds: String,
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
}

/// Why a path of `[lock] functions` names no function whose body `niti` can
/// hash.
#[derive(Debug)]
pub enum FunctionProblem {
    Malformed {
        path: String,
        reason: String,
    },
    OutsideWorkspace(String),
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
            FunctionProblem::OutsideWorkspace(path) => write!(
                f,
                "`{path}` is outside the workspace; its body cannot be read"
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

impl fmt::Display for NitiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NitiError::Toolchain { detail } => write!(
                f,
                "the {TOOLCHAIN} toolchain could not be run: {detail}\n\
                 install it with:\n    \
                 rustup toolchain install {TOOLCHAIN} --component rustc-dev llvm-tools"
            ),
            NitiError::CargoSpawn(source) => write!(f, "could not run cargo: {source}"),
            NitiError::Cargo { command, status } => write!(f, "`cargo {command}` failed: {status}"),
            NitiError::Metadata(source) => {
                write!(f, "could not read the output of `cargo metadata`: {source}")
            }
            NitiError::DriverMissing(path) => write!(
                f,
                "niti-driver is not next to niti at {}; build both binaries of the niti package",
                path.display()
            ),
            NitiError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            NitiError::Shapes(source) => write!(f, "{source}"),
            NitiError::UnsafeFileName(name) => {
                write!(
                    f,
                    "a declaration cannot be written to a file named {name:?}"
                )
            }
            NitiError::Config { path, source } => write!(f, "{}: {source}", path.display()),
            NitiError::LockFileName(path) => write!(
                f,
                "{}: a lock file is named <kind>.<path>.json, with kind one of event, \
                 snapshot and system_event",
                path.display()
            ),
            NitiError::LockFile { path, source } => {
                write!(f, "{}: not a lock file: {source}", path.display())
            }
            NitiError::LockFileMismatch { path, holds } => write!(
                f,
                "{}: holds the document of {holds}, which is not the declaration its name states",
                path.display()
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
        }
    }
}

impl std::error::Error for NitiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            NitiError::CargoSpawn(source) | NitiError::Io { source, .. } => Some(source),
            NitiError::Metadata(source)
            | NitiError::LockFile { source, .. }
            | NitiError::FunctionsLock { source, .. } => Some(source),
            NitiError::Shapes(source) => Some(source),
            NitiError::Config { source, .. } => Some(source),
            NitiError::Toolchain { .. }
            | NitiError::Cargo { .. }
            | NitiError::DriverMissing(_)
            | NitiError::UnsafeFileName(_)
            | NitiError::LockFileName(_)
            | NitiError::LockFileMismatch { .. }
            | NitiError::NotLocked(_)
            | NitiError::Functions(_) => None,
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

impl From<ShapesError> for NitiError {
    fn from(source: ShapesError) -> NitiError {
        NitiError::Shapes(source)
    }
}
