//! The lock: one document per declaration in the lock directory, named as
//! `niti shape dump` names it, which `niti lock update` writes and
//! `niti lock check` compares the declarations of the sources with.
//!
//! A declaration is compared by its kind, path, revision, content type and
//! shape; `info` is compared only to note a lock file that `update` would
//! rewrite. A declaration whose path is opted out is neither written,
//! removed nor compared.
//!
//! The function lock beside the documents is not a declaration's; the
//! `functions` module owns it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use niti::{split_file_name, Declaration, FILE_EXTENSION};

use crate::diff;
use crate::documents;
use crate::error::NitiError;
use crate::functions;

/// A file of the lock directory, by the path its name states.
struct LockFile {
    name: String,
    path: String,
    file: PathBuf,
}

/// The declarations of the sources, split by whether they are opted out.
struct Targets<'a> {
    locked: Vec<&'a Declaration>,
    opted_out: usize,
}

/// How a declaration or a lock file stands against the other.
enum Status<'a> {
    Matching,
    /// Only `info` differs, which `update` rewrites; not a mismatch.
    InfoStale,
    /// A declaration without a lock file.
    Unlocked,
    /// A lock file without a declaration.
    Stale,
    OutOfDate {
        locked: u32,
        current: u32,
    },
    ShapeChanged {
        lock: Box<Declaration>,
        current: &'a Declaration,
    },
}

impl Status<'_> {
    fn is_mismatch(&self) -> bool {
        match self {
            Status::Matching | Status::InfoStale => false,
            Status::Unlocked
            | Status::Stale
            | Status::OutOfDate { .. }
            | Status::ShapeChanged { .. } => true,
        }
    }

    /// The report of a declaration at `path`, empty for one that matches.
    fn report(&self, path: &str) -> String {
        match self {
            Status::Matching => String::new(),
            Status::InfoStale => format!("info stale: {path}\n"),
            Status::Unlocked => format!("unlocked: {path} — run niti lock update\n"),
            Status::Stale => format!(
                "stale lock: {path} — declaration removed; run niti lock update if intended\n"
            ),
            Status::OutOfDate { locked, current } => format!(
                "lock out of date: {path} (revision {locked} -> {current}) — run niti lock update\n"
            ),
            Status::ShapeChanged { lock, current } => {
                let mut report = format!(
                    "shape changed without a REVISION bump: {path} (revision {})\n",
                    current.revision()
                );
                if lock.content_type() != current.content_type() {
                    report.push_str(&format!(
                        "content_type: {} -> {}\n",
                        lock.content_type(),
                        current.content_type()
                    ));
                }
                let lock_block = shape_block(lock);
                let current_block = shape_block(current);
                let lock_lines: Vec<&str> = lock_block.lines().collect();
                let current_lines: Vec<&str> = current_block.lines().collect();
                report.push_str(&diff::unified(
                    "lock",
                    &lock_lines,
                    "current",
                    &current_lines,
                ));
                report.push_str("raise REVISION or revert the change, then run niti lock update\n");
                report
            }
        }
    }
}

/// Writes the lock file of every declaration that is not opted out, unless it
/// already holds the same bytes, and removes the lock files of declarations
/// that are gone, each named on stderr.
pub fn update(
    lock_dir: &Path,
    declarations: &[Declaration],
    unlocked: &BTreeSet<String>,
) -> Result<(), NitiError> {
    let targets = targets(declarations, unlocked);
    let existing = list(lock_dir)?;
    let documents = targets
        .locked
        .iter()
        .map(|declaration| Ok((documents::file_name(declaration)?, declaration.to_json())))
        .collect::<Result<BTreeMap<String, String>, NitiError>>()?;

    fs::create_dir_all(lock_dir).map_err(io_error(lock_dir))?;
    let mut written = 0;
    for (name, json) in &documents {
        let file = lock_dir.join(name);
        if read_if_present(&file)?.as_deref() != Some(json.as_bytes()) {
            fs::write(&file, json).map_err(io_error(&file))?;
            written += 1;
        }
    }

    let mut removed = 0;
    for stale in existing
        .iter()
        .filter(|lock_file| !documents.contains_key(&lock_file.name))
        .filter(|lock_file| !unlocked.contains(&lock_file.path))
    {
        fs::remove_file(&stale.file).map_err(io_error(&stale.file))?;
        eprintln!(
            "removed: {} (rows already stored under it can no longer be read by this binary)",
            stale.path
        );
        removed += 1;
    }

    print(&format!(
        "locked: {}, unlocked (opted out): {}, written: {written}, removed: {removed}\n",
        targets.locked.len(),
        targets.opted_out
    ))
}

