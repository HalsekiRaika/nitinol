//! The lock: one document per declaration in the lock directory, at
//! `<crate>/<kind>/<path>.json` as `niti shape dump --out` writes it, which
//! `niti lock update` writes and `niti lock check` compares the declarations
//! of the sources with.
//!
//! A lock file is known by the kind and path of the document it holds, which
//! must be those its kind's directory and its name state; the crate's
//! directory only sorts the files. A declaration is compared by its kind,
//! path, revision, content type and shape; the crate and `info` are compared
//! only to note a lock file that `update` would move or rewrite. A
//! declaration whose path is opted out is neither written, removed nor
//! compared.
//!
//! The function locks beside the documents are not a declaration's; the
//! `functions` module owns them.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::{Declaration, Kind};

use crate::cli::diff;
use crate::cli::documents;
use crate::cli::error::NitiError;
use crate::cli::layout::{self, io_error, read_if_present};

/// A declaration by its kind and file name, `<path>.json`: what a lock file
/// is known by, in the order `update` and `shape dump` write in.
type Key = (Kind, String);

/// A lock file and the document it holds.
struct Locked {
    /// The crate whose directory the file is in.
    crate_name: String,
    file: PathBuf,
    declaration: Declaration,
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
    /// The lock file is in the directory of another crate than the one now
    /// declaring it, which `update` moves it from; not a mismatch.
    Moved {
        from: String,
        to: &'a str,
    },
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
            Status::Matching | Status::InfoStale | Status::Moved { .. } => false,
            Status::Unlocked
            | Status::Stale
            | Status::OutOfDate { .. }
            | Status::ShapeChanged { .. } => true,
        }
    }

    /// The report of the declaration of `kind` at `path`, empty for one that
    /// matches.
    fn report(&self, kind: Kind, path: &str) -> String {
        match self {
            Status::Matching => String::new(),
            Status::InfoStale => format!("info stale: {path}\n"),
            Status::Moved { from, to } => {
                format!("moved: {kind} {path} ({from} -> {to}) — run niti lock update\n")
            }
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
/// that are gone, each named on stderr. The lock file of a declaration now in
/// another crate is moved to that crate's directory, which is neither named
/// nor counted as removed. A directory left empty is removed.
pub fn update(
    lock_dir: &Path,
    declarations: &[Declaration],
    unlocked: &BTreeSet<String>,
) -> Result<(), NitiError> {
    let targets = targets(declarations, unlocked);
    let existing = locked(lock_dir)?;
    let documents = targets
        .locked
        .iter()
        .map(|declaration| {
            let file = lock_dir.join(documents::relative_path(declaration)?);
            Ok((
                key(declaration),
                (*declaration, file, declaration.to_json()),
            ))
        })
        .collect::<Result<BTreeMap<Key, (&Declaration, PathBuf, String)>, NitiError>>()?;

    fs::create_dir_all(lock_dir).map_err(io_error(lock_dir))?;
    let mut written = 0;
    for (_, file, json) in documents.values() {
        if read_if_present(file)?.as_deref() != Some(json.as_bytes()) {
            layout::write(file, json)?;
            written += 1;
        }
    }

    let mut removed = 0;
    for (key, lock) in &existing {
        match documents.get(key) {
            Some((declaration, ..)) if declaration.info().crate_name == lock.crate_name => {}
            Some(_) => layout::remove(lock_dir, &lock.file)?,
            None if unlocked.contains(lock.declaration.path()) => {}
            None => {
                layout::remove(lock_dir, &lock.file)?;
                eprintln!(
                    "removed: {} (rows already stored under it can no longer be read by this binary)",
                    lock.declaration.path()
                );
                removed += 1;
            }
        }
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
    let mut existing = locked(lock_dir)?;

    let mut statuses: BTreeMap<Key, (&str, Status<'_>)> = BTreeMap::new();
    for declaration in &targets.locked {
        // A declaration `update` could not write fails the check as well.
        documents::relative_path(declaration)?;
        let key = key(declaration);
        let status = match existing.remove(&key) {
            None => Status::Unlocked,
            Some(lock) => compare(lock, declaration),
        };
        statuses.insert(key, (declaration.path(), status));
    }
    for (key, lock) in &existing {
        if !unlocked.contains(lock.declaration.path()) {
            statuses.insert(key.clone(), (lock.declaration.path(), Status::Stale));
        }
    }

    let mut text = String::new();
    let mut mismatches = 0;
    for ((kind, _), (path, status)) in &statuses {
        text.push_str(&status.report(*kind, path));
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
    let declarations: Vec<Declaration> = locked(lock_dir)?
        .into_values()
        .map(|lock| lock.declaration)
        .filter(|declaration| declaration.path() == path)
        .collect();
    if declarations.is_empty() {
        return Err(NitiError::NotLocked(path.to_owned()));
    }
    let mut text = String::new();
    for declaration in &declarations {
        text.push_str(&format!(
            "{} {}\nrevision: {}\ncontent_type: {}\n{}",
            declaration.kind(),
            declaration.path(),
            declaration.revision(),
            declaration.content_type(),
            shape_block(declaration)
        ));
    }
    print(&text)
}

/// The one status of a declaration that has a lock file: a revision that
/// differs outranks a shape that differs, which outranks a crate that
/// differs, which outranks an `info` that differs.
fn compare<'a>(lock: Locked, current: &'a Declaration) -> Status<'a> {
    let Locked {
        crate_name,
        declaration: lock,
        ..
    } = lock;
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
    } else if crate_name != current.info().crate_name {
        Status::Moved {
            from: crate_name,
            to: &current.info().crate_name,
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

fn key(declaration: &Declaration) -> Key {
    (declaration.kind(), declaration.file_name())
}

/// Every lock file of the lock directory, by the key of the document it
/// holds. A document whose kind or file name is not that of the file, and a
/// key held by two files, fail the reading.
fn locked(lock_dir: &Path) -> Result<BTreeMap<Key, Locked>, NitiError> {
    let mut locked: BTreeMap<Key, Locked> = BTreeMap::new();
    for document in layout::list(lock_dir)?.documents {
        let declaration = read(&document.file)?;
        if declaration.kind() != document.kind || declaration.file_name() != document.file_name {
            return Err(NitiError::LockFileMismatch {
                path: document.file,
                holds: identity(&declaration),
            });
        }
        match locked.entry(key(&declaration)) {
            Entry::Occupied(first) => {
                return Err(NitiError::DuplicateLockFile {
                    identity: identity(&declaration),
                    first: first.get().file.clone(),
                    second: document.file,
                })
            }
            Entry::Vacant(slot) => {
                slot.insert(Locked {
                    crate_name: document.crate_name,
                    file: document.file,
                    declaration,
                });
            }
        }
    }
    Ok(locked)
}

/// `<kind> <path>`.
fn identity(declaration: &Declaration) -> String {
    format!("{} {}", declaration.kind(), declaration.path())
}

fn read(file: &Path) -> Result<Declaration, NitiError> {
    let json = fs::read(file).map_err(io_error(file))?;
    serde_json::from_slice(&json).map_err(|source| NitiError::LockFile {
        path: file.to_path_buf(),
        source,
    })
}

pub fn print(text: &str) -> Result<(), NitiError> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .map_err(NitiError::stdout)?;
    stdout.flush().map_err(NitiError::stdout)
}
