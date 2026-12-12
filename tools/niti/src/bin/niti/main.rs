//! `niti shape dump [--manifest-path <Cargo.toml>] [--out <dir>]`
//!
//! Checks the workspace with `niti-driver` in place of the compiler and writes
//! the document of every `Event`, `Snapshot` and `SystemEvent` declaration of
//! its members: one `<crate>/<kind>/<path>.json` file each under `--out`, or
//! all of them one after another on stdout.
//!
//! `niti shape show <path> [--manifest-path <Cargo.toml>]`
//!
//! Prints the locked document of the declaration at `<path>`, its shape as a
//! text tree.
//!
//! `niti lock update [--manifest-path <Cargo.toml>]`
//! `niti lock check [--manifest-path <Cargo.toml>]`
//!
//! Dump the declarations as `shape dump` does, and write them to, or compare
//! them with, the lock directory `.nitinol/lock/` under the workspace root,
//! which holds a directory per crate laid out as `shape dump --out` lays it
//! out. The `niti.toml` next to the `Cargo.toml` of a package names the
//! declarations of the package left out of the lock, and the functions of
//! the package whose bodies are hashed into the `functions.json` of the
//! crate's directory. The version of each crate from outside the workspace
//! that the locked declarations' shapes have a leaf of is locked in
//! `crates.json`; a change of one is a warning unless the
//! `[workspace.lock.crates]` of the workspace root's `niti.toml` says
//! otherwise.
//!
//! Exit code 0 is success, 1 a check that found a mismatch or a change of a
//! crate set to `error`, and 2 a failure of the environment, of `cargo` or of
//! a file `niti` reads.

mod args;
mod cargo;
mod config;
mod crates;
mod diff;
mod documents;
mod error;
mod functions;
mod layout;
mod lock;
mod workspace;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use niti::{read_functions, read_shapes, Declaration, FunctionHash, FunctionPath};

use crate::args::{Cli, Command, LockCommand, ShapeCommand};
use crate::cargo::DriverRun;
use crate::config::CratePolicies;
use crate::crates::Crates;
use crate::error::NitiError;
use crate::workspace::Workspace;

/// The directory, under the workspace root, that holds what `niti` keeps in
/// the repository.
const NITINOL_DIR: &str = ".nitinol";
const LOCK_DIR: &str = "lock";

/// How a command that ran to its end came out.
enum Outcome {
    Clean,
    Mismatch,
}

/// What both lock commands work on.
struct LockRun {
    lock_dir: PathBuf,
    unlocked: BTreeSet<String>,
    declarations: Vec<Declaration>,
    /// The hash of each declared function, by crate and path.
    function_hashes: BTreeMap<String, BTreeMap<String, String>>,
    /// The crates from outside the workspace the locked declarations depend
    /// on.
    crates: Crates,
    crate_policies: CratePolicies,
}

/// What `niti-driver` wrote of the workspace members.
struct Dump {
    declarations: Vec<Declaration>,
    function_hashes: Vec<FunctionHash>,
}

