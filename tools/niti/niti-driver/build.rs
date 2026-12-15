//! Links niti-driver with the path of the compiler libraries it loads, the
//! `lib` of the sysroot of the compiler that builds it, so that it starts
//! without `LD_LIBRARY_PATH`.

use std::env;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=RUSTC");
    let rustc = env::var_os("RUSTC").expect("cargo names the compiler to a build script");
    let output = Command::new(&rustc)
        .args(["--print", "sysroot"])
        .output()
        .unwrap_or_else(|error| panic!("could not run {rustc:?}: {error}"));
    if !output.status.success() {
        panic!(
            "{rustc:?} --print sysroot failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let sysroot = String::from_utf8(output.stdout)
        .unwrap_or_else(|_| panic!("{rustc:?} --print sysroot printed what is not UTF-8"));
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}/lib", sysroot.trim());
}
