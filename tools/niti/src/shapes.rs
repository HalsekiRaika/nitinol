//! The files `niti-driver` writes, one per crate, and `niti` reads back.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::document::Kind;

/// A rendered document, with the kind and path it is filed under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapeFile {
    pub kind: Kind,
    pub path: String,
    pub document: String,
}

impl ShapeFile {
    /// `<kind>.<path>.shape`.
    pub fn file_name(&self) -> String {
        format!("{}.{}.shape", self.kind, self.path)
    }
}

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
    /// Two declarations are filed under one name.
    DuplicateDeclaration {
        file_name: String,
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
            ShapesError::DuplicateDeclaration { file_name } => {
                write!(f, "two declarations are both written as {file_name}")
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
    files: &[ShapeFile],
) -> Result<(), ShapesError> {
    let path = dir.join(format!("{crate_name}.json"));
    let json = serde_json::to_vec(files).map_err(|source| ShapesError::Json {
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

/// Every document written into `dir`, ordered by file name.
pub fn read_shapes(dir: &Path) -> Result<Vec<ShapeFile>, ShapesError> {
    let io_error = |path: &Path| {
        let path = path.to_path_buf();
        move |source| ShapesError::Io { path, source }
    };
    let mut by_name = BTreeMap::new();
    for entry in fs::read_dir(dir).map_err(io_error(dir))? {
        let path = entry.map_err(io_error(dir))?.path();
        let json = fs::read(&path).map_err(io_error(&path))?;
        let files: Vec<ShapeFile> =
            serde_json::from_slice(&json).map_err(|source| ShapesError::Json {
                path: path.clone(),
                source,
            })?;
        for file in files {
            let file_name = file.file_name();
            if by_name.insert(file_name.clone(), file).is_some() {
                return Err(ShapesError::DuplicateDeclaration { file_name });
            }
        }
    }
    Ok(by_name.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape_file(path: &str) -> ShapeFile {
        ShapeFile {
            kind: Kind::Event,
            path: path.to_owned(),
            document: format!("event {path}\n"),
        }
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
    fn documents_of_every_crate_are_read_back_ordered_by_file_name() {
        let dir = scratch("ordered");
        write_crate_shapes(&dir, "b", &[shape_file("z.y.X"), shape_file("a.b.C")])
            .expect("write b");
        write_crate_shapes(&dir, "a", &[shape_file("m.n.O")]).expect("write a");

        let read = read_shapes(&dir).expect("read");

        assert_eq!(
            read,
            vec![
                shape_file("a.b.C"),
                shape_file("m.n.O"),
                shape_file("z.y.X")
            ]
        );
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    #[test]
    fn a_crate_name_written_twice_is_refused() {
        let dir = scratch("twice");
        write_crate_shapes(&dir, "a", &[shape_file("a.b.C")]).expect("write a");

        let second = write_crate_shapes(&dir, "a", &[shape_file("d.e.F")]);

        assert!(matches!(second, Err(ShapesError::CrateWrittenTwice { .. })));
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }

    #[test]
    fn one_file_name_from_two_crates_is_refused() {
        let dir = scratch("duplicate");
        write_crate_shapes(&dir, "a", &[shape_file("a.b.C")]).expect("write a");
        write_crate_shapes(&dir, "b", &[shape_file("a.b.C")]).expect("write b");

        let read = read_shapes(&dir);

        assert!(matches!(
            read,
            Err(ShapesError::DuplicateDeclaration { file_name }) if file_name == "event.a.b.C.shape"
        ));
        fs::remove_dir_all(&dir).expect("remove the scratch directory");
    }
}
