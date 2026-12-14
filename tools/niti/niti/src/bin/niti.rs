//! `niti <command>`.

use std::process::ExitCode;

use clap::Parser;
use niti::Cli;

fn main() -> ExitCode {
    niti::run(Cli::parse())
}
