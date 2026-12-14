//! Records the compiler niti is built with, the only one niti-driver can load
//! the libraries of and so the one niti runs on, and stops a build by one that
//! cannot build niti-driver before its `extern crate rustc_driver` fails.

#[path = "src/cli/rustc_version.rs"]
mod rustc_version;

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::Command;

use rustc_version::RustcVersion;

/// How to build niti, for a build by a compiler that cannot.
const HOW_TO_BUILD: &str = "niti is built with a nightly toolchain that has the rustc-dev \
component:\n    rustup toolchain install nightly-2026-10-30 --component rustc-dev llvm-tools\n    \
cargo +nightly-2026-10-30 install niti";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/cli/rustc_version.rs");
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-env-changed=RUSTUP_TOOLCHAIN");

    let rustc = env::var_os("RUSTC").expect("cargo names the compiler to a build script");
    let version = RustcVersion::parse(&run(&rustc, &["-vV"])).unwrap_or_else(|error| {
        panic!("{error}");
    });
    if !version.release.ends_with("-nightly") {
        panic!(
            "rustc {} is not a nightly compiler; {HOW_TO_BUILD}",
            version.release
        );
    }
    let sysroot = run(&rustc, &["--print", "sysroot"]);
    let rustlib = Path::new(sysroot.trim())
        .join("lib/rustlib")
        .join(&version.host)
        .join("lib");
    if !has_rustc_driver(&rustlib) {
        panic!(
            "rustc {} has no rustc-dev component: no librustc_driver in {}; {HOW_TO_BUILD}",
            version.release,
            rustlib.display()
        );
    }

    let toolchain = match env::var("RUSTUP_TOOLCHAIN") {
        Ok(toolchain) => toolchain,
        Err(env::VarError::NotPresent) => String::new(),
        Err(env::VarError::NotUnicode(toolchain)) => {
            panic!("RUSTUP_TOOLCHAIN is not UTF-8: {toolchain:?}")
        }
    };
    println!("cargo:rustc-env=NITI_BUILT_TOOLCHAIN={toolchain}");
    println!("cargo:rustc-env=NITI_BUILT_RELEASE={}", version.release);
    println!(
        "cargo:rustc-env=NITI_BUILT_COMMIT_HASH={}",
        version.commit_hash
    );
    println!("cargo:rustc-env=NITI_BUILT_HOST={}", version.host);
}

/// The stdout of `rustc <args…>`, which must succeed.
fn run(rustc: &OsStr, args: &[&str]) -> String {
    let output = Command::new(rustc)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("could not run {rustc:?}: {error}"));
    if !output.status.success() {
        panic!(
            "{rustc:?} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8(output.stdout)
        .unwrap_or_else(|_| panic!("{rustc:?} {} printed what is not UTF-8", args.join(" ")))
}

/// Whether `dir` holds the compiler's own crates, which rustc-dev puts there.
fn has_rustc_driver(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("librustc_driver"))
        })
    })
}
