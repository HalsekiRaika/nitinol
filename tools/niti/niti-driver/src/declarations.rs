//! The declarations a crate makes: its own impls of `Event`, `Snapshot` and
//! `SystemEvent`. Impls of the crates it depends on are left to those crates.

use std::collections::BTreeSet;

use rustc_attr_ir::find_attr;
use rustc_middle::ty::{self, Ty, TyCtxt};
use rustc_span::def_id::{CrateNum, DefId, LOCAL_CRATE};

use niti_internal::{check_identity, Declaration, Info, Kind};

use crate::consts;
use crate::paths::def_path;
use crate::walk::{normalize, type_path, Walker};

/// A trait that makes a declaration, and the constant naming its path.
struct DeclaringTrait {
    kind: Kind,
    krate: &'static str,
    name: &'static str,
    path_const: &'static str,
}

const DECLARING_TRAITS: [DeclaringTrait; 3] = [
    DeclaringTrait {
        kind: Kind::Event,
        krate: "nitinol_contract",
        name: "Event",
        path_const: "EVENT_TYPE",
    },
    DeclaringTrait {
        kind: Kind::Snapshot,
        krate: "nitinol_contract",
        name: "Snapshot",
        path_const: "SNAPSHOT_TYPE",
    },
    DeclaringTrait {
        kind: Kind::SystemEvent,
        krate: "nitinol_eventsource",
        name: "SystemEvent",
        path_const: "EVENT_TYPE",
    },
];

/// The declarations of this crate, each with the crates outside the workspace
/// its shape has a leaf of, the toolchain's aside. A crate that sees a crate
/// of a declaring trait without that trait fails: it is of a version niti
/// cannot read, and its declarations would pass unread.
pub fn collect(
    tcx: TyCtxt<'_>,
    workspace_crates: &BTreeSet<String>,
) -> Result<Vec<(Declaration, BTreeSet<CrateNum>)>, String> {
    let mut declarations = Vec::new();
    for declaring in &DECLARING_TRAITS {
        let traits = find_traits(tcx, declaring.krate, declaring.name);
        if traits.is_empty() && crates_named(tcx, declaring.krate).next().is_some() {
            return Err(unknown_version(tcx, declaring));
        }
        for trait_did in traits {
            for impl_did in tcx.all_impls(trait_did).filter(|did| did.is_local()) {
                let (declaration, leaf_crates) =
                    declaration(tcx, workspace_crates, declaring, trait_did, impl_did).map_err(
                        |message| {
                            format!(
                                "the {} declaration of {}: {message}",
                                declaring.name,
                                self_type_path(tcx, impl_did)
                            )
                        },
                    )?;
                check_identity(declaration.path(), declaration.content_type()).map_err(
                    |reason| {
                        format!(
                            "invalid declaration identity: {} {}: {reason}",
                            tcx.crate_name(LOCAL_CRATE),
                            self_type_path(tcx, impl_did)
                        )
                    },
                )?;
                declarations.push((declaration, leaf_crates));
            }
        }
    }
    Ok(declarations)
}

/// That the crate `declaring.krate`, which this crate is or depends on, has
/// no trait `declaring.name`.
fn unknown_version(tcx: TyCtxt<'_>, declaring: &DeclaringTrait) -> String {
    let local = tcx.crate_name(LOCAL_CRATE);
    let package = declaring.krate.replace('_', "-");
    let missing = if local.as_str() == declaring.krate {
        format!("{} has no trait `{}`", declaring.krate, declaring.name)
    } else {
        format!(
            "{} is a dependency of `{local}` but has no trait `{}`",
            declaring.krate, declaring.name
        )
    };
    format!("{missing}; this niti does not understand this version of {package}")
}

/// The path of the type an impl is made for, as it is written in the impl.
fn self_type_path(tcx: TyCtxt<'_>, impl_did: DefId) -> String {
    let self_ty = tcx
        .impl_trait_ref(impl_did)
        .instantiate_identity()
        .skip_normalization()
        .self_ty();
    type_path(tcx, self_ty)
}

