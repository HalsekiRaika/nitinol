//! The parts of niti that both `niti` and `niti-driver` link: the shape tree
//! of a declaration's type, the document a declaration is written, dumped
//! and locked as, the paths and hashes of the functions locked beside the
//! declarations, the files `niti-driver` hands them and the crates of the
//! declarations' leaves to `niti` in, and what `niti` hands `niti-driver`
//! ([`protocol`]) through the environment ([`env`]).
//!
//! An internal crate of niti, not meant to be used directly.

mod digest;
mod document;
pub mod env;
mod functions;
pub mod protocol;
mod shape;
mod shapes;

pub use document::{check_identity, Declaration, Info, Kind, FILE_EXTENSION};
pub use functions::{FunctionHash, FunctionPath};
pub use shape::{single_line, ArrayLen, Field, FieldName, ShapeNode, Variant};
pub use shapes::{
    read_crate_artifacts, read_functions, read_shapes, write_compilation_functions,
    write_crate_artifacts, write_crate_shapes, CrateArtifact, LeafCrates, ShapesError,
};
