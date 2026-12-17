//! `niti lock update`, `niti lock check` and `niti shape show` run against the
//! fixture workspace in `tests/fixture`, whose lock directory is
//! `.nitinol/lock/` under the workspace root: a directory per crate, holding
//! `<kind>/<path>.json` per declaration and the crate's `functions.json`.
//!
//! Each test locks the fixture as committed, edits its sources or its lock
//! files, and reads what the next command reports and leaves behind.

#[path = "common/digest.rs"]
mod digest;
// Each test binary uses a part of the shared helpers.
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::SystemTime;

use digest::{canonical_json, sha256_hex};
use fixture::{Fixture, TOOLCHAIN};
use serde_json::Value;

const ACCOUNT_OPENED: &str = "fixture.account.opened";
const LEDGER_MOVED: &str = "fixture.ledger.moved";
const ENVELOPE: &str = "fixture.Envelope";
const BALANCE: &str = "fixture.Balance";
const ACCOUNT_CLOSED: &str = "fixture.account.closed";

/// The crate names the fixture's two members are compiled as, which name
/// their directories in the lock rather than the packages' names.
const ROOT_CRATE: &str = "niti_fixture";
const SHARED_CRATE: &str = "niti_fixture_shared";

const ENVELOPE_FILE: &str = "niti_fixture/event/fixture.Envelope.json";
const ACCOUNT_OPENED_FILE: &str = "niti_fixture/event/fixture.account.opened.json";
const BALANCE_FILE: &str = "niti_fixture_shared/snapshot/fixture.Balance.json";

/// The lock files of the committed fixture, ordered by their path under the
/// lock directory.
const LOCK_FILES: [&str; 4] = [
    ENVELOPE_FILE,
    ACCOUNT_OPENED_FILE,
    "niti_fixture/event/fixture.ledger.moved.json",
    BALANCE_FILE,
];

const PATHS: [&str; 4] = [ACCOUNT_OPENED, LEDGER_MOVED, ENVELOPE, BALANCE];

const ACCOUNT_RS: &str = "src/account.rs";
const LIB_RS: &str = "src/lib.rs";
const SHARED_LIB_RS: &str = "shared/src/lib.rs";
/// The config next to the workspace root's `Cargo.toml`, whose `[lock]` is
/// that of the root package, `niti-fixture`.
const NITI_TOML: &str = "niti.toml";
/// The config of the package `niti-fixture-shared`, next to its `Cargo.toml`.
const SHARED_NITI_TOML: &str = "shared/niti.toml";
const ROOT_PACKAGE: &str = "niti-fixture";
const SHARED_PACKAGE: &str = "niti-fixture-shared";
const WIRE_RS: &str = "src/wire.rs";
const MAIN_RS: &str = "src/main.rs";

/// The lock files of the declared functions' hashes, one per crate.
const FUNCTIONS_FILE: &str = "niti_fixture/functions.json";
const SHARED_FUNCTIONS_FILE: &str = "niti_fixture_shared/functions.json";

/// The functions of `src/wire.rs`, one of each form `[lock] functions` takes.
const ENCODE_AMOUNT: &str = "niti_fixture::wire::encode_amount";
const MONEY_TO_BYTES: &str = "niti_fixture::wire::Money::to_bytes";
const MONEY_SERIALIZE: &str = "niti_fixture::wire::<impl serde::Serialize for Money>::serialize";
const WIRE_FUNCTIONS: [&str; 3] = [ENCODE_AMOUNT, MONEY_TO_BYTES, MONEY_SERIALIZE];

/// A function of `bytes`, a dependency of the fixture outside its workspace.
const OUTSIDE_FUNCTION: &str = "bytes::Bytes::new";

/// What a run says of a path of `functions` in `file` that is not a function
/// of `package`.
fn not_a_function_of(path: &str, file: &str, package: &str) -> String {
    format!("`{path}` in {file} is not a function of package `{package}`")
}

/// What a run says of a path of `unlocked` in `file` that `package` does not
/// declare.
fn not_declared_by(path: &str, file: &str, package: &str) -> String {
    format!("`{path}` in {file} is not declared by package `{package}`")
}

/// The text tree of `AccountOpened` as committed, its root unindented.
const ACCOUNT_OPENED_TREE: &str = r#"struct
  field holder
    type alloc::string::String
  field balance
    prim u64
"#;

const BALANCE_SNAPSHOT: &str = r#"#[derive(Clone, Snapshot)]
#[snapshot(family = "fixture", codec = SharedCodec)]
pub struct Balance(pub u64);"#;

/// One run of `niti`.
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn of(output: Output) -> Run {
        Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).expect("stdout is UTF-8"),
            stderr: String::from_utf8(output.stderr).expect("stderr is UTF-8"),
        }
    }

    fn lines(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.stdout.lines().chain(self.stderr.lines())
    }

    fn has_line_containing(&self, text: &str) -> bool {
        self.lines().any(|line| line.contains(text))
    }

    /// The lines that name the declaration `path`.
    fn lines_naming(&self, path: &str) -> Vec<&str> {
        self.lines()
            .filter(|line| {
                line.split(|c: char| c.is_whitespace() || c == ':' || c == '(')
                    .any(|word| word == path)
            })
            .collect()
    }

    /// The fields of the last summary line, `locked: N, …`, by name.
    fn summary(&self) -> BTreeMap<String, String> {
        self.summary_of("locked")
    }

    /// The fields of the last summary line of the declared functions,
    /// `functions: N, …`, by name.
    fn function_summary(&self) -> BTreeMap<String, String> {
        self.summary_of("functions")
    }

    /// The fields of the last line that starts with the field `first`.
    fn summary_of(&self, first: &str) -> BTreeMap<String, String> {
        let start = format!("{first}: ");
        let line = self
            .lines()
            .rfind(|line| line.trim_start().starts_with(&start))
            .unwrap_or_else(|| panic!("no `{start}…` summary line in\n{self}"));
        line.trim()
            .split(", ")
            .map(|field| {
                let (name, value) = field.rsplit_once(": ").unwrap_or_else(|| {
                    panic!("`{field}` of the summary `{line}` is not `name: N`")
                });
                (name.to_owned(), value.to_owned())
            })
            .collect()
    }

    /// The lines that name the function `path`.
    fn lines_naming_function(&self, path: &str) -> Vec<&str> {
        self.lines().filter(|line| line.contains(path)).collect()
    }

    /// The lines after the first one containing `text`, in the stream that
    /// line was written to.
    fn lines_after(&self, text: &str) -> Vec<&str> {
        for stream in [&self.stdout, &self.stderr] {
            let mut lines = stream.lines();
            if lines.by_ref().any(|line| line.contains(text)) {
                return lines.collect();
            }
        }
        panic!("no line containing `{text}` in\n{self}")
    }
}

impl std::fmt::Display for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            r#"exit code {:?}
stdout:
{}
stderr:
{}"#,
            self.code, self.stdout, self.stderr
        )
    }
}

fn run(fixture: &Fixture, words: &[&str]) -> Run {
    Run::of(fixture.niti(words).output().expect("start niti"))
}

fn update(fixture: &Fixture) -> Run {
    run(fixture, &["lock", "update"])
}

fn check(fixture: &Fixture) -> Run {
    run(fixture, &["lock", "check"])
}

/// Locks the committed fixture, which must succeed.
fn lock_committed(fixture: &Fixture) -> BTreeMap<String, String> {
    let run = update(fixture);
    assert_eq!(run.code, Some(0), "{run}");
    fixture.lock_files()
}

fn assert_summary(run: &Run, expected: &[(&str, &str)]) {
    let summary = run.summary();
    for (name, value) in expected {
        assert_eq!(
            summary.get(*name).map(String::as_str),
            Some(*value),
            "`{name}` of the summary in\n{run}"
        );
    }
}

fn assert_function_summary(run: &Run, expected: &[(&str, &str)]) {
    let summary = run.function_summary();
    for (name, value) in expected {
        assert_eq!(
            summary.get(*name).map(String::as_str),
            Some(*value),
            "`{name}` of the functions summary in\n{run}"
        );
    }
}

/// Writes the root package's `niti.toml` declaring `paths`, one to a line, as
/// the functions to hash.
fn declare_functions(fixture: &Fixture, paths: &[&str]) {
    declare_functions_in(fixture, NITI_TOML, paths);
}

/// Writes the `niti.toml` `file` declaring `paths`, one to a line, as the
/// functions to hash.
fn declare_functions_in(fixture: &Fixture, file: &str, paths: &[&str]) {
    let mut toml = String::from(
        r#"[lock]
functions = [
"#,
    );
    for path in paths {
        toml.push_str(&format!("    {path:?},\n"));
    }
    toml.push_str("]\n");
    fixture.write(file, &toml);
}

/// The hashes the root crate's `functions.json` holds, by path.
fn function_hashes(fixture: &Fixture) -> BTreeMap<String, String> {
    function_hashes_in(fixture, FUNCTIONS_FILE)
}

/// The hashes the function lock `file` holds, by path.
fn function_hashes_in(fixture: &Fixture, file: &str) -> BTreeMap<String, String> {
    let text = fixture
        .lock_files()
        .remove(file)
        .unwrap_or_else(|| panic!("no {file} in the lock directory"));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{file} is not one object of strings: {error}\n{text}"))
}

/// Declares `paths` and hashes them by an update, which must succeed.
fn hash_declared(fixture: &Fixture, paths: &[&str]) -> BTreeMap<String, String> {
    declare_functions(fixture, paths);
    let run = update(fixture);
    assert_eq!(run.code, Some(0), "{run}");
    function_hashes(fixture)
}

/// The check reports `path` as a hashed function whose body changed, and
/// says to raise `REVISION` and then run `niti lock update`.
fn assert_function_changed(run: &Run, path: &str) {
    assert!(
        run.has_line_containing(&format!("hashed function changed: {path}")),
        "{path} is not reported as changed in\n{run}"
    );
    assert!(
        run.lines()
            .any(|line| line.contains("REVISION") && line.contains("niti lock update")),
        "no hint to raise REVISION and run `niti lock update` in\n{run}"
    );
}

fn narrow_balance(fixture: &Fixture) {
    fixture.edit(
        ACCOUNT_RS,
        "    pub balance: u64,\n",
        "    pub balance: u32,\n",
    );
}

fn remove_balance_snapshot(fixture: &Fixture) {
    fixture.edit(
        SHARED_LIB_RS,
        BALANCE_SNAPSHOT,
        "#[derive(Clone)]\npub struct Balance(pub u64);",
    );
}

const ENVELOPE_DECLARATION: &str = r#"/// A generic declaration.
#[derive(Clone, Event)]
#[event(family = "fixture", codec = FixtureCodec)]
pub struct Envelope<T: Clone + Send + Sync + 'static> {
    pub body: T,
}
"#;

const SHARED_FORMAT_DOC: &str = "/// The format of this member's declarations.";

/// Moves `Envelope` from the root package to `shared`, with a codec of the
/// same content type: its kind, path, revision, content type and shape stay
/// as they were, and only `info` changes.
fn move_envelope_to_shared(fixture: &Fixture) {
    fixture.edit(LIB_RS, ENVELOPE_DECLARATION, "");
    fixture.edit(
        SHARED_LIB_RS,
        "use nitinol::contract::{Codec, Format, MediaType, Snapshot};",
        "use nitinol::contract::{Codec, Event, Format, MediaType, Snapshot};",
    );
    fixture.edit(
        SHARED_LIB_RS,
        SHARED_FORMAT_DOC,
        r#"/// A generic declaration, moved here from the other member.
#[derive(Clone, Event)]
#[event(family = "fixture", codec = EnvelopeCodec)]
pub struct Envelope<T: Clone + Send + Sync + 'static> {
    pub body: T,
}

/// The format `Envelope` was written in by the other member.
pub struct EnvelopeCodec;

impl Format for EnvelopeCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/x-niti-fixture");
}

impl<T: Send + Sync + 'static> Codec<T> for EnvelopeCodec {
    type Error = std::fmt::Error;

    fn encode(_value: &T) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<T, Self::Error> {
        Err(std::fmt::Error)
    }
}

/// The format of this member's declarations."#,
    );
}

/// Moves `Balance`, the only declaration of `shared`, to the root package
/// with the same codec: only `info` changes.
fn move_balance_to_root(fixture: &Fixture) {
    remove_balance_snapshot(fixture);
    fixture.edit(
        LIB_RS,
        "use nitinol::contract::{Codec, Event, EventType, Format, MediaType};",
        "use nitinol::contract::{Codec, Event, EventType, Format, MediaType, Snapshot};",
    );
    fixture.edit(
        LIB_RS,
        "pub mod wire;\n",
        r#"pub mod wire;

/// The balance an account is checkpointed as, moved here from the
/// other member.
#[derive(Clone, Snapshot)]
#[snapshot(family = "fixture", codec = niti_fixture_shared::SharedCodec)]
pub struct Balance(pub u64);

impl Codec<Balance> for niti_fixture_shared::SharedCodec {
    type Error = std::convert::Infallible;

    fn encode(value: &Balance) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(_payload: &[u8]) -> Result<Balance, Self::Error> {
        Ok(Balance(0))
    }
}
"#,
    );
}

