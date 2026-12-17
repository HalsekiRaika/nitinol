//! What `niti` needs to know of the workspace before it is checked, as
//! `cargo metadata` lists it.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Workspace {
    pub root: PathBuf,
    pub members: Vec<Member>,
    /// Every package of the dependency graph other than the members, by
    /// package id.
    pub dependencies: BTreeMap<String, Dependency>,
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

/// A package of the dependency graph outside the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub version: String,
}

impl Workspace {
    /// The crate name of every target of every member.
    pub fn crate_names(&self) -> impl Iterator<Item = &str> {
        self.members
            .iter()
            .flat_map(|member| &member.crate_names)
            .map(String::as_str)
    }

    /// Whether the dependency graph holds a package named `name`, as a member
    /// or as a dependency.
    pub fn has_package(&self, name: &str) -> bool {
        self.members.iter().any(|member| member.name == name)
            || self
                .dependencies
                .values()
                .any(|dependency| dependency.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(packages: &[(&str, &str)]) -> Workspace {
        Workspace {
            root: PathBuf::from("/workspace"),
            members: Vec::new(),
            dependencies: packages
                .iter()
                .map(|(name, version)| {
                    (
                        format!("registry+https://github.com/rust-lang/crates.io-index#{name}@{version}"),
                        Dependency {
                            name: (*name).to_owned(),
                            version: (*version).to_owned(),
                        },
                    )
                })
                .collect(),
        }
    }

    fn member(name: &str) -> Member {
        Member {
            name: name.to_owned(),
            dir: PathBuf::from("/workspace").join(name),
            crate_names: vec![name.replace('-', "_")],
        }
    }

    #[test]
    fn a_member_or_a_dependency_is_a_package_of_the_graph() {
        let mut with_member = workspace(&[("bytes", "1.11.1")]);
        with_member.members.push(member("nitinol-contract"));
        let with_dependency = workspace(&[("nitinol-contract", "0.1.0")]);
        let with_two_versions =
            workspace(&[("nitinol-contract", "0.1.0"), ("nitinol-contract", "0.2.0")]);

        assert!(with_member.has_package("nitinol-contract"));
        assert!(with_dependency.has_package("nitinol-contract"));
        assert!(with_two_versions.has_package("nitinol-contract"));
    }

    #[test]
    fn a_package_neither_member_nor_dependency_is_not_of_the_graph() {
        let mut workspace = workspace(&[("nitinol-contract-extra", "0.1.0")]);
        workspace.members.push(member("nitinol"));

        assert!(!workspace.has_package("nitinol-contract"));
        assert!(!workspace.has_package("nitinol_contract"));
    }
}
