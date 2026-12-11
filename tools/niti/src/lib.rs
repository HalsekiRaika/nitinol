//! The parts of `niti` that do not need the compiler: the shape tree of a
//! declaration's type, the document a declaration is written, dumped and
//! locked as, and the per-crate files `niti-driver` hands those declarations
//! to `niti` in.
//!
//! Both binaries link this library. Only `niti-driver` links the compiler's
//! own crates, so that `niti` starts, and can say which toolchain is missing,
//! on a machine where that toolchain is not installed.

mod document;
mod shape;
mod shapes;

pub use document::{check_identity, split_file_name, Declaration, Info, Kind, FILE_EXTENSION};
pub use shape::{single_line, ArrayLen, Field, FieldName, ShapeNode, Variant};
pub use shapes::{read_shapes, write_crate_shapes, ShapesError};

/// The toolchain `niti` drives `cargo` with and `niti-driver` is built by.
pub const TOOLCHAIN: &str = "nightly-2026-10-30";

/// The directory `niti-driver` writes one `<crate>.json` per crate into.
pub const SHAPES_DIR_ENV: &str = "NITI_SHAPES_DIR";

/// The crate names of every target of every workspace member, separated by
/// [`WORKSPACE_CRATES_SEPARATOR`]. Their types are expanded in a shape.
pub const WORKSPACE_CRATES_ENV: &str = "NITI_WORKSPACE_CRATES";

/// Separates the names in [`WORKSPACE_CRATES_ENV`].
pub const WORKSPACE_CRATES_SEPARATOR: char = ',';

/// The sysroot of [`TOOLCHAIN`], passed to the compiler `niti-driver` runs.
pub const SYSROOT_ENV: &str = "NITI_SYSROOT";