/// The function of `shared` that `add_shared_function` adds.
const SHARED_CHECKSUM: &str = "niti_fixture_shared::checksum";

fn add_shared_function(fixture: &Fixture) {
    fixture.edit(
        SHARED_LIB_RS,
        SHARED_FORMAT_DOC,
        r#"/// A function of this member whose body decides bytes.
pub fn checksum(value: u64) -> u64 {
    value ^ 0x5a
}

/// The format of this member's declarations."#,
    );
}

const LOCK_DIR: &str = ".nitinol/lock";

/// Writes `contents` to `entry`, a path under the lock directory, creating
/// the directories it is in.
fn write_lock_entry(fixture: &Fixture, entry: &str, contents: &str) {
    fixture.write(&format!("{LOCK_DIR}/{entry}"), contents);
}

/// Removes `entry`, a file or a directory under the lock directory.
fn remove_lock_entry(fixture: &Fixture, entry: &str) {
    let path = fixture.lock_dir().join(entry);
    let removed = if path.is_dir() {
        fs::remove_dir_all(&path)
    } else {
        fs::remove_file(&path)
    };
    removed.unwrap_or_else(|error| panic!("remove {}: {error}", path.display()));
}

/// The run stopped at `entry`, a path under the lock directory, as an entry
/// the lock has no place for.
fn assert_unexpected_entry(run: &Run, entry: &str) {
    assert!(
        run.stderr.lines().any(
            |line| line.contains("unexpected entry in the lock directory: ")
                && line.contains(entry)
        ),
        "{entry} is not named as an unexpected entry in\n{run}"
    );
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The tree `tree` stands in `text` as consecutive lines, all indented by the
/// same number of spaces.
fn contains_tree(text: &str, tree: &str) -> bool {
    let text: String = text.lines().map(|line| format!("\n{line}")).collect();
    (0..=8).step_by(2).any(|indent| {
        let indented: String = tree
            .lines()
            .map(|line| format!("\n{}{line}", " ".repeat(indent)))
            .collect();
        format!("{text}\n").contains(&format!("{indented}\n"))
    })
}

/// The lines of a unified diff marked by `sign`, without the sign and the
/// indentation, leaving out the file header that starts with `header`.
fn changed_lines<'a>(lines: &[&'a str], sign: char, header: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| !line.starts_with(header))
        .filter_map(|line| line.strip_prefix(sign))
        .map(str::trim)
        .collect()
}

/// `json` with every space, tab, CR and LF outside its strings removed.
fn minify(json: &str) -> String {
    let mut minified = String::with_capacity(json.len());
    let mut in_string = false;
    let mut escaped = false;
    for c in json.chars() {
        if in_string {
            minified.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            minified.push(c);
        } else if !matches!(c, ' ' | '\t' | '\r' | '\n') {
            minified.push(c);
        }
    }
    minified
}

/// `json`, as serde_json pretty-prints it, indented by four spaces per level
/// and with CRLF line ends.
fn reindent_crlf(json: &str) -> String {
    json.lines()
        .map(|line| {
            let content = line.trim_start_matches(' ');
            let indent = line.len() - content.len();
            format!("{}{content}\r\n", " ".repeat(indent * 2))
        })
        .collect()
}

/// (1) Given the committed fixture, When it is locked, Then there is one lock
/// file per declaration, the summary counts every declaration as locked and
/// written, and a check right after finds nothing to report and exits 0.
#[test]
fn update_locks_every_declaration_and_check_then_exits_0() {
    let fixture = Fixture::acquire();

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_summary(
        &updated,
        &[
            ("locked", "4"),
            ("unlocked (opted out)", "0"),
            ("written", "4"),
            ("removed", "0"),
        ],
    );
    assert_eq!(
        fixture
            .lock_files()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        LOCK_FILES,
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_summary(
        &checked,
        &[
            ("locked", "4"),
            ("unlocked (opted out)", "0"),
            ("mismatches", "0"),
        ],
    );
    for path in PATHS {
        assert_eq!(
            checked.lines_naming(path),
            Vec::<&str>::new(),
            "a matching declaration is not reported:\n{checked}"
        );
    }
}

/// A lock file holds the document `niti shape dump` writes for the
/// declaration, byte for byte.
#[test]
fn lock_files_are_the_documents_shape_dump_writes() {
    let fixture = Fixture::acquire();

    let locked = lock_committed(&fixture);
    let dumped = fixture.dump_to_files();

    assert_eq!(locked, dumped);
}

/// A second update over unchanged sources writes no file: each lock file
/// keeps its bytes and its modification time.
#[test]
fn second_update_over_unchanged_sources_writes_nothing() {
    let fixture = Fixture::acquire();
    let first = lock_committed(&fixture);
    let times: Vec<SystemTime> = LOCK_FILES
        .iter()
        .map(|name| modified(&fixture.lock_dir().join(name)))
        .collect();

    let second = update(&fixture);

    assert_eq!(second.code, Some(0), "{second}");
    assert_summary(
        &second,
        &[("locked", "4"), ("written", "0"), ("removed", "0")],
    );
    assert_eq!(fixture.lock_files(), first);
    for (name, time) in LOCK_FILES.iter().zip(times) {
        assert_eq!(
            modified(&fixture.lock_dir().join(name)),
            time,
            "{name} was written again"
        );
    }
}

/// (2) A field's type changed while `REVISION` stays fails the check with
/// exit code 1, names the declaration and its revision, and shows the change
/// as a unified diff of the text trees: the old line removed, the new line
/// added, and the unchanged lines as context only.
#[test]
fn shape_change_without_revision_bump_fails_check_with_a_tree_diff() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    narrow_balance(&fixture);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    let header = "shape changed without a REVISION bump: fixture.account.opened (revision 1)";
    assert!(checked.has_line_containing(header), "{checked}");
    let after = checked.lines_after(header);
    assert!(
        after.iter().any(|line| line.starts_with("---")),
        "no `---` line of a unified diff in\n{checked}"
    );
    assert!(
        after.iter().any(|line| line.starts_with("+++")),
        "no `+++` line of a unified diff in\n{checked}"
    );
    assert!(
        after.iter().any(|line| line.starts_with("@@")),
        "no hunk of a unified diff in\n{checked}"
    );
    let removed = changed_lines(&after, '-', "---");
    let added = changed_lines(&after, '+', "+++");
    assert_eq!(removed, ["prim u64"], "{checked}");
    assert_eq!(added, ["prim u32"], "{checked}");
    assert!(
        after.iter().any(|line| line.contains("niti lock update")),
        "no hint to run `niti lock update` after the change in\n{checked}"
    );
    assert_summary(&checked, &[("mismatches", "1")]);
}

/// (3) The same change with `REVISION = 2` is reported as a lock out of date
/// and nothing else for that declaration; after an update the check exits 0.
#[test]
fn shape_change_with_revision_bump_is_a_lock_out_of_date_until_update() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    narrow_balance(&fixture);
    fixture.edit(
        ACCOUNT_RS,
        "    type Codec = crate::FixtureCodec;\n",
        r#"    const REVISION: u32 = 2;

    type Codec = crate::FixtureCodec;
"#,
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    let reports = checked.lines_naming(ACCOUNT_OPENED);
    assert_eq!(
        reports.len(),
        1,
        "one report of {ACCOUNT_OPENED} in\n{checked}"
    );
    assert!(
        reports[0].contains(
            "lock out of date: fixture.account.opened (revision 1 -> 2) — run niti lock update"
        ),
        "{checked}"
    );
    assert_summary(&checked, &[("mismatches", "1")]);

    let updated = update(&fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    assert_summary(&updated, &[("written", "1"), ("removed", "0")]);

    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
    assert_summary(&rechecked, &[("mismatches", "0")]);
}

/// (4) A declaration removed from the sources leaves a stale lock, which the
/// check reports with exit code 1; the update deletes its file, says so on
/// stderr, and the check after it exits 0.
#[test]
fn removed_declaration_is_a_stale_lock_that_update_deletes() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    remove_balance_snapshot(&fixture);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    assert!(
        checked.has_line_containing(
            "stale lock: fixture.Balance — declaration removed; run niti lock update if intended"
        ),
        "{checked}"
    );
    assert_summary(&checked, &[("mismatches", "1")]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert!(
        updated
            .stderr
            .lines()
            .any(|line| line.contains("removed: fixture.Balance")),
        "no `removed:` line on stderr in\n{updated}"
    );
    assert_summary(
        &updated,
        &[("locked", "3"), ("written", "0"), ("removed", "1")],
    );
    assert!(
        !fixture.lock_files().contains_key(BALANCE_FILE),
        "{BALANCE_FILE} is still there"
    );

    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
}

/// (5) A declaration opted out in `niti.toml` is counted in the summary as
/// unlocked, and a change to its shape is neither reported nor counted as a
/// mismatch.
#[test]
fn opted_out_declaration_is_counted_as_unlocked_and_not_checked() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    fixture.write(
        NITI_TOML,
        r#"[lock]
unlocked = ["fixture.account.opened"]
"#,
    );
    narrow_balance(&fixture);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_summary(
        &checked,
        &[
            ("locked", "3"),
            ("unlocked (opted out)", "1"),
            ("mismatches", "0"),
        ],
    );
    assert_eq!(
        checked.lines_naming(ACCOUNT_OPENED),
        Vec::<&str>::new(),
        "{checked}"
    );
}

/// (5) An update neither writes nor deletes the lock file of an opted-out
/// declaration, although its shape changed and the file is no longer
/// written for it.
#[test]
fn update_leaves_the_lock_file_of_an_opted_out_declaration_alone() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    fixture.write(
        NITI_TOML,
        r#"[lock]
unlocked = ["fixture.account.opened"]
"#,
    );
    narrow_balance(&fixture);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_summary(
        &updated,
        &[
            ("locked", "3"),
            ("unlocked (opted out)", "1"),
            ("written", "0"),
            ("removed", "0"),
        ],
    );
    assert_eq!(
        fixture.lock_files().get(ACCOUNT_OPENED_FILE),
        locked.get(ACCOUNT_OPENED_FILE),
    );
}

/// (5) A declaration opted out before the first update gets no lock file.
#[test]
fn update_writes_no_lock_file_for_an_opted_out_declaration() {
    let fixture = Fixture::acquire();
    fixture.write(
        NITI_TOML,
        r#"[lock]
unlocked = ["fixture.account.opened"]
"#,
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_summary(
        &updated,
        &[
            ("locked", "3"),
            ("unlocked (opted out)", "1"),
            ("written", "3"),
            ("removed", "0"),
        ],
    );
    assert!(
        !fixture.lock_files().contains_key(ACCOUNT_OPENED_FILE),
        "{ACCOUNT_OPENED_FILE} was written"
    );
}

/// A `niti.toml` that does not state `unlocked` as a list of paths fails the
/// check with exit code 2 rather than locking everything.
#[test]
fn malformed_niti_toml_exits_2() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    fixture.write(
        NITI_TOML,
        r#"[lock]
unlocked = "fixture.account.opened"
"#,
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
}

/// (6) A new declaration without a lock file fails the check with exit code
/// 1 as unlocked.
#[test]
fn new_declaration_without_a_lock_file_fails_check_as_unlocked() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    fixture.edit(
        ACCOUNT_RS,
        "impl Event for AccountOpened {",
        r#"#[derive(Clone)]
pub struct AccountClosed {
    pub reason: String,
}

impl Event for AccountClosed {
    const EVENT_TYPE: &'static EventType = EventType::new("fixture.account.closed");

    type Codec = crate::FixtureCodec;
}

impl Event for AccountOpened {"#,
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    assert!(
        checked.has_line_containing("unlocked: fixture.account.closed — run niti lock update"),
        "{checked}"
    );
    assert_eq!(checked.lines_naming(ACCOUNT_CLOSED).len(), 1, "{checked}");
    assert_summary(&checked, &[("mismatches", "1")]);
}

/// The check reports every mismatch it finds before it exits.
#[test]
fn check_reports_every_mismatch_before_exiting() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    narrow_balance(&fixture);
    remove_balance_snapshot(&fixture);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    assert!(
        checked.has_line_containing(
            "shape changed without a REVISION bump: fixture.account.opened (revision 1)"
        ),
        "{checked}"
    );
    assert!(
        checked.has_line_containing("stale lock: fixture.Balance"),
        "{checked}"
    );
    assert_summary(&checked, &[("mismatches", "2")]);
}

/// Lock files laid out anew, by spaces and line ends only, still check clean,
/// and the digest each states is still that of its shape.
#[test]
fn relaid_lock_files_still_check_clean_and_keep_their_digest() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    for (index, (name, document)) in locked.iter().enumerate() {
        let relaid = if index == 0 {
            minify(document)
        } else {
            reindent_crlf(document)
        };
        assert_ne!(&relaid, document, "{name} was not laid out anew");
        let original: Value = serde_json::from_str(document).expect("a lock file is JSON");
        let reread: Value = serde_json::from_str(&relaid).expect("a relaid lock file is JSON");
        assert_eq!(original, reread, "{name} must keep its value");
        fs::write(fixture.lock_dir().join(name), relaid).expect("write a relaid lock file");
    }

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_summary(&checked, &[("mismatches", "0")]);
    for path in PATHS {
        assert_eq!(checked.lines_naming(path), Vec::<&str>::new(), "{checked}");
    }
    for (name, document) in fixture.lock_files() {
        let value: Value = serde_json::from_str(&document).expect("a lock file is JSON");
        let stated = value["shape_sha256"]
            .as_str()
            .unwrap_or_else(|| panic!("{name} has no shape_sha256 string"));
        assert!(
            stated.eq_ignore_ascii_case(&sha256_hex(canonical_json(&value["shape"]).as_bytes())),
            "{name}: the digest is not that of the relaid shape"
        );
    }
}

