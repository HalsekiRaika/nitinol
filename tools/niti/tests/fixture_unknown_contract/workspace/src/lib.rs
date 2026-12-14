//! A crate whose dependency graph holds a `nitinol_contract` that niti cannot
//! read: it has no trait `Event`.

// The compiler loads an `--extern` crate only once it is named.
use nitinol_contract as _;
