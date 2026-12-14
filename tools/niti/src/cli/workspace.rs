//! What `niti` needs to know of the workspace before it is checked, as
//! `cargo metadata` lists it.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Workspace {
    pub root: PathBuf,
    pub members: Vec<Member>,
    /// The version of every package of the dependency graph other than the
    /// members, by package name: one per package, so a name the graph holds
    /// in several versions has several.
    pub dependency_versions: BTreeMap<String, Vec<String>>,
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

    /// Whether the dependency graph holds a package named `name`, as a member
    /// or as a dependency.
    pub fn has_package(&self, name: &str) -> bool {
        self.members.iter().any(|member| member.name == name)
            || self.dependency_versions.contains_key(name)
    }

    /// The version of the package outside the workspace that the crate
    /// `crate_name` is of: that of the one package named `crate_name`, or,
    /// with none, of the one whose name is `crate_name` with `_` written as
    /// `-`, which a crate name cannot hold. None when no package, or more
    /// than one, is so named, as which of them defines a type is not known.
    pub fn dependency_version(&self, crate_name: &str) -> Option<&str> {
        let versions: Vec<&String> = match self.dependency_versions.get(crate_name) {
            Some(versions) => versions.iter().collect(),
            None => self
                .dependency_versions
                .iter()
                .filter(|(name, _)| name.replace('-', "_") == crate_name)
                .flat_map(|(_, versions)| versions)
                .collect(),
        };
        match versions.as_slice() {
            [version] => Some(version),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(packages: &[(&str, &str)]) -> Workspace {
        let mut dependency_versions: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, version) in packages {
            dependency_versions
                .entry((*name).to_owned())
                .or_default()
                .push((*version).to_owned());
        }
        Workspace {
            root: PathBuf::from("/workspace"),
            members: Vec::new(),
            dependency_versions,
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

        assert!(with_member.has_package("nitinol-contract"));
        assert!(with_dependency.has_package("nitinol-contract"));
    }

    #[test]
    fn a_package_neither_member_nor_dependency_is_not_of_the_graph() {
        let mut workspace = workspace(&[("nitinol-contract-extra", "0.1.0")]);
        workspace.members.push(member("nitinol"));

        assert!(!workspace.has_package("nitinol-contract"));
        assert!(!workspace.has_package("nitinol_contract"));
    }

    #[test]
    fn the_one_package_of_the_crate_name_gives_its_version() {
        let workspace = workspace(&[("bytes", "1.11.1"), ("serde", "1.0.0")]);

        assert_eq!(workspace.dependency_version("bytes"), Some("1.11.1"));
    }

    #[test]
    fn a_package_name_with_dashes_is_matched_with_underscores() {
        let workspace = workspace(&[("serde-json", "1.0.0")]);

        assert_eq!(workspace.dependency_version("serde_json"), Some("1.0.0"));
    }

    #[test]
    fn the_exact_package_name_is_taken_before_one_with_dashes() {
        let workspace = workspace(&[("a-b", "2.0.0"), ("a_b", "1.0.0")]);

        assert_eq!(workspace.dependency_version("a_b"), Some("1.0.0"));
    }

    #[test]
    fn a_name_in_several_versions_or_in_none_has_no_version() {
        let workspace = workspace(&[
            ("syn", "1.0.0"),
            ("syn", "2.0.0"),
            ("rand-core", "0.6.0"),
            ("rand-core", "0.9.0"),
        ]);

        assert_eq!(workspace.dependency_version("syn"), None);
        assert_eq!(workspace.dependency_version("rand_core"), None);
        assert_eq!(workspace.dependency_version("jiff"), None);
    }

    #[test]
    fn two_package_names_with_dashes_for_one_crate_name_give_no_version() {
        let workspace = workspace(&[("a-b_c", "1.0.0"), ("a_b-c", "2.0.0")]);

        assert_eq!(workspace.dependency_version("a_b_c"), None);
    }
}
