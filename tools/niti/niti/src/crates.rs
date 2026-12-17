//! The crates' lock: `crates.json` in the lock directory, one JSON object
//! from the name of each crate outside the workspace that a leaf of a locked
//! declaration's shape is of, `alloc`, `core` and `std` aside, to a list of
//! its versions, each with the paths of the locked declarations depending on
//! it, which `niti lock update` writes and `niti lock check` compares the
//! crates of the sources with.
//!
//! The version of a crate is that of the package whose artifact the compiler
//! read the crate from: `niti-driver` names the artifact of each leaf's
//! crate, and `cargo check` the package of each artifact it compiled or found
//! fresh. A crate the leaves have of two packages of one name, such as two
//! versions of it, is listed with each version; a crate whose artifact is of
//! no package `cargo check` names stops the run.
//!
//! A shape does not show how such a crate encodes its types, so its versions
//! stand in for its encoding: a set of versions that differs is a warning to
//! confirm the encoding by hand, as a new version need not change it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use niti_internal::LeafCrates;
use serde::{Deserialize, Serialize};

use crate::config::{CratePolicies, Policy};
use crate::error::NitiError;
use crate::layout::{self, read_if_present, CRATES_FILE};
use crate::lock::print;
use crate::workspace::Dependency;

/// What the lock holds of a version of a crate, its keys in the order they
/// are written.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    version: String,
    /// The paths of the locked declarations whose shapes have a leaf of the
    /// crate of this version.
    declarations: BTreeSet<String>,
}

/// Every crate by name, with each of its versions.
pub type Crates = BTreeMap<String, Vec<Entry>>;

/// How a crate of the sources or of the lock stands against the other.
enum Status<'a> {
    Matching,
    /// The sets of versions differ.
    VersionChanged {
        locked: BTreeSet<&'a str>,
        current: BTreeSet<&'a str>,
        /// The declarations depending on any version of the crate.
        declarations: BTreeSet<&'a str>,
    },
    /// A crate of the leaves without an entry in the lock.
    NotInLock,
    /// An entry of the lock without a leaf of its crate.
    NoLongerDependedOn,
}

impl Status<'_> {
    /// The report of the crate `name`, none for one that matches.
    fn report(&self, name: &str) -> Option<String> {
        match self {
            Status::Matching => None,
            Status::VersionChanged {
                locked,
                current,
                declarations,
            } => Some(format!(
                "`{name}` locked: {} -> current: {} — declarations depending on it: {}. \
                 Confirm its encoding is unchanged, then run `niti lock update`\n",
                joined(locked),
                joined(current),
                joined(declarations)
            )),
            Status::NotInLock => Some(format!(
                "`{name}` is not in {CRATES_FILE} — run `niti lock update`\n"
            )),
            Status::NoLongerDependedOn => Some(format!(
                "`{name}` is no longer depended on — run `niti lock update`\n"
            )),
        }
    }
}

fn joined(items: &BTreeSet<&str>) -> String {
    items.iter().copied().collect::<Vec<_>>().join(", ")
}

/// The reports of the crates that changed, and how many did.
struct Changes {
    text: String,
    changed: usize,
    /// How many of those that changed are of crates set to `error`.
    errors: usize,
}

/// Every crate a leaf of a declaration not opted out is of, with each version
/// of it and the declarations depending on that version. `leaf_crates` names
/// the artifact the compiler read each crate from, and `artifacts` the
/// package each artifact of the dependencies is of; a crate whose artifact is
/// not among them fails, naming the crate and the artifact.
pub fn current(
    leaf_crates: &LeafCrates,
    unlocked: &BTreeSet<String>,
    artifacts: &BTreeMap<PathBuf, Dependency>,
) -> Result<Crates, NitiError> {
    let mut crates: BTreeMap<&str, BTreeMap<&str, BTreeSet<String>>> = BTreeMap::new();
    let mut unresolved = BTreeSet::new();
    for (declaration, leaves) in leaf_crates
        .iter()
        .filter(|(declaration, _)| !unlocked.contains(*declaration))
    {
        for leaf in leaves {
            match artifacts.get(&leaf.artifact) {
                Some(dependency) => {
                    crates
                        .entry(&leaf.name)
                        .or_default()
                        .entry(&dependency.version)
                        .or_default()
                        .insert(declaration.clone());
                }
                None => {
                    unresolved.insert(leaf.clone());
                }
            }
        }
    }
    if !unresolved.is_empty() {
        return Err(NitiError::UnresolvedCrateArtifacts(
            unresolved.into_iter().collect(),
        ));
    }
    Ok(crates
        .into_iter()
        .map(|(name, versions)| {
            let entries = versions
                .into_iter()
                .map(|(version, declarations)| Entry {
                    version: version.to_owned(),
                    declarations,
                })
                .collect();
            (name.to_owned(), entries)
        })
        .collect())
}

