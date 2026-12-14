//! Which toolchain niti runs `cargo` and `rustc` of.

use std::env;

use niti_internal::env::{RUSTUP_TOOLCHAIN, RUSTUP_TOOLCHAIN_SOURCE};

/// The rustup toolchain niti was built with, none when rustup did not choose
/// the compiler.
const BUILT_TOOLCHAIN: Option<&str> = option_env!("RUSTUP_TOOLCHAIN");

/// The value of `RUSTUP_TOOLCHAIN_SOURCE` with which rustup passes on its
/// default toolchain, one nobody chose for this run.
const RUSTUP_DEFAULT: &str = "default";

/// Which toolchain's `cargo` and `rustc` niti runs.
#[derive(Debug, PartialEq, Eq)]
pub enum Selection {
    /// The one `RUSTUP_TOOLCHAIN` names.
    Env(String),
    /// The one niti was built with.
    Built(&'static str),
    /// Whichever `cargo` and `rustc` are on `PATH`.
    Path,
}

impl Selection {
    /// The toolchain the environment niti runs in chooses.
    pub fn from_env() -> Selection {
        select(
            env::var(RUSTUP_TOOLCHAIN).ok().as_deref(),
            env::var(RUSTUP_TOOLCHAIN_SOURCE).ok().as_deref(),
            BUILT_TOOLCHAIN,
        )
    }

    /// The rustup toolchain's name, none for what is on `PATH`.
    pub fn toolchain(&self) -> Option<&str> {
        match self {
            Selection::Env(toolchain) => Some(toolchain),
            Selection::Built(toolchain) => Some(toolchain),
            Selection::Path => None,
        }
    }
}

/// `RUSTUP_TOOLCHAIN` when someone chose it, else the toolchain niti was built
/// with, else `PATH`. An empty name is no name.
fn select(
    rustup_toolchain: Option<&str>,
    source: Option<&str>,
    built: Option<&'static str>,
) -> Selection {
    match (rustup_toolchain, built) {
        (Some(toolchain), _) if !toolchain.is_empty() && source != Some(RUSTUP_DEFAULT) => {
            Selection::Env(toolchain.to_owned())
        }
        (_, Some(built)) if !built.is_empty() => Selection::Built(built),
        _ => Selection::Path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILT: &str = "nightly-2026-10-30-x86_64-unknown-linux-gnu";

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
                select(Some("stable"), source, Some(BUILT)),
                Selection::Env("stable".to_owned()),
                "{source:?}"
            );
        }
    }

    #[test]
    fn rustup_default_toolchain_gives_way_to_the_built_one() {
        assert_eq!(
            select(Some("stable"), Some("default"), Some(BUILT)),
            Selection::Built(BUILT)
        );
    }

    #[test]
    fn without_rustup_toolchain_the_built_one_is_taken() {
        assert_eq!(select(None, None, Some(BUILT)), Selection::Built(BUILT));
        assert_eq!(select(Some(""), None, Some(BUILT)), Selection::Built(BUILT));
    }

    #[test]
    fn without_either_name_path_is_taken() {
        for built in [None, Some("")] {
            assert_eq!(select(None, None, built), Selection::Path, "{built:?}");
            assert_eq!(
                select(Some(""), Some("cli"), built),
                Selection::Path,
                "{built:?}"
            );
            assert_eq!(
                select(Some("stable"), Some("default"), built),
                Selection::Path,
                "{built:?}"
            );
        }
    }
}
