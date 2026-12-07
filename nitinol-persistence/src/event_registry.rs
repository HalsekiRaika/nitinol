use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::LazyLock;

use linkme::distributed_slice;
use nitinol_contract::{DeclarationKind, EventRegistryEntry, EventType, MaterializedPath};

/// Where every declaration in a binary places its entry.
///
/// `#[derive(Event)]` writes the placement for a type it expands over; a
/// hand-written `impl Event` or `SystemEvent` places the same shape itself:
///
/// ```
/// use linkme::distributed_slice;
/// use nitinol_persistence::{EventRegistryEntry, EventType, MediaType, EVENT_REGISTRY};
///
/// const OPENED: &EventType = EventType::new("shop.Opened");
///
/// #[distributed_slice(EVENT_REGISTRY)]
/// static OPENED_ENTRY: EventRegistryEntry = EventRegistryEntry::event(
///     concat!(module_path!(), "::Opened"),
///     OPENED,
///     1,
///     MediaType::new("application/json"),
/// );
/// ```
///
/// - Placing the entry is the whole of it: [`linked_registry`] enumerates the
///   declarations this binary linked out of this slice, in place of
///   reflection, and looks one up by its kind and path.
/// - The slice is not what a row is loaded through. A store loads every row
///   with the path it carries, whether or not a declaration of this binary
///   claims that path.
/// - The linker fills the slice, so a crate no item of the binary references
///   may be dropped from the link with its entries, silently. Its rows are
///   still loaded; what is lost is the declaration — the enumeration does not
///   list it, and two of its declarations claiming one path go unnoticed. A
///   binary that depends on a crate only for its event declarations has to
///   reference something of that crate.
/// - Collection is native-only (servers, Tauri); WASM targets do not gather
///   statics into one named region of the binary.
#[distributed_slice]
pub static EVENT_REGISTRY: [EventRegistryEntry];

/// The declarations of a binary, keyed by their kind and the canonical path
/// each is written down as.
///
/// An event and a snapshot value may be written down as one path: they are
/// declarations of different kinds, and each is found under its own. Two
/// declarations of one kind cannot share a path; the registry is not built
/// from entries that do.
#[derive(Debug)]
pub struct EventRegistry {
    declarations: HashMap<DeclarationKind, HashMap<MaterializedPath, &'static EventRegistryEntry>>,
}

impl EventRegistry {
    /// The declaration of `kind` written down as `path`, or `None` if no entry
    /// of that kind claims it.
    ///
    /// `path` is a declaration's `&'static EventType` or a row's path borrowed
    /// as `&*row.event_type`; neither allocates.
    pub fn lookup(
        &self,
        kind: DeclarationKind,
        path: &EventType,
    ) -> Option<&'static EventRegistryEntry> {
        self.declarations.get(&kind)?.get(path).copied()
    }

    /// Every declaration the registry was built from, of both kinds, in no
    /// particular order.
    pub fn declarations(&self) -> impl Iterator<Item = &'static EventRegistryEntry> + '_ {
        self.declarations
            .values()
            .flat_map(|by_path| by_path.values().copied())
    }

    /// How many declarations the registry was built from.
    pub fn len(&self) -> usize {
        self.declarations.values().map(HashMap::len).sum()
    }

    /// Whether the registry was built from no declarations at all.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The declarations this binary linked, built once for the process.
///
/// What it lists is what reached [`EVENT_REGISTRY`]; see that slice for what
/// link-time collection does not reach. It stands in for reflection: it
/// enumerates the declarations and looks one up by its kind and path. It does
/// not restore rows — a row is loaded with the path it carries, declared or
/// not.
///
/// A binary whose declarations collide has no registry either time it is asked
/// for: the outcome is built once and handed out again, so the refusal is not
/// consumed by whoever asked first.
pub fn linked_registry() -> Result<&'static EventRegistry, &'static EventRegistryError> {
    static LINKED: LazyLock<Result<EventRegistry, EventRegistryError>> =
        LazyLock::new(|| event_registry_from_entries(EVENT_REGISTRY.iter()));

    LINKED.as_ref()
}

