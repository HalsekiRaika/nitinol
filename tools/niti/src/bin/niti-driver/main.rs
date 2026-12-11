//! The compiler `niti` runs on each workspace member, as
//! `RUSTC_WORKSPACE_WRAPPER`: it compiles the crate as `rustc` would, and
//! after analysis writes the crate's own declarations to
//! `<NITI_SHAPES_DIR>/<crate>.json`, and the hashes of the functions of
//! `NITI_FUNCTIONS` it defines to a file of its compilation in
//! `NITI_FUNCTIONS_DIR`.
//!
//! A declaration or a function that cannot be read is reported as a compiler
//! error, which fails the `cargo check` `niti` runs.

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

mod attrs;
mod consts;
mod declarations;
mod functions;
mod paths;
mod walk;

use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use rustc_driver::{Callbacks, Compilation};
use rustc_interface::interface::Compiler;
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::LOCAL_CRATE;

use niti::{
    write_compilation_functions, write_crate_shapes, FunctionPath, FUNCTIONS_DIR_ENV,
    FUNCTIONS_ENV, FUNCTIONS_SEPARATOR, SHAPES_DIR_ENV, SYSROOT_ENV, WORKSPACE_CRATES_ENV,
    WORKSPACE_CRATES_SEPARATOR,
};

/// What `niti` hands every compilation through the environment.
struct Settings {
    shapes_dir: PathBuf,
    /// Crates whose types are expanded in a shape rather than named.
    workspace_crates: BTreeSet<String>,
    functions_dir: PathBuf,
    /// The functions to hash, of every crate of the workspace.
    functions: Vec<FunctionPath>,
}

struct ShapeDump {
    settings: Settings,
}

impl Callbacks for ShapeDump {
    fn after_analysis<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        // Each is reported on its own, so that neither hides the other.
        if let Err(message) = dump(tcx, &self.settings) {
            tcx.dcx().err(format!("niti: {message}"));
        }
        if let Err(message) = hash_functions(tcx, &self.settings) {
            tcx.dcx().err(format!("niti: {message}"));
        }
        // The crate's metadata is still emitted, as the crates depending on
        // it are checked against it.
        Compilation::Continue
    }
}

fn dump(tcx: TyCtxt<'_>, settings: &Settings) -> Result<(), String> {
    let declarations = declarations::collect(tcx, &settings.workspace_crates)?;
    if declarations.is_empty() {
        // A crate of no declarations writes nothing, so that a binary sharing
        // its library's crate name does not hide the library's file.
        return Ok(());
    }
    let crate_name = tcx.crate_name(LOCAL_CRATE);
    write_crate_shapes(&settings.shapes_dir, crate_name.as_str(), &declarations)
        .map_err(|error| error.to_string())
}

fn hash_functions(tcx: TyCtxt<'_>, settings: &Settings) -> Result<(), String> {
    let hashes = functions::collect(tcx, &settings.functions)?;
    if hashes.is_empty() {
        return Ok(());
    }
    write_compilation_functions(
        &settings.functions_dir,
        tcx.crate_name(LOCAL_CRATE).as_str(),
        tcx.stable_crate_id(LOCAL_CRATE).as_u64(),
        &hashes,
    )
    .map_err(|error| error.to_string())
}

fn required_env(name: &str) -> Result<String, String> {
    env::var(name).map_err(|error| format!("{name}: {error}; niti-driver is run by niti"))
}

fn main() -> ExitCode {
    let (settings, sysroot) = match read_settings() {
        Ok(read) => read,
        Err(message) => {
            eprintln!("niti-driver: {message}");
            return ExitCode::FAILURE;
        }
    };

    // Cargo runs a workspace wrapper as `<wrapper> <rustc> <args…>`; the
    // compiler's own argument list starts with the program name, here `<rustc>`.
    let mut args: Vec<String> = env::args().skip(1).collect();
    if !args
        .iter()
        .any(|arg| arg == "--sysroot" || arg.starts_with("--sysroot="))
    {
        args.push("--sysroot".to_owned());
        args.push(sysroot);
    }

    let mut callbacks = ShapeDump { settings };
    rustc_driver::catch_with_exit_code(|| rustc_driver::compiler_entrypoint(&args, &mut callbacks))
}

fn read_settings() -> Result<(Settings, String), String> {
    let shapes_dir = PathBuf::from(required_env(SHAPES_DIR_ENV)?);
    let workspace_crates = required_env(WORKSPACE_CRATES_ENV)?
        .split(WORKSPACE_CRATES_SEPARATOR)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let functions_dir = PathBuf::from(required_env(FUNCTIONS_DIR_ENV)?);
    let functions = required_env(FUNCTIONS_ENV)?
        .split(FUNCTIONS_SEPARATOR)
        .filter(|path| !path.is_empty())
        .map(|path| {
            FunctionPath::parse(path)
                .map_err(|reason| format!("{FUNCTIONS_ENV}: {path:?}: {reason}"))
        })
        .collect::<Result<_, _>>()?;
    let sysroot = required_env(SYSROOT_ENV)?;
    Ok((
        Settings {
            shapes_dir,
            workspace_crates,
            functions_dir,
            functions,
        },
        sysroot,
    ))
}
