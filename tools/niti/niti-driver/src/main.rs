//! The compiler `niti` runs on each workspace member, as
//! `RUSTC_WORKSPACE_WRAPPER`: it compiles the crate as `rustc` would, and
//! after analysis writes the crate's own declarations to
//! `<shapes_dir>/<crate>.json`, the crates outside the workspace each of them
//! has a leaf of, with the artifact the compiler read each from, to
//! `<crates_dir>/<crate>.json`, and the hashes of the `functions` it defines
//! to a file of its compilation in `functions_dir`, as the settings `niti`
//! hands it in `NITI_SETTINGS` state.
//!
//! A declaration or a function that cannot be read is reported as a compiler
//! error, which fails the `cargo check` `niti` runs.
//!
//! `niti-driver -V` prints `niti-driver <version> <toolchain> <compiler>`:
//! the version of niti it is of, the rustup toolchain it was built with (`-`
//! for none) and the compiler it links, by which `niti` tells whether it can
//! run the driver.
//!
//! An internal crate of niti, not meant to be used directly.

#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_ast;
extern crate rustc_ast_pretty;
extern crate rustc_attr_ir;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;

mod artifacts;
mod attrs;
mod consts;
mod declarations;
mod functions;
mod paths;
mod walk;

use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use rustc_driver::{Callbacks, Compilation};
use rustc_interface::interface::Compiler;
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::LOCAL_CRATE;

use niti_internal::env::{NITI_SETTINGS, RUSTUP_HOME, RUSTUP_TOOLCHAIN};
use niti_internal::protocol::Settings;
use niti_internal::{
    write_compilation_functions, write_crate_artifacts, write_crate_shapes, FunctionPath,
    LeafCrates,
};

/// What `niti` hands every compilation, as the driver uses it.
struct ShapeDump {
    shapes_dir: PathBuf,
    /// Crates whose types are expanded in a shape rather than named.
    workspace_crates: BTreeSet<String>,
    functions_dir: PathBuf,
    crates_dir: PathBuf,
    /// The functions to hash, of every crate of the workspace.
    functions: Vec<FunctionPath>,
}

impl ShapeDump {
    fn new(settings: Settings) -> ShapeDump {
        ShapeDump {
            shapes_dir: settings.shapes_dir,
            workspace_crates: settings.workspace_crates.into_iter().collect(),
            functions_dir: settings.functions_dir,
            crates_dir: settings.crates_dir,
            functions: settings.functions,
        }
    }
}

impl Callbacks for ShapeDump {
    fn after_analysis<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        // Each is reported on its own, so that neither hides the other.
        if let Err(message) = dump(tcx, self) {
            tcx.dcx().err(format!("niti: {message}"));
        }
        if let Err(message) = hash_functions(tcx, self) {
            tcx.dcx().err(format!("niti: {message}"));
        }
        // The crate's metadata is still emitted, as the crates depending on
        // it are checked against it.
        Compilation::Continue
    }
}

fn dump(tcx: TyCtxt<'_>, run: &ShapeDump) -> Result<(), String> {
    let collected = declarations::collect(tcx, &run.workspace_crates)?;
    if collected.is_empty() {
        // A crate of no declarations writes nothing, so that a binary sharing
        // its library's crate name does not hide the library's files.
        return Ok(());
    }
    let mut declarations = Vec::with_capacity(collected.len());
    let mut leaf_crates = LeafCrates::new();
    for (declaration, crates) in collected {
        leaf_crates
            .entry(declaration.path().to_owned())
            .or_default()
            .extend(artifacts::of_crates(tcx, &crates)?);
        declarations.push(declaration);
    }
    let crate_name = tcx.crate_name(LOCAL_CRATE);
    write_crate_shapes(&run.shapes_dir, crate_name.as_str(), &declarations)
        .map_err(|error| error.to_string())?;
    write_crate_artifacts(&run.crates_dir, crate_name.as_str(), &leaf_crates)
        .map_err(|error| error.to_string())
}

fn hash_functions(tcx: TyCtxt<'_>, run: &ShapeDump) -> Result<(), String> {
    let hashes = functions::collect(tcx, &run.functions)?;
    if hashes.is_empty() {
        return Ok(());
    }
    write_compilation_functions(
        &run.functions_dir,
        tcx.crate_name(LOCAL_CRATE).as_str(),
        tcx.stable_crate_id(LOCAL_CRATE).as_u64(),
        &hashes,
    )
    .map_err(|error| error.to_string())
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("-V") {
        println!(
            "niti-driver {} {} {}",
            env!("CARGO_PKG_VERSION"),
            option_env!("RUSTUP_TOOLCHAIN").unwrap_or("-"),
            rustc_interface::util::rustc_version_str().unwrap_or("unknown")
        );
        return ExitCode::SUCCESS;
    }

    // Cargo runs a workspace wrapper as `<wrapper> <rustc> <args…>`; the
    // compiler's own argument list starts with the program name, here `<rustc>`.
    let mut args: Vec<String> = env::args().skip(1).collect();
    let mut callbacks = match prepare(&mut args) {
        Ok(callbacks) => callbacks,
        Err(message) => {
            eprintln!("niti-driver: {message}");
            return ExitCode::FAILURE;
        }
    };

    rustc_driver::catch_with_exit_code(|| rustc_driver::compiler_entrypoint(&args, &mut callbacks))
}

/// The callbacks of the settings `niti` hands over, with `--sysroot` added
/// to `args` when cargo gave none.
fn prepare(args: &mut Vec<String>) -> Result<ShapeDump, String> {
    let settings = read_settings()?;
    if !args
        .iter()
        .any(|arg| arg == "--sysroot" || arg.starts_with("--sysroot="))
    {
        let sysroot = sysroot(args.first())?;
        args.push("--sysroot".to_owned());
        args.push(sysroot);
    }
    Ok(ShapeDump::new(settings))
}

fn read_settings() -> Result<Settings, String> {
    let json = env::var(NITI_SETTINGS)
        .map_err(|error| format!("{NITI_SETTINGS}: {error}; niti-driver is run by niti"))?;
    Settings::from_json(&json).map_err(|error| format!("{NITI_SETTINGS}: {error}"))
}

/// The sysroot of the toolchain the compiler is of: the rustup toolchain
/// `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN` name, which rustup sets for the
/// `cargo` it runs, else what `rustc`, which cargo runs the driver with,
/// says of itself.
fn sysroot(rustc: Option<&String>) -> Result<String, String> {
    let sysroot = match (env::var_os(RUSTUP_HOME), env::var_os(RUSTUP_TOOLCHAIN)) {
        (Some(home), Some(toolchain)) => PathBuf::from(home).join("toolchains").join(toolchain),
        _ => {
            let rustc = rustc.ok_or("cargo runs niti-driver with the compiler to run")?;
            let output = Command::new(rustc)
                .args(["--print", "sysroot"])
                .stdin(Stdio::null())
                .output()
                .map_err(|error| format!("could not run {rustc}: {error}"))?;
            if !output.status.success() {
                return Err(format!(
                    "`{rustc} --print sysroot` failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            let stdout = String::from_utf8(output.stdout)
                .map_err(|_| format!("`{rustc} --print sysroot` printed what is not UTF-8"))?;
            PathBuf::from(stdout.trim())
        }
    };
    sysroot
        .into_os_string()
        .into_string()
        .map_err(|sysroot| format!("the sysroot {sysroot:?} is not UTF-8"))
}