/// Writes the crates as the lock unless it already holds the same bytes, and
/// removes the lock when there is no crate.
pub fn update(lock_dir: &Path, crates: &Crates) -> Result<(), NitiError> {
    let file = layout::crates_file(lock_dir);
    let existing = read_if_present(&file)?;
    if crates.is_empty() {
        if existing.is_some() {
            layout::remove(lock_dir, &file)?;
        }
        return Ok(());
    }
    let json = to_json(crates);
    if existing.as_deref() != Some(json.as_bytes()) {
        layout::write(&file, &json)?;
    }
    print(&format!("crates: {}\n", crates.len()))
}

/// Reports every crate that changed against the lock, unless its policy is
/// `ignore`, and returns how many of them are set to `error`. Without a crate
/// or a lock, nothing is printed.
pub fn check(
    lock_dir: &Path,
    crates: &Crates,
    policies: &CratePolicies,
) -> Result<usize, NitiError> {
    let file = layout::crates_file(lock_dir);
    let locked = match read_if_present(&file)? {
        Some(bytes) => parse(&file, &bytes)?,
        None if crates.is_empty() => return Ok(0),
        None => Crates::new(),
    };
    let changes = changes(&locked, crates, policies);
    let mut text = changes.text;
    text.push_str(&format!(
        "crates: {}, changed: {}\n",
        crates.len(),
        changes.changed
    ));
    print(&text)?;
    Ok(changes.errors)
}

/// The status of every crate of the sources and of the lock, by name: a crate
/// matches when the lock holds the same set of its versions.
fn statuses<'a>(locked: &'a Crates, crates: &'a Crates) -> BTreeMap<&'a str, Status<'a>> {
    let mut statuses = BTreeMap::new();
    for (name, current) in crates {
        let status = match locked.get(name) {
            None => Status::NotInLock,
            Some(lock) => {
                let locked = versions(lock);
                let current_versions = versions(current);
                if locked == current_versions {
                    Status::Matching
                } else {
                    Status::VersionChanged {
                        locked,
                        current: current_versions,
                        declarations: current
                            .iter()
                            .flat_map(|entry| &entry.declarations)
                            .map(String::as_str)
                            .collect(),
                    }
                }
            }
        };
        statuses.insert(name.as_str(), status);
    }
    for name in locked.keys().filter(|name| !crates.contains_key(*name)) {
        statuses.insert(name.as_str(), Status::NoLongerDependedOn);
    }
    statuses
}

fn versions(entries: &[Entry]) -> BTreeSet<&str> {
    entries.iter().map(|entry| entry.version.as_str()).collect()
}

fn changes(locked: &Crates, crates: &Crates, policies: &CratePolicies) -> Changes {
    let mut changes = Changes {
        text: String::new(),
        changed: 0,
        errors: 0,
    };
    for (name, status) in statuses(locked, crates) {
        let policy = policies.get(name).copied().unwrap_or_default();
        if policy == Policy::Ignore {
            continue;
        }
        let Some(report) = status.report(name) else {
            continue;
        };
        changes.text.push_str(&report);
        changes.changed += 1;
        if policy == Policy::Error {
            changes.errors += 1;
        }
    }
    changes
}

/// The lock as serde_json pretty-prints it, its crates and their versions
/// sorted, followed by one LF.
fn to_json(crates: &Crates) -> String {
    let mut json =
        serde_json::to_string_pretty(crates).expect("a map of strings, lists and sets serializes");
    json.push('\n');
    json
}

