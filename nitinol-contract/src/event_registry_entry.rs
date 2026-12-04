use crate::event_type::{is_within_reserved_namespace, EventType};
use crate::media_type::MediaType;

/// Which kind of declaration an [`EventRegistryEntry`] was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclarationKind {
    /// A domain event, or a record the framework keeps of its own, written to
    /// a journal.
    Event,
    /// A snapshot value an aggregate is checkpointed as.
    Snapshot,
}

/// One declaration, as the machinery collects it.
///
/// A declaration is a single type, and a row of it carries that type's one
/// path — which arm of an enum the row holds is the payload's to say. The entry
/// therefore carries one path, together with the kind of declaration, the
/// revision of its wire shape and the content type its format names.
///
/// The entry is how a declaration tells the machinery what it is: the machinery
/// gathers every entry a binary links (the `EVENT_REGISTRY` slice
/// `nitinol-persistence` owns) and restores a stored row's declaration from the
/// path the row carries. What it reads is exactly what the entry was built
/// with, through the accessors; building one stays with
/// [`event`](Self::event) and [`snapshot`](Self::snapshot), which refuse the
/// reserved namespace and revision `0`.
///
/// `declared_by` names the declaring type well enough for a caller to go and
/// find it. Nothing resolves against it; it is what a collision is reported
/// with, and collection happens at link time, so without it the two definitions
/// to rename are not otherwise in front of the caller.
#[derive(Debug)]
pub struct EventRegistryEntry {
    declared_by: &'static str,
    kind: DeclarationKind,
    path: EventType,
    revision: u32,
    content_type: MediaType,
}

impl EventRegistryEntry {
    /// An entry for an event declared outside the `nitinol` reserved namespace.
    ///
    /// # Panics
    ///
    /// When `path` lies within the reserved namespace or `revision` is `0`.
    /// A declaration reaches the `event_type` column through its entry as much
    /// as through its `EVENT_TYPE`, so the namespace is refused here too —
    /// while the `static` holding the entry is evaluated, which is a compile
    /// error rather than a condition a running deployment discovers.
    pub const fn event(
        declared_by: &'static str,
        path: EventType,
        revision: u32,
        content_type: MediaType,
    ) -> Self {
        Self::declared(
            declared_by,
            DeclarationKind::Event,
            path,
            revision,
            content_type,
        )
    }

    /// An entry for a snapshot value declared outside the `nitinol` reserved
    /// namespace.
    ///
    /// # Panics
    ///
    /// As [`event`](Self::event) does: when `path` lies within the reserved
    /// namespace or `revision` is `0`.
    pub const fn snapshot(
        declared_by: &'static str,
        path: EventType,
        revision: u32,
        content_type: MediaType,
    ) -> Self {
        Self::declared(
            declared_by,
            DeclarationKind::Snapshot,
            path,
            revision,
            content_type,
        )
    }

    const fn declared(
        declared_by: &'static str,
        kind: DeclarationKind,
        path: EventType,
        revision: u32,
        content_type: MediaType,
    ) -> Self {
        if is_within_reserved_namespace(path.family().as_str()) {
            panic!(
                "an entry claiming a path within the `nitinol` reserved namespace belongs to \
                 framework-owned records; name the family outside it"
            );
        }
        Self::reserved(declared_by, kind, path, revision, content_type)
    }

    /// The same entry without the namespace refusal, for the framework's own
    /// records. A revision is numbered from 1 whoever declares it.
    const fn reserved(
        declared_by: &'static str,
        kind: DeclarationKind,
        path: EventType,
        revision: u32,
        content_type: MediaType,
    ) -> Self {
        if revision == 0 {
            panic!("a revision is numbered from 1; an entry cannot declare revision 0");
        }
        Self {
            declared_by,
            kind,
            path,
            revision,
            content_type,
        }
    }

    /// The declaring type this entry was built for.
    pub const fn declared_by(&self) -> &'static str {
        self.declared_by
    }

    /// Whether this entry declares an event or a snapshot value.
    pub const fn kind(&self) -> DeclarationKind {
        self.kind
    }

    /// The one path this declaration is written down under.
    pub const fn path(&self) -> EventType {
        self.path
    }

    /// The revision of this declaration's wire shape.
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    /// The content type this declaration's format names.
    pub const fn content_type(&self) -> MediaType {
        self.content_type
    }
}

/// Build an [`EventRegistryEntry`] whose path lies inside the `nitinol`
/// reserved namespace.
///
/// The counterpart of
/// [`reserved_family`](crate::event_type::reserved_family): a framework record
/// is collected the way a user declaration is, and this is what lets its entry
/// name the family [`EventRegistryEntry::event`] refuses. It waives the
/// namespace rule alone; revision `0` is refused here too.
///
/// Reachable only through this crate's `__private`, which `nitinol-persistence`
/// re-exports in its own; it is not a user surface.
pub const fn reserved_event_registry_entry(
    declared_by: &'static str,
    kind: DeclarationKind,
    path: EventType,
    revision: u32,
    content_type: MediaType,
) -> EventRegistryEntry {
    EventRegistryEntry::reserved(declared_by, kind, path, revision, content_type)
}

#[cfg(doctest)]
mod compile_fail_fixtures {
    /// An entry at revision `0` is refused while the `static` holding it is
    /// evaluated:
    ///
    /// ```compile_fail
    /// use nitinol_contract::{EventRegistryEntry, EventType, Family, MediaType, TypeName};
    ///
    /// static ENTRY: EventRegistryEntry = EventRegistryEntry::event(
    ///     "doc::Opened",
    ///     EventType::new(Family::new("shop.order"), TypeName::new("Opened")),
    ///     0,
    ///     MediaType::new("application/json"),
    /// );
    /// ```
    ///
    /// ```compile_fail
    /// use nitinol_contract::{EventRegistryEntry, EventType, Family, MediaType, TypeName};
    ///
    /// static ENTRY: EventRegistryEntry = EventRegistryEntry::snapshot(
    ///     "doc::OrderState",
    ///     EventType::new(Family::new("shop.order"), TypeName::new("OrderState")),
    ///     0,
    ///     MediaType::new("application/json"),
    /// );
    /// ```
    fn an_entry_at_revision_zero_is_refused_at_compile_time() {}
}
