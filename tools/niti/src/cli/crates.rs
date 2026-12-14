//! The crates' lock: `crates.json` in the lock directory, one JSON object
//! from the name of each crate outside the workspace that a leaf of a locked
//! declaration's shape is of, `alloc`, `core` and `std` aside, to the version
//! of its package and the paths of the locked declarations depending on it,
//! which `niti lock update` writes and `niti lock check` compares the crates
//! of the sources with.
//!
//! A shape does not show how such a crate encodes its types, so its version
//! stands in for its encoding: a version that differs is a warning to
//! confirm the encoding by hand, as a new version need not change it. A
//! crate the dependency graph holds in more than one version is locked as
//! `unknown`, which never matches.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::{Declaration, ShapeNode};
use serde::{Deserialize, Serialize};

use crate::cli::config::{CratePolicies, Policy};
use crate::cli::error::NitiError;
use crate::cli::layout::{self, read_if_present, CRATES_FILE};
use crate::cli::lock::print;
use crate::cli::workspace::Workspace;

/// The version of a crate whose package is not known for certain.
const UNKNOWN_VERSION: &str = "unknown";

/// The crates of the toolchain, whose types are not taken as a dependency.
const TOOLCHAIN_CRATES: [&str; 3] = ["alloc", "core", "std"];

/// What the lock holds of a crate, its keys in the order they are written.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    version: String,
    /// The paths of the locked declarations whose shapes have a leaf of the
    /// crate.
    declarations: BTreeSet<String>,
}

/// Every crate by name.
pub type Crates = BTreeMap<String, Entry>;

