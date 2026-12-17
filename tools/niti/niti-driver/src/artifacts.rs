//! The artifact the compiler read a crate from, by which `niti` tells apart
//! two crates of one name, such as two versions of one package.

use std::collections::BTreeSet;
use std::fs;

use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::CrateNum;

use niti_internal::CrateArtifact;

/// The name of each crate and the metadata the compiler read it from, else
/// its rlib, else its dylib. The path is canonical, as `niti` matches it with
/// the files `cargo` names.
pub fn of_crates(
    tcx: TyCtxt<'_>,
    crates: &BTreeSet<CrateNum>,
) -> Result<BTreeSet<CrateArtifact>, String> {
    crates.iter().map(|cnum| of_crate(tcx, *cnum)).collect()
}

fn of_crate(tcx: TyCtxt<'_>, cnum: CrateNum) -> Result<CrateArtifact, String> {
    let name = tcx.crate_name(cnum).to_string();
    let source = tcx.used_crate_source(cnum);
    let read = [&source.rmeta, &source.rlib, &source.dylib]
        .into_iter()
        .find_map(Option::as_ref)
        .ok_or_else(|| format!("the compiler read the crate `{name}` from no file"))?;
    let artifact = fs::canonicalize(read)
        .map_err(|error| format!("the crate `{name}` at {}: {error}", read.display()))?;
    Ok(CrateArtifact { name, artifact })
}
