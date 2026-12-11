//! The function lock: `functions.json` in the lock directory, one JSON object
//! from the path of each function `[lock] functions` declares to the hash of
//! its source text, which `niti lock update` writes and `niti lock check`
//! compares the functions of the sources with.
//!
//! Only the declared function's own text is hashed, not the functions it
//! calls, and only a function of the workspace can be: the body of any other
//! is not read.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use niti::{FunctionHash, FunctionPath};

use crate::error::{FunctionProblem, NitiError};
use crate::lock::{io_error, print, read_if_present};

/// The name of the function lock in the lock directory.
pub const LOCK_FILE_NAME: &str = "functions.json";

/// The declared paths, each of which must be in a form `niti` reads and in a
/// crate of the workspace; every path that is not is reported at once.
pub fn declared(
    paths: &BTreeSet<String>,
    workspace_crates: &[String],
) -> Result<Vec<FunctionPath>, NitiError> {
    let mut declared = Vec::with_capacity(paths.len());
    let mut problems = Vec::new();
    for path in paths {
        match FunctionPath::parse(path) {
            Err(reason) => problems.push(FunctionProblem::Malformed {
                path: path.clone(),
                reason,
            }),
            Ok(function)
                if !workspace_crates
                    .iter()
                    .any(|name| name == function.crate_name()) =>
            {
                problems.push(FunctionProblem::OutsideWorkspace(path.clone()));
            }
            Ok(function) => declared.push(function),
        }
    }
    if problems.is_empty() {
        Ok(declared)
    } else {
        Err(NitiError::Functions(problems))
    }
}

/// The hash of each declared function by path, from what every compilation
/// found: each path must name exactly one function of the workspace.
pub fn hashes(
    declared: &[FunctionPath],
    found: Vec<FunctionHash>,
) -> Result<BTreeMap<String, String>, NitiError> {
    let mut by_path: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for hash in found {
        by_path.entry(hash.path).or_default().push(hash.sha256);
    }
    let mut hashes = BTreeMap::new();
    let mut problems = Vec::new();
    for function in declared {
        let path = function.as_str();
        match by_path.remove(path).as_deref() {
            None => problems.push(FunctionProblem::Unresolved(path.to_owned())),
            Some([sha256]) => {
                hashes.insert(path.to_owned(), sha256.clone());
            }
            Some(several) => problems.push(FunctionProblem::Ambiguous {
                path: path.to_owned(),
                found: several.len(),
            }),
        }
    }
    if problems.is_empty() {
        Ok(hashes)
    } else {
        Err(NitiError::Functions(problems))
    }
}

/// Writes `hashes` as the function lock unless it already holds the same
/// bytes, and removes the lock when no function is declared, each hash that
/// is dropped named on stderr.
pub fn update(lock_dir: &Path, hashes: &BTreeMap<String, String>) -> Result<(), NitiError> {
    let file = lock_dir.join(LOCK_FILE_NAME);
    let current = read_if_present(&file)?;
    let locked = match &current {
        Some(bytes) => parse(&file, bytes)?,
        None => BTreeMap::new(),
    };

    if hashes.is_empty() {
        if current.is_some() {
            fs::remove_file(&file).map_err(io_error(&file))?;
        }
    } else {
        let json = to_json(hashes);
        if current.as_deref() != Some(json.as_bytes()) {
            fs::create_dir_all(lock_dir).map_err(io_error(lock_dir))?;
            fs::write(&file, json).map_err(io_error(&file))?;
        }
    }

    let written = hashes
        .iter()
        .filter(|(path, sha256)| locked.get(*path) != Some(*sha256))
        .count();
    let mut removed = 0;
    for path in locked.keys().filter(|path| !hashes.contains_key(*path)) {
        eprintln!("removed function hash: {path}");
        removed += 1;
    }
    if hashes.is_empty() && locked.is_empty() {
        return Ok(());
    }
    print(&format!(
        "functions: {}, written: {written}, removed: {removed}\n",
        hashes.len()
    ))
}