/// Reports every declaration and lock file that do not match, and returns
/// how many mismatches there are.
pub fn check(
    lock_dir: &Path,
    declarations: &[Declaration],
    unlocked: &BTreeSet<String>,
) -> Result<usize, NitiError> {
    let targets = targets(declarations, unlocked);
    let mut lock_files: BTreeMap<String, LockFile> = list(lock_dir)?
        .into_iter()
        .map(|lock_file| (lock_file.name.clone(), lock_file))
        .collect();

    // By file name, the order `update` and `shape dump` write in.
    let mut statuses: BTreeMap<String, (&str, Status<'_>)> = BTreeMap::new();
    for declaration in &targets.locked {
        let name = documents::file_name(declaration)?;
        let status = match lock_files.remove(&name) {
            None => Status::Unlocked,
            Some(lock_file) => compare(read(&lock_file)?, declaration),
        };
        statuses.insert(name, (declaration.path(), status));
    }
    for (name, lock_file) in &lock_files {
        if !unlocked.contains(&lock_file.path) {
            statuses.insert(name.clone(), (&lock_file.path, Status::Stale));
        }
    }

    let mut text = String::new();
    let mut mismatches = 0;
    for (path, status) in statuses.values() {
        text.push_str(&status.report(path));
        if status.is_mismatch() {
            mismatches += 1;
        }
    }
    text.push_str(&format!(
        "locked: {}, unlocked (opted out): {}, mismatches: {mismatches}\n",
        targets.locked.len(),
        targets.opted_out
    ));
    print(&text)?;
    Ok(mismatches)
}

/// Prints the locked document of every declaration at `path`, its shape as
/// the text tree.
pub fn show(lock_dir: &Path, path: &str) -> Result<(), NitiError> {
    let lock_files: Vec<LockFile> = list(lock_dir)?
        .into_iter()
        .filter(|lock_file| lock_file.path == path)
        .collect();
    if lock_files.is_empty() {
        return Err(NitiError::NotLocked(path.to_owned()));
    }
    let mut text = String::new();
    for lock_file in &lock_files {
        let declaration = read(lock_file)?;
        text.push_str(&format!(
            "{} {}\nrevision: {}\ncontent_type: {}\n{}",
            declaration.kind(),
            declaration.path(),
            declaration.revision(),
            declaration.content_type(),
            shape_block(&declaration)
        ));
    }
    print(&text)
}

/// The one status of a declaration that has a lock file: a revision that
/// differs outranks a shape that differs, which outranks an `info` that
/// differs.
fn compare<'a>(lock: Declaration, current: &'a Declaration) -> Status<'a> {
    if lock.revision() != current.revision() {
        Status::OutOfDate {
            locked: lock.revision(),
            current: current.revision(),
        }
    } else if lock.shape() != current.shape() || lock.content_type() != current.content_type() {
        Status::ShapeChanged {
            lock: Box::new(lock),
            current,
        }
    } else if lock.info() != current.info() {
        Status::InfoStale
    } else {
        Status::Matching
    }
}

fn targets<'a>(declarations: &'a [Declaration], unlocked: &BTreeSet<String>) -> Targets<'a> {
    let (opted_out, locked): (Vec<&Declaration>, Vec<&Declaration>) = declarations
        .iter()
        .partition(|declaration| unlocked.contains(declaration.path()));
    Targets {
        locked,
        opted_out: opted_out.len(),
    }
}

/// `shape:` and, one level below it, the shape's text tree.
fn shape_block(declaration: &Declaration) -> String {
    let mut block = "shape:\n".to_owned();
    for line in declaration.shape().to_text().lines() {
        block.push_str("  ");
        block.push_str(line);
        block.push('\n');
    }
    block
}

/// The `.json` files of the lock directory other than the function lock,
/// ordered by name; none when the directory does not exist.
fn list(lock_dir: &Path) -> Result<Vec<LockFile>, NitiError> {
    let entries = match fs::read_dir(lock_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(lock_dir)(error)),
    };
    let mut lock_files = Vec::new();
    for entry in entries {
        let file = entry.map_err(io_error(lock_dir))?.path();
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(FILE_EXTENSION) || name == functions::LOCK_FILE_NAME {
            continue;
        }
        let (_, path) =
            split_file_name(name).ok_or_else(|| NitiError::LockFileName(file.clone()))?;
        lock_files.push(LockFile {
            name: name.to_owned(),
            path: path.to_owned(),
            file: file.clone(),
        });
    }
    lock_files.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(lock_files)
}

/// The declaration a lock file holds, which must be the one its name states.
fn read(lock_file: &LockFile) -> Result<Declaration, NitiError> {
    let json = fs::read(&lock_file.file).map_err(io_error(&lock_file.file))?;
    let declaration: Declaration =
        serde_json::from_slice(&json).map_err(|source| NitiError::LockFile {
            path: lock_file.file.clone(),
            source,
        })?;
    if declaration.file_name() != lock_file.name {
        return Err(NitiError::LockFileMismatch {
            path: lock_file.file.clone(),
            holds: format!("{} {}", declaration.kind(), declaration.path()),
        });
    }
    Ok(declaration)
}

pub fn read_if_present(file: &Path) -> Result<Option<Vec<u8>>, NitiError> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(file)(error)),
    }
}

pub fn print(text: &str) -> Result<(), NitiError> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .map_err(NitiError::stdout)?;
    stdout.flush().map_err(NitiError::stdout)
}

pub fn io_error(path: &Path) -> impl FnOnce(io::Error) -> NitiError {
    let path = path.to_path_buf();
    move |source| NitiError::Io { path, source }
}
