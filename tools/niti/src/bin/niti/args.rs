//! The command line of `niti`.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::error::NitiError;

pub enum Command {
    ShapeDump {
        manifest_path: Option<PathBuf>,
        out: Option<PathBuf>,
    },
    ShapeShow {
        path: String,
        manifest_path: Option<PathBuf>,
    },
    LockUpdate {
        manifest_path: Option<PathBuf>,
    },
    LockCheck {
        manifest_path: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Name {
    ShapeDump,
    ShapeShow,
    LockUpdate,
    LockCheck,
}

/// `args` without the program name.
pub fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, NitiError> {
    let words: Vec<OsString> = args.by_ref().take(2).collect();
    let words: Vec<Option<&str>> = words.iter().map(|word| word.to_str()).collect();
    let name = match words.as_slice() {
        [Some("shape"), Some("dump")] => Name::ShapeDump,
        [Some("shape"), Some("show")] => Name::ShapeShow,
        [Some("lock"), Some("update")] => Name::LockUpdate,
        [Some("lock"), Some("check")] => Name::LockCheck,
        _ => return Err(NitiError::Usage("unknown command".to_owned())),
    };

    let mut manifest_path = None;
    let mut out = None;
    let mut operands = Vec::new();
    while let Some(arg) = args.next() {
        let slot = match arg.to_str() {
            Some("--manifest-path") => &mut manifest_path,
            Some("--out") if name == Name::ShapeDump => &mut out,
            Some(flag) if flag.starts_with('-') => return Err(unexpected(&arg)),
            _ => {
                operands.push(arg);
                continue;
            }
        };
        let value = args
            .next()
            .ok_or_else(|| NitiError::Usage(format!("{} needs a value", arg.to_string_lossy())))?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(NitiError::Usage(format!(
                "{} is given twice",
                arg.to_string_lossy()
            )));
        }
    }

    let no_operands = || match operands.first() {
        Some(operand) => Err(unexpected(operand)),
        None => Ok(()),
    };
    match name {
        Name::ShapeDump => {
            no_operands()?;
            Ok(Command::ShapeDump { manifest_path, out })
        }
        Name::LockUpdate => {
            no_operands()?;
            Ok(Command::LockUpdate { manifest_path })
        }
        Name::LockCheck => {
            no_operands()?;
            Ok(Command::LockCheck { manifest_path })
        }
        Name::ShapeShow => {
            let [path] = <[OsString; 1]>::try_from(operands).map_err(|_| {
                NitiError::Usage("niti shape show takes one declaration path".to_owned())
            })?;
            let path = path.into_string().map_err(|path| {
                NitiError::Usage(format!(
                    "the declaration path {} is not UTF-8",
                    path.to_string_lossy()
                ))
            })?;
            Ok(Command::ShapeShow {
                path,
                manifest_path,
            })
        }
    }
}

fn unexpected(arg: &OsString) -> NitiError {
    NitiError::Usage(format!("unexpected argument {}", arg.to_string_lossy()))
}