/// A type moved to another module changes only `info`: the check notes the
/// declaration as info stale, exits 0 and leaves the file alone; the update
/// then writes the new `info.type`, after which nothing is noted.
#[test]
fn info_only_change_is_noted_as_info_stale_and_rewritten_by_update() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    fixture.edit(
        LIB_RS,
        "pub mod account;",
        r#"pub mod books {
    pub mod account;
}"#,
    );
    fixture.move_file(ACCOUNT_RS, "src/books/account.rs");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert!(
        checked.has_line_containing("info stale: fixture.account.opened"),
        "{checked}"
    );
    assert_summary(&checked, &[("mismatches", "0")]);
    assert_eq!(fixture.lock_files(), locked, "check wrote a lock file");

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_summary(&updated, &[("written", "1"), ("removed", "0")]);
    let rewritten: Value = serde_json::from_str(&fixture.lock_files()[ACCOUNT_OPENED_FILE])
        .expect("a lock file is JSON");
    assert_eq!(
        rewritten["info"]["type"],
        "niti_fixture::books::account::AccountOpened"
    );

    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
    assert!(
        !rechecked.lines().any(|line| line.contains("info stale")),
        "{rechecked}"
    );
}

/// `niti shape show` prints the locked shape of one declaration as its text
/// tree: what the lock holds, not what the sources say now.
#[test]
fn show_prints_the_locked_shape_as_a_text_tree() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    narrow_balance(&fixture);

    let shown = run(&fixture, &["shape", "show", ACCOUNT_OPENED]);

    assert_eq!(shown.code, Some(0), "{shown}");
    assert!(
        contains_tree(&shown.stdout, ACCOUNT_OPENED_TREE),
        "the locked tree is not on stdout:\n{shown}"
    );
    assert!(
        !shown.stdout.lines().any(|line| line.trim() == "prim u32"),
        "the current shape was shown:\n{shown}"
    );
}

/// `niti shape show` of a declaration without a lock file exits 2.
#[test]
fn show_without_a_lock_file_exits_2() {
    let fixture = Fixture::acquire();

    let shown = run(&fixture, &["shape", "show", ACCOUNT_OPENED]);

    assert_eq!(shown.code, Some(2), "{shown}");
}

/// A workspace that does not compile makes both lock commands exit 2 with
/// rustc's diagnostic, not 1, and the update leaves every lock file as it
/// was.
#[test]
fn failing_cargo_check_exits_2_and_leaves_the_lock_files_alone() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    fixture.edit(
        LIB_RS,
        "pub mod account;",
        r#"pub mod account;

pub const BROKEN: u32 = "not a number";"#,
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(updated.stderr.contains("error[E0308]"), "{updated}");
    assert_eq!(fixture.lock_files(), locked);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(checked.stderr.contains("error[E0308]"), "{checked}");
}

/// Without the toolchain installed, `niti lock check` names the command that
/// installs it and exits 2.
#[test]
fn lock_check_without_the_toolchain_exits_2_with_the_install_command() {
    let fixture = Fixture::acquire();
    let rustup_home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("empty-rustup-home-lock");
    if rustup_home.exists() {
        fs::remove_dir_all(&rustup_home).expect("remove the previous empty rustup home");
    }
    fs::create_dir_all(&rustup_home).expect("create an empty rustup home");

    let checked = Run::of(
        fixture
            .niti(&["lock", "check"])
            .env("RUSTUP_HOME", &rustup_home)
            .env("RUSTUP_AUTO_INSTALL", "0")
            .output()
            .expect("start niti"),
    );

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked
            .stderr
            .contains(&format!("rustup toolchain install {TOOLCHAIN}")),
        "{checked}"
    );
}

/// `RUSTUP_TOOLCHAIN` names the toolchain niti runs on, whether rustup set it
/// for a toolchain chosen on the command line, in the environment, by a
/// toolchain file or by a directory override, or nothing says how it was
/// chosen. When it is not installed, the check exits 2 with the command that
/// installs the toolchain niti-driver is built with.
#[test]
fn lock_check_with_rustup_toolchain_not_installed_exits_2_with_the_install_command() {
    let fixture = Fixture::acquire();

    for source in [
        None,
        Some("cli"),
        Some("env"),
        Some("toolchain-file"),
        Some("path-override"),
    ] {
        let mut command = fixture.niti(&["lock", "check"]);
        command
            .env("RUSTUP_TOOLCHAIN", "niti-no-such-toolchain")
            .env("RUSTUP_AUTO_INSTALL", "0");
        match source {
            Some(source) => command.env("RUSTUP_TOOLCHAIN_SOURCE", source),
            None => command.env_remove("RUSTUP_TOOLCHAIN_SOURCE"),
        };
        let checked = Run::of(command.output().expect("start niti"));

        assert_eq!(checked.code, Some(2), "{source:?}:\n{checked}");
        for text in [
            &format!("rustup toolchain install {TOOLCHAIN}")[..],
            "rustc-dev",
            "llvm-tools",
        ] {
            assert!(
                checked.stderr.contains(text),
                "{source:?}: `{text}` is not in\n{checked}"
            );
        }
    }
}

/// Function (1): a free function, an associated function and a method of a
/// trait implementation, the trait named by the crate the fixture depends on
/// it through, are each hashed into `functions.json` as a lowercase hex
/// SHA-256 of its own. The declarations' lock files stay as they were, and a
/// check right after the update exits 0 with a summary line of its own for the
/// functions.
#[test]
fn declared_functions_of_every_form_are_hashed_and_check_then_exits_0() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    declare_functions(&fixture, &WIRE_FUNCTIONS);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    let files = fixture.lock_files();
    let mut expected_files: Vec<&str> = LOCK_FILES.to_vec();
    expected_files.push(FUNCTIONS_FILE);
    expected_files.sort_unstable();
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        expected_files
    );
    for name in LOCK_FILES {
        assert_eq!(
            files[name], locked[name],
            "{name} changed when functions were declared"
        );
    }
    let hashes = function_hashes(&fixture);
    let mut expected_paths = WIRE_FUNCTIONS.to_vec();
    expected_paths.sort_unstable();
    assert_eq!(
        hashes.keys().map(String::as_str).collect::<Vec<_>>(),
        expected_paths
    );
    for (path, hash) in &hashes {
        assert!(
            hash.len() == 64 && hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
            "the hash of {path} is not a lowercase hex SHA-256: {hash}"
        );
    }
    let distinct: std::collections::BTreeSet<&String> = hashes.values().collect();
    assert_eq!(
        distinct.len(),
        hashes.len(),
        "functions with different bodies share a hash: {hashes:?}"
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_eq!(
        checked
            .summary()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["locked", "mismatches", "unlocked (opted out)"],
        "the declarations' summary line keeps its fields:\n{checked}"
    );
    assert_summary(
        &checked,
        &[
            ("locked", "4"),
            ("unlocked (opted out)", "0"),
            ("mismatches", "0"),
        ],
    );
    assert_function_summary(&checked, &[("functions", "3"), ("mismatches", "0")]);
    for path in WIRE_FUNCTIONS {
        assert_eq!(
            checked.lines_naming_function(path),
            Vec::<&str>::new(),
            "a function whose body is unchanged is reported:\n{checked}"
        );
    }
}

