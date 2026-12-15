//! [`MaterializedPath`], the owned form of an [`EventType`].
//!
//! An `EventType` borrows a canonical path and a `MaterializedPath` owns one,
//! as [`std::path::Path`] and [`std::path::PathBuf`] do. A row read back from
//! storage carries a `MaterializedPath`, parsed at the store boundary through
//! the same shape rule [`EventType::new`] applies to a declaration; everything
//! a path is asked — its family, its type name, its segments, whether it lies
//! within another — is answered by the `EventType` it dereferences to.
//!
//! Both forms compare, hash and order as the path's text does. A map keyed by
//! `MaterializedPath` is therefore looked up with an `&EventType` through
//! [`Borrow`], a map keyed by `&'static EventType` is looked up with `&*path`,
//! and a row is matched to the type that declares it with `==`, none of which
//! allocates.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

use crate::event_type::{validate, view_of_validated, EventType, EventTypeParseError};

/// The owned form of an [`EventType`]: a canonical `.`-separated path, such as
/// `shop.order.Placed`, whose segments are each an ASCII letter followed by
/// ASCII letters, digits, `_` and `-`.
///
/// Built only by parsing a string, which applies the shape rule, or from an
/// `&EventType`, which is already canonical; the text it holds is therefore
/// always a canonical path.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaterializedPath(String);

impl Deref for MaterializedPath {
    type Target = EventType;

    fn deref(&self) -> &EventType {
        view_of_validated(&self.0)
    }
}

impl Borrow<EventType> for MaterializedPath {
    fn borrow(&self) -> &EventType {
        self
    }
}

impl AsRef<EventType> for MaterializedPath {
    fn as_ref(&self) -> &EventType {
        self
    }
}

impl From<&EventType> for MaterializedPath {
    fn from(event_type: &EventType) -> Self {
        Self(event_type.as_str().to_owned())
    }
}

/// A path is non-empty, has no empty segment, and each of its segments is an
/// ASCII letter followed by ASCII letters, digits, `_` and `-`: the shape rule
/// [`EventType::try_from_str`] applies. The reserved namespace is not refused
/// here, because rows the framework writes for itself carry it.
impl FromStr for MaterializedPath {
    type Err = EventTypeParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match validate(s.as_bytes()) {
            Ok(()) => Ok(Self(s.to_owned())),
            Err(violation) => Err(EventTypeParseError::of(violation, s)),
        }
    }
}

impl fmt::Display for MaterializedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for MaterializedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl PartialEq<EventType> for MaterializedPath {
    fn eq(&self, other: &EventType) -> bool {
        **self == *other
    }
}

impl PartialEq<&EventType> for MaterializedPath {
    fn eq(&self, other: &&EventType) -> bool {
        **self == **other
    }
}

impl PartialEq<MaterializedPath> for EventType {
    fn eq(&self, other: &MaterializedPath) -> bool {
        *self == **other
    }
}
