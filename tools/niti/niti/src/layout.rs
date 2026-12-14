//! The lock directory: `crates.json` and a directory per crate, named by the
//! crate name the crate is compiled under. A crate's directory holds its
//! `functions.json` and a directory per kind of declaration, which holds one
//! `<path>.json` document per declaration.
//!
//! Nothing else has a place in it: any other file or directory stops a lock
//! command rather than being passed over.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use niti_internal::{Kind, FILE_EXTENSION};

use crate::error::NitiError;

/// The lock of the crates from outside the workspace that the locked
/// declarations depend on, beside the crates' directories.
pub const CRATES_FILE: &str = "crates.json";

/// The function lock in a crate's directory.
const FUNCTIONS_FILE: &str = "functions.json";

/// What the lock directory holds.
pub struct Layout {
    /// Ordered by crate, then kind, then file name.
    pub documents: Vec<DocumentFile>,
    /// The function lock of each crate that has one, by crate name.
    pub function_locks: BTreeMap<String, PathBuf>,
}

/// A `.json` file in the directory of a kind.
pub struct DocumentFile {
    pub crate_name: String,
    pub kind: Kind,
    pub file_name: String,
    pub file: PathBuf,
}

/// An entry of a directory, by a name that is UTF-8.
struct Entry {
    name: String,
    path: PathBuf,
    file_type: fs::FileType,
}

/// Everything the lock directory holds, nothing when it does not exist. The
/// first entry that has no place in it, in name order, fails the listing.
pub fn list(lock_dir: &Path) -> Result<Layout, NitiError> {
    let mut layout = Layout {
        documents: Vec::new(),
        function_locks: BTreeMap::new(),
    };
    match fs::metadata(lock_dir) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(layout),
        Err(error) => return Err(io_error(lock_dir)(error)),
    }
    for entry in entries(lock_dir)? {
        if entry.file_type.is_dir() {
            list_crate(&entry, &mut layout)?;
        } else if !(entry.file_type.is_file() && entry.name == CRATES_FILE) {
            return Err(NitiError::UnexpectedLockEntry(entry.path));
        }
    }
    Ok(layout)
}

fn list_crate(crate_dir: &Entry, layout: &mut Layout) -> Result<(), NitiError> {
    for entry in entries(&crate_dir.path)? {
        if entry.file_type.is_file() && entry.name == FUNCTIONS_FILE {
            layout
                .function_locks
                .insert(crate_dir.name.clone(), entry.path);
            continue;
        }
        let kind = Kind::named(&entry.name)
            .filter(|_| entry.file_type.is_dir())
            .ok_or_else(|| NitiError::UnexpectedLockEntry(entry.path.clone()))?;
        for document in entries(&entry.path)? {
            if !(document.file_type.is_file() && document.name.ends_with(FILE_EXTENSION)) {
                return Err(NitiError::UnexpectedLockEntry(document.path));
            }
            layout.documents.push(DocumentFile {
                crate_name: crate_dir.name.clone(),
                kind,
                file_name: document.name,
                file: document.path,
            });
        }
    }
    Ok(())
}

/// The entries of `dir` in name order. A symbolic link is taken as neither a
/// file nor a directory, and a name that is not UTF-8 has no place in the
/// lock directory.
fn entries(dir: &Path) -> Result<Vec<Entry>, NitiError> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(io_error(dir))? {
        let entry = entry.map_err(io_error(dir))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(io_error(&path))?;
        let Ok(name) = entry.file_name().into_string() else {
            return Err(NitiError::UnexpectedLockEntry(path));
        };
        entries.push(Entry {
            name,
            path,
            file_type,
        });
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}

/// Where the crates' lock is.
pub fn crates_file(lock_dir: &Path) -> PathBuf {
    lock_dir.join(CRATES_FILE)
}

/// Where the function lock of `crate_name` is.
pub fn functions_file(lock_dir: &Path, crate_name: &str) -> PathBuf {
    lock_dir.join(crate_name).join(FUNCTIONS_FILE)
}

/// Writes `contents` to `file`, creating the directories it is in.
pub fn write(file: &Path, contents: &str) -> Result<(), NitiError> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(io_error(dir))?;
    }
    fs::write(file, contents).map_err(io_error(file))
}

/// Removes `file`, a file under `lock_dir`, and each directory it leaves
/// empty up to `lock_dir`, which stays.
pub fn remove(lock_dir: &Path, file: &Path) -> Result<(), NitiError> {
    fs::remove_file(file).map_err(io_error(file))?;
    for dir in file.ancestors().skip(1).take_while(|dir| *dir != lock_dir) {
        match fs::remove_dir(dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => break,
            Err(error) => return Err(io_error(dir)(error)),
        }
    }
    Ok(())
}

pub fn read_if_present(file: &Path) -> Result<Option<Vec<u8>>, NitiError> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(file)(error)),
    }
}

pub fn io_error(path: &Path) -> impl FnOnce(io::Error) -> NitiError {
    let path = path.to_path_buf();
    move |source| NitiError::Io { path, source }
}