/// `functions.json` is one JSON object from path to hash, pretty-printed
/// with its keys sorted, whatever order `niti.toml` lists the paths in.
#[test]
fn functions_json_is_one_pretty_printed_object_with_sorted_keys() {
    let fixture = Fixture::acquire();
    declare_functions(&fixture, &[ENCODE_AMOUNT, MONEY_SERIALIZE]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    let text = &fixture.lock_files()[FUNCTIONS_FILE];
    let hashes = function_hashes(&fixture);
    assert_eq!(
        text.trim_end(),
        serde_json::to_string_pretty(&hashes).expect("print the hashes"),
        "{FUNCTIONS_FILE} is not the key-sorted, pretty-printed object"
    );
}

/// Function (2): one character changed inside the body of a hashed function
/// fails the check with exit code 1, names that function and no other, and
/// says to raise `REVISION` before `niti lock update`. Each form is changed in
/// turn, the previous change undone first.
#[test]
fn one_character_changed_in_a_hashed_body_fails_check_naming_that_function() {
    let fixture = Fixture::acquire();
    hash_declared(&fixture, &WIRE_FUNCTIONS);
    let changes = [
        (ENCODE_AMOUNT, "to_wire(amount, 8)", "to_wire(amount, 4)"),
        (
            MONEY_TO_BYTES,
            "self.0.to_be_bytes()",
            "self.0.to_le_bytes()",
        ),
        (
            MONEY_SERIALIZE,
            "(\"Money\", &self.0)",
            "(\"Monet\", &self.0)",
        ),
    ];

    for (path, from, to) in changes {
        fixture.edit(WIRE_RS, from, to);

        let checked = check(&fixture);

        assert_eq!(checked.code, Some(1), "{path} changed:\n{checked}");
        assert_function_changed(&checked, path);
        for other in WIRE_FUNCTIONS.iter().filter(|other| **other != path) {
            assert_eq!(
                checked.lines_naming_function(other),
                Vec::<&str>::new(),
                "only {path} changed:\n{checked}"
            );
        }
        assert_function_summary(&checked, &[("functions", "3"), ("mismatches", "1")]);

        fixture.edit(WIRE_RS, to, from);
    }
}

/// The hash is of the source text: a change of spacing alone in a hashed body
/// fails the check.
#[test]
fn spacing_changed_in_a_hashed_body_fails_check() {
    let fixture = Fixture::acquire();
    hash_declared(&fixture, &[ENCODE_AMOUNT]);
    fixture.edit(WIRE_RS, "to_wire(amount, 8)", "to_wire(amount,8)");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    assert_function_changed(&checked, ENCODE_AMOUNT);
}

/// Function (3): only the named body is hashed, not what it calls. A change
/// to the body of an undeclared callee leaves the hash as it was, and the
/// check exits 0.
#[test]
fn changing_only_a_callee_leaves_the_hash_and_check_exits_0() {
    let fixture = Fixture::acquire();
    let hashed = hash_declared(&fixture, &[ENCODE_AMOUNT]);
    fixture.edit(WIRE_RS, "amount.to_le_bytes()", "amount.to_be_bytes()");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_function_summary(&checked, &[("functions", "1"), ("mismatches", "0")]);
    assert_eq!(
        checked.lines_naming_function(ENCODE_AMOUNT),
        Vec::<&str>::new(),
        "{checked}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(function_hashes(&fixture), hashed);
}

/// Function (4): a path into a crate outside the workspace makes both lock
/// commands exit 2, naming it, the root package's `niti.toml` by its path
/// under the workspace root and the package, and the update writes nothing.
#[test]
fn path_outside_the_workspace_exits_2_and_update_writes_nothing() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    declare_functions(&fixture, &[ENCODE_AMOUNT, OUTSIDE_FUNCTION]);
    let refusal = not_a_function_of(OUTSIDE_FUNCTION, NITI_TOML, ROOT_PACKAGE);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(checked.has_line_containing(&refusal), "{checked}");

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(updated.has_line_containing(&refusal), "{updated}");
    assert_eq!(fixture.lock_files(), locked);
}

/// Function (4): a path of the workspace that resolves to no function makes
/// both lock commands exit 2 naming it, not as a function of another package,
/// and the update writes nothing.
#[test]
fn unresolvable_path_exits_2_naming_it_and_update_writes_nothing() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    let misspelt = "niti_fixture::wire::encode_amout";
    declare_functions(&fixture, &[MONEY_TO_BYTES, misspelt]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    let reports = checked.lines_naming_function(misspelt);
    assert!(!reports.is_empty(), "{misspelt} is not named in\n{checked}");
    assert!(
        reports
            .iter()
            .all(|line| !line.contains("is not a function of package")),
        "{misspelt} is in the root package's crate:\n{checked}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(
        !updated.lines_naming_function(misspelt).is_empty(),
        "{misspelt} is not named in\n{updated}"
    );
    assert_eq!(fixture.lock_files(), locked);
}

/// Function (4): a path not in either accepted form exits 2 naming it.
#[test]
fn malformed_path_exits_2_naming_it() {
    let fixture = Fixture::acquire();
    let malformed = "niti_fixture::wire::<impl serde::Serialize Money>::serialize";
    declare_functions(&fixture, &[malformed]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        !checked.lines_naming_function(malformed).is_empty(),
        "{malformed} is not named in\n{checked}"
    );
}

/// A hashed function removed from the sources while still declared cannot
/// be resolved: the check exits 2 naming it rather than reporting a changed
/// body.
#[test]
fn hashed_function_removed_from_the_sources_exits_2_naming_it() {
    let fixture = Fixture::acquire();
    hash_declared(&fixture, &[ENCODE_AMOUNT, MONEY_TO_BYTES]);
    fixture.edit(
        WIRE_RS,
        "pub fn to_bytes(&self)",
        "pub fn into_bytes(&self)",
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    let reports = checked.lines_naming_function(MONEY_TO_BYTES);
    assert!(
        !reports.is_empty(),
        "{MONEY_TO_BYTES} is not named in\n{checked}"
    );
    assert!(
        reports
            .iter()
            .all(|line| !line.contains("hashed function changed")),
        "a function that is gone is not a changed body:\n{checked}"
    );
}

/// A path must resolve exactly once across the workspace. The fixture's
/// binary shares the library's crate name; given a function at the same
/// path, the update exits 2 naming the path and writes nothing.
#[test]
fn path_resolved_twice_in_the_workspace_exits_2_naming_it() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    fixture.write(
        MAIN_RS,
        r#"//! A binary sharing the library's crate name, with a function at
//! the path of one of the library's.

mod wire {
    #[allow(dead_code)]
    pub fn encode_amount(amount: u64) -> Vec<u8> {
        amount.to_be_bytes().to_vec()
    }
}

fn main() {}
"#,
    );
    declare_functions(&fixture, &[ENCODE_AMOUNT]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(
        !updated.lines_naming_function(ENCODE_AMOUNT).is_empty(),
        "{ENCODE_AMOUNT} is not named in\n{updated}"
    );
    assert_eq!(fixture.lock_files(), locked);
}

/// Function (5): a path removed from `niti.toml` leaves a stale hash, which
/// the check reports with exit code 1; the update deletes that entry alone,
/// and the check after it exits 0.
#[test]
fn path_removed_from_config_is_a_stale_hash_that_update_deletes() {
    let fixture = Fixture::acquire();
    let hashed = hash_declared(&fixture, &[ENCODE_AMOUNT, MONEY_TO_BYTES]);
    declare_functions(&fixture, &[ENCODE_AMOUNT]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    assert!(
        checked.has_line_containing(&format!("stale function hash: {MONEY_TO_BYTES}")),
        "{checked}"
    );
    assert_eq!(
        checked.lines_naming_function(ENCODE_AMOUNT),
        Vec::<&str>::new(),
        "{checked}"
    );
    assert_function_summary(&checked, &[("mismatches", "1")]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        function_hashes(&fixture),
        BTreeMap::from([(ENCODE_AMOUNT.to_owned(), hashed[ENCODE_AMOUNT].clone())])
    );

    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
}

/// Function (5): with no function declared any more, every hash is stale
/// until the update, which leaves the lock directory with the declarations'
/// lock files only.
#[test]
fn every_function_undeclared_is_stale_until_update_drops_the_hashes() {
    let fixture = Fixture::acquire();
    hash_declared(&fixture, &[ENCODE_AMOUNT]);
    fixture.write(NITI_TOML, "[lock]\n");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(1), "{checked}");
    assert!(
        checked.has_line_containing(&format!("stale function hash: {ENCODE_AMOUNT}")),
        "{checked}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        fixture
            .lock_files()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        LOCK_FILES,
    );

    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
}

/// A declared function without a hash fails the check with exit code 1 as
/// unhashed, both before the first hash is written and when added to the
/// declarations later; the update hashes it.
#[test]
fn declared_function_without_a_hash_fails_check_as_unhashed() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    declare_functions(&fixture, &[ENCODE_AMOUNT]);

    let first = check(&fixture);

    assert_eq!(first.code, Some(1), "{first}");
    assert!(
        first.has_line_containing(&format!(
            "unhashed function: {ENCODE_AMOUNT} — run niti lock update"
        )),
        "{first}"
    );
    assert_function_summary(&first, &[("mismatches", "1")]);

    hash_declared(&fixture, &[ENCODE_AMOUNT]);
    declare_functions(&fixture, &[ENCODE_AMOUNT, MONEY_SERIALIZE]);

    let added = check(&fixture);

    assert_eq!(added.code, Some(1), "{added}");
    assert!(
        added.has_line_containing(&format!(
            "unhashed function: {MONEY_SERIALIZE} — run niti lock update"
        )),
        "{added}"
    );
    assert_eq!(
        added.lines_naming_function(ENCODE_AMOUNT),
        Vec::<&str>::new(),
        "{added}"
    );

    let updated = update(&fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
}

/// `niti shape show` reads the declarations' lock files beside
/// `functions.json` and is not stopped by it.
#[test]
fn show_reads_past_the_functions_lock() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    hash_declared(&fixture, &[ENCODE_AMOUNT]);

    let shown = run(&fixture, &["shape", "show", ACCOUNT_OPENED]);

    assert_eq!(shown.code, Some(0), "{shown}");
    assert!(
        contains_tree(&shown.stdout, ACCOUNT_OPENED_TREE),
        "the locked tree is not on stdout:\n{shown}"
    );
}

/// Each package declares its own functions in its own `niti.toml`. Each
/// crate's `functions.json` holds the hashes of that crate's functions only,
/// and the check sums both crates up in one summary line. Once no function of
/// a crate is declared, the update removes that crate's file and leaves the
/// other's hashes and the crate's declarations as they were.
#[test]
fn function_hashes_are_locked_in_the_directory_of_their_crate() {
    let fixture = Fixture::acquire();
    add_shared_function(&fixture);
    declare_functions(&fixture, &[ENCODE_AMOUNT]);
    declare_functions_in(&fixture, SHARED_NITI_TOML, &[SHARED_CHECKSUM]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    let root_hashes = function_hashes(&fixture);
    assert_eq!(
        root_hashes.keys().map(String::as_str).collect::<Vec<_>>(),
        [ENCODE_AMOUNT],
        "{FUNCTIONS_FILE} holds the hashes of {ROOT_CRATE} only"
    );
    assert_eq!(
        function_hashes_in(&fixture, SHARED_FUNCTIONS_FILE)
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [SHARED_CHECKSUM],
        "{SHARED_FUNCTIONS_FILE} holds the hashes of {SHARED_CRATE} only"
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_function_summary(&checked, &[("functions", "2"), ("mismatches", "0")]);

    fixture.write(SHARED_NITI_TOML, "[lock]\n");
    let dropped = update(&fixture);

    assert_eq!(dropped.code, Some(0), "{dropped}");
    let files = fixture.lock_files();
    assert!(
        !files.contains_key(SHARED_FUNCTIONS_FILE),
        "{SHARED_FUNCTIONS_FILE} is still there"
    );
    assert!(
        files.contains_key(BALANCE_FILE),
        "{BALANCE_FILE} went with the function lock of its crate"
    );
    assert_eq!(function_hashes(&fixture), root_hashes);

    let rechecked = check(&fixture);
    assert_eq!(rechecked.code, Some(0), "{rechecked}");
}

/// Package config (1): the functions `shared/niti.toml` declares,
/// with no `niti.toml` at the workspace root, are hashed into the
/// `functions.json` of `shared`'s crate, and the check right after exits 0.
#[test]
fn functions_declared_in_a_member_config_are_hashed_under_its_crate() {
    let fixture = Fixture::acquire();
    add_shared_function(&fixture);
    declare_functions_in(&fixture, SHARED_NITI_TOML, &[SHARED_CHECKSUM]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    let files = fixture.lock_files();
    assert!(
        !files.contains_key(FUNCTIONS_FILE),
        "{FUNCTIONS_FILE} was written though {ROOT_CRATE} declares no function"
    );
    assert_eq!(
        function_hashes_in(&fixture, SHARED_FUNCTIONS_FILE)
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [SHARED_CHECKSUM],
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_function_summary(&checked, &[("functions", "1"), ("mismatches", "0")]);
}

/// Package config (2): a function of the root package declared in `shared`'s
/// `niti.toml` makes both lock commands exit 2, naming the path, the file by
/// its path under the workspace root and the package, and the update writes
/// nothing.
#[test]
fn function_of_another_package_in_a_member_config_exits_2_naming_file_and_path() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    declare_functions_in(&fixture, SHARED_NITI_TOML, &[ENCODE_AMOUNT]);
    let refusal = not_a_function_of(ENCODE_AMOUNT, SHARED_NITI_TOML, SHARED_PACKAGE);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(checked.has_line_containing(&refusal), "{checked}");

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(updated.has_line_containing(&refusal), "{updated}");
    assert_eq!(fixture.lock_files(), locked);
}

/// The `niti.toml` at the root of a workspace whose root is a package is that
/// package's: a function of `shared` declared there exits 2 as not a
/// function of the root package.
#[test]
fn function_of_a_member_in_the_root_package_config_exits_2() {
    let fixture = Fixture::acquire();
    add_shared_function(&fixture);
    declare_functions(&fixture, &[SHARED_CHECKSUM]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing(&not_a_function_of(SHARED_CHECKSUM, NITI_TOML, ROOT_PACKAGE)),
        "{checked}"
    );
}

/// Makes the fixture's binary fail to compile, so that a run which gets as
/// far as checking the workspace fails there.
fn break_the_build(fixture: &Fixture) {
    fixture.write(
        MAIN_RS,
        r#"compile_error!("not to be compiled");
fn main() {}
"#,
    );
}

/// A run stopped by `niti.toml` alone: the workspace was never checked.
fn assert_not_checked(run: &Run) {
    assert!(
        !run.has_line_containing("`cargo check` failed"),
        "the workspace was checked before niti.toml was:\n{run}"
    );
}

/// A function of another package is refused from the config and the
/// metadata alone, before the workspace is checked: with a source that does
/// not compile, the run still exits 2 naming the function.
#[test]
fn function_of_another_package_is_refused_before_the_workspace_is_checked() {
    let fixture = Fixture::acquire();
    break_the_build(&fixture);
    declare_functions_in(&fixture, SHARED_NITI_TOML, &[ENCODE_AMOUNT]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing(&not_a_function_of(
            ENCODE_AMOUNT,
            SHARED_NITI_TOML,
            SHARED_PACKAGE
        )),
        "{checked}"
    );
    assert_not_checked(&checked);
}

/// A member's `niti.toml` refuses a key `niti` does not read, as the one at
/// the workspace root does, before the workspace is checked.
#[test]
fn unknown_key_in_a_member_config_exits_2_before_the_workspace_is_checked() {
    let fixture = Fixture::acquire();
    break_the_build(&fixture);
    fixture.write(
        SHARED_NITI_TOML,
        r#"[lock]
function = ["niti_fixture_shared::checksum"]
"#,
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert_unknown_field(&checked, SHARED_NITI_TOML, "function");
    assert_not_checked(&checked);
}

/// The run stopped at the `niti.toml` `file` for its unknown field `key`.
fn assert_unknown_field(run: &Run, file: &str, key: &str) {
    assert!(
        run.stderr
            .lines()
            .any(|line| line.starts_with("niti: ") && line.contains(file)),
        "{file} is not named in\n{run}"
    );
    assert!(
        run.stderr.contains(&format!("unknown field `{key}`")),
        "the unknown field `{key}` is not named in\n{run}"
    );
}

/// Package config (3): a declaration of the root package opted out in
/// `shared`'s `niti.toml` makes both lock commands exit 2, naming the path,
/// the file and the package, and the update writes nothing although a
/// declaration of `shared` is gone.
#[test]
fn declaration_of_another_package_in_unlocked_exits_2_and_update_writes_nothing() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    fixture.write(
        SHARED_NITI_TOML,
        &format!(
            r#"[lock]
unlocked = [{ACCOUNT_OPENED:?}]
"#
        ),
    );
    remove_balance_snapshot(&fixture);
    let refusal = not_declared_by(ACCOUNT_OPENED, SHARED_NITI_TOML, SHARED_PACKAGE);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(checked.has_line_containing(&refusal), "{checked}");

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(updated.has_line_containing(&refusal), "{updated}");
    assert_eq!(fixture.lock_files(), locked);
}

/// A path of `unlocked` that no declaration of the package has exits 2 as
/// not declared by it.
#[test]
fn undeclared_path_in_unlocked_exits_2() {
    let fixture = Fixture::acquire();
    let undeclared = "fixture.account.renamed";
    fixture.write(
        NITI_TOML,
        &format!(
            r#"[lock]
unlocked = [{undeclared:?}]
"#
        ),
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing(&not_declared_by(undeclared, NITI_TOML, ROOT_PACKAGE)),
        "{checked}"
    );
}

/// A declaration of `shared` opted out in `shared`'s own `niti.toml` is
/// counted as unlocked and not checked.
#[test]
fn declaration_opted_out_in_its_member_config_is_unlocked() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    fixture.write(
        SHARED_NITI_TOML,
        &format!(
            r#"[lock]
unlocked = [{BALANCE:?}]
"#
        ),
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_summary(
        &checked,
        &[
            ("locked", "3"),
            ("unlocked (opted out)", "1"),
            ("mismatches", "0"),
        ],
    );
}

/// Package config (4): with no `niti.toml` at the workspace root or in a
/// member, every declaration is locked and no function is hashed.
#[test]
fn without_any_config_every_declaration_is_locked_and_no_function_hashed() {
    let fixture = Fixture::acquire();

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        fixture
            .lock_files()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        LOCK_FILES,
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_summary(
        &checked,
        &[
            ("locked", "4"),
            ("unlocked (opted out)", "0"),
            ("mismatches", "0"),
        ],
    );
    assert!(
        !checked.has_line_containing("functions: "),
        "a function summary without a function declared:\n{checked}"
    );
}

/// Package config (5): a `niti.toml` under `.nitinol/` is read neither at the
/// workspace root nor in a member. Each opts a declaration of its package
/// out, which would leave fewer than the four declarations locked were it
/// read.
#[test]
fn niti_toml_under_nitinol_is_read_neither_at_the_root_nor_in_a_member() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    fixture.write(
        ".nitinol/niti.toml",
        &format!(
            r#"[lock]
unlocked = [{ACCOUNT_OPENED:?}]
"#
        ),
    );
    fixture.write(
        "shared/.nitinol/niti.toml",
        &format!(
            r#"[lock]
unlocked = [{BALANCE:?}]
"#
        ),
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_summary(
        &checked,
        &[
            ("locked", "4"),
            ("unlocked (opted out)", "0"),
            ("mismatches", "0"),
        ],
    );
}

/// Package config (6): the `niti.toml` at the root of a workspace whose root
/// is a package states `[workspace]` and, beside it, the root package's
/// `[lock]`, whose functions are hashed as without `[workspace]`.
#[test]
fn root_niti_toml_states_workspace_beside_the_root_package_lock() {
    let fixture = Fixture::acquire();
    fixture.write(
        NITI_TOML,
        &format!(
            r#"[workspace]

[lock]
functions = [{ENCODE_AMOUNT:?}]
"#
        ),
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        function_hashes(&fixture)
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [ENCODE_AMOUNT],
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_function_summary(&checked, &[("functions", "1"), ("mismatches", "0")]);
}

/// Package config (7): `[workspace]`, even empty, in the `niti.toml` of a
/// member other than the root exits 2 naming the file, before the workspace
/// is checked.
#[test]
fn workspace_table_in_a_member_config_exits_2_naming_the_file() {
    let fixture = Fixture::acquire();
    break_the_build(&fixture);
    fixture.write(SHARED_NITI_TOML, "[workspace]\n");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing(&format!(
            "`workspace` in {SHARED_NITI_TOML} belongs in the workspace root's niti.toml"
        )),
        "{checked}"
    );
    assert_not_checked(&checked);
}

/// Writes a package named `nitinol-contract` to
/// `CARGO_TARGET_TMPDIR/<name>-nitinol-contract`, in place of what was there,
/// and returns the `[dependencies]` line that names it: niti refuses a
/// workspace no member of which depends on nitinol-contract. It depends on
/// nothing, so that a workspace written by a test resolves without a
/// registry.
fn nitinol_contract_dependency(name: &str) -> String {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-nitinol-contract"));
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove the previous nitinol-contract");
    }
    fs::create_dir_all(dir.join("src")).expect("create the nitinol-contract package");
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "nitinol-contract"
version = "0.0.0"
edition = "2021"
publish = false
"#,
    )
    .expect("write the nitinol-contract manifest");
    fs::write(dir.join("src/lib.rs"), "").expect("write the nitinol-contract source");
    let dir = dir.to_str().expect("the nitinol-contract path is UTF-8");
    format!("nitinol-contract = {{ path = {dir:?} }}\n")
}

/// A fresh workspace under `CARGO_TARGET_TMPDIR/<name>` whose root is not a
/// package, with one member, `niti-virtual-member`, that depends on
/// nitinol-contract and does not compile: a run that gets as far as checking
/// it fails there. Returns its manifest.
fn virtual_workspace(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if root.exists() {
        fs::remove_dir_all(&root).expect("remove the previous virtual workspace");
    }
    let member_manifest = format!(
        r#"[package]
name = "niti-virtual-member"
version = "0.0.0"
edition = "2021"
publish = false

[dependencies]
{}"#,
        nitinol_contract_dependency(name)
    );
    let files = [
        (
            "Cargo.toml",
            r#"[workspace]
members = ["member"]
resolver = "2"
"#,
        ),
        ("member/Cargo.toml", member_manifest.as_str()),
        (
            "member/src/lib.rs",
            r#"pub fn checksum() {}
compile_error!("not to be compiled");
"#,
        ),
    ];
    for (file, contents) in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().expect("a file has a directory"))
            .expect("create a virtual workspace directory");
        fs::write(&path, contents).expect("write a virtual workspace file");
    }
    root.join("Cargo.toml")
}

