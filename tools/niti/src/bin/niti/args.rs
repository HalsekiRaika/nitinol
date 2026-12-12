//! The command line of `niti`.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Work on the shapes of the declarations.
    #[command(subcommand)]
    Shape(ShapeCommand),
    /// Work on the lock directory `.nitinol/lock/`.
    #[command(subcommand)]
    Lock(LockCommand),
}

#[derive(Subcommand)]
pub enum ShapeCommand {
    /// Write the document of every declaration of the workspace members.
    Dump {
        /// The `Cargo.toml` of the workspace.
        #[arg(long, value_name = "Cargo.toml")]
        manifest_path: Option<PathBuf>,
        /// Write one file per declaration under this directory instead of
        /// all of them on stdout.
        #[arg(long, value_name = "dir")]
        out: Option<PathBuf>,
    },
    /// Print the locked document of a declaration as a text tree.
    Show {
        /// The path of the declaration.
        #[arg(value_name = "path")]
        path: String,
        /// The `Cargo.toml` of the workspace.
        #[arg(long, value_name = "Cargo.toml")]
        manifest_path: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum LockCommand {
    /// Write the documents of the declarations, the hashes of the declared
    /// functions, and the versions of the crates the declarations depend on,
    /// to the lock directory.
    Update {
        /// The `Cargo.toml` of the workspace.
        #[arg(long, value_name = "Cargo.toml")]
        manifest_path: Option<PathBuf>,
    },
    /// Compare the documents of the declarations, the hashes of the declared
    /// functions, and the versions of the crates the declarations depend on,
    /// with the lock directory.
    Check {
        /// The `Cargo.toml` of the workspace.
        #[arg(long, value_name = "Cargo.toml")]
        manifest_path: Option<PathBuf>,
    },
}
