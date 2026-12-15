//! Item paths as their defining crate names them.

use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::DefId;

/// `<defining crate>::<module>::…::<item>`, built from the item's definition
/// path rather than from the path it is visible at: `alloc::string::String`,
/// not `std::string::String`. The crate's version is not part of it.
pub fn def_path(tcx: TyCtxt<'_>, did: DefId) -> String {
    let path = tcx.def_path(did);
    let mut text = tcx.crate_name(path.krate).to_string();
    for segment in &path.data {
        text.push_str("::");
        text.push_str(&segment.data.to_string());
    }
    text
}
