//! What `niti` needs to know of the workspace before it is checked, as
//! `cargo metadata` lists it.

use std::path::PathBuf;

pub struct Workspace {
    pub root: PathBuf,
    pub members: Vec<Member>,
}

/// A package of the workspace.
pub struct Member {
    /// The package name, for `cargo clean -p` and for naming the package.
    pub name: String,
    /// The directory of the package's `Cargo.toml`.
    pub dir: PathBuf,
    /// The crate name of every target of the package.
    pub crate_names: Vec<String>,
}

impl Workspace {
    /// The crate name of every target of every member.
    pub fn crate_names(&self) -> impl Iterator<Item = &str> {
        self.members
            .iter()
            .flat_map(|member| &member.crate_names)
            .map(String::as_str)
    }
}