/// The registry of `entries`, whatever gathered them.
///
/// One canonical path answers for one declaration of each kind, so an entry
/// claiming a path another entry of its kind already claimed fails the build
/// outright: two types declaring one family and one type name between them are
/// written down as the same string, and a lookup of it would find whichever
/// came last. A declaration collected twice fails the same way — which of the
/// two copies the linker placed last would otherwise decide what the registry
/// answers.
///
/// This is the run-time half of the two layers a collision is caught by. The
/// link-time half is the symbol a declaration exports under its own canonical
/// path, which neither reaches an entry placed by hand nor survives every way
/// a binary can be linked — so this layer runs whatever the other found.
///
/// Reachable only through `nitinol_persistence::__private`, where it serves the
/// process-wide build above and the suites that judge this validation on its
/// own; it is not a user surface.
pub fn event_registry_from_entries<I>(entries: I) -> Result<EventRegistry, EventRegistryError>
where
    I: IntoIterator<Item = &'static EventRegistryEntry>,
{
    // Ordered by kind and path so that a refusal reads the same from one build
    // to the next: the order entries reach here in is the linker's, which
    // nothing in the source fixes.
    let mut claims: BTreeMap<(&'static str, &'static str), Claim> = BTreeMap::new();
    for entry in entries {
        let kind = entry.kind();
        let path = entry.path().as_str();
        claims
            .entry((kind_label(kind), path))
            .or_insert_with(|| Claim {
                kind,
                entries: Vec::new(),
            })
            .entries
            .push(entry);
    }

    let mut declarations: HashMap<DeclarationKind, HashMap<MaterializedPath, _>> = HashMap::new();
    let mut collisions = Vec::new();
    for ((_, path), claim) in claims {
        match claim.entries.as_slice() {
            [entry] => {
                declarations
                    .entry(claim.kind)
                    .or_default()
                    .insert(entry.path().to_owned(), *entry);
            }
            // Every contested path is reported, not only the first, so a
            // caller fixes them in one pass rather than one build per
            // collision.
            contested => {
                let mut declared_by: Vec<&'static str> =
                    contested.iter().map(|entry| entry.declared_by()).collect();
                declared_by.sort_unstable();
                collisions.push(Collision {
                    kind: claim.kind,
                    path: path.to_owned(),
                    declared_by,
                });
            }
        }
    }

    if !collisions.is_empty() {
        return Err(EventRegistryError { collisions });
    }

    Ok(EventRegistry { declarations })
}

/// How a kind of declaration is named in a refusal, and ordered among others.
fn kind_label(kind: DeclarationKind) -> &'static str {
    match kind {
        DeclarationKind::Event => "event",
        DeclarationKind::Snapshot => "snapshot",
    }
}

/// Every entry of one kind that claimed one canonical path while entries are
/// being read.
struct Claim {
    kind: DeclarationKind,
    entries: Vec<&'static EventRegistryEntry>,
}

/// One canonical path, and every declaration of one kind that claimed it.
#[derive(Clone, Debug)]
struct Collision {
    kind: DeclarationKind,
    path: String,
    declared_by: Vec<&'static str>,
}

/// A registry could not be built from the entries it was given.
///
/// `Clone` because the process-wide build is kept and handed out by reference:
/// a caller that reports the refusal as a failure of its own takes a copy
/// rather than borrowing for as long as it lives.
#[derive(Clone, Debug)]
pub struct EventRegistryError {
    collisions: Vec<Collision>,
}

impl fmt::Display for EventRegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "a canonical path answers for one declaration of each kind, and these were claimed \
             more than once: ",
        )?;
        for (nth, collision) in self.collisions.iter().enumerate() {
            if nth > 0 {
                f.write_str("; ")?;
            }
            write!(
                f,
                "{} {:?} claimed by ",
                kind_label(collision.kind),
                collision.path
            )?;
            for (nth, declared_by) in collision.declared_by.iter().enumerate() {
                if nth > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{declared_by:?}")?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for EventRegistryError {}
