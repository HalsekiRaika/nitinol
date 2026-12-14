//! The `niti-driver` niti runs, and what its `-V` says of it:
//! `niti-driver <version> <toolchain> <compiler>`, the version of niti it is
//! of, the rustup toolchain it was built with (`-` for none) and the
//! compiler it links, as `rustc --version` names it without `rustc `.

use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use niti_internal::env::NITI_DRIVER;

use super::{Compiler, ToolchainError, NITI_VERSION};

/// The name of the driver's binary, and the first word of its `-V`.
const DRIVER: &str = "niti-driver";

/// What `niti-driver -V` says of a driver.
#[derive(Debug, PartialEq, Eq)]
pub struct DriverVersion {
    /// The version of niti the driver is of.
    pub version: String,
    /// The compiler the driver links, and the toolchain it was built with.
    pub compiler: Compiler,
}

impl DriverVersion {
    /// Reads the first line of `niti-driver -V`. The compiler, the rest of
    /// the line, holds spaces.
    pub fn parse(output: &str) -> Result<DriverVersion, String> {
        let line = output.lines().next().unwrap_or_default();
        let unreadable =
            || format!("printed {line:?}, not `{DRIVER} <version> <toolchain> <compiler>`");
        let fields: Vec<&str> = line.splitn(4, ' ').collect();
        let [name, version, toolchain, compiler] = fields[..] else {
            return Err(unreadable());
        };
        if name != DRIVER
            || [version, toolchain, compiler]
                .iter()
                .any(|field| field.is_empty())
        {
            return Err(unreadable());
        }
        Ok(DriverVersion {
            version: version.to_owned(),
            compiler: Compiler {
                toolchain: (toolchain != "-").then(|| toolchain.to_owned()),
                version: compiler.to_owned(),
            },
        })
    }
}

/// The driver `NITI_DRIVER` names, else the one installed beside `niti` and
/// `cargo-niti`.
pub fn locate() -> io::Result<PathBuf> {
    match env::var_os(NITI_DRIVER) {
        Some(path) => Ok(PathBuf::from(path)),
        None => Ok(env::current_exe()?.with_file_name(DRIVER)),
    }
}

