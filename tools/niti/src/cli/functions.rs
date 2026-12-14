//! The function locks: a `functions.json` in the directory of each crate
//! that defines a function `[lock] functions` declares, one JSON object from
//! the path of each such function of the crate to the hash of its source
//! text, which `niti lock update` writes and `niti lock check` compares the
//! functions of the sources with.
//!
//! Only the declared function's own text is hashed, not the functions it
//! calls, and only a function of the workspace can be: the body of any other
//! is not read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::{FunctionHash, FunctionPath};

use crate::cli::config::PackageConfig;
use crate::cli::error::{FunctionProblem, NitiError};
use crate::cli::layout::{self, read_if_present};
use crate::cli::lock::print;

/// The hash of each function by path.
type Hashes = BTreeMap<String, String>;

/// The paths every package declares, each of which must be in a form `niti`
/// reads and in a crate of its package; every path that is not is reported
/// at once.
pub fn declared(configs: &[PackageConfig<'_>]) -> Result<Vec<FunctionPath>, NitiError> {
    let mut declared = Vec::new();
    let mut problems = Vec::new();
    for config in configs {
        for path in &config.functions {
            match FunctionPath::parse(path) {
                Err(reason) => problems.push(FunctionProblem::Malformed {
                    path: path.clone(),
                    reason,
                }),
                Ok(function)
                    if !config
                        .package
                        .crate_names
                        .iter()
                        .any(|name| name == function.crate_name()) =>
                {
                    problems.push(FunctionProblem::NotOfPackage {
                        path: path.clone(),
                        file: config.file.clone(),
                        package: config.package.name.clone(),
                    });
                }
                Ok(function) => declared.push(function),
            }
        }
    }
    if problems.is_empty() {
        Ok(declared)
    } else {
        Err(NitiError::Functions(problems))
    }
}

/// The hash of each declared function by crate and path, from what every
/// compilation found: each path must name exactly one function of the
/// workspace.
pub fn hashes(
    declared: &[FunctionPath],
    found: Vec<FunctionHash>,
) -> Result<BTreeMap<String, Hashes>, NitiError> {
    let mut by_path: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for hash in found {
        by_path.entry(hash.path).or_default().push(hash.sha256);
    }
    let mut hashes: BTreeMap<String, Hashes> = BTreeMap::new();
    let mut problems = Vec::new();
    for function in declared {
        let path = function.as_str();
        match by_path.remove(path).as_deref() {
            None => problems.push(FunctionProblem::Unresolved(path.to_owned())),
            Some([sha256]) => {
                hashes
                    .entry(function.crate_name().to_owned())
                    .or_default()
                    .insert(path.to_owned(), sha256.clone());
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

/// Writes the hashes of each crate as its function lock unless it already
/// holds the same bytes, and removes the function lock of a crate with no
/// function declared, each hash that is dropped named on stderr.
pub fn update(lock_dir: &Path, hashes: &BTreeMap<String, Hashes>) -> Result<(), NitiError> {
    let mut written = 0;
    let mut removed = 0;
    let mut any_locked = false;
    for crate_name in crates(lock_dir, hashes)? {
        let file = layout::functions_file(lock_dir, &crate_name);
        let current = read_if_present(&file)?;
        let locked = match &current {
            Some(bytes) => parse(&file, bytes)?,
            None => Hashes::new(),
        };
        let crate_hashes = hashes.get(&crate_name);

        match crate_hashes {
            None => {
                if current.is_some() {
                    layout::remove(lock_dir, &file)?;
                }
            }
            Some(crate_hashes) => {
                let json = to_json(crate_hashes);
                if current.as_deref() != Some(json.as_bytes()) {
                    layout::write(&file, &json)?;
                }
                written += crate_hashes
                    .iter()
                    .filter(|(path, sha256)| locked.get(*path) != Some(*sha256))
                    .count();
            }
        }
        for path in dropped(&locked, crate_hashes) {
            eprintln!("removed function hash: {path}");
            removed += 1;
        }
        any_locked |= !locked.is_empty();
    }

    let declared = count(hashes);
    if declared == 0 && !any_locked {
        return Ok(());
    }
    print(&format!(
        "functions: {declared}, written: {written}, removed: {removed}\n"
    ))
}

/// Reports every declared function whose hash differs from its crate's lock
/// or is not in it, and every hash in a crate's lock of a function of that
/// crate no longer declared, and returns how many there are.
pub fn check(lock_dir: &Path, hashes: &BTreeMap<String, Hashes>) -> Result<usize, NitiError> {
    // By path, then crate: a hash in another crate's lock is reported for
    // both crates.
    let mut reports: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut any_locked = false;
    for crate_name in crates(lock_dir, hashes)? {
        let file = layout::functions_file(lock_dir, &crate_name);
        let locked = match read_if_present(&file)? {
            Some(bytes) => parse(&file, &bytes)?,
            None => Hashes::new(),
        };
        let crate_hashes = hashes.get(&crate_name);

        for (path, sha256) in crate_hashes.into_iter().flatten() {
            let report = match locked.get(path) {
                None => format!("unhashed function: {path} — run niti lock update\n"),
                Some(locked) if locked != sha256 => format!(
                    "hashed function changed: {path} — raise REVISION if the bytes it \
                     decides change, then run niti lock update\n"
                ),
                Some(_) => continue,
            };
            reports.insert((path.clone(), crate_name.clone()), report);
        }
        for path in dropped(&locked, crate_hashes) {
            reports.insert(
                (path.clone(), crate_name.clone()),
                format!("stale function hash: {path}\n"),
            );
        }
        any_locked |= !locked.is_empty();
    }

    let declared = count(hashes);
    if declared == 0 && !any_locked {
        return Ok(0);
    }
    let mismatches = reports.len();
    let mut text: String = reports.into_values().collect();
    text.push_str(&format!(
        "functions: {declared}, mismatches: {mismatches}\n"
    ));
    print(&text)?;
    Ok(mismatches)
}

/// Every crate with a declared function or a function lock.
fn crates(
    lock_dir: &Path,
    hashes: &BTreeMap<String, Hashes>,
) -> Result<BTreeSet<String>, NitiError> {
    let mut crates: BTreeSet<String> = layout::list(lock_dir)?.function_locks.into_keys().collect();
    crates.extend(hashes.keys().cloned());
    Ok(crates)
}

/// The paths `locked` holds a hash of and `declared` does not.
fn dropped<'a>(
    locked: &'a Hashes,
    declared: Option<&'a Hashes>,
) -> impl Iterator<Item = &'a String> {
    locked
        .keys()
        .filter(move |path| !declared.is_some_and(|declared| declared.contains_key(*path)))
}

fn count(hashes: &BTreeMap<String, Hashes>) -> usize {
    hashes.values().map(BTreeMap::len).sum()
}

/// The lock as serde_json pretty-prints it, its keys sorted, followed by one
/// LF.
fn to_json(hashes: &Hashes) -> String {
    let mut json = serde_json::to_string_pretty(hashes).expect("a map of strings serializes");
    json.push('\n');
    json
}

fn parse(file: &Path, bytes: &[u8]) -> Result<Hashes, NitiError> {
    serde_json::from_slice(bytes).map_err(|source| NitiError::FunctionsLock {
        path: file.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::cli::workspace::Member;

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
    fn a_path_found_once_is_hashed_under_its_crate() {
        let hashes = hashes(
            &[path("a::f"), path("b::m::g"), path("a::h")],
            vec![
                found("b::m::g", "2"),
                found("a::f", "1"),
                found("a::h", "3"),
            ],
        )
        .expect("every path is found once");

        assert_eq!(
            hashes,
            BTreeMap::from([
                (
                    "a".to_owned(),
                    BTreeMap::from([
                        ("a::f".to_owned(), "1".to_owned()),
                        ("a::h".to_owned(), "3".to_owned()),
                    ])
                ),
                (
                    "b".to_owned(),
                    BTreeMap::from([("b::m::g".to_owned(), "2".to_owned())])
                ),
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

    fn member(name: &str, crate_name: &str) -> Member {
        Member {
            name: name.to_owned(),
            dir: PathBuf::from(name),
            crate_names: vec![crate_name.to_owned()],
        }
    }

    fn config<'a>(package: &'a Member, functions: &[&str]) -> PackageConfig<'a> {
        PackageConfig {
            file: Path::new(&package.name).join("niti.toml"),
            package,
            unlocked: BTreeSet::new(),
            functions: functions.iter().map(|path| (*path).to_owned()).collect(),
        }
    }

    #[test]
    fn every_malformed_path_and_path_of_another_package_is_reported() {
        let a = member("pkg-a", "a");
        let b = member("pkg-b", "b");
        let configs = [
            config(&a, &["a::f", "b::g", "a::f<T>"]),
            config(&b, &["b::h"]),
        ];

        let error = declared(&configs).expect_err("two paths are refused");

        let problems = problems(error);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            matches!(&problems[0], FunctionProblem::Malformed { path, .. } if path == "a::f<T>"),
            "{problems:?}"
        );
        assert!(
            matches!(
                &problems[1],
                FunctionProblem::NotOfPackage { path, file, package }
                    if path == "b::g"
                        && file == Path::new("pkg-a/niti.toml")
                        && package == "pkg-a"
            ),
            "{problems:?}"
        );
    }
}
