//! The parts of `niti` that do not need the compiler: the shape tree of a
//! declaration's type, the document a declaration is written, dumped and
//! locked as, the paths and hashes of the functions locked beside the
//! declarations, and the files `niti-driver` hands both to `niti` in.
//!
//! Both binaries link this library. Only `niti-driver` links the compiler's
//! own crates, so that `niti` starts, and can say which toolchain is missing,
//! on a machine where that toolchain is not installed.

mod digest;
mod document;
mod functions;
mod shape;
mod shapes;

pub use document::{check_identity, split_file_name, Declaration, Info, Kind, FILE_EXTENSION};
pub use functions::{FunctionHash, FunctionPath};
pub use shape::{single_line, ArrayLen, Field, FieldName, ShapeNode, Variant};
pub use shapes::{
    read_functions, read_shapes, write_compilation_functions, write_crate_shapes, ShapesError,
};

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

/// The paths of the functions to hash, as `[lock] functions` names them,
/// separated by [`FUNCTIONS_SEPARATOR`].
pub const FUNCTIONS_ENV: &str = "NITI_FUNCTIONS";

/// Separates the paths in [`FUNCTIONS_ENV`]. A path may hold `,` and spaces,
/// but no control character.
pub const FUNCTIONS_SEPARATOR: char = '\n';

/// The directory `niti-driver` writes the hashes of the functions each
/// compilation finds into, one file per compilation.
pub const FUNCTIONS_DIR_ENV: &str = "NITI_FUNCTIONS_DIR";
