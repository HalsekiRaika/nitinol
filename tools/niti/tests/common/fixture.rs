//! A copy of the fixture workspace under `CARGO_TARGET_TMPDIR`, edited and
//! dumped by one test at a time.
//!
//! The copy is shared rather than made per test so that the fixture's
//! dependencies are compiled once: every run of `niti` cleans only the
//! workspace members, and a fresh target directory per test would rebuild
//! `nitinol` each time.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The toolchain `niti` drives, and the one whose libraries it is run with.
pub const TOOLCHAIN: &str = "nightly-2026-10-30";

/// The dependency path the committed fixture names the repository by.
const REPOSITORY_PATH: &str = r#"path = "../../../..""#;

/// Exclusive use of the shared fixture copy, with its sources as committed.
pub struct Fixture {
    root: PathBuf,
    out: PathBuf,
    // `cargo test` runs one binary's tests on threads and nextest runs each in
    // a process of its own; a lock on a file serialises both.
    _lock: File,
}

impl Fixture {
    pub fn acquire() -> Fixture {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let lock = File::create(base.join("fixture.lock")).expect("create the fixture lock file");
        lock.lock().expect("lock the fixture lock file");
        let root = base.join("fixture");
        restore(&root);
        Fixture {
            root,
            out: base.join("fixture-out"),
            _lock: lock,
        }
    }

    /// Replaces the one occurrence of `from` in `file` with `to`.
    pub fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.root.join(file);
        let source = fs::read_to_string(&path).expect("read a fixture source");
        assert_eq!(
            source.matches(from).count(),
            1,
            "{file} must contain `{from}` exactly once"
        );
        fs::write(&path, source.replacen(from, to, 1)).expect("write a fixture source");
    }

    /// Moves a source file within the fixture.
    pub fn move_file(&self, from: &str, to: &str) {
        let target = self.root.join(to);
        fs::create_dir_all(target.parent().expect("a source file has a directory"))
            .expect("create the destination directory");
        fs::rename(self.root.join(from), target).expect("move a fixture source");
    }

    /// `niti shape dump --manifest-path <fixture> [extra…]`, not yet run.
    pub fn niti(&self, extra: &[&Path]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_niti"));
        command
            .args(["shape", "dump", "--manifest-path"])
            .arg(self.root.join("Cargo.toml"))
            .args(extra)
            .current_dir(env!("CARGO_TARGET_TMPDIR"))
            .env("LD_LIBRARY_PATH", library_path());
        command
    }

    /// Runs `niti shape dump --out` and reads back every file it wrote, by
    /// file name.
    pub fn dump_to_files(&self) -> BTreeMap<String, String> {
        if self.out.exists() {
            fs::remove_dir_all(&self.out).expect("remove the previous output directory");
        }
        let output = self
            .niti(&[Path::new("--out"), self.out.as_path()])
            .output()
            .expect("start niti");
        assert_succeeded(&output);
        assert!(
            output.stdout.is_empty(),
            "with --out nothing is written to stdout, got:\n{}",
            String::from_utf8_lossy(&output.stdout)
        );
        fs::read_dir(&self.out)
            .expect("read the output directory")
            .map(|entry| {
                let entry = entry.expect("read an output directory entry");
                let name = entry
                    .file_name()
                    .into_string()
                    .expect("an output file name is UTF-8");
                let document = fs::read_to_string(entry.path()).expect("a document is UTF-8");
                (name, document)
            })
            .collect()
    }

    /// Runs `niti shape dump` without `--out` and returns its stdout.
    pub fn dump_to_stdout(&self) -> String {
        let output = self.niti(&[]).output().expect("start niti");
        assert_succeeded(&output);
        String::from_utf8(output.stdout).expect("stdout is UTF-8")
    }
}

/// The document's `shape:` body: from the line after `shape:` up to the
/// `info:` line, with the line feeds in between.
pub fn shape_body(document: &str) -> &str {
    let start = line_offset(document, "shape:") + "shape:\n".len();
    &document[start..line_offset(document, "info:")]
}

/// Everything before the `info:` line, which is the part compared between
/// two runs.
pub fn before_info(document: &str) -> &str {
    &document[..line_offset(document, "info:")]
}

/// The lines of the `info:` block.
pub fn info_lines(document: &str) -> Vec<&str> {
    document[line_offset(document, "info:")..]
        .lines()
        .skip(1)
        .collect()
}

fn line_offset(document: &str, line: &str) -> usize {
    let mut offset = 0;
    for candidate in document.split_inclusive('\n') {
        if candidate.strip_suffix('\n') == Some(line) {
            return offset;
        }
        offset += candidate.len();
    }
    panic!("the document has no `{line}` line:\n{document}")
}

pub fn assert_succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "the command failed with {:?}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Puts the copy back to the committed fixture, keeping its `target`
/// directory, with the repository named by its absolute path.
fn restore(root: &Path) {
    if root.exists() {
        for entry in fs::read_dir(root).expect("read the fixture copy") {
            let path = entry.expect("read a fixture copy entry").path();
            if path.file_name() == Some("target".as_ref()) {
                continue;
            }
            if path.is_dir() {
                fs::remove_dir_all(&path).expect("remove a fixture copy directory");
            } else {
                fs::remove_file(&path).expect("remove a fixture copy file");
            }
        }
    }
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
    copy_tree(&original, root);

    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve the repository root");
    let repository = repository.to_str().expect("the repository path is UTF-8");
    let manifest_path = root.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).expect("read the fixture manifest");
    assert_eq!(
        manifest.matches(REPOSITORY_PATH).count(),
        1,
        "the fixture manifest names the repository once"
    );
    fs::write(
        &manifest_path,
        manifest.replace(REPOSITORY_PATH, &format!("path = {repository:?}")),
    )
    .expect("write the fixture manifest");
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create a fixture copy directory");
    for entry in fs::read_dir(from).expect("read the committed fixture") {
        let entry = entry.expect("read a committed fixture entry");
        let destination = to.join(entry.file_name());
        if entry
            .file_type()
            .expect("read a fixture entry type")
            .is_dir()
        {
            copy_tree(&entry.path(), &destination);
        } else {
            fs::copy(entry.path(), &destination).expect("copy a fixture file");
        }
    }
}

/// `LD_LIBRARY_PATH` with the toolchain's `lib` in front, which a binary
/// linked against the compiler's libraries needs to start.
fn library_path() -> String {
    let output = Command::new("rustc")
        .args([&format!("+{TOOLCHAIN}"), "--print", "sysroot"])
        .output()
        .expect("start rustc");
    assert_succeeded(&output);
    let sysroot = String::from_utf8(output.stdout).expect("the sysroot path is UTF-8");
    let lib = Path::new(sysroot.trim()).join("lib");
    let lib = lib.to_str().expect("the toolchain lib path is UTF-8");
    match std::env::var("LD_LIBRARY_PATH") {
        Ok(existing) if !existing.is_empty() => format!("{lib}:{existing}"),
        _ => lib.to_owned(),
    }
}