/// Reports every declared function whose hash differs from the lock's or is
/// not in it, and every hash in the lock of a function no longer declared,
/// and returns how many there are.
pub fn check(lock_dir: &Path, hashes: &BTreeMap<String, String>) -> Result<usize, NitiError> {
    let file = lock_dir.join(LOCK_FILE_NAME);
    let locked = match read_if_present(&file)? {
        Some(bytes) => parse(&file, &bytes)?,
        None => BTreeMap::new(),
    };
    if hashes.is_empty() && locked.is_empty() {
        return Ok(0);
    }

    let mut reports: BTreeMap<&str, String> = BTreeMap::new();
    for (path, sha256) in hashes {
        match locked.get(path) {
            None => {
                reports.insert(
                    path,
                    format!("unhashed function: {path} — run niti lock update\n"),
                );
            }
            Some(locked) if locked != sha256 => {
                reports.insert(
                    path,
                    format!(
                        "hashed function changed: {path} — raise REVISION if the bytes it \
                         decides change, then run niti lock update\n"
                    ),
                );
            }
            Some(_) => {}
        }
    }
    for path in locked.keys().filter(|path| !hashes.contains_key(*path)) {
        reports.insert(path, format!("stale function hash: {path}\n"));
    }

    let mismatches = reports.len();
    let mut text: String = reports.into_values().collect();
    text.push_str(&format!(
        "functions: {}, mismatches: {mismatches}\n",
        hashes.len()
    ));
    print(&text)?;
    Ok(mismatches)
}

/// The lock as serde_json pretty-prints it, its keys sorted, followed by one
/// LF.
fn to_json(hashes: &BTreeMap<String, String>) -> String {
    let mut json = serde_json::to_string_pretty(hashes).expect("a map of strings serializes");
    json.push('\n');
    json
}

fn parse(file: &Path, bytes: &[u8]) -> Result<BTreeMap<String, String>, NitiError> {
    serde_json::from_slice(bytes).map_err(|source| NitiError::FunctionsLock {
        path: file.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> FunctionPath {
        FunctionPath::parse(text).expect("a function path")
    }

    fn found(path: &str, sha256: &str) -> FunctionHash {
        FunctionHash {
            path: path.to_owned(),
            sha256: sha256.to_owned(),
        }
    }

    fn problems(error: NitiError) -> Vec<FunctionProblem> {
        match error {
            NitiError::Functions(problems) => problems,
            other => panic!("not a function problem: {other}"),
        }
    }

    #[test]
    fn a_path_found_once_is_hashed() {
        let hashes = hashes(
            &[path("a::f"), path("a::g")],
            vec![found("a::g", "2"), found("a::f", "1")],
        )
        .expect("every path is found once");

        assert_eq!(
            hashes,
            BTreeMap::from([
                ("a::f".to_owned(), "1".to_owned()),
                ("a::g".to_owned(), "2".to_owned()),
            ])
        );
    }

    #[test]
    fn every_path_found_never_or_more_than_once_is_reported() {
        let error = hashes(
            &[path("a::f"), path("a::g"), path("a::h")],
            vec![found("a::g", "2"), found("a::h", "3"), found("a::h", "3")],
        )
        .expect_err("a::f is not found and a::h twice");

        let problems = problems(error);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            matches!(&problems[0], FunctionProblem::Unresolved(path) if path == "a::f"),
            "{problems:?}"
        );
        assert!(
            matches!(
                &problems[1],
                FunctionProblem::Ambiguous { path, found: 2 } if path == "a::h"
            ),
            "{problems:?}"
        );
    }

    #[test]
    fn every_malformed_path_and_path_outside_the_workspace_is_reported() {
        let paths = BTreeSet::from(["a::f".to_owned(), "b::g".to_owned(), "a::f<T>".to_owned()]);

        let error = declared(&paths, &["a".to_owned()]).expect_err("two paths are refused");

        let problems = problems(error);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            matches!(&problems[0], FunctionProblem::Malformed { path, .. } if path == "a::f<T>"),
            "{problems:?}"
        );
        assert!(
            matches!(&problems[1], FunctionProblem::OutsideWorkspace(path) if path == "b::g"),
            "{problems:?}"
        );
    }
}
