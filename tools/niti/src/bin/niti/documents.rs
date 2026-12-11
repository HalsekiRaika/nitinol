//! Declarations written out as documents, by `niti shape dump` and by
//! `niti lock update`.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use niti::Declaration;

use crate::error::NitiError;

/// The name of the file `declaration` is written to, refused when it would
/// not stay inside the directory it is written in.
pub fn file_name(declaration: &Declaration) -> Result<String, NitiError> {
    let name = declaration.file_name();
    if name.contains(['/', '\\', '\0']) {
        return Err(NitiError::UnsafeFileName(name));
    }
    Ok(name)
}

/// One file per declaration in `out`, which is created when missing.
pub fn write_files(out: &Path, declarations: &[Declaration]) -> Result<(), NitiError> {
    fs::create_dir_all(out).map_err(|source| NitiError::Io {
        path: out.to_path_buf(),
        source,
    })?;
    for declaration in declarations {
        let path = out.join(file_name(declaration)?);
        fs::write(&path, declaration.to_json()).map_err(|source| NitiError::Io { path, source })?;
    }
    Ok(())
}

/// Every document one after another on stdout, as `write_files` would write
/// them.
pub fn write_stdout(declarations: &[Declaration]) -> Result<(), NitiError> {
    let mut stdout = io::stdout().lock();
    for declaration in declarations {
        stdout
            .write_all(declaration.to_json().as_bytes())
            .map_err(NitiError::stdout)?;
    }
    stdout.flush().map_err(NitiError::stdout)
}
