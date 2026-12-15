//! The functions `[lock] functions` names that this crate defines, each
//! hashed by its source text.
//!
//! Every match is returned, however many there are: whether each path names
//! exactly one function is decided by `niti`, which sees every compilation.

use rustc_hir::def::{DefKind, Res};
use rustc_middle::ty::print::{with_no_trimmed_paths, with_resolve_crate_name};
use rustc_middle::ty::{AssocKind, TyCtxt};
use rustc_span::def_id::{DefId, LocalDefId, LOCAL_CRATE};

use niti_internal::{FunctionHash, FunctionPath};

use crate::paths::def_path;

pub fn collect(tcx: TyCtxt<'_>, functions: &[FunctionPath]) -> Result<Vec<FunctionHash>, String> {
    let crate_name = tcx.crate_name(LOCAL_CRATE);
    let own: Vec<&FunctionPath> = functions
        .iter()
        .filter(|function| function.crate_name() == crate_name.as_str())
        .collect();
    if own.is_empty() {
        return Ok(Vec::new());
    }

    let mut found = Vec::new();
    for did in tcx.hir_crate_items(()).definitions() {
        if !matches!(tcx.def_kind(did), DefKind::Fn | DefKind::AssocFn) {
            continue;
        }
        let path = with_no_trimmed_paths!(with_resolve_crate_name!(tcx.def_path_str(did)));
        for function in &own {
            if matches!(function, FunctionPath::Item { path: named } if *named == path) {
                found.push(hash(tcx, function, did)?);
            }
        }
    }
    for function in &own {
        if let FunctionPath::TraitImplMethod {
            trait_path,
            self_type,
            method,
            ..
        } = function
        {
            for did in impl_methods(tcx, trait_path, self_type, method) {
                found.push(hash(tcx, function, did)?);
            }
        }
    }
    Ok(found)
}

/// The `method` of each impl in this crate of a trait at `trait_path` for the
/// ADT defined at `self_type`.
fn impl_methods(
    tcx: TyCtxt<'_>,
    trait_path: &[String],
    self_type: &str,
    method: &str,
) -> Vec<LocalDefId> {
    let mut methods = Vec::new();
    for trait_did in traits(tcx, trait_path) {
        for impl_did in tcx.all_impls(trait_did).filter_map(DefId::as_local) {
            let is_for_self_type = tcx
                .impl_trait_ref(impl_did)
                .instantiate_identity()
                .skip_normalization()
                .self_ty()
                .ty_adt_def()
                .is_some_and(|adt| def_path(tcx, adt.did()) == self_type);
            if !is_for_self_type {
                continue;
            }
            methods.extend(
                tcx.associated_items(impl_did)
                    .in_definition_order()
                    .filter(|item| {
                        matches!(item.kind, AssocKind::Fn { .. }) && item.name().as_str() == method
                    })
                    .filter_map(|item| item.def_id.as_local()),
            );
        }
    }
    methods
}

/// The traits `trait_path` reaches from the root of each crate of its first
/// segment that this crate sees, itself included, through re-exports as
/// well: `serde::Serialize` is defined in `serde_core`.
fn traits(tcx: TyCtxt<'_>, trait_path: &[String]) -> Vec<DefId> {
    let (krate, rest) = trait_path
        .split_first()
        .expect("a parsed trait path has a crate and a name");
    let (name, modules) = rest
        .split_last()
        .expect("a parsed trait path has a crate and a name");
    let mut scopes: Vec<DefId> = std::iter::once(LOCAL_CRATE)
        .chain(tcx.crates(()).iter().copied())
        .filter(|cnum| tcx.crate_name(*cnum).as_str() == krate)
        .map(|cnum| cnum.as_def_id())
        .collect();
    for module in modules {
        scopes = scopes
            .into_iter()
            .flat_map(|scope| children(tcx, scope, module, DefKind::Mod))
            .collect();
    }
    scopes
        .into_iter()
        .flat_map(|scope| children(tcx, scope, name, DefKind::Trait))
        .collect()
}

/// The items of `kind` named `name` in the module `scope`, re-exports
/// included. A name may stand for several items of different kinds, such as
/// a trait and the derive macro of the same name.
fn children(tcx: TyCtxt<'_>, scope: DefId, name: &str, kind: DefKind) -> Vec<DefId> {
    let children = match scope.as_local() {
        Some(local) => tcx.module_children_local(local),
        None => tcx.module_children(scope),
    };
    children
        .iter()
        .filter(|child| child.ident.name.as_str() == name)
        .filter_map(|child| match child.res {
            Res::Def(child_kind, did) if child_kind == kind => Some(did),
            _ => None,
        })
        .collect()
}

/// The hash of the function's source text, from the start of its item to the
/// end of its body: what the function's own body does, and not what the
/// functions it calls do.
fn hash(tcx: TyCtxt<'_>, function: &FunctionPath, did: LocalDefId) -> Result<FunctionHash, String> {
    let span = tcx.hir_span_with_body(tcx.local_def_id_to_hir_id(did));
    let source = tcx
        .sess
        .source_map()
        .span_to_snippet(span)
        .map_err(|error| {
            format!(
                "the source text of {} cannot be read: {error:?}",
                function.as_str()
            )
        })?;
    Ok(FunctionHash::of_source(
        function.as_str().to_owned(),
        &source,
    ))
}
