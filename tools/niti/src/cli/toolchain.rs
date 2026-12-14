//! The toolchain niti runs `cargo` and the compiler of. niti-driver links the
//! compiler libraries of the toolchain niti was built with and loads no
//! other's, so the one niti runs on must be that compiler.

use std::env;
use std::fmt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::cli::rustc_version::RustcVersion;

/// The rustup toolchain niti was built with, empty when rustup did not choose
/// the compiler.
const BUILT_TOOLCHAIN: &str = env!("NITI_BUILT_TOOLCHAIN");

/// The value of `RUSTUP_TOOLCHAIN_SOURCE` with which rustup passes on its
/// default toolchain, one nobody chose for this run.
const RUSTUP_DEFAULT: &str = "default";

/// Which toolchain's `cargo` and `rustc` niti runs.
#[derive(Debug, PartialEq, Eq)]
pub enum Selection {
    /// The one `RUSTUP_TOOLCHAIN` names, which the rustup proxies `cargo` and
    /// `rustc` run as they inherit it.
    Env(String),
    /// The one niti was built with, chosen with `+<toolchain>`.
    Built(&'static str),
    /// Whichever `cargo` and `rustc` are on `PATH`.
    Path,
}

impl Selection {
    /// The toolchain the environment niti runs in chooses.
    pub fn from_env() -> Selection {
        select(
            env::var("RUSTUP_TOOLCHAIN").ok().as_deref(),
            env::var("RUSTUP_TOOLCHAIN_SOURCE").ok().as_deref(),
            BUILT_TOOLCHAIN,
        )
    }

    /// `cargo <subcommand>` of the toolchain, not yet run.
    pub fn cargo(&self, subcommand: &str) -> Command {
        let mut command = self.command("cargo");
        command.arg(subcommand);
        command
    }

    fn rustc(&self) -> Command {
        self.command("rustc")
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        if let Selection::Built(toolchain) = self {
            command.arg(format!("+{toolchain}"));
        }
        command
    }

    /// The rustup toolchain's name, none for what is on `PATH`.
    fn toolchain(&self) -> Option<String> {
        match self {
            Selection::Env(toolchain) => Some(toolchain.clone()),
            Selection::Built(toolchain) => Some((*toolchain).to_owned()),
            Selection::Path => None,
        }
    }
}

/// `RUSTUP_TOOLCHAIN` when someone chose it, else the toolchain niti was built
/// with, else `PATH`. An empty name is no name.
fn select(rustup_toolchain: Option<&str>, source: Option<&str>, built: &'static str) -> Selection {
    match rustup_toolchain {
        Some(toolchain) if !toolchain.is_empty() && source != Some(RUSTUP_DEFAULT) => {
            Selection::Env(toolchain.to_owned())
        }
        _ if !built.is_empty() => Selection::Built(built),
        _ => Selection::Path,
    }
}

/// A compiler, by the rustup toolchain it is of and what `rustc -vV` says of
/// it.
#[derive(Clone, Debug)]
pub struct Compiler {
    /// None for a compiler rustup did not choose.
    toolchain: Option<String>,
    version: RustcVersion,
}

impl Compiler {
    /// The toolchain's name, or the compiler's release when it has none.
    fn name(&self) -> &str {
        self.toolchain.as_deref().unwrap_or(&self.version.release)
    }
}

impl fmt::Display for Compiler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (commit {}, host {})",
            self.name(),
            self.version.commit_hash,
            self.version.host
        )
    }
}

/// Why the toolchain niti runs on cannot run niti-driver.
#[derive(Debug)]
pub enum ToolchainError {
    /// Its compiler could not be run, so the toolchain is taken to be
    /// missing. `built` names the toolchain niti was built with, the one niti
    /// runs on.
    Missing { built: String, detail: String },
    /// Its compiler is not the one niti was built with, whose libraries
    /// niti-driver loads.
    Mismatch {
        built: Box<Compiler>,
        current: Box<Compiler>,
    },
}

impl fmt::Display for ToolchainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToolchainError::Missing { built, detail } => write!(
                f,
                "the {built} toolchain could not be run: {detail}\n\
                 install it with:\n    \
                 rustup toolchain install {built} --component rustc-dev llvm-tools"
            ),
            ToolchainError::Mismatch { built, current } => {
                write!(
                    f,
                    "niti was built with {built} but runs on {current}; niti-driver loads \
                     only the compiler niti was built with"
                )?;
                if let Some(toolchain) = &built.toolchain {
                    write!(
                        f,
                        "\nrun niti on the toolchain it was built with:\n    \
                         cargo +{toolchain} niti …"
                    )?;
                }
                let install = match &current.toolchain {
                    Some(toolchain) => format!("cargo +{toolchain} install niti"),
                    None => "cargo install niti".to_owned(),
                };
                write!(
                    f,
                    "\nor install niti again with the toolchain it runs on:\n    {install}"
                )
            }
        }
    }
}

impl std::error::Error for ToolchainError {}

/// The compiler niti was built with, as the build script recorded it.
fn built() -> Compiler {
    Compiler {
        toolchain: Some(BUILT_TOOLCHAIN)
            .filter(|toolchain| !toolchain.is_empty())
            .map(str::to_owned),
        version: RustcVersion {
            release: env!("NITI_BUILT_RELEASE").to_owned(),
            commit_hash: env!("NITI_BUILT_COMMIT_HASH").to_owned(),
            host: env!("NITI_BUILT_HOST").to_owned(),
        },
    }
}