/// Writes the `niti.toml` next to the manifest `manifest_path`.
fn write_config(manifest_path: &Path, contents: &str) {
    let dir = manifest_path.parent().expect("a manifest has a directory");
    fs::write(dir.join(NITI_TOML), contents).expect("write niti.toml");
}

fn check_workspace(manifest_path: &Path) -> Run {
    Run::of(
        fixture::niti(manifest_path, &["lock", "check"])
            .output()
            .expect("start niti"),
    )
}

/// The `niti.toml` at the root of a workspace whose root is not a package
/// states no `functions` or `unlocked`: either exits 2 saying `[lock]`
/// belongs in a package's `niti.toml`, before the workspace is checked.
#[test]
fn functions_or_unlocked_at_the_root_of_a_virtual_workspace_exit_2() {
    let manifest_path = virtual_workspace("virtual-workspace-keys");

    for (key, toml) in [
        (
            "functions",
            r#"[lock]
functions = ["niti_virtual_member::checksum"]
"#,
        ),
        (
            "unlocked",
            r#"[lock]
unlocked = ["virtual.thing"]
"#,
        ),
    ] {
        write_config(&manifest_path, toml);

        let checked = check_workspace(&manifest_path);

        assert_eq!(checked.code, Some(2), "{key}:\n{checked}");
        assert!(
            checked.has_line_containing("`lock` in niti.toml belongs in a package's niti.toml"),
            "{key}:\n{checked}"
        );
        assert_not_checked(&checked);
    }
}

/// The `niti.toml` at the root of a workspace whose root is not a package
/// takes `[workspace]` and a `[lock]` that states nothing: the run gets as
/// far as checking the workspace, whose member does not compile.
#[test]
fn workspace_and_empty_lock_at_the_root_of_a_virtual_workspace_are_taken() {
    let manifest_path = virtual_workspace("virtual-workspace-empty-lock");
    write_config(
        &manifest_path,
        r#"[workspace]

[lock]
unlocked = []
functions = []
"#,
    );

    let checked = check_workspace(&manifest_path);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing("`cargo check` failed"),
        "the run stopped before checking the workspace:\n{checked}"
    );
}

/// The `niti.toml` at the root of a workspace whose root is not a package
/// refuses a key `niti` does not read at any depth, `[workspace]` and
/// `[workspace.lock]` included, before the workspace is checked.
#[test]
fn unknown_key_at_the_root_of_a_virtual_workspace_exits_2() {
    let manifest_path = virtual_workspace("virtual-workspace-unknown-key");

    for (key, toml) in [
        ("tool", "[tool]\n"),
        (
            "members",
            r#"[workspace]
members = []
"#,
        ),
        (
            "other",
            r#"[workspace.lock]
other = 1
"#,
        ),
    ] {
        write_config(&manifest_path, toml);

        let checked = check_workspace(&manifest_path);

        assert_eq!(checked.code, Some(2), "{key}:\n{checked}");
        assert_unknown_field(&checked, NITI_TOML, key);
        assert_not_checked(&checked);
    }
}

/// The `niti.toml` at the root of a workspace whose root is not a package
/// takes `[workspace.lock.crates]`, with a crate no leaf names: the run gets
/// as far as checking the workspace, whose member does not compile.
#[test]
fn crate_policies_at_the_root_of_a_virtual_workspace_are_taken() {
    let manifest_path = virtual_workspace("virtual-workspace-crate-policies");
    write_config(
        &manifest_path,
        r#"[workspace.lock.crates]
jiff = "error"
bytes = "ignore"
serde = "warn"
"#,
    );

    let checked = check_workspace(&manifest_path);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing("`cargo check` failed"),
        "the run stopped before checking the workspace:\n{checked}"
    );
}

/// A workspace under `CARGO_TARGET_TMPDIR/<name>` whose root is a package
/// that `cargo metadata` lists after its member, neither of which compiles.
/// The member depends on nitinol-contract. Returns its manifest.
fn root_package_listed_last(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if root.exists() {
        fs::remove_dir_all(&root).expect("remove the previous workspace");
    }
    let member_manifest = format!(
        r#"[package]
name = "niti-listed-first"
version = "0.0.0"
edition = "2021"
publish = false

[dependencies]
{}"#,
        nitinol_contract_dependency(name)
    );
    let files = [
        (
            "Cargo.toml",
            r#"[package]
name = "niti-listed-last"
version = "0.0.0"
edition = "2021"
publish = false

[workspace]
members = ["member"]
resolver = "2"
"#,
        ),
        ("src/lib.rs", "compile_error!(\"not to be compiled\");\n"),
        ("member/Cargo.toml", member_manifest.as_str()),
        (
            "member/src/lib.rs",
            "compile_error!(\"not to be compiled\");\n",
        ),
    ];
    for (file, contents) in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().expect("a file has a directory"))
            .expect("create a workspace directory");
        fs::write(&path, contents).expect("write a workspace file");
    }
    root.join("Cargo.toml")
}

/// The `niti.toml` of the root package is read before a member's, whatever
/// the order `cargo metadata` lists them in: when both state an unknown key,
/// the run stops at the root's.
#[test]
fn root_package_config_is_read_before_a_member_config_listed_first() {
    let manifest_path = root_package_listed_last("root-package-listed-last");
    write_config(
        &manifest_path,
        r#"[lock]
root_key = []
"#,
    );
    let member = manifest_path
        .parent()
        .expect("a manifest has a directory")
        .join("member");
    write_config(
        &member.join("Cargo.toml"),
        r#"[lock]
member_key = []
"#,
    );

    let checked = check_workspace(&manifest_path);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert_unknown_field(&checked, NITI_TOML, "root_key");
    assert!(
        !checked.stderr.contains("member_key"),
        "the member's niti.toml was read before the root package's:\n{checked}"
    );
    assert_not_checked(&checked);
}

/// (2) A declaration moved from the root package to `shared` differs from
/// its lock file in `info` alone: the check notes it as moved between the two
/// crates, counts no mismatch, exits 0 and writes nothing; the update then
/// writes it under the new crate's directory and deletes the old file, after
/// which nothing is noted.
#[test]
fn declaration_moved_to_another_crate_is_noted_and_moved_by_update() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    move_envelope_to_shared(&fixture);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_eq!(
        checked.lines_naming(ENVELOPE),
        [
            "moved: event fixture.Envelope (niti_fixture -> niti_fixture_shared) — run niti lock update"
        ],
        "{checked}"
    );
    assert_summary(&checked, &[("locked", "4"), ("mismatches", "0")]);
    assert_eq!(fixture.lock_files(), locked, "check wrote a lock file");

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_summary(
        &updated,
        &[("locked", "4"), ("written", "1"), ("removed", "0")],
    );
    assert!(
        !updated
            .stderr
            .lines()
            .any(|line| line.starts_with("removed:")),
        "a moved declaration is not a removed one:\n{updated}"
    );
    let moved_file = "niti_fixture_shared/event/fixture.Envelope.json";
    let files = fixture.lock_files();
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            ACCOUNT_OPENED_FILE,
            "niti_fixture/event/fixture.ledger.moved.json",
            moved_file,
            BALANCE_FILE,
        ],
    );
    let moved: Value = serde_json::from_str(&files[moved_file]).expect("a lock file is JSON");
    assert_eq!(moved["info"]["crate"], SHARED_CRATE);

    let rechecked = check(&fixture);

    assert_eq!(rechecked.code, Some(0), "{rechecked}");
    assert_eq!(
        rechecked.lines_naming(ENVELOPE),
        Vec::<&str>::new(),
        "{rechecked}"
    );
    assert_summary(&rechecked, &[("mismatches", "0")]);
}