/// Runs `<driver> -V`, which fails when the loader cannot start the driver,
/// with what it wrote on stderr.
pub fn version(driver: &Path) -> Result<DriverVersion, String> {
    let output = Command::new(driver)
        .arg("-V")
        .stdin(Stdio::null())
        .output()
        .map_err(|source| format!("could not be run: {source}"))?;
    if !output.status.success() {
        return Err(format!(
            "failed with {}:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    let stdout =
        String::from_utf8(output.stdout).map_err(|_| "printed what is not UTF-8".to_owned())?;
    DriverVersion::parse(&stdout)
}

/// Fails unless the driver at `path` is of this version of niti.
pub fn check_version(path: &Path, driver: &DriverVersion) -> Result<(), ToolchainError> {
    if driver.version == NITI_VERSION {
        Ok(())
    } else {
        Err(ToolchainError::DriverVersion {
            path: path.to_path_buf(),
            version: driver.version.clone(),
            toolchain: driver.compiler.toolchain.clone(),
        })
    }
}

/// Fails unless `current`, the compiler niti runs on, is the one the driver
/// links.
pub fn check_compiler(driver: &DriverVersion, current: &Compiler) -> Result<(), ToolchainError> {
    if driver.compiler.version == current.version {
        Ok(())
    } else {
        Err(ToolchainError::Mismatch {
            driver: Box::new(driver.compiler.clone()),
            current: Box::new(current.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILT: &str = "nightly-2026-10-30-x86_64-unknown-linux-gnu";
    const NIGHTLY: &str = "1.101.0-nightly (92b5b8c87 2026-10-29)";
    const STABLE: &str = "1.95.0 (0f1e2d3c4 2026-09-14)";

    fn compiler(toolchain: Option<&str>, version: &str) -> Compiler {
        Compiler {
            toolchain: toolchain.map(str::to_owned),
            version: version.to_owned(),
        }
    }

    fn driver(version: &str) -> DriverVersion {
        DriverVersion {
            version: version.to_owned(),
            compiler: compiler(Some(BUILT), NIGHTLY),
        }
    }

    #[test]
    fn version_line_is_read_with_the_spaces_of_the_compiler() {
        let read = DriverVersion::parse(&format!("niti-driver 0.1.0 {BUILT} {NIGHTLY}\n"))
            .expect("a version line");

        assert_eq!(read, driver("0.1.0"));
    }

    #[test]
    fn version_line_with_no_toolchain_has_none() {
        let read = DriverVersion::parse(&format!("niti-driver 0.1.0 - {NIGHTLY}\n"))
            .expect("a version line");

        assert_eq!(read.compiler, compiler(None, NIGHTLY));
    }

    #[test]
    fn version_line_of_another_form_is_refused() {
        for output in [
            String::new(),
            "\n".to_owned(),
            format!("niti 0.1.0 {BUILT} {NIGHTLY}"),
            format!("niti-driver 0.1.0 {BUILT}"),
            "niti-driver 0.1.0".to_owned(),
            format!("niti-driver  0.1.0 {BUILT} {NIGHTLY}"),
            format!("rustc {NIGHTLY}"),
        ] {
            let error = DriverVersion::parse(&output).expect_err("not a version line");

            assert!(
                error.contains("niti-driver <version>"),
                "{output:?}: {error}"
            );
        }
    }

    #[test]
    fn driver_of_this_version_passes() {
        assert!(check_version(Path::new(DRIVER), &driver(NITI_VERSION)).is_ok());
    }

    #[test]
    fn driver_of_another_version_is_refused_naming_both_versions() {
        let error =
            check_version(Path::new(DRIVER), &driver("0.0.0")).expect_err("another version");

        let message = error.to_string();
        for text in [
            "0.0.0",
            NITI_VERSION,
            &format!("cargo +{BUILT} install niti niti-driver"),
        ] {
            assert!(message.contains(text), "`{text}` is not in:\n{message}");
        }
    }

    #[test]
    fn compiler_the_driver_links_passes() {
        let current = compiler(Some("nightly-2026-10-30"), NIGHTLY);

        assert!(check_compiler(&driver(NITI_VERSION), &current).is_ok());
    }

    #[test]
    fn another_compiler_is_refused_with_both_and_the_remedies() {
        let current = compiler(Some("stable-x86_64-unknown-linux-gnu"), STABLE);

        let error = check_compiler(&driver(NITI_VERSION), &current).expect_err("another compiler");

        assert!(
            matches!(error, ToolchainError::Mismatch { .. }),
            "{error:?}"
        );
        let message = error.to_string();
        for text in [
            BUILT,
            NIGHTLY,
            "stable-x86_64-unknown-linux-gnu",
            STABLE,
            &format!("cargo +{BUILT} niti")[..],
            "cargo +stable-x86_64-unknown-linux-gnu install niti niti-driver",
        ] {
            assert!(message.contains(text), "`{text}` is not in:\n{message}");
        }
    }

    #[test]
    fn compilers_rustup_did_not_choose_are_named_by_their_version() {
        let driver = DriverVersion {
            version: NITI_VERSION.to_owned(),
            compiler: compiler(None, NIGHTLY),
        };
        let current = compiler(None, STABLE);

        let message = check_compiler(&driver, &current)
            .expect_err("another compiler")
            .to_string();

        assert!(message.contains(NIGHTLY), "{message}");
        assert!(message.contains(STABLE), "{message}");
        assert!(
            message.contains("cargo install niti niti-driver"),
            "{message}"
        );
        assert!(!message.contains("cargo +"), "{message}");
    }
}
