//! `niti shape dump [--manifest-path <Cargo.toml>] [--out <dir>]`
//!
//! Checks the workspace with `niti-driver` in place of the compiler and writes
//! the shape document of every `Event`, `Snapshot` and `SystemEvent`
//! declaration of its members: one `<kind>.<path>.shape` file each under
//! `--out`, or all of them one after another on stdout.
//!
//! Exit code 0 is success and 2 a failure of the environment or of `cargo`.

mod cargo;
mod error;

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use niti::{read_shapes, ShapeFile};

use crate::cargo::DriverRun;
use crate::error::NitiError;

struct DumpArgs {
    manifest_path: Option<PathBuf>,
    out: Option<PathBuf>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("niti: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), NitiError> {
    let args = parse_args(std::env::args_os().skip(1))?;
    let sysroot = cargo::sysroot()?;
    let driver = driver_path()?;
    let manifest_path = args.manifest_path.as_deref();

    let workspace = cargo::workspace(manifest_path)?;
    let target_dir = workspace.root.join("target").join("niti");
    let shapes_dir = target_dir.join("shapes");
    // Cleaning first lets `cargo` create the target directory: it refuses to
    // clean one it did not create.
    cargo::clean_members(&workspace, &target_dir, manifest_path)?;
    reset_dir(&shapes_dir)?;
    cargo::check(
        &workspace,
        &DriverRun {
            driver: &driver,
            sysroot: &sysroot,
            shapes_dir: &shapes_dir,
            target_dir: &target_dir,
            manifest_path,
        },
    )?;

    let files = read_shapes(&shapes_dir)?;
    match &args.out {
        Some(out) => write_files(out, &files),
        None => write_stdout(&files),
    }
}

fn parse_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<DumpArgs, NitiError> {
    let command: Vec<_> = args.by_ref().take(2).collect();
    if command != ["shape", "dump"] {
        return Err(NitiError::Usage("unknown command".to_owned()));
    }
    let mut dump = DumpArgs {
        manifest_path: None,
        out: None,
    };
    while let Some(flag) = args.next() {
        let slot = match flag.to_str() {
            Some("--manifest-path") => &mut dump.manifest_path,
            Some("--out") => &mut dump.out,
            _ => {
                return Err(NitiError::Usage(format!(
                    "unexpected argument {}",
                    flag.to_string_lossy()
                )))
            }
        };
        let value = args
            .next()
            .ok_or_else(|| NitiError::Usage(format!("{} needs a value", flag.to_string_lossy())))?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(NitiError::Usage(format!(
                "{} is given twice",
                flag.to_string_lossy()
            )));
        }
    }
    Ok(dump)
}

/// `niti-driver`, which is built next to `niti`.
fn driver_path() -> Result<PathBuf, NitiError> {
    let niti = std::env::current_exe().map_err(|source| NitiError::Io {
        path: PathBuf::from("niti"),
        source,
    })?;
    let driver = niti.with_file_name("niti-driver");
    if driver.is_file() {
        Ok(driver)
    } else {
        Err(NitiError::DriverMissing(driver))
    }
}

/// Empties `dir`, so that a crate that no longer declares anything leaves no
/// document of an earlier run behind.
fn reset_dir(dir: &Path) -> Result<(), NitiError> {
    let io_error = |source| NitiError::Io {
        path: dir.to_path_buf(),
        source,
    };
    match fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(error)),
    }
    fs::create_dir_all(dir).map_err(io_error)
}

fn write_files(out: &Path, files: &[ShapeFile]) -> Result<(), NitiError> {
    fs::create_dir_all(out).map_err(|source| NitiError::Io {
        path: out.to_path_buf(),
        source,
    })?;
    for file in files {
        let name = file.file_name();
        if name.contains(['/', '\\', '\0']) {
            return Err(NitiError::UnsafeFileName(name));
        }
        let path = out.join(&name);
        fs::write(&path, &file.document).map_err(|source| NitiError::Io { path, source })?;
    }
    Ok(())
}

fn write_stdout(files: &[ShapeFile]) -> Result<(), NitiError> {
    let mut stdout = io::stdout().lock();
    for file in files {
        stdout
            .write_all(file.document.as_bytes())
            .map_err(stdout_error)?;
    }
    stdout.flush().map_err(stdout_error)
}

fn stdout_error(source: io::Error) -> NitiError {
    NitiError::Io {
        path: PathBuf::from("<stdout>"),
        source,
    }
}