/// The last declaration of a crate moved to another crate leaves the old
/// crate's directory empty, and the update removes that directory with the
/// old file.
#[test]
fn moving_the_last_declaration_of_a_crate_removes_its_directory() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    move_balance_to_root(&fixture);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_eq!(
        checked.lines_naming(BALANCE),
        [
            "moved: snapshot fixture.Balance (niti_fixture_shared -> niti_fixture) — run niti lock update"
        ],
        "{checked}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        fixture
            .lock_files()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            ENVELOPE_FILE,
            ACCOUNT_OPENED_FILE,
            "niti_fixture/event/fixture.ledger.moved.json",
            "niti_fixture/snapshot/fixture.Balance.json",
        ],
    );
    let old_dir = fixture.lock_dir().join(SHARED_CRATE);
    assert!(
        !old_dir.exists(),
        "{} is left behind although it is empty",
        old_dir.display()
    );
}

/// (3) The same document in two crates' directories stops the check with
/// exit code 2 naming both files.
#[test]
fn one_document_in_two_crate_directories_exits_2_naming_both_files() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    let duplicate = "niti_fixture_shared/event/fixture.Envelope.json";
    write_lock_entry(&fixture, duplicate, &locked[ENVELOPE_FILE]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    for file in [ENVELOPE_FILE, duplicate] {
        assert!(
            checked.stderr.contains(file),
            "{file} is not named in\n{checked}"
        );
    }
}

/// (4) A file in the lock directory beside the crates' directories, and an
/// unknown file in a crate's directory, each stop both lock commands with
/// exit code 2 naming it, and the update writes nothing although a shape
/// changed.
#[test]
fn unknown_file_in_the_lock_or_a_crate_directory_stops_both_commands_naming_it() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    narrow_balance(&fixture);

    for entry in ["notes.txt", "niti_fixture/README.md"] {
        write_lock_entry(&fixture, entry, "notes\n");
        let before = fixture.lock_files();

        let checked = check(&fixture);
        let updated = update(&fixture);

        assert_eq!(checked.code, Some(2), "check with {entry}:\n{checked}");
        assert_unexpected_entry(&checked, entry);
        assert_eq!(updated.code, Some(2), "update with {entry}:\n{updated}");
        assert_unexpected_entry(&updated, entry);
        assert_eq!(fixture.lock_files(), before, "update wrote with {entry}");

        remove_lock_entry(&fixture, entry);
    }
}

/// Every other entry the layout has no place for stops the check with exit
/// code 2 naming it: a document left flat in the lock directory, a document
/// in a crate's directory outside a kind's, a directory of no kind's name, a
/// file in a kind's directory that is not `.json`, and a directory in a
/// kind's directory. Each pair is the file written and the entry named.
#[test]
fn every_entry_the_layout_has_no_place_for_exits_2_naming_it() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    let document = &locked[ENVELOPE_FILE];

    for (written, named) in [
        ("event.fixture.Envelope.json", "event.fixture.Envelope.json"),
        (
            "niti_fixture/fixture.Envelope.json",
            "niti_fixture/fixture.Envelope.json",
        ),
        (
            "niti_fixture/events/fixture.Envelope.json",
            "niti_fixture/events",
        ),
        (
            "niti_fixture/event/fixture.Envelope.txt",
            "niti_fixture/event/fixture.Envelope.txt",
        ),
        (
            "niti_fixture/event/nested/fixture.Envelope.json",
            "niti_fixture/event/nested",
        ),
    ] {
        write_lock_entry(&fixture, written, document);

        let checked = check(&fixture);

        assert_eq!(checked.code, Some(2), "check with {written}:\n{checked}");
        assert_unexpected_entry(&checked, named);

        remove_lock_entry(&fixture, named);
    }
}

/// `crates.json` beside the crates' directories is read by the check: one that
/// is not the crates' lock stops it with exit code 2 naming the file. The
/// update, with no crate from outside the workspace among the leaves, removes
/// it.
#[test]
fn malformed_crates_json_stops_the_check_and_update_without_leaves_removes_it() {
    let fixture = Fixture::acquire();
    lock_committed(&fixture);
    write_lock_entry(&fixture, CRATES_FILE, "not the crates' lock\n");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked
            .stderr
            .lines()
            .any(|line| line.starts_with("niti: ") && line.contains(CRATES_FILE)),
        "{CRATES_FILE} is not named in\n{checked}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert!(
        !fixture.lock_files().contains_key(CRATES_FILE),
        "{CRATES_FILE} is left although no leaf is of a crate outside the workspace"
    );
}

/// A lock file is known by what it holds, and must sit where that puts it: a
/// document under the file name of another path, or in the directory of
/// another kind, stops the check with exit code 2 naming the file.
#[test]
fn document_under_another_name_or_kind_exits_2_naming_the_file() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    let document = &locked[ENVELOPE_FILE];

    for (misplaced, created) in [
        (
            "niti_fixture/event/fixture.Parcel.json",
            "niti_fixture/event/fixture.Parcel.json",
        ),
        (
            "niti_fixture/snapshot/fixture.Envelope.json",
            "niti_fixture/snapshot",
        ),
    ] {
        remove_lock_entry(&fixture, ENVELOPE_FILE);
        write_lock_entry(&fixture, misplaced, document);

        let checked = check(&fixture);

        assert_eq!(checked.code, Some(2), "{misplaced}:\n{checked}");
        assert!(
            checked.stderr.contains(misplaced),
            "{misplaced} is not named in\n{checked}"
        );

        remove_lock_entry(&fixture, created);
        write_lock_entry(&fixture, ENVELOPE_FILE, document);
    }
}

/// A path that cannot be a file name, for a `/` in it, stops the update with
/// exit code 2 naming it, and the update writes nothing.
#[test]
fn path_that_cannot_be_a_file_name_exits_2_naming_it_and_update_writes_nothing() {
    let fixture = Fixture::acquire();
    let locked = lock_committed(&fixture);
    fixture.edit(
        LIB_RS,
        "EventType::new(\"fixture.ledger.moved\")",
        "EventType::new(\"fixture.ledger/moved\")",
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(2), "{updated}");
    assert!(
        updated.stderr.contains("fixture.ledger/moved"),
        "the path is not named in\n{updated}"
    );
    assert_eq!(fixture.lock_files(), locked);
}

/// The lock of the crates from outside the workspace that the leaves of the
/// locked declarations' shapes are of, beside the crates' directories.
const CRATES_FILE: &str = "crates.json";

/// The crate name of the package `niti-fixture-extern`, which the fixture is
/// given a path dependency on by `depend_on_extern`, and a second one under
/// another name by `depend_on_two_versions`: its name is not the package's,
/// and its version is that of the package whose artifact the compiler read.
const EXTERN_CRATE: &str = "niti_fixture_extern";
const BYTES_CRATE: &str = "bytes";
/// The version of `bytes` in the fixture's `Cargo.lock`.
const BYTES_VERSION: &str = "1.11.1";

/// The directories, under `CARGO_TARGET_TMPDIR`, of the two packages named
/// `niti-fixture-extern`. They are outside the fixture copy: a path
/// dependency inside its directory would be a member of its workspace, which
/// lists `.`, whatever its `exclude` says.
const EXTERN_DIR: &str = "fixture-extern";
const SECOND_EXTERN_DIR: &str = "fixture-extern-2";

/// `crates.json` once `depend_on_extern` gave the fixture's declarations their
/// fields from outside the workspace: `core` of `Option`, `alloc` of `String`
/// and `std` of `PathBuf` are left out.
const CRATES_JSON_WITH_EXTERN_FIELDS: &str = r#"{
  "bytes": [
    {
      "version": "1.11.1",
      "declarations": [
        "fixture.ledger.moved"
      ]
    }
  ],
  "niti_fixture_extern": [
    {
      "version": "1.0.0",
      "declarations": [
        "fixture.Envelope",
        "fixture.ledger.moved"
      ]
    }
  ]
}
"#;

/// `crates.json` once `depend_on_two_versions` gave the declarations leaves
/// of both versions of `niti_fixture_extern`: each version is listed with the
/// declarations depending on it, `Envelope` under both.
const CRATES_JSON_WITH_TWO_VERSIONS: &str = r#"{
  "bytes": [
    {
      "version": "1.11.1",
      "declarations": [
        "fixture.ledger.moved"
      ]
    }
  ],
  "niti_fixture_extern": [
    {
      "version": "1.0.0",
      "declarations": [
        "fixture.Envelope",
        "fixture.ledger.moved"
      ]
    },
    {
      "version": "2.0.0",
      "declarations": [
        "fixture.Envelope",
        "fixture.Restamped"
      ]
    }
  ]
}
"#;

/// The lock `crates.json` had before each crate held a list of versions: one
/// version per crate.
const CRATES_JSON_OF_ONE_VERSION_PER_CRATE: &str = r#"{
  "bytes": {
    "version": "1.11.1",
    "declarations": [
      "fixture.ledger.moved"
    ]
  },
  "niti_fixture_extern": {
    "version": "1.0.0",
    "declarations": [
      "fixture.Envelope",
      "fixture.ledger.moved"
    ]
  }
}
"#;

/// The fields `depend_on_extern` adds to `LedgerMoved`: one of a crate from
/// outside the workspace inside the arguments of `Option`, one of `bytes`, and
/// one of `std`.
const LEDGER_EXTERN_FIELD: &str = "    pub stamp: Option<niti_fixture_extern::Stamp>,\n";
const LEDGER_BYTES_FIELD: &str = "    pub payload: Bytes,\n";
const LEDGER_STD_FIELD: &str = "    pub origin: std::path::PathBuf,\n";
/// The field `depend_on_extern` adds to `Envelope`.
const ENVELOPE_EXTERN_FIELD: &str = "    pub stamp: niti_fixture_extern::Stamp,\n";

/// Writes the package `niti-fixture-extern` of `version`, defining `Stamp`, to
/// `CARGO_TARGET_TMPDIR/<dir>`, in place of what was there. Returns the
/// directory.
fn write_extern_package(dir: &str, version: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(dir);
    if root.exists() {
        fs::remove_dir_all(&root).expect("remove the previous extern package");
    }
    fs::create_dir_all(root.join("src")).expect("create the extern package");
    fs::write(
        root.join("src/lib.rs"),
        r#"#[derive(Clone)]
pub struct Stamp(pub u64);
"#,
    )
    .expect("write the extern package's source");
    set_extern_version(&root, version);
    root
}

/// Rewrites the manifest of the extern package in `dir` with `version`.
fn set_extern_version(dir: &Path, version: &str) {
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "niti-fixture-extern"
version = {version:?}
edition = "2021"
publish = false
"#
        ),
    )
    .expect("write the extern package's manifest");
}

/// Adds `line` to the root package's `[dependencies]`.
fn add_dependency(fixture: &Fixture, line: &str) {
    fixture.edit(
        "Cargo.toml",
        "[dependencies]\n",
        &format!(
            r#"[dependencies]
{line}
"#
        ),
    );
}

/// Gives the fixture's root package a path dependency on
/// `niti-fixture-extern` 1.0.0, and its declarations fields from outside the
/// workspace: `LedgerMoved` an `Option<Stamp>`, a `Bytes` and a `PathBuf`,
/// `Envelope` a `Stamp`. Returns the extern package's directory.
fn depend_on_extern(fixture: &Fixture) -> PathBuf {
    let dir = write_extern_package(EXTERN_DIR, "1.0.0");
    let path = dir.to_str().expect("the extern package's path is UTF-8");
    add_dependency(
        fixture,
        &format!("niti-fixture-extern = {{ path = {path:?} }}"),
    );
    fixture.edit(
        LIB_RS,
        "    pub memo: Option<u64>,\n",
        &format!("    pub memo: Option<u64>,\n{LEDGER_EXTERN_FIELD}{LEDGER_BYTES_FIELD}{LEDGER_STD_FIELD}"),
    );
    fixture.edit(
        LIB_RS,
        "    pub body: T,\n",
        &format!("    pub body: T,\n{ENVELOPE_EXTERN_FIELD}"),
    );
    dir
}

/// The name the root package depends on `niti-fixture-extern` 2.0.0 by, beside
/// 1.0.0 under its own name.
const SECOND_EXTERN_DEPENDENCY: &str = "extern_two";
/// The field `depend_on_two_versions` adds to `Envelope`, which already has
/// one of 1.0.0.
const ENVELOPE_SECOND_EXTERN_FIELD: &str = "    pub second_stamp: extern_two::Stamp,\n";
/// The declaration `depend_on_two_versions` adds, whose one field is of 2.0.0.
const RESTAMPED: &str = "fixture.Restamped";
const RESTAMPED_RS: &str = "src/restamped.rs";

