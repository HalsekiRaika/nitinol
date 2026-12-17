//! The files `niti-driver` writes, the declarations and the crates their
//! leaves are of one per crate and the function hashes one per compilation,
//! and `niti` reads back.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::document::Declaration;
use crate::functions::FunctionHash;

#[derive(Debug)]
pub enum ShapesError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    /// Two compilations of one crate name both declared something; one would
    /// otherwise hide the other's declarations.
    CrateWrittenTwice {
        path: PathBuf,
    },
    /// Two declarations of one kind and path.
    DuplicateDeclaration {
        identity: String,
    },
}

impl fmt::Display for ShapesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShapesError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            ShapesError::Json { path, source } => write!(f, "{}: {source}", path.display()),
            ShapesError::CrateWrittenTwice { path } => write!(
                f,
                "{} was already written by another compilation of the same crate name",
                path.display()
            ),
            ShapesError::DuplicateDeclaration { identity } => {
                write!(f, "two declarations are both {identity}")
            }
        }
    }
}

impl std::error::Error for ShapesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ShapesError::Io { source, .. } => Some(source),
            ShapesError::Json { source, .. } => Some(source),
            ShapesError::CrateWrittenTwice { .. } | ShapesError::DuplicateDeclaration { .. } => {
                None
            }
        }
    }
}

/// Writes `dir/<crate_name>.json`, which must not exist yet.
pub fn write_crate_shapes(
    dir: &Path,
    crate_name: &str,
    declarations: &[Declaration],
) -> Result<(), ShapesError> {
    write_new(dir.join(format!("{crate_name}.json")), declarations)
}

/// A crate outside the workspace a leaf of a declaration's shape is of: its
/// name and the artifact the compiler read it from, which tells apart two
/// crates of one name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrateArtifact {
    pub name: String,
    pub artifact: PathBuf,
}

/// The crates each declaration has a leaf of, by the declaration's path.
pub type LeafCrates = BTreeMap<String, BTreeSet<CrateArtifact>>;

/// Writes `dir/<crate_name>.json`, which must not exist yet.
pub fn write_crate_artifacts(
    dir: &Path,
    crate_name: &str,
    leaf_crates: &LeafCrates,
) -> Result<(), ShapesError> {
    write_new(dir.join(format!("{crate_name}.json")), leaf_crates)
}

/// The crates of every declaration written into `dir`, those of one path in
/// two files together.
pub fn read_crate_artifacts(dir: &Path) -> Result<LeafCrates, ShapesError> {
    let mut leaf_crates = LeafCrates::new();
    for path in files(dir)? {
        for (declaration, crates) in read_json::<LeafCrates>(&path)? {
            leaf_crates.entry(declaration).or_default().extend(crates);
        }
    }
    Ok(leaf_crates)
}

/// Writes `dir/<crate_name>-<compilation>.json`, which must not exist yet.
///
/// `compilation` tells apart the compilations that share a crate name, such
/// as a library and a binary of one package: each resolves the paths of its
/// own crate name, and `niti` counts what they all found.
pub fn write_compilation_functions(
    dir: &Path,
    crate_name: &str,
    compilation: u64,
    hashes: &[FunctionHash],
) -> Result<(), ShapesError> {
    write_new(
        dir.join(format!("{crate_name}-{compilation:016x}.json")),
        hashes,
    )
}

/// Every function hash written into `dir`, as many times as it was written.
pub fn read_functions(dir: &Path) -> Result<Vec<FunctionHash>, ShapesError> {
    let mut hashes = Vec::new();
    for path in files(dir)? {
        hashes.extend(read_json::<Vec<FunctionHash>>(&path)?);
    }
    Ok(hashes)
}

fn write_new<T: Serialize + ?Sized>(path: PathBuf, value: &T) -> Result<(), ShapesError> {
    let json = serde_json::to_vec(value).map_err(|source| ShapesError::Json {
        path: path.clone(),
        source,
    })?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                ShapesError::CrateWrittenTwice { path: path.clone() }
            } else {
                ShapesError::Io {
                    path: path.clone(),
                    source,
                }
            }
        })?;
    file.write_all(&json)
        .map_err(|source| ShapesError::Io { path, source })
}

/// Every declaration written into `dir`, ordered by kind and then by file
/// name: the order of `<kind>.<path>.json`, as no kind's name followed by `.`
/// starts another's.
pub fn read_shapes(dir: &Path) -> Result<Vec<Declaration>, ShapesError> {
    let mut by_kind_and_name = BTreeMap::new();
    for path in files(dir)? {
        for declaration in read_json::<Vec<Declaration>>(&path)? {
            let key = (declaration.kind(), declaration.file_name());
            if let Some(other) = by_kind_and_name.insert(key, declaration) {
                return Err(ShapesError::DuplicateDeclaration {
                    identity: format!("{} {}", other.kind(), other.path()),
                });
            }
        }
    }
    Ok(by_kind_and_name.into_values().collect())
}

