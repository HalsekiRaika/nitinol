//! Declarations written out as documents, by `niti shape dump` and by
//! `niti lock update`.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use niti_internal::Declaration;

use crate::error::NitiError;
use crate::layout;

/// Where `declaration` is written in a directory of documents:
/// `<crate>/<kind>/<path>.json`, by the crate name it was compiled under.
/// Refused unless the crate name and each segment of the path name exactly
/// one directory or file there.
pub fn relative_path(declaration: &Declaration) -> Result<PathBuf, NitiError> {
    let crate_name = &declaration.info().crate_name;
    let path = declaration.path();
    let writable = is_name(crate_name)
        && !matches!(crate_name.as_str(), "." | "..")
        && path.split('.').all(is_name);
    if !writable {
        return Err(NitiError::UnwritableDeclaration {
            kind: declaration.kind(),
            path: path.to_owned(),
            crate_name: crate_name.clone(),
        });
    }
    Ok(PathBuf::from(crate_name)
        .join(declaration.kind().as_str())
        .join(declaration.file_name()))
}

/// Whether `name` can stand in a file name without naming another directory.
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', '\0'])
}

/// One file per declaration under `out`, at its `relative_path`; `out` and
/// the directories in it are created when missing.
pub fn write_files(out: &Path, declarations: &[Declaration]) -> Result<(), NitiError> {
    let files = declarations
        .iter()
        .map(|declaration| Ok((out.join(relative_path(declaration)?), declaration)))
        .collect::<Result<Vec<_>, NitiError>>()?;
    fs::create_dir_all(out).map_err(layout::io_error(out))?;
    for (file, declaration) in files {
        layout::write(&file, &declaration.to_json())?;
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

#[cfg(test)]
mod tests {
    use niti_internal::{Info, Kind, ShapeNode};

    use super::*;

    fn declaration(kind: Kind, path: &str, crate_name: &str) -> Declaration {
        Declaration::new(
            kind,
            path.to_owned(),
            1,
            "text/plain".to_owned(),
            ShapeNode::Prim {
                name: "u8".to_owned(),
            },
            Info {
                type_path: "x::Y".to_owned(),
                codec: "x::C".to_owned(),
                crate_name: crate_name.to_owned(),
                serialize: "absent".to_owned(),
                deserialize: "absent".to_owned(),
            },
        )
    }

    #[test]
    fn a_declaration_is_written_under_its_crate_and_kind_by_its_path() {
        let path = relative_path(&declaration(Kind::SystemEvent, "a.b.C", "x_y"))
            .expect("a writable declaration");

        assert_eq!(
            path,
            Path::new("x_y").join("system_event").join("a.b.C.json")
        );
    }

    #[test]
    fn a_path_or_crate_name_that_names_another_place_is_refused_naming_it() {
        for (path, crate_name) in [
            ("a..b", "x"),
            (".a", "x"),
            ("a.", "x"),
            ("", "x"),
            ("a/b", "x"),
            ("a\\b", "x"),
            ("a\0b", "x"),
            ("a.b", ""),
            ("a.b", "."),
            ("a.b", ".."),
            ("a.b", "x/y"),
            ("a.b", "x\\y"),
        ] {
            let refused = relative_path(&declaration(Kind::Event, path, crate_name));

            assert!(
                matches!(
                    &refused,
                    Err(NitiError::UnwritableDeclaration { kind: Kind::Event, path: named, crate_name: named_crate })
                        if named == path && named_crate == crate_name
                ),
                "{path:?} of {crate_name:?}: {refused:?}"
            );
        }
    }
}