/// Gives the fixture's root package a path dependency on
/// `niti-fixture-extern` 2.0.0 as `extern_two`, without a leaf of it.
fn depend_on_second_extern_version(fixture: &Fixture) {
    let dir = write_extern_package(SECOND_EXTERN_DIR, "2.0.0");
    let path = dir.to_str().expect("the extern package's path is UTF-8");
    add_dependency(
        fixture,
        &format!(
            "{SECOND_EXTERN_DEPENDENCY} = {{ package = \"niti-fixture-extern\", path = {path:?} }}"
        ),
    );
}

/// Gives the fixture `depend_on_extern`'s dependency on `niti-fixture-extern`
/// 1.0.0 and `depend_on_second_extern_version`'s on 2.0.0: `LedgerMoved` has a
/// leaf of 1.0.0 alone, `Envelope` one of each version, and the new
/// `Restamped` one of 2.0.0 alone.
fn depend_on_two_versions(fixture: &Fixture) {
    depend_on_extern(fixture);
    depend_on_second_extern_version(fixture);
    fixture.edit(
        LIB_RS,
        ENVELOPE_EXTERN_FIELD,
        &format!("{ENVELOPE_EXTERN_FIELD}{ENVELOPE_SECOND_EXTERN_FIELD}"),
    );
    fixture.edit(
        LIB_RS,
        "pub mod wire;\n",
        r#"pub mod wire;
pub mod restamped;
"#,
    );
    fixture.write(
        RESTAMPED_RS,
        r#"use nitinol::contract::Event;

use crate::FixtureCodec;

/// A declaration whose one leaf is of the second version of the extern crate.
#[derive(Clone, Event)]
#[event(family = "fixture", codec = FixtureCodec)]
pub struct Restamped {
    pub stamp: extern_two::Stamp,
}
"#,
    );
}

/// Gives the fixture `depend_on_two_versions`'s leaves and locks it, which
/// must succeed with both versions in `crates.json`.
fn lock_with_two_versions(fixture: &Fixture) {
    depend_on_two_versions(fixture);
    let updated = update(fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_json(fixture).as_deref(),
        Some(CRATES_JSON_WITH_TWO_VERSIONS),
        "{updated}"
    );
}

/// Gives the fixture's root package `depend_on_extern`'s fields and locks it,
/// which must succeed. Returns the extern package's directory.
fn lock_with_extern_fields(fixture: &Fixture) -> PathBuf {
    let dir = depend_on_extern(fixture);
    let updated = update(fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_json(fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS),
        "{updated}"
    );
    dir
}

/// Writes the root package's `niti.toml` with `[workspace.lock.crates]` holding
/// `policies`, each a crate name and its policy, and `[lock]` opting
/// `unlocked` out.
fn write_root_config(fixture: &Fixture, policies: &[(&str, &str)], unlocked: &[&str]) {
    let mut toml = String::from("[workspace.lock.crates]\n");
    for (name, policy) in policies {
        toml.push_str(&format!("{name} = {policy:?}\n"));
    }
    toml.push_str(
        r#"
[lock]
unlocked = [
"#,
    );
    for path in unlocked {
        toml.push_str(&format!("    {path:?},\n"));
    }
    toml.push_str("]\n");
    fixture.write(NITI_TOML, &toml);
}

fn write_crate_policies(fixture: &Fixture, policies: &[(&str, &str)]) {
    write_root_config(fixture, policies, &[]);
}

/// Keeps `policies` and opts both declarations with a field from outside the
/// workspace out of the lock, which leaves no leaf of `bytes` or of the extern
/// crate without changing a locked shape.
fn opt_out_extern_declarations(fixture: &Fixture, policies: &[(&str, &str)]) {
    write_root_config(fixture, policies, &[ENVELOPE, LEDGER_MOVED]);
}

/// The text of `crates.json`, none without the file.
fn crates_json(fixture: &Fixture) -> Option<String> {
    fixture.lock_files().remove(CRATES_FILE)
}

/// `crates.json` parsed.
fn crates_lock(fixture: &Fixture) -> Value {
    let text =
        crates_json(fixture).unwrap_or_else(|| panic!("no {CRATES_FILE} in the lock directory"));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{CRATES_FILE} is not JSON: {error}\n{text}"))
}

/// The crate names `crates.json` holds an entry of, in its order.
fn locked_crates(fixture: &Fixture) -> Vec<String> {
    crates_lock(fixture)
        .as_object()
        .unwrap_or_else(|| panic!("{CRATES_FILE} is not one object"))
        .keys()
        .cloned()
        .collect()
}

fn assert_crate_summary(run: &Run, expected: &[(&str, &str)]) {
    let summary = run.summary_of("crates");
    for (name, value) in expected {
        assert_eq!(
            summary.get(*name).map(String::as_str),
            Some(*value),
            "`{name}` of the crates summary in\n{run}"
        );
    }
}

fn assert_no_crate_summary(run: &Run) {
    assert!(
        !run.lines()
            .any(|line| line.trim_start().starts_with("crates: ")),
        "a crates summary line in\n{run}"
    );
}

/// The lines on stdout that name the crate `name`.
fn stdout_lines_naming_crate<'a>(run: &'a Run, name: &str) -> Vec<&'a str> {
    run.stdout
        .lines()
        .filter(|line| line.contains(name))
        .collect()
}

/// The warning `check` writes on stdout of a crate whose set of versions
/// differs from its lock: both sets, each sorted, and the declarations
/// depending on any version of it.
fn version_changed(name: &str, locked: &[&str], current: &[&str], declarations: &[&str]) -> String {
    format!(
        "`{name}` locked: {} -> current: {} — declarations depending on it: {}. Confirm its encoding is unchanged, then run `niti lock update`",
        locked.join(", "),
        current.join(", "),
        declarations.join(", ")
    )
}

fn no_longer_depended_on(name: &str) -> String {
    format!("`{name}` is no longer depended on — run `niti lock update`")
}

fn not_in_crates_json(name: &str) -> String {
    format!("`{name}` is not in crates.json — run `niti lock update`")
}

fn assert_stdout_has(run: &Run, warning: &str) {
    assert!(
        run.stdout.lines().any(|line| line.contains(warning)),
        "no `{warning}` on stdout in\n{run}"
    );
}

/// Crates (1): each crate a leaf of a locked declaration's shape is of, the
/// arguments of a leaf included, is locked in `crates.json` with its version
/// and the sorted paths of the declarations depending on it, the crates
/// sorted by name and `alloc`, `core` and `std` left out. The check right
/// after exits 0 with its summary line after those of the declarations and
/// the functions.
#[test]
fn update_locks_each_leaf_crate_with_its_version_and_declarations() {
    let fixture = Fixture::acquire();
    depend_on_extern(&fixture);
    declare_functions(&fixture, &[ENCODE_AMOUNT]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS),
        "{updated}"
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_crate_summary(&checked, &[("crates", "2"), ("changed", "0")]);
    for name in [EXTERN_CRATE, BYTES_CRATE] {
        assert_eq!(
            stdout_lines_naming_crate(&checked, &format!("`{name}`")),
            Vec::<&str>::new(),
            "a crate whose version is unchanged is reported:\n{checked}"
        );
    }
    let position = |start: &str| {
        checked
            .stdout
            .lines()
            .position(|line| line.trim_start().starts_with(start))
            .unwrap_or_else(|| panic!("no `{start}` line on stdout in\n{checked}"))
    };
    assert!(
        position("locked: ") < position("crates: ")
            && position("functions: ") < position("crates: "),
        "the crates summary is not after those of the declarations and the functions:\n{checked}"
    );
}

/// A second update over unchanged sources leaves `crates.json` alone: its
/// bytes and its modification time.
#[test]
fn second_update_over_unchanged_leaves_writes_no_crates_json() {
    let fixture = Fixture::acquire();
    lock_with_extern_fields(&fixture);
    let file = fixture.lock_dir().join(CRATES_FILE);
    let time = modified(&file);

    let second = update(&fixture);

    assert_eq!(second.code, Some(0), "{second}");
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS)
    );
    assert_eq!(modified(&file), time, "{CRATES_FILE} was written again");
}

/// The leaves of a declaration opted out of the lock are not counted: a
/// crate only it depends on is not locked, and it is not listed among the
/// declarations of a crate another declaration depends on.
#[test]
fn leaves_of_an_opted_out_declaration_are_not_counted() {
    let fixture = Fixture::acquire();
    depend_on_extern(&fixture);
    fixture.write(
        NITI_TOML,
        &format!(
            r#"[lock]
unlocked = [{LEDGER_MOVED:?}]
"#
        ),
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(locked_crates(&fixture), [EXTERN_CRATE]);
    assert_eq!(
        crates_lock(&fixture)[EXTERN_CRATE],
        serde_json::json!([{ "version": "1.0.0", "declarations": [ENVELOPE] }])
    );
}

/// Crates (2): the version of a locked crate raised is a warning on stdout
/// naming the crate, both versions and the declarations depending on it; the
/// check counts it as changed, but not as a mismatch, exits 0 and leaves
/// `crates.json` alone. The update then locks the new version, after which
/// nothing is changed.
#[test]
fn raised_version_is_a_warning_and_check_exits_0_until_update() {
    let fixture = Fixture::acquire();
    let extern_dir = lock_with_extern_fields(&fixture);
    set_extern_version(&extern_dir, "1.0.1");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_stdout_has(
        &checked,
        &version_changed(
            EXTERN_CRATE,
            &["1.0.0"],
            &["1.0.1"],
            &[ENVELOPE, LEDGER_MOVED],
        ),
    );
    assert_eq!(
        stdout_lines_naming_crate(&checked, &format!("`{BYTES_CRATE}`")),
        Vec::<&str>::new(),
        "a crate whose version is unchanged is reported:\n{checked}"
    );
    assert_crate_summary(&checked, &[("crates", "2"), ("changed", "1")]);
    assert_summary(&checked, &[("mismatches", "0")]);
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS),
        "check wrote {CRATES_FILE}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    let lock = crates_lock(&fixture);
    assert_eq!(
        lock[EXTERN_CRATE],
        serde_json::json!([{ "version": "1.0.1", "declarations": [ENVELOPE, LEDGER_MOVED] }])
    );
    assert_eq!(
        lock[BYTES_CRATE],
        serde_json::json!([{ "version": BYTES_VERSION, "declarations": [LEDGER_MOVED] }])
    );

    let rechecked = check(&fixture);

    assert_eq!(rechecked.code, Some(0), "{rechecked}");
    assert_crate_summary(&rechecked, &[("changed", "0")]);
}

