//! `.nitinol/niti.toml` under the workspace root, which names the
//! declarations left out of the lock and the functions whose bodies the lock
//! hashes:
//!
//! ```toml
//! [lock]
//! unlocked = ["<path>", …]
//! functions = ["<crate>::<module>::<function>", …]
//! ```
//!
//! Without the file, every declaration is locked and no function is hashed.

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
    #[serde(default)]
    functions: Vec<String>,
}

/// What `niti.toml` states, as it is written.
pub struct Config {
    /// The paths of the declarations opted out of the lock.
    pub unlocked: BTreeSet<String>,
    /// The paths of the functions whose bodies are hashed.
    pub functions: BTreeSet<String>,
}

pub fn read(config_file: &Path) -> Result<Config, NitiError> {
    let text = match fs::read_to_string(config_file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Config {
                unlocked: BTreeSet::new(),
                functions: BTreeSet::new(),
            })
        }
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
    Ok(Config {
        unlocked: config.lock.unlocked.into_iter().collect(),
        functions: config.lock.functions.into_iter().collect(),
    })
}
