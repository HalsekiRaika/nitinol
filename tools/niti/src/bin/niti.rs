//! `niti <command>`.

use std::process::ExitCode;

use clap::Parser;
use niti::cli::{self, Cli};

fn main() -> ExitCode {
    cli::run(Cli::parse())
}
