//! The `cargo` and `rustc` processes of the selected toolchain.
//!
//! The toolchain is handed to them in `RUSTUP_TOOLCHAIN`, which the rustup
//! proxies read, rather than as `+<toolchain>`, which only the proxies
//! accept: what is on `PATH` may be a toolchain's own `cargo` and `rustc`.
//! `CARGO` and `RUSTC`, which name the programs of the `cargo` that started
//! niti, and that `cargo`'s `RUSTUP_TOOLCHAIN` are removed first, so that
//! nothing of another toolchain reaches them.

use std::process::Command;

use niti_internal::env::{CARGO, RUSTC, RUSTUP_TOOLCHAIN};

use super::Selection;

impl Selection {
    /// `cargo <subcommand>` of the toolchain, not yet run.
    pub fn cargo(&self, subcommand: &str) -> Command {
        let mut command = self.command("cargo");
        command.arg(subcommand);
        command
    }

    /// `rustc` of the toolchain, not yet run.
    pub fn rustc(&self) -> Command {
        self.command("rustc")
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.env_remove(CARGO).env_remove(RUSTC);
        match self.toolchain() {
            Some(toolchain) => command.env(RUSTUP_TOOLCHAIN, toolchain),
            None => command.env_remove(RUSTUP_TOOLCHAIN),
        };
        command
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    const BUILT: &str = "nightly-2026-10-30-x86_64-unknown-linux-gnu";

    fn selections() -> [Selection; 3] {
        [
            Selection::Env("stable".to_owned()),
            Selection::Built(BUILT),
            Selection::Path,
        ]
    }

    fn commands(selection: &Selection) -> [Command; 2] {
        [selection.cargo("check"), selection.rustc()]
    }

    /// What `command` does with the environment variable `name`: `None` when
    /// it leaves it as inherited, `Some(None)` when it removes it.
    fn env_of<'a>(command: &'a Command, name: &str) -> Option<Option<&'a OsStr>> {
        command
            .get_envs()
            .find(|(key, _)| *key == OsStr::new(name))
            .map(|(_, value)| value)
    }

    #[test]
    fn no_toolchain_is_chosen_with_plus() {
        for selection in selections() {
            for command in commands(&selection) {
                assert!(
                    !command
                        .get_args()
                        .any(|arg| arg.to_string_lossy().starts_with('+')),
                    "{selection:?}: {command:?}"
                );
            }
        }
    }

    #[test]
    fn cargo_and_rustc_of_the_starting_cargo_are_removed() {
        for selection in selections() {
            for command in commands(&selection) {
                for name in [CARGO, RUSTC] {
                    assert_eq!(
                        env_of(&command, name),
                        Some(None),
                        "{selection:?}: {name} in {command:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_named_toolchain_is_handed_on_in_rustup_toolchain() {
        for (selection, name) in [
            (Selection::Env("stable".to_owned()), "stable"),
            (Selection::Built(BUILT), BUILT),
        ] {
            for command in commands(&selection) {
                assert_eq!(
                    env_of(&command, RUSTUP_TOOLCHAIN),
                    Some(Some(OsStr::new(name))),
                    "{command:?}"
                );
            }
        }
    }

    #[test]
    fn path_hands_on_no_rustup_toolchain() {
        for command in commands(&Selection::Path) {
            assert_eq!(
                env_of(&command, RUSTUP_TOOLCHAIN),
                Some(None),
                "{command:?}"
            );
        }
    }
}