/// The pinned toolchain and the compiler `niti` runs on the members.
struct Toolchain {
    sysroot: PathBuf,
    driver: PathBuf,
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(Outcome::Clean) => ExitCode::SUCCESS,
        Ok(Outcome::Mismatch) => ExitCode::from(1),
        Err(error) => {
            eprintln!("niti: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(command: Command) -> Result<Outcome, NitiError> {
    match command {
        Command::Shape(ShapeCommand::Dump { manifest_path, out }) => {
            let toolchain = toolchain()?;
            let manifest_path = manifest_path.as_deref();
            let workspace = cargo::workspace(manifest_path)?;
            let declarations = dump(&toolchain, &workspace, manifest_path, &[])?.declarations;
            match &out {
                Some(out) => documents::write_files(out, &declarations)?,
                None => documents::write_stdout(&declarations)?,
            }
            Ok(Outcome::Clean)
        }
        Command::Shape(ShapeCommand::Show {
            path,
            manifest_path,
        }) => {
            let workspace = cargo::workspace(manifest_path.as_deref())?;
            lock::show(&lock_dir(&workspace.root), &path)?;
            Ok(Outcome::Clean)
        }
        Command::Lock(LockCommand::Update { manifest_path }) => {
            let run = lock_run(manifest_path.as_deref())?;
            lock::update(&run.lock_dir, &run.declarations, &run.unlocked)?;
            functions::update(&run.lock_dir, &run.function_hashes)?;
            crates::update(&run.lock_dir, &run.crates)?;
            Ok(Outcome::Clean)
        }
        Command::Lock(LockCommand::Check { manifest_path }) => {
            let run = lock_run(manifest_path.as_deref())?;
            let mismatches = lock::check(&run.lock_dir, &run.declarations, &run.unlocked)?
                + functions::check(&run.lock_dir, &run.function_hashes)?
                + crates::check(&run.lock_dir, &run.crates, &run.crate_policies)?;
            Ok(if mismatches == 0 {
                Outcome::Clean
            } else {
                Outcome::Mismatch
            })
        }
    }
}

/// The lock directory, the declarations of the workspace, the opted-out
/// paths, the hashes of the declared functions and the crates the locked
/// declarations depend on. The `niti.toml` of the workspace and of each
/// package are read first: a malformed one, or a declared function that is
/// not in a crate of its package, fails before the workspace is checked.
/// Nothing is written or compared unless every opted-out path is a
/// declaration of its package and every declared function was found exactly
/// once.
fn lock_run(manifest_path: Option<&Path>) -> Result<LockRun, NitiError> {
    let toolchain = toolchain()?;
    let workspace = cargo::workspace(manifest_path)?;
    let configs = config::read(&workspace)?;
    let declared = functions::declared(&configs.packages)?;
    let dump = dump(&toolchain, &workspace, manifest_path, &declared)?;
    let unlocked = config::unlocked(&configs.packages, &dump.declarations)?;
    let function_hashes = functions::hashes(&declared, dump.function_hashes)?;
    let crates = crates::current(&dump.declarations, &unlocked, &workspace);
    Ok(LockRun {
        lock_dir: lock_dir(&workspace.root),
        unlocked,
        declarations: dump.declarations,
        function_hashes,
        crates,
        crate_policies: configs.crate_policies,
    })
}

/// Fails first when the toolchain is missing, before `cargo` is run on it.
fn toolchain() -> Result<Toolchain, NitiError> {
    Ok(Toolchain {
        sysroot: cargo::sysroot()?,
        driver: driver_path()?,
    })
}

/// Every declaration of the workspace members, ordered by kind and path, and a
/// hash of each function of `functions` for every time a member defines it.
fn dump(
    toolchain: &Toolchain,
    workspace: &Workspace,
    manifest_path: Option<&Path>,
    functions: &[FunctionPath],
) -> Result<Dump, NitiError> {
    let target_dir = workspace.root.join("target").join("niti");
    let shapes_dir = target_dir.join("shapes");
    let functions_dir = target_dir.join("functions");
    // Cleaning first lets `cargo` create the target directory: it refuses to
    // clean one it did not create.
    cargo::clean_members(workspace, &target_dir, manifest_path)?;
    reset_dir(&shapes_dir)?;
    reset_dir(&functions_dir)?;
    cargo::check(
        workspace,
        &DriverRun {
            driver: &toolchain.driver,
            sysroot: &toolchain.sysroot,
            shapes_dir: &shapes_dir,
            functions_dir: &functions_dir,
            functions,
            target_dir: &target_dir,
            manifest_path,
        },
    )?;
    Ok(Dump {
        declarations: read_shapes(&shapes_dir)?,
        function_hashes: read_functions(&functions_dir)?,
    })
}

fn lock_dir(workspace_root: &Path) -> PathBuf {
    workspace_root.join(NITINOL_DIR).join(LOCK_DIR)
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
/// document or hash of an earlier run behind.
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
