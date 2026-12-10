//! Every way `niti shape dump` can fail. Each one ends the run with exit code
//! 2: the environment or `cargo` failed, as opposed to a check that found a
//! mismatch.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

use niti::{ShapesError, TOOLCHAIN};

#[derive(Debug)]
pub enum NitiError {
    Usage(String),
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
    /// A declaration whose file name would not stay inside `--out`.
    UnsafeFileName(String),
}

const USAGE: &str = "usage: niti shape dump [--manifest-path <Cargo.toml>] [--out <dir>]";

impl fmt::Display for NitiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NitiError::Usage(message) => write!(f, "{message}\n{USAGE}"),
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
        }
    }
}

impl std::error::Error for NitiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            NitiError::CargoSpawn(source) | NitiError::Io { source, .. } => Some(source),
            NitiError::Metadata(source) => Some(source),
            NitiError::Shapes(source) => Some(source),
            NitiError::Usage(_)
            | NitiError::Toolchain { .. }
            | NitiError::Cargo { .. }
            | NitiError::DriverMissing(_)
            | NitiError::UnsafeFileName(_) => None,
        }
    }
}

impl From<ShapesError> for NitiError {
    fn from(source: ShapesError) -> NitiError {
        NitiError::Shapes(source)
    }
}
