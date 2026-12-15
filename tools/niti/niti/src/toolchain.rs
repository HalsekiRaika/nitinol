//! The toolchain niti runs `cargo` and the compiler of, and the `niti-driver`
//! it runs as that compiler. niti-driver links the compiler libraries of the
//! toolchain it was built with and loads no other's; its `-V` names that
//! compiler, which must be the one of the toolchain niti runs on, and the
//! version of niti it is of, which must be this one.

mod command;
mod driver;
mod selection;

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;

pub use selection::Selection;

/// The version of niti, the only one whose driver niti runs.
const NITI_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The prefix `rustc --version` prints before the compiler's version.
const RUSTC_VERSION_PREFIX: &str = "rustc ";

/// A compiler, by the rustup toolchain it is of and its version as
/// `rustc --version` names it without `rustc `, such as
/// `1.101.0-nightly (92b5b8c87 2026-10-29)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiler {
    /// None for a compiler rustup did not choose.
    toolchain: Option<String>,
    version: String,
}

impl Compiler {
    /// The toolchain's name, or the compiler's version when it has none.
    fn name(&self) -> &str {
        self.toolchain.as_deref().unwrap_or(&self.version)
    }
}

impl fmt::Display for Compiler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.toolchain {
            Some(toolchain) => write!(f, "{toolchain} (rustc {})", self.version),
            None => write!(f, "rustc {}", self.version),
        }
    }
}

/// Why niti cannot run its driver on the toolchain it runs on.
#[derive(Debug)]
pub enum ToolchainError {
    /// Where niti looks for the driver beside it is unknown.
    CurrentExe(io::Error),
    /// No driver at `path`. `toolchain` is the one niti runs on.
    DriverMissing {
        path: PathBuf,
        toolchain: Option<String>,
    },
    /// The driver's `-V` could not be run, failed or could not be read, as
    /// when the loader cannot find the compiler libraries it links.
    /// `toolchain` is the one niti runs on.
    DriverFailed {
        path: PathBuf,
        detail: String,
        toolchain: Option<String>,
    },
    /// The driver is of version `version` of niti, not of this one.
    /// `toolchain` is the one it was built with.
    DriverVersion {
        path: PathBuf,
        version: String,
        toolchain: Option<String>,
    },
    /// Its compiler could not be run, so the toolchain is taken to be
    /// missing. `toolchain` names the one the driver was built with, the one
    /// niti runs on.
    Missing { toolchain: String, detail: String },
    /// Its compiler is not the one the driver links.
    Mismatch {
        driver: Box<Compiler>,
        current: Box<Compiler>,
    },
}

impl fmt::Display for ToolchainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToolchainError::CurrentExe(source) => write!(
                f,
                "could not find where niti is, to find niti-driver beside it: {source}"
            ),
            ToolchainError::DriverMissing { path, toolchain } => write!(
                f,
                "there is no niti-driver at {}\ninstall it with:\n    {}",
                path.display(),
                install(toolchain.as_deref(), "niti-driver")
            ),
            ToolchainError::DriverFailed {
                path,
                detail,
                toolchain,
            } => write!(
                f,
                "`{} -V` {detail}\ninstall niti-driver again with the toolchain niti runs \
                 on:\n    {}",
                path.display(),
                install(toolchain.as_deref(), "niti-driver")
            ),
            ToolchainError::DriverVersion {
                path,
                version,
                toolchain,
            } => write!(
                f,
                "niti-driver at {} is of niti {version}, not of niti {}\ninstall both \
                 again with:\n    {}",
                path.display(),
                NITI_VERSION,
                install(toolchain.as_deref(), "niti niti-driver")
            ),
            ToolchainError::Missing { toolchain, detail } => write!(
                f,
                "the {toolchain} toolchain could not be run: {detail}\n\
                 install it with:\n    \
                 rustup toolchain install {toolchain} --component rustc-dev llvm-tools"
            ),
            ToolchainError::Mismatch { driver, current } => {
                write!(
                    f,
                    "niti-driver links {driver} but niti runs on {current}; niti-driver loads \
                     only the compiler it was built with"
                )?;
                if let Some(toolchain) = &driver.toolchain {
                    write!(
                        f,
                        "\nrun niti on the toolchain niti-driver was built with:\n    \
                         cargo +{toolchain} niti …"
                    )?;
                }
                write!(
                    f,
                    "\nor install niti again with the toolchain it runs on:\n    {}",
                    install(current.toolchain.as_deref(), "niti niti-driver")
                )
            }
        }
    }
}

impl std::error::Error for ToolchainError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ToolchainError::CurrentExe(source) => Some(source),
            ToolchainError::DriverMissing { .. }
            | ToolchainError::DriverFailed { .. }
            | ToolchainError::DriverVersion { .. }
            | ToolchainError::Missing { .. }
            | ToolchainError::Mismatch { .. } => None,
        }
    }
}

/// `cargo [+<toolchain>] install <packages>`.
fn install(toolchain: Option<&str>, packages: &str) -> String {
    match toolchain {
        Some(toolchain) => format!("cargo +{toolchain} install {packages}"),
        None => format!("cargo install {packages}"),
    }
}

/// The driver niti runs on the selected toolchain. It fails before `cargo`
/// runs the driver unless the driver is of this version of niti and links
/// the compiler of that toolchain.
pub fn check(selection: &Selection) -> Result<PathBuf, ToolchainError> {
    let selected = || selection.toolchain().map(str::to_owned);
    let path = driver::locate().map_err(ToolchainError::CurrentExe)?;
    if !path.is_file() {
        return Err(ToolchainError::DriverMissing {
            path,
            toolchain: selected(),
        });
    }
    let version = driver::version(&path).map_err(|detail| ToolchainError::DriverFailed {
        path: path.clone(),
        detail,
        toolchain: selected(),
    })?;
    driver::check_version(&path, &version)?;
    let current = current_compiler(selection).map_err(|detail| ToolchainError::Missing {
        toolchain: version.compiler.name().to_owned(),
        detail,
    })?;
    driver::check_compiler(&version, &current)?;
    Ok(path)
}

/// The compiler of the selected toolchain, which cannot be run when the
/// toolchain is not installed.
fn current_compiler(selection: &Selection) -> Result<Compiler, String> {
    let output = selection
        .rustc()
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|source| format!("could not run rustc: {source}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| "rustc --version printed what is not UTF-8".to_owned())?;
    let version = stdout
        .trim()
        .strip_prefix(RUSTC_VERSION_PREFIX)
        .ok_or_else(|| format!("rustc --version printed {stdout:?}, which names no rustc"))?;
    Ok(Compiler {
        toolchain: selection.toolchain().map(str::to_owned),
        version: version.to_owned(),
    })
}