fn declaration(
    tcx: TyCtxt<'_>,
    workspace_crates: &BTreeSet<String>,
    declaring: &DeclaringTrait,
    trait_did: DefId,
    impl_did: DefId,
) -> Result<(Declaration, BTreeSet<CrateNum>), String> {
    let typing_env = ty::TypingEnv::post_analysis(tcx, impl_did);
    let trait_ref = tcx.impl_trait_ref(impl_did).instantiate_identity();
    let args = trait_ref.skip_normalization().args;
    let self_ty = normalize(
        tcx,
        typing_env,
        trait_ref.map(|trait_ref| trait_ref.self_ty()),
    )?;

    let path = consts::eval_str_ref(
        tcx,
        typing_env,
        assoc_item(tcx, trait_did, declaring.path_const)?,
        args,
    )?;
    let revision = consts::eval_u32(
        tcx,
        typing_env,
        assoc_item(tcx, trait_did, "REVISION")?,
        args,
    )?;
    let (content_type, codec) = match declaring.kind {
        // A system event writes its own bytes and states their content type.
        Kind::SystemEvent => (
            consts::eval_str_newtype(
                tcx,
                typing_env,
                assoc_item(tcx, trait_did, "CONTENT_TYPE")?,
                args,
            )?,
            self_ty,
        ),
        Kind::Event | Kind::Snapshot => {
            let codec = impl_codec(tcx, typing_env, trait_did, impl_did)?;
            let format = find_traits(tcx, declaring.krate, "Format")
                .into_iter()
                .find(|format| format.krate == trait_did.krate)
                .ok_or_else(|| format!("no Format trait next to {}", declaring.name))?;
            let content_type = consts::eval_str_newtype(
                tcx,
                typing_env,
                assoc_item(tcx, format, "CONTENT_TYPE")?,
                tcx.mk_args(&[codec.into()]),
            )?;
            (content_type, codec)
        }
    };

    let (shape, leaf_crates) =
        Walker::new(tcx, typing_env, workspace_crates, impl_did).shape(self_ty)?;
    let self_adt = self_ty.ty_adt_def().map(|adt| adt.did());
    let info = Info {
        type_path: type_path(tcx, self_ty),
        codec: type_path(tcx, codec),
        crate_name: tcx.crate_name(LOCAL_CRATE).to_string(),
        serialize: serde_impl(tcx, "Serialize", self_adt).to_owned(),
        deserialize: serde_impl(tcx, "Deserialize", self_adt).to_owned(),
    };
    let declaration = Declaration::new(declaring.kind, path, revision, content_type, shape, info);
    Ok((declaration, leaf_crates))
}

/// The type the impl names as `type Codec`.
fn impl_codec<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    trait_did: DefId,
    impl_did: DefId,
) -> Result<Ty<'tcx>, String> {
    let trait_codec = assoc_item(tcx, trait_did, "Codec")?;
    let impl_codec = tcx
        .associated_items(impl_did)
        .in_definition_order()
        .find(|item| item.trait_item_def_id() == Some(trait_codec))
        .ok_or_else(|| "the impl names no Codec".to_owned())?;
    normalize(
        tcx,
        typing_env,
        tcx.type_of(impl_codec.def_id).instantiate_identity(),
    )
}

/// Every crate named `krate` this crate sees, itself included.
fn crates_named<'tcx>(tcx: TyCtxt<'tcx>, krate: &str) -> impl Iterator<Item = CrateNum> + 'tcx {
    let krate = krate.to_owned();
    std::iter::once(LOCAL_CRATE)
        .chain(tcx.crates(()).iter().copied())
        .filter(move |cnum: &CrateNum| tcx.crate_name(*cnum).as_str() == krate)
}

/// The traits named `name` of every crate named `krate` this crate sees,
/// itself included.
fn find_traits(tcx: TyCtxt<'_>, krate: &str, name: &str) -> Vec<DefId> {
    crates_named(tcx, krate)
        .flat_map(|cnum| tcx.traits(cnum).iter().copied())
        .filter(|did| tcx.item_name(*did).as_str() == name)
        .collect()
}

fn assoc_item(tcx: TyCtxt<'_>, trait_did: DefId, name: &str) -> Result<DefId, String> {
    tcx.associated_items(trait_did)
        .in_definition_order()
        .find(|item| item.name().as_str() == name)
        .map(|item| item.def_id)
        .ok_or_else(|| format!("{} has no item {name}", def_path(tcx, trait_did)))
}

/// Whether this crate implements serde's `trait_name` for the declared type
/// by `#[derive]` or by hand. Serde's traits live in the `serde_core` crate.
fn serde_impl(tcx: TyCtxt<'_>, trait_name: &str, self_adt: Option<DefId>) -> &'static str {
    let Some(self_adt) = self_adt else {
        return "absent";
    };
    let implementation = find_traits(tcx, "serde_core", trait_name)
        .into_iter()
        .flat_map(|trait_did| tcx.all_impls(trait_did))
        .filter(|did| did.is_local())
        .find(|impl_did| {
            tcx.impl_trait_ref(*impl_did)
                .instantiate_identity()
                .skip_normalization()
                .self_ty()
                .ty_adt_def()
                .is_some_and(|adt| adt.did() == self_adt)
        });
    match implementation {
        None => "absent",
        Some(impl_did) if find_attr!(tcx, impl_did, AutomaticallyDerived) => "derived",
        Some(_) => "manual",
    }
}
