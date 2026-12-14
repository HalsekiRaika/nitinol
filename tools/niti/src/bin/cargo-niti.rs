//! `cargo niti <command>`, which cargo runs as `cargo-niti niti <command>`.

use std::process::ExitCode;

use clap::Parser;
use niti::cli::{self, Cli};

#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo")]
enum CargoCli {
    Niti(Cli),
}

fn main() -> ExitCode {
    let CargoCli::Niti(cli) = CargoCli::parse();
    cli::run(cli)
}