fn parse(file: &Path, bytes: &[u8]) -> Result<Crates, NitiError> {
    serde_json::from_slice(bytes).map_err(|source| NitiError::CratesLock {
        path: file.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use niti_internal::CrateArtifact;

    use super::*;

    fn leaf(name: &str, artifact: &str) -> CrateArtifact {
        CrateArtifact {
            name: name.to_owned(),
            artifact: PathBuf::from(artifact),
        }
    }

    fn leaf_crates<const N: usize>(declarations: [(&str, &[CrateArtifact]); N]) -> LeafCrates {
        declarations
            .into_iter()
            .map(|(path, leaves)| (path.to_owned(), leaves.iter().cloned().collect()))
            .collect()
    }

    fn artifacts<const N: usize>(
        packages: [(&str, &str, &str); N],
    ) -> BTreeMap<PathBuf, Dependency> {
        packages
            .into_iter()
            .map(|(artifact, name, version)| {
                (
                    PathBuf::from(artifact),
                    Dependency {
                        name: name.to_owned(),
                        version: version.to_owned(),
                    },
                )
            })
            .collect()
    }

    fn entry(version: &str, declarations: &[&str]) -> Entry {
        Entry {
            version: version.to_owned(),
            declarations: declarations.iter().map(|path| (*path).to_owned()).collect(),
        }
    }

    fn crates<const N: usize>(entries: [(&str, Vec<Entry>); N]) -> Crates {
        entries
            .into_iter()
            .map(|(name, entries)| (name.to_owned(), entries))
            .collect()
    }

    const JIFF_02: &str = "/target/deps/libjiff-02.rmeta";
    const JIFF_1: &str = "/target/deps/libjiff-1.rmeta";
    const BYTES: &str = "/target/deps/libbytes-1.rmeta";
    const UUID: &str = "/target/deps/libuuid-1.rmeta";

    #[test]
    fn crates_list_each_version_of_the_artifacts_with_the_declarations_not_opted_out() {
        let leaves = leaf_crates([
            ("a.moved", &[leaf("jiff", JIFF_1), leaf("bytes", BYTES)]),
            ("a.created", &[leaf("jiff", JIFF_1), leaf("jiff", JIFF_02)]),
            ("a.legacy", &[leaf("jiff", JIFF_02)]),
            ("a.plain", &[]),
            ("a.hidden", &[leaf("uuid", UUID)]),
        ]);
        let unlocked = BTreeSet::from(["a.hidden".to_owned()]);
        let artifacts = artifacts([
            (JIFF_02, "jiff", "0.2.24"),
            (JIFF_1, "jiff", "1.1.1"),
            (BYTES, "bytes", "1.11.1"),
        ]);

        let found = current(&leaves, &unlocked, &artifacts).expect("every artifact is known");

        assert_eq!(
            found,
            crates([
                ("bytes", vec![entry("1.11.1", &["a.moved"])]),
                (
                    "jiff",
                    vec![
                        entry("0.2.24", &["a.created", "a.legacy"]),
                        entry("1.1.1", &["a.created", "a.moved"]),
                    ]
                ),
            ])
        );
    }

    #[test]
    fn two_artifacts_of_one_version_are_one_entry() {
        let leaves = leaf_crates([
            ("a.moved", &[leaf("jiff", JIFF_1)]),
            ("a.created", &[leaf("jiff", JIFF_02)]),
        ]);
        let artifacts = artifacts([(JIFF_02, "jiff", "1.1.1"), (JIFF_1, "jiff", "1.1.1")]);

        let found =
            current(&leaves, &BTreeSet::new(), &artifacts).expect("every artifact is known");

        assert_eq!(
            found,
            crates([("jiff", vec![entry("1.1.1", &["a.created", "a.moved"])])])
        );
    }

    #[test]
    fn an_artifact_of_no_package_fails_naming_the_crate_and_the_artifact() {
        let leaves = leaf_crates([
            ("a.moved", &[leaf("jiff", JIFF_1), leaf("bytes", BYTES)]),
            ("a.created", &[leaf("jiff", JIFF_02)]),
            ("a.hidden", &[leaf("uuid", UUID)]),
        ]);
        let unlocked = BTreeSet::from(["a.hidden".to_owned()]);
        let artifacts = artifacts([(JIFF_02, "jiff", "0.2.24")]);

        let error =
            current(&leaves, &unlocked, &artifacts).expect_err("two artifacts are of no package");

        let NitiError::UnresolvedCrateArtifacts(unresolved) = &error else {
            panic!("the artifacts of no package are the error, got {error:?}");
        };
        assert_eq!(unresolved, &[leaf("bytes", BYTES), leaf("jiff", JIFF_1)]);
        let message = error.to_string();
        for crate_artifact in [leaf("bytes", BYTES), leaf("jiff", JIFF_1)] {
            assert!(
                message.contains(&format!("`{}`", crate_artifact.name))
                    && message.contains(&crate_artifact.artifact.display().to_string()),
                "{message}"
            );
        }
        assert!(!message.contains("uuid"), "{message}");
    }

    #[test]
    fn the_lock_is_pretty_json_of_each_version_before_its_declarations() {
        let json = to_json(&crates([(
            "jiff",
            vec![entry("0.2.24", &["b", "a"]), entry("1.1.1", &["c"])],
        )]));

        assert_eq!(
            json,
            r#"{
  "jiff": [
    {
      "version": "0.2.24",
      "declarations": [
        "a",
        "b"
      ]
    },
    {
      "version": "1.1.1",
      "declarations": [
        "c"
      ]
    }
  ]
}
"#
        );
        assert_eq!(
            parse(Path::new("crates.json"), json.as_bytes()).expect("the lock parses back"),
            crates([(
                "jiff",
                vec![entry("0.2.24", &["a", "b"]), entry("1.1.1", &["c"])]
            )])
        );
    }

    #[test]
    fn a_lock_of_one_version_per_crate_is_refused_naming_niti_lock_update() {
        let parsed = parse(
            Path::new("crates.json"),
            br#"{
  "bytes": {
    "version": "1.11.1",
    "declarations": [
      "a"
    ]
  }
}
"#,
        );

        let error = parsed.expect_err("the form of one version per crate is refused");
        assert!(matches!(error, NitiError::CratesLock { .. }));
        let message = error.to_string();
        assert!(message.starts_with("crates.json: "), "{message}");
        assert!(message.contains("`niti lock update`"), "{message}");
    }

    #[test]
    fn each_kind_of_change_is_reported_and_counted() {
        let locked = crates([
            ("gone", vec![entry("1.0.0", &["a"])]),
            ("raised", vec![entry("1.0.0", &["a"])]),
            ("same", vec![entry("1.0.0", &["a"])]),
            (
                "same_two",
                vec![entry("2.0.0", &["a"]), entry("1.0.0", &["b"])],
            ),
            (
                "one_of_two",
                vec![entry("0.2.24", &["a"]), entry("1.1.1", &["b"])],
            ),
            ("added", vec![entry("1.0.0", &["a"])]),
        ]);
        let current = crates([
            (
                "added",
                vec![entry("1.0.0", &["a"]), entry("2.0.0", &["b"])],
            ),
            ("new", vec![entry("1.0.0", &["a"])]),
            (
                "one_of_two",
                vec![entry("0.2.29", &["a"]), entry("1.1.1", &["b", "c"])],
            ),
            ("raised", vec![entry("1.0.1", &["a", "b"])]),
            ("same", vec![entry("1.0.0", &["b"])]),
            (
                "same_two",
                vec![entry("1.0.0", &["a"]), entry("2.0.0", &["b"])],
            ),
        ]);

        let changes = changes(&locked, &current, &CratePolicies::new());

        assert_eq!(
            changes.text,
            r#"`added` locked: 1.0.0 -> current: 1.0.0, 2.0.0 — declarations depending on it: a, b. Confirm its encoding is unchanged, then run `niti lock update`
`gone` is no longer depended on — run `niti lock update`
`new` is not in crates.json — run `niti lock update`
`one_of_two` locked: 0.2.24, 1.1.1 -> current: 0.2.29, 1.1.1 — declarations depending on it: a, b, c. Confirm its encoding is unchanged, then run `niti lock update`
`raised` locked: 1.0.0 -> current: 1.0.1 — declarations depending on it: a, b. Confirm its encoding is unchanged, then run `niti lock update`
"#
        );
        assert_eq!(changes.changed, 5);
        assert_eq!(changes.errors, 0);
    }

    #[test]
    fn an_error_crate_that_changed_is_counted_and_an_ignored_one_is_not_reported() {
        let locked = crates([
            ("ignored", vec![entry("1.0.0", &["a"])]),
            (
                "strict",
                vec![entry("1.0.0", &["a"]), entry("2.0.0", &["a"])],
            ),
            ("strict_same", vec![entry("1.0.0", &["a"])]),
        ]);
        let current = crates([
            ("ignored", vec![entry("2.0.0", &["a"])]),
            (
                "strict",
                vec![entry("1.0.0", &["a"]), entry("2.0.1", &["a"])],
            ),
            ("strict_same", vec![entry("1.0.0", &["a"])]),
        ]);
        let policies = CratePolicies::from([
            ("ignored".to_owned(), Policy::Ignore),
            ("strict".to_owned(), Policy::Error),
            ("strict_same".to_owned(), Policy::Error),
        ]);

        let changes = changes(&locked, &current, &policies);

        assert!(
            !changes.text.contains("ignored"),
            "an ignored crate is reported:\n{}",
            changes.text
        );
        assert!(changes
            .text
            .contains("`strict` locked: 1.0.0, 2.0.0 -> current: 1.0.0, 2.0.1"));
        assert_eq!(changes.changed, 1);
        assert_eq!(changes.errors, 1);
    }
}
