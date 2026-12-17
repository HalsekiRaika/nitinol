//! What `niti` hands every compilation `niti-driver` runs, as one JSON value
//! in [`crate::env::NITI_SETTINGS`].

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::FunctionPath;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The directory `niti-driver` writes one `<crate>.json` per crate into.
    pub shapes_dir: PathBuf,
    /// The directory `niti-driver` writes the hashes of the functions each
    /// compilation finds into, one file per compilation.
    pub functions_dir: PathBuf,
    /// The directory `niti-driver` writes one `<crate>.json` per crate into,
    /// of the crates outside the workspace each declaration has a leaf of and
    /// the artifact the compiler read each of them from.
    pub crates_dir: PathBuf,
    /// The crate names of every target of every workspace member. Their
    /// types are expanded in a shape rather than named.
    pub workspace_crates: Vec<String>,
    /// The functions to hash, of every crate of the workspace.
    pub functions: Vec<FunctionPath>,
}

impl Settings {
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    pub fn from_json(json: &str) -> Result<Settings, serde_json::Error> {
        serde_json::from_str(json)
    }
}