/// The sysroot of the selected toolchain, whose compiler must be the one niti
/// was built with. It fails before `cargo` runs niti-driver, which could not
/// load another compiler's libraries.
pub fn sysroot(selection: &Selection) -> Result<PathBuf, ToolchainError> {
    let built = built();
    let version = RustcVersion::parse(&rustc_output(selection, &built, &["-vV"])?)
        .map_err(|detail| missing(&built, detail))?;
    check_commit(
        &built,
        &Compiler {
            toolchain: selection.toolchain(),
            version,
        },
    )?;
    let sysroot = rustc_output(selection, &built, &["--print", "sysroot"])?;
    Ok(PathBuf::from(sysroot.trim()))
}

/// Fails unless `current` is the compiler of the commit `built` is of.
fn check_commit(built: &Compiler, current: &Compiler) -> Result<(), ToolchainError> {
    if built.version.commit_hash == current.version.commit_hash {
        Ok(())
    } else {
        Err(ToolchainError::Mismatch {
            built: Box::new(built.clone()),
            current: Box::new(current.clone()),
        })
    }
}

/// The stdout of the selected `rustc` run with `args`, which fails when the
/// toolchain is not installed.
fn rustc_output(
    selection: &Selection,
    built: &Compiler,
    args: &[&str],
) -> Result<String, ToolchainError> {
    let output = selection
        .rustc()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| missing(built, format!("could not run rustc: {source}")))?;
    if !output.status.success() {
        return Err(missing(
            built,
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| {
        missing(
            built,
            format!("rustc {} printed what is not UTF-8", args.join(" ")),
        )
    })
}

fn missing(built: &Compiler, detail: String) -> ToolchainError {
    ToolchainError::Missing {
        built: built.name().to_owned(),
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILT: &str = "nightly-2026-10-30-x86_64-unknown-linux-gnu";

    fn compiler(toolchain: Option<&str>, commit_hash: &str) -> Compiler {
        Compiler {
            toolchain: toolchain.map(str::to_owned),
            version: RustcVersion {
                release: "1.101.0-nightly".to_owned(),
                commit_hash: commit_hash.to_owned(),
                host: "x86_64-unknown-linux-gnu".to_owned(),
            },
        }
    }

    #[test]
    fn rustup_toolchain_is_taken_before_the_built_one() {
        for source in [
            None,
            Some("cli"),
            Some("env"),
            Some("toolchain-file"),
            Some("path-override"),
        ] {
            assert_eq!(
                select(Some("stable"), source, BUILT),
                Selection::Env("stable".to_owned()),
                "{source:?}"
            );
        }
    }

    #[test]
    fn rustup_default_toolchain_gives_way_to_the_built_one() {
        assert_eq!(
            select(Some("stable"), Some("default"), BUILT),
            Selection::Built(BUILT)
        );
    }

    #[test]
    fn without_rustup_toolchain_the_built_one_is_taken() {
        assert_eq!(select(None, None, BUILT), Selection::Built(BUILT));
        assert_eq!(select(Some(""), None, BUILT), Selection::Built(BUILT));
    }

    #[test]
    fn without_either_name_path_is_taken() {
        assert_eq!(select(None, None, ""), Selection::Path);
        assert_eq!(select(Some(""), Some("cli"), ""), Selection::Path);
        assert_eq!(select(Some("stable"), Some("default"), ""), Selection::Path);
    }

    #[test]
    fn only_the_built_toolchain_is_chosen_with_plus() {
        let args = |selection: Selection| {
            selection
                .cargo("check")
                .get_args()
                .map(|arg| arg.to_str().expect("UTF-8").to_owned())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            args(Selection::Built(BUILT)),
            [format!("+{BUILT}"), "check".to_owned()]
        );
        assert_eq!(args(Selection::Env("stable".to_owned())), ["check"]);
        assert_eq!(args(Selection::Path), ["check"]);
    }

    #[test]
    fn the_compiler_of_the_built_commit_passes() {
        let built = compiler(Some(BUILT), "92b5b8c87");
        let current = compiler(Some("nightly-2026-10-30"), "92b5b8c87");

        assert!(check_commit(&built, &current).is_ok());
    }

    #[test]
    fn the_compiler_of_another_commit_is_refused_with_both_and_the_remedies() {
        let built = compiler(Some(BUILT), "92b5b8c87");
        let current = compiler(Some("stable-x86_64-unknown-linux-gnu"), "0f1e2d3c4");

        let error = check_commit(&built, &current).expect_err("another commit");

        assert!(
            matches!(error, ToolchainError::Mismatch { .. }),
            "{error:?}"
        );
        let message = error.to_string();
        for text in [
            BUILT,
            "92b5b8c87",
            "stable-x86_64-unknown-linux-gnu",
            "0f1e2d3c4",
            &format!("cargo +{BUILT} niti")[..],
            "cargo +stable-x86_64-unknown-linux-gnu install niti",
        ] {
            assert!(message.contains(text), "`{text}` is not in:\n{message}");
        }
    }

    #[test]
    fn a_compiler_rustup_did_not_choose_is_named_by_its_release() {
        let current = compiler(None, "0f1e2d3c4");

        assert_eq!(current.name(), "1.101.0-nightly");
    }
}
