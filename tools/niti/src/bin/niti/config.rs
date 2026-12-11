//! `.nitinol/niti.toml` under the workspace root, which names the
//! declarations left out of the lock:
//!
//! ```toml
//! [lock]
//! unlocked = ["<path>", …]
//! ```
//!
//! Without the file, every declaration is locked.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::Deserialize;

use crate::error::NitiError;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NitiToml {
    #[serde(default)]
    lock: LockTable,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockTable {
    #[serde(default)]
    unlocked: Vec<String>,
}

/// The paths of the declarations opted out of the lock by `config_file`.
pub fn unlocked_paths(config_file: &Path) -> Result<BTreeSet<String>, NitiError> {
    let text = match fs::read_to_string(config_file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(source) => {
            return Err(NitiError::Io {
                path: config_file.to_path_buf(),
                source,
            })
        }
    };
    let config: NitiToml = toml::from_str(&text).map_err(|source| NitiError::Config {
        path: config_file.to_path_buf(),
        source,
    })?;
    Ok(config.lock.unlocked.into_iter().collect())
}