/// Crates (3): a crate set to `error` in `[workspace.lock.crates]` fails the
/// check with exit code 1 for any change: its version raised, its entry
/// missing from `crates.json`, and its leaves gone.
#[test]
fn error_policy_fails_the_check_with_exit_1_for_any_change_of_its_crate() {
    let fixture = Fixture::acquire();
    write_crate_policies(&fixture, &[(EXTERN_CRATE, "error")]);
    let extern_dir = lock_with_extern_fields(&fixture);

    set_extern_version(&extern_dir, "1.0.1");
    let raised = check(&fixture);

    assert_eq!(raised.code, Some(1), "{raised}");
    assert_stdout_has(
        &raised,
        &version_changed(
            EXTERN_CRATE,
            &["1.0.0"],
            &["1.0.1"],
            &[ENVELOPE, LEDGER_MOVED],
        ),
    );

    let updated = update(&fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    let mut lock = crates_lock(&fixture);
    lock.as_object_mut()
        .expect("crates.json is one object")
        .remove(EXTERN_CRATE);
    write_lock_entry(
        &fixture,
        CRATES_FILE,
        &serde_json::to_string_pretty(&lock).expect("print the crates' lock"),
    );
    let missing = check(&fixture);

    assert_eq!(missing.code, Some(1), "{missing}");
    assert_stdout_has(&missing, &not_in_crates_json(EXTERN_CRATE));

    let updated = update(&fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    opt_out_extern_declarations(&fixture, &[(EXTERN_CRATE, "error")]);
    let gone = check(&fixture);

    assert_eq!(gone.code, Some(1), "{gone}");
    assert_stdout_has(&gone, &no_longer_depended_on(EXTERN_CRATE));
}

/// Crates (3): a crate set to `ignore` is still locked in `crates.json`, but
/// neither its version raised nor its leaves gone is reported or counted, and
/// the check exits 0.
#[test]
fn ignore_policy_locks_the_crate_but_reports_nothing_of_it() {
    let fixture = Fixture::acquire();
    write_crate_policies(&fixture, &[(EXTERN_CRATE, "ignore")]);
    let extern_dir = lock_with_extern_fields(&fixture);

    set_extern_version(&extern_dir, "1.0.1");
    let raised = check(&fixture);

    assert_eq!(raised.code, Some(0), "{raised}");
    assert_eq!(
        raised
            .lines()
            .filter(|line| line.contains(EXTERN_CRATE))
            .collect::<Vec<_>>(),
        Vec::<&str>::new(),
        "an ignored crate is reported:\n{raised}"
    );
    assert_crate_summary(&raised, &[("changed", "0")]);

    let updated = update(&fixture);
    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_lock(&fixture)[EXTERN_CRATE],
        serde_json::json!([{ "version": "1.0.1", "declarations": [ENVELOPE, LEDGER_MOVED] }])
    );
    opt_out_extern_declarations(&fixture, &[(EXTERN_CRATE, "ignore")]);
    let gone = check(&fixture);

    assert_eq!(gone.code, Some(0), "{gone}");
    assert_eq!(
        gone.lines()
            .filter(|line| line.contains(EXTERN_CRATE))
            .collect::<Vec<_>>(),
        Vec::<&str>::new(),
        "an ignored crate is reported:\n{gone}"
    );
    assert_stdout_has(&gone, &no_longer_depended_on(BYTES_CRATE));
    assert_crate_summary(&gone, &[("changed", "1")]);
}

/// A policy in `[workspace.lock.crates]` other than `warn`, `error` and
/// `ignore`, in any case, exits 2 naming the file before the workspace is
/// checked.
#[test]
fn crate_policy_other_than_the_three_exits_2_before_the_workspace_is_checked() {
    let fixture = Fixture::acquire();
    break_the_build(&fixture);

    for policy in ["fatal", "Warn", ""] {
        write_crate_policies(&fixture, &[(BYTES_CRATE, policy)]);

        let checked = check(&fixture);

        assert_eq!(checked.code, Some(2), "{policy:?}:\n{checked}");
        assert!(
            checked
                .stderr
                .lines()
                .any(|line| line.starts_with("niti: ") && line.contains(NITI_TOML)),
            "{policy:?}: {NITI_TOML} is not named in\n{checked}"
        );
        assert_not_checked(&checked);
    }
}

/// A crate in `[workspace.lock.crates]` that no leaf is of, whether in the
/// dependency graph or not, is neither refused nor reported, and without a
/// crate from outside the workspace among the leaves there is no crates
/// summary line.
#[test]
fn crate_policy_of_a_crate_no_leaf_is_of_is_neither_refused_nor_reported() {
    let fixture = Fixture::acquire();
    write_crate_policies(&fixture, &[("jiff", "error"), ("no_such_crate", "warn")]);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    for name in ["jiff", "no_such_crate"] {
        assert_eq!(
            checked
                .lines()
                .filter(|line| line.contains(name))
                .collect::<Vec<_>>(),
            Vec::<&str>::new(),
            "{name} is reported:\n{checked}"
        );
    }
    assert_no_crate_summary(&checked);
}

/// Without a crate from outside the workspace among the leaves and without
/// `crates.json`, neither lock command writes a crates summary line, and the
/// update writes no `crates.json`.
#[test]
fn without_leaf_crates_or_crates_json_there_is_no_crates_summary() {
    let fixture = Fixture::acquire();

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_no_crate_summary(&updated);
    assert_eq!(crates_json(&fixture), None);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_no_crate_summary(&checked);
}

/// A locked crate no leaf is of any longer, here for the declarations
/// depending on it opted out, is a warning: the check counts it as changed,
/// exits 0 and leaves `crates.json` alone.
#[test]
fn locked_crate_without_leaves_is_a_warning_and_check_exits_0() {
    let fixture = Fixture::acquire();
    lock_with_extern_fields(&fixture);
    opt_out_extern_declarations(&fixture, &[]);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    for name in [EXTERN_CRATE, BYTES_CRATE] {
        assert_stdout_has(&checked, &no_longer_depended_on(name));
    }
    assert_crate_summary(&checked, &[("changed", "2")]);
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS),
        "check wrote {CRATES_FILE}"
    );
}

/// Crates (4): the update drops the entry of a crate whose leaves are gone
/// from the sources and keeps the others; once no leaf is of a crate from
/// outside the workspace, it removes `crates.json`, and neither command
/// writes a crates summary line any longer.
#[test]
fn update_drops_the_entry_of_a_crate_gone_from_the_leaves_and_then_the_file() {
    let fixture = Fixture::acquire();
    lock_with_extern_fields(&fixture);
    fixture.edit(LIB_RS, LEDGER_EXTERN_FIELD, "");
    fixture.edit(LIB_RS, ENVELOPE_EXTERN_FIELD, "");

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(locked_crates(&fixture), [BYTES_CRATE]);
    assert_eq!(
        crates_lock(&fixture)[BYTES_CRATE],
        serde_json::json!([{ "version": BYTES_VERSION, "declarations": [LEDGER_MOVED] }])
    );

    fixture.edit(LIB_RS, LEDGER_BYTES_FIELD, "");
    let emptied = update(&fixture);

    assert_eq!(emptied.code, Some(0), "{emptied}");
    assert_eq!(crates_json(&fixture), None, "{emptied}");
    assert_no_crate_summary(&emptied);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_no_crate_summary(&checked);
}

/// A crate among the leaves that `crates.json` has no entry of, or that has no
/// `crates.json` at all, is a warning: the check counts it as changed and
/// exits 0.
#[test]
fn leaf_crate_missing_from_crates_json_is_a_warning_and_check_exits_0() {
    let fixture = Fixture::acquire();
    lock_with_extern_fields(&fixture);
    remove_lock_entry(&fixture, CRATES_FILE);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    for name in [EXTERN_CRATE, BYTES_CRATE] {
        assert_stdout_has(&checked, &not_in_crates_json(name));
    }
    assert_crate_summary(&checked, &[("crates", "2"), ("changed", "2")]);
}

/// A crate the dependency graph holds in two versions, of which the leaves
/// name one alone, is locked with the version of the artifact the compiler
/// read, as it is with one version in the graph: the check right after counts
/// nothing as changed and exits 0, under `error` too.
#[test]
fn crate_in_two_versions_of_which_one_is_a_leaf_is_locked_with_that_version() {
    let fixture = Fixture::acquire();
    write_crate_policies(&fixture, &[(EXTERN_CRATE, "error")]);
    depend_on_extern(&fixture);
    depend_on_second_extern_version(&fixture);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS),
        "{updated}"
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_crate_summary(&checked, &[("crates", "2"), ("changed", "0")]);
}

/// Each version of a crate the leaves name in two versions is
/// locked in `crates.json`, sorted, with the declarations depending on it: a
/// declaration with a leaf of each version is listed under both. The check
/// right after counts nothing as changed and exits 0, and `unknown` is on no
/// line either command writes.
#[test]
fn update_locks_each_version_of_a_crate_with_the_declarations_depending_on_it() {
    let fixture = Fixture::acquire();
    depend_on_two_versions(&fixture);

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_TWO_VERSIONS),
        "{updated}"
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(0), "{checked}");
    assert_crate_summary(&checked, &[("crates", "2"), ("changed", "0")]);
    assert_summary(&checked, &[("mismatches", "0")]);
    for run in [&updated, &checked] {
        assert_eq!(
            run.lines()
                .filter(|line| line.to_lowercase().contains("unknown"))
                .collect::<Vec<_>>(),
            Vec::<&str>::new(),
            "a line names `unknown` in\n{run}"
        );
    }
}

/// The update right after one that compiled both versions of the extern crate
/// compiles no dependency again, every one of them fresh to `cargo`, and still
/// finds the version of each artifact: it exits 0 and leaves the same bytes in
/// `crates.json`.
#[test]
fn second_update_with_every_dependency_fresh_finds_the_same_versions() {
    let fixture = Fixture::acquire();
    depend_on_two_versions(&fixture);
    let compiled_extern = |run: &Run| -> Vec<String> {
        run.stderr
            .lines()
            .map(str::trim_start)
            .filter(|line| {
                (line.starts_with("Checking ") || line.starts_with("Compiling "))
                    && line.contains("niti-fixture-extern")
            })
            .map(str::to_owned)
            .collect()
    };
    let first = update(&fixture);
    assert_eq!(first.code, Some(0), "{first}");
    assert_eq!(
        compiled_extern(&first).len(),
        2,
        "the first update did not compile both versions of the extern crate:\n{first}"
    );
    let locked = crates_json(&fixture);
    assert_eq!(
        locked.as_deref(),
        Some(CRATES_JSON_WITH_TWO_VERSIONS),
        "{first}"
    );

    let second = update(&fixture);

    assert_eq!(second.code, Some(0), "{second}");
    assert_eq!(
        compiled_extern(&second),
        Vec::<String>::new(),
        "the second update compiled the extern crate again:\n{second}"
    );
    assert_eq!(crates_json(&fixture), locked, "{second}");
}

/// Under `error`, a crate of two versions whose locked set of versions differs
/// from that of the sources in one version, raised or missing, fails the check
/// with exit code 1 and a report of both sets, each sorted, and of the
/// declarations depending on any version of it; the crate of one version
/// unchanged is not reported, and no declaration is a mismatch.
#[test]
fn error_policy_reports_both_sets_when_one_of_two_versions_differs_from_the_lock() {
    let fixture = Fixture::acquire();
    write_crate_policies(&fixture, &[(EXTERN_CRATE, "error")]);
    lock_with_two_versions(&fixture);
    let current = crates_lock(&fixture);

    for (case, locked_versions) in [
        ("one version raised", ["1.0.0", "1.5.0"].as_slice()),
        ("one version missing", ["1.0.0"].as_slice()),
    ] {
        let mut lock = current.clone();
        let versions = lock[EXTERN_CRATE]
            .as_array_mut()
            .expect("a crate's entry in crates.json is a list of versions");
        assert_eq!(versions.len(), 2, "{case}: {current}");
        match locked_versions {
            [_, raised] => versions[1]["version"] = Value::from(*raised),
            _ => {
                versions.remove(1);
            }
        }
        write_lock_entry(
            &fixture,
            CRATES_FILE,
            &serde_json::to_string_pretty(&lock).expect("print the crates' lock"),
        );

        let checked = check(&fixture);

        assert_eq!(checked.code, Some(1), "{case}:\n{checked}");
        assert_eq!(
            stdout_lines_naming_crate(&checked, &format!("`{EXTERN_CRATE}`")),
            [version_changed(
                EXTERN_CRATE,
                locked_versions,
                &["1.0.0", "2.0.0"],
                &[ENVELOPE, RESTAMPED, LEDGER_MOVED],
            )],
            "{case}:\n{checked}"
        );
        assert_eq!(
            stdout_lines_naming_crate(&checked, &format!("`{BYTES_CRATE}`")),
            Vec::<&str>::new(),
            "{case}: a crate whose version is unchanged is reported:\n{checked}"
        );
        assert_crate_summary(&checked, &[("crates", "2"), ("changed", "1")]);
        assert_summary(&checked, &[("mismatches", "0")]);
    }
}

/// `crates.json` of the form that held one version per crate stops the check
/// with exit code 2, naming the file and `niti lock update`, which rewrites
/// it in the form of today: the check after it exits 0.
#[test]
fn crates_json_of_one_version_per_crate_exits_2_until_update_rewrites_it() {
    let fixture = Fixture::acquire();
    lock_with_extern_fields(&fixture);
    write_lock_entry(&fixture, CRATES_FILE, CRATES_JSON_OF_ONE_VERSION_PER_CRATE);

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    let error = checked
        .stderr
        .lines()
        .skip_while(|line| !(line.starts_with("niti: ") && line.contains(CRATES_FILE)))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !error.is_empty(),
        "{CRATES_FILE} is not named in\n{checked}"
    );
    assert!(
        error.contains("niti lock update"),
        "the error does not name `niti lock update`:\n{checked}"
    );

    let updated = update(&fixture);

    assert_eq!(updated.code, Some(0), "{updated}");
    assert_eq!(
        crates_json(&fixture).as_deref(),
        Some(CRATES_JSON_WITH_EXTERN_FIELDS),
        "{updated}"
    );

    let rechecked = check(&fixture);

    assert_eq!(rechecked.code, Some(0), "{rechecked}");
    assert_crate_summary(&rechecked, &[("changed", "0")]);
}

/// Crates (5): `[workspace.lock.crates]` in the `niti.toml` of a member other
/// than the root exits 2 naming the file, before the workspace is checked.
#[test]
fn crate_policies_in_a_member_config_exit_2_naming_the_file() {
    let fixture = Fixture::acquire();
    break_the_build(&fixture);
    fixture.write(
        SHARED_NITI_TOML,
        &format!(
            r#"[workspace.lock.crates]
{BYTES_CRATE} = "error"
"#
        ),
    );

    let checked = check(&fixture);

    assert_eq!(checked.code, Some(2), "{checked}");
    assert!(
        checked.has_line_containing(&format!(
            "`workspace` in {SHARED_NITI_TOML} belongs in the workspace root's niti.toml"
        )),
        "{checked}"
    );
    assert_not_checked(&checked);
}
