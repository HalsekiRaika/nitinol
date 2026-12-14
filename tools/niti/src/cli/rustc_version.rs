//! What `rustc -vV` says of a compiler. The build script reads it of the
//! compiler niti is built with, and niti of the one it runs on, from this one
//! file: a build script cannot depend on the library of its own package.

/// The lines of `rustc -vV` that tell one compiler from another.
#[derive(Clone, Debug)]
pub struct RustcVersion {
    /// Such as `1.101.0-nightly`.
    pub release: String,
    pub commit_hash: String,
    /// The target the compiler runs on, such as `x86_64-unknown-linux-gnu`.
    pub host: String,
}

impl RustcVersion {
    /// Reads the output of `rustc -vV`, a `<key>: <value>` line each.
    pub fn parse(verbose_version: &str) -> Result<RustcVersion, String> {
        let field = |key: &str| {
            verbose_version
                .lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
                .map(|value| value.trim().to_owned())
                .ok_or_else(|| format!("`rustc -vV` printed no `{key}` line"))
        };
        Ok(RustcVersion {
            release: field("release")?,
            commit_hash: field("commit-hash")?,
            host: field("host")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHTLY: &str = "rustc 1.101.0-nightly (92b5b8c87 2026-10-29)
binary: rustc
commit-hash: 92b5b8c87c61b20adc9001b41baf587634a74734
commit-date: 2026-10-29
host: x86_64-unknown-linux-gnu
release: 1.101.0-nightly
LLVM version: 23.1.4
";

    #[test]
    fn release_commit_hash_and_host_are_read() {
        let version = RustcVersion::parse(NIGHTLY).expect("parse rustc -vV");

        assert_eq!(version.release, "1.101.0-nightly");
        assert_eq!(
            version.commit_hash,
            "92b5b8c87c61b20adc9001b41baf587634a74734"
        );
        assert_eq!(version.host, "x86_64-unknown-linux-gnu");
    }

    #[test]
    fn an_output_without_a_commit_hash_is_refused() {
        let output = NIGHTLY.replace(
            "commit-hash: 92b5b8c87c61b20adc9001b41baf587634a74734\n",
            "",
        );

        let error = RustcVersion::parse(&output).expect_err("no commit-hash line");

        assert!(error.contains("commit-hash"), "{error}");
    }
}