/// How a crate of the sources or of the lock stands against the other.
enum Status<'a> {
    Matching,
    /// The versions differ, or either is unknown.
    VersionChanged {
        locked: &'a str,
        current: &'a str,
        declarations: &'a BTreeSet<String>,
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
                "`{name}` {locked} -> {current} — declarations depending on it: {}. Confirm \
                 its encoding is unchanged, then run `niti lock update`\n",
                declarations
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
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

/// The reports of the crates that changed, and how many did.
struct Changes {
    text: String,
    changed: usize,
    /// How many of those that changed are of crates set to `error`.
    errors: usize,
}

/// Every crate a leaf of a declaration not opted out is of, with the version
/// of its package and the declarations depending on it.
pub fn current(
    declarations: &[Declaration],
    unlocked: &BTreeSet<String>,
    workspace: &Workspace,
) -> Crates {
    let mut dependents: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for declaration in declarations
        .iter()
        .filter(|declaration| !unlocked.contains(declaration.path()))
    {
        let mut names = BTreeSet::new();
        leaf_crates(declaration.shape(), &mut names);
        for name in names {
            dependents
                .entry(name)
                .or_default()
                .insert(declaration.path().to_owned());
        }
    }
    dependents
        .into_iter()
        .map(|(name, declarations)| {
            let version = workspace
                .dependency_version(name)
                .unwrap_or(UNKNOWN_VERSION)
                .to_owned();
            (
                name.to_owned(),
                Entry {
                    version,
                    declarations,
                },
            )
        })
        .collect()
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

/// The status of every crate of the sources and of the lock, by name.
fn statuses<'a>(locked: &'a Crates, crates: &'a Crates) -> BTreeMap<&'a str, Status<'a>> {
    let mut statuses = BTreeMap::new();
    for (name, current) in crates {
        let status = match locked.get(name) {
            None => Status::NotInLock,
            Some(lock) if lock.version == current.version && current.version != UNKNOWN_VERSION => {
                Status::Matching
            }
            Some(lock) => Status::VersionChanged {
                locked: &lock.version,
                current: &current.version,
                declarations: &current.declarations,
            },
        };
        statuses.insert(name.as_str(), status);
    }
    for name in locked.keys().filter(|name| !crates.contains_key(*name)) {
        statuses.insert(name.as_str(), Status::NoLongerDependedOn);
    }
    statuses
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

/// Adds the crate of every `type` leaf of `node`, its arguments included, to
/// `names`, but the toolchain's.
fn leaf_crates<'a>(node: &'a ShapeNode, names: &mut BTreeSet<&'a str>) {
    match node {
        ShapeNode::Struct { fields, .. } | ShapeNode::Union { fields, .. } => {
            for field in fields {
                leaf_crates(&field.ty, names);
            }
        }
        ShapeNode::Enum { variants, .. } => {
            for field in variants.iter().flat_map(|variant| &variant.fields) {
                leaf_crates(&field.ty, names);
            }
        }
        ShapeNode::Type { path, args } => {
            let name = path
                .split_once("::")
                .map_or(path.as_str(), |(name, _)| name);
            if !TOOLCHAIN_CRATES.contains(&name) {
                names.insert(name);
            }
            for arg in args {
                leaf_crates(arg, names);
            }
        }
        ShapeNode::Array { elem, .. } | ShapeNode::Slice { elem } => leaf_crates(elem, names),
        ShapeNode::Tuple { elems } => {
            for elem in elems {
                leaf_crates(elem, names);
            }
        }
        ShapeNode::Prim { .. }
        | ShapeNode::Param { .. }
        | ShapeNode::Recursive { .. }
        | ShapeNode::Other { .. } => {}
    }
}

/// The lock as serde_json pretty-prints it, its crates sorted, followed by
/// one LF.
fn to_json(crates: &Crates) -> String {
    let mut json =
        serde_json::to_string_pretty(crates).expect("a map of strings and sets serializes");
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
    use std::path::PathBuf;

    use crate::{ArrayLen, Field, FieldName, Info, Kind, Variant};

    use super::*;

    fn leaf(path: &str, args: Vec<ShapeNode>) -> ShapeNode {
        ShapeNode::Type {
            path: path.to_owned(),
            args,
        }
    }

    fn field(name: &str, ty: ShapeNode) -> Field {
        Field {
            name: FieldName::Name(name.to_owned()),
            attrs: Vec::new(),
            ty,
        }
    }

    fn declaration(path: &str, shape: ShapeNode) -> Declaration {
        Declaration::new(
            Kind::Event,
            path.to_owned(),
            1,
            path.to_owned(),
            shape,
            Info {
                type_path: format!("fixture::{path}"),
                codec: "json".to_owned(),
                crate_name: "fixture".to_owned(),
                serialize: "derived".to_owned(),
                deserialize: "derived".to_owned(),
            },
        )
    }

    fn workspace(packages: &[(&str, &[&str])]) -> Workspace {
        Workspace {
            root: PathBuf::from("/workspace"),
            members: Vec::new(),
            dependency_versions: packages
                .iter()
                .map(|(name, versions)| {
                    (
                        (*name).to_owned(),
                        versions
                            .iter()
                            .map(|version| (*version).to_owned())
                            .collect(),
                    )
                })
                .collect(),
        }
    }

    fn entry(version: &str, declarations: &[&str]) -> Entry {
        Entry {
            version: version.to_owned(),
            declarations: declarations.iter().map(|path| (*path).to_owned()).collect(),
        }
    }

    fn crates<const N: usize>(entries: [(&str, Entry); N]) -> Crates {
        entries
            .into_iter()
            .map(|(name, entry)| (name.to_owned(), entry))
            .collect()
    }

    #[test]
    fn every_leaf_crate_but_the_toolchains_is_found_at_any_depth() {
        let shape = ShapeNode::Enum {
            attrs: Vec::new(),
            variants: vec![Variant {
                name: "A".to_owned(),
                attrs: Vec::new(),
                fields: vec![
                    field(
                        "option",
                        leaf(
                            "core::option::Option",
                            vec![leaf("jiff::Timestamp", vec![])],
                        ),
                    ),
                    field(
                        "array",
                        ShapeNode::Array {
                            len: ArrayLen::Value(2),
                            elem: Box::new(ShapeNode::Tuple {
                                elems: vec![
                                    leaf("alloc::string::String", vec![]),
                                    ShapeNode::Slice {
                                        elem: Box::new(leaf("bytes::bytes::Bytes", vec![])),
                                    },
                                ],
                            }),
                        },
                    ),
                    field("path", leaf("std::path::PathBuf", vec![])),
                    field("bare", leaf("uuid", vec![])),
                ],
            }],
        };
        let mut names = BTreeSet::new();

        leaf_crates(&shape, &mut names);

        assert_eq!(names, BTreeSet::from(["bytes", "jiff", "uuid"]));
    }

    #[test]
    fn crates_list_the_declarations_not_opted_out_with_the_package_version() {
        let declarations = [
            declaration(
                "a.moved",
                ShapeNode::Struct {
                    attrs: Vec::new(),
                    fields: vec![
                        field("at", leaf("jiff::Timestamp", vec![])),
                        field("body", leaf("bytes::Bytes", vec![])),
                    ],
                },
            ),
            declaration(
                "a.created",
                ShapeNode::Struct {
                    attrs: Vec::new(),
                    fields: vec![
                        field("at", leaf("jiff::Timestamp", vec![])),
                        field("again", leaf("jiff::Timestamp", vec![])),
                    ],
                },
            ),
            declaration(
                "a.hidden",
                ShapeNode::Struct {
                    attrs: Vec::new(),
                    fields: vec![field("id", leaf("uuid::Uuid", vec![]))],
                },
            ),
        ];
        let unlocked = BTreeSet::from(["a.hidden".to_owned()]);
        let workspace = workspace(&[("jiff", &["0.2.5"]), ("bytes", &["1.0.0", "1.1.0"])]);

        let crates = current(&declarations, &unlocked, &workspace);

        assert_eq!(
            crates,
            BTreeMap::from([
                ("bytes".to_owned(), entry(UNKNOWN_VERSION, &["a.moved"])),
                ("jiff".to_owned(), entry("0.2.5", &["a.created", "a.moved"])),
            ])
        );
    }

    #[test]
    fn the_lock_is_pretty_json_with_the_version_before_the_declarations() {
        let json = to_json(&crates([("bytes", entry("1.10.1", &["b", "a"]))]));

        assert_eq!(
            json,
            "{\n  \"bytes\": {\n    \"version\": \"1.10.1\",\n    \"declarations\": [\n      \
             \"a\",\n      \"b\"\n    ]\n  }\n}\n"
        );
        assert_eq!(
            parse(Path::new("crates.json"), json.as_bytes()).expect("the lock parses back"),
            crates([("bytes", entry("1.10.1", &["a", "b"]))])
        );
    }

    #[test]
    fn each_kind_of_change_is_reported_and_counted() {
        let locked = crates([
            ("gone", entry("1.0.0", &["a"])),
            ("raised", entry("1.0.0", &["a"])),
            ("same", entry("1.0.0", &["a"])),
            ("unsure", entry(UNKNOWN_VERSION, &["a"])),
        ]);
        let current = crates([
            ("new", entry("1.0.0", &["a"])),
            ("raised", entry("1.0.1", &["a", "b"])),
            ("same", entry("1.0.0", &["b"])),
            ("unsure", entry(UNKNOWN_VERSION, &["a"])),
        ]);

        let changes = changes(&locked, &current, &CratePolicies::new());

        assert_eq!(
            changes.text,
            "`gone` is no longer depended on — run `niti lock update`\n\
             `new` is not in crates.json — run `niti lock update`\n\
             `raised` 1.0.0 -> 1.0.1 — declarations depending on it: a, b. Confirm its \
             encoding is unchanged, then run `niti lock update`\n\
             `unsure` unknown -> unknown — declarations depending on it: a. Confirm its \
             encoding is unchanged, then run `niti lock update`\n"
        );
        assert_eq!(changes.changed, 4);
        assert_eq!(changes.errors, 0);
    }

    #[test]
    fn an_error_crate_that_changed_is_counted_and_an_ignored_one_is_not_reported() {
        let locked = crates([
            ("ignored", entry("1.0.0", &["a"])),
            ("strict", entry("1.0.0", &["a"])),
            ("strict_same", entry("1.0.0", &["a"])),
        ]);
        let current = crates([
            ("ignored", entry("2.0.0", &["a"])),
            ("strict", entry("2.0.0", &["a"])),
            ("strict_same", entry("1.0.0", &["a"])),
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
        assert!(changes.text.contains("`strict` 1.0.0 -> 2.0.0"));
        assert_eq!(changes.changed, 1);
        assert_eq!(changes.errors, 1);
    }
}