fn files(dir: &Path) -> Result<Vec<PathBuf>, ShapesError> {
    fs::read_dir(dir)
        .map_err(io_error(dir))?
        .map(|entry| Ok(entry.map_err(io_error(dir))?.path()))
        .collect()
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, ShapesError> {
    let json = fs::read(path).map_err(io_error(path))?;
    serde_json::from_slice(&json).map_err(|source| ShapesError::Json {
        path: path.to_path_buf(),
        source,
    })
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> ShapesError {
    let path = path.to_path_buf();
    move |source| ShapesError::Io { path, source }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Info, Kind};
    use crate::shape::ShapeNode;

    fn declaration(path: &str) -> Declaration {
        Declaration::new(
            Kind::Event,
            path.to_owned(),
            1,
            "text/plain".to_owned(),
            ShapeNode::Prim {
                name: "u8".to_owned(),
            },
            Info {
                type_path: "x::Y".to_owned(),
                codec: "x::C".to_owned(),
                crate_name: "x".to_owned(),
                serialize: "absent".to_owned(),
                deserialize: "absent".to_owned(),
            },
        )
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("niti-shapes-{}-{name}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("remove a previous scratch directory");
        }
        fs::create_dir_all(&dir).expect("create a scratch directory");
        dir
    }

    #[test]
    fn documents_of_every_crate_are_read_back_ordered_by_path() {
        let dir = scratch("ordered");
        write_crate_shapes(&dir, "b", &[declaration("z.y.X"), declaration("a.b.C")])
            .expect("write b");
        write_crate_shapes(&dir, "a", &[declaration("m.n.O")]).expect("write a");

        let read = read_shapes(&dir).expect("read");

        assert_eq!(
            read,
            vec![
                declaration("a.b.C"),
                declaration("m.n.O"),
                declaration("z.y.X")
            ]
        );
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    #[test]
    fn a_crate_name_written_twice_is_refused() {
        let dir = scratch("twice");
        write_crate_shapes(&dir, "a", &[declaration("a.b.C")]).expect("write a");

        let second = write_crate_shapes(&dir, "a", &[declaration("d.e.F")]);

        assert!(matches!(second, Err(ShapesError::CrateWrittenTwice { .. })));
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    #[test]
    fn one_kind_and_path_from_two_crates_is_refused() {
        let dir = scratch("duplicate");
        write_crate_shapes(&dir, "a", &[declaration("a.b.C")]).expect("write a");
        write_crate_shapes(&dir, "b", &[declaration("a.b.C")]).expect("write b");

        let read = read_shapes(&dir);

        assert!(matches!(
            read,
            Err(ShapesError::DuplicateDeclaration { identity }) if identity == "event a.b.C"
        ));
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    fn artifact(name: &str, artifact: &str) -> CrateArtifact {
        CrateArtifact {
            name: name.to_owned(),
            artifact: PathBuf::from(artifact),
        }
    }

    #[test]
    fn crates_of_one_declaration_path_in_two_files_are_read_back_together() {
        let dir = scratch("crates");
        let a = LeafCrates::from([
            (
                "a.b.C".to_owned(),
                BTreeSet::from([
                    artifact("jiff", "/deps/libjiff-1.rmeta"),
                    artifact("jiff", "/deps/libjiff-2.rmeta"),
                ]),
            ),
            ("a.b.D".to_owned(), BTreeSet::new()),
        ]);
        let b = LeafCrates::from([(
            "a.b.C".to_owned(),
            BTreeSet::from([
                artifact("jiff", "/deps/libjiff-2.rmeta"),
                artifact("bytes", "/deps/libbytes-1.rmeta"),
            ]),
        )]);
        write_crate_artifacts(&dir, "a", &a).expect("write a");
        write_crate_artifacts(&dir, "b", &b).expect("write b");

        let read = read_crate_artifacts(&dir).expect("read");

        assert_eq!(
            read,
            LeafCrates::from([
                (
                    "a.b.C".to_owned(),
                    BTreeSet::from([
                        artifact("bytes", "/deps/libbytes-1.rmeta"),
                        artifact("jiff", "/deps/libjiff-1.rmeta"),
                        artifact("jiff", "/deps/libjiff-2.rmeta"),
                    ]),
                ),
                ("a.b.D".to_owned(), BTreeSet::new()),
            ])
        );
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    #[test]
    fn crates_of_a_crate_name_written_twice_are_refused() {
        let dir = scratch("crates-twice");
        write_crate_artifacts(&dir, "a", &LeafCrates::new()).expect("write a");

        let second = write_crate_artifacts(&dir, "a", &LeafCrates::new());

        assert!(matches!(second, Err(ShapesError::CrateWrittenTwice { .. })));
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    #[test]
    fn functions_of_two_compilations_of_one_crate_name_are_all_read_back() {
        let dir = scratch("functions");
        let lib = FunctionHash::of_source("a::f".to_owned(), "fn f() {}");
        let bin = FunctionHash::of_source("a::f".to_owned(), "fn f() { 1 }");
        write_compilation_functions(&dir, "a", 1, std::slice::from_ref(&lib)).expect("write lib");
        write_compilation_functions(&dir, "a", 2, std::slice::from_ref(&bin)).expect("write bin");

        let mut read = read_functions(&dir).expect("read");

        read.sort_by(|left, right| left.sha256.cmp(&right.sha256));
        let mut expected = vec![lib, bin];
        expected.sort_by(|left, right| left.sha256.cmp(&right.sha256));
        assert_eq!(read, expected);
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }
}
