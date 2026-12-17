//! A declaration's type written as its shape tree.
//!
//! An ADT of the workspace is expanded without its name or module, so that
//! renaming or moving it leaves the shape as it was; a type from outside the
//! workspace is named by the path its defining crate gives it, with its
//! generic arguments beneath. References and owning pointers are see-through.
//! The crate of each named type is gathered beside the shape, the toolchain's
//! aside.

use std::collections::BTreeSet;

use rustc_hir::def::CtorKind;
use rustc_middle::ty::print::with_no_trimmed_paths;
use rustc_middle::ty::{
    self, AdtDef, Const, GenericArgKind, GenericArgsRef, Generics, Ty, TyCtxt, Unnormalized,
};
use rustc_span::def_id::{CrateNum, DefId};
use rustc_span::sym;

use niti_internal::{single_line, ArrayLen, Field, FieldName, ShapeNode, Variant};

use crate::attrs;
use crate::paths::def_path;

/// The crates of the toolchain, whose types are not taken as a dependency.
const TOOLCHAIN_CRATES: [&str; 3] = ["alloc", "core", "std"];

/// Resolves type aliases and associated types, and erases lifetimes.
pub fn normalize<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    ty: Unnormalized<'tcx, Ty<'tcx>>,
) -> Result<Ty<'tcx>, String> {
    tcx.try_normalize_erasing_regions(typing_env, ty)
        .map_err(|error| format!("a type could not be normalized: {error:?}"))
}

/// The path of an ADT, or how the compiler writes any other type.
pub fn type_path<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> String {
    match ty.ty_adt_def() {
        Some(adt) => def_path(tcx, adt.did()),
        None => with_no_trimmed_paths!(ty.to_string()),
    }
}

pub struct Walker<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    workspace_crates: &'a BTreeSet<String>,
    /// The generics of the impl the declaration is made by, which every type
    /// parameter met in the walk belongs to.
    generics: &'tcx Generics,
    /// The ADTs being expanded, outermost first, each as the type its generic
    /// arguments make of it: `W<W<u8>>` is two levels of `W`, not a recursion.
    expanding: Vec<Ty<'tcx>>,
    /// The crate of every named type met so far, the toolchain's aside.
    leaf_crates: BTreeSet<CrateNum>,
}

impl<'a, 'tcx> Walker<'a, 'tcx> {
    pub fn new(
        tcx: TyCtxt<'tcx>,
        typing_env: ty::TypingEnv<'tcx>,
        workspace_crates: &'a BTreeSet<String>,
        impl_did: DefId,
    ) -> Walker<'a, 'tcx> {
        Walker {
            tcx,
            typing_env,
            workspace_crates,
            generics: tcx.generics_of(impl_did),
            expanding: Vec::new(),
            leaf_crates: BTreeSet::new(),
        }
    }

    /// The shape of `ty`, which is normalized, and the crate of each of its
    /// named types, the toolchain's aside.
    pub fn shape(mut self, ty: Ty<'tcx>) -> Result<(ShapeNode, BTreeSet<CrateNum>), String> {
        let node = self.ty(ty)?;
        Ok((node, self.leaf_crates))
    }

    fn ty(&mut self, ty: Ty<'tcx>) -> Result<ShapeNode, String> {
        let node = match *ty.kind() {
            ty::Bool => prim("bool"),
            ty::Char => prim("char"),
            ty::Int(int) => prim(int.name_str()),
            ty::Uint(uint) => prim(uint.name_str()),
            ty::Float(float) => prim(float.name_str()),
            ty::Str => prim("str"),
            ty::Never => prim("!"),
            ty::Ref(_, inner, _) => self.ty(inner)?,
            ty::Adt(adt, args) => {
                if let Some(inner) = self.see_through(adt, args) {
                    self.ty(inner)?
                } else if self.is_expanded(adt) {
                    self.adt(ty, adt, args)?
                } else {
                    self.named(adt.did(), args)?
                }
            }
            ty::Array(element, len) => ShapeNode::Array {
                len: self.array_len(len),
                elem: Box::new(self.ty(element)?),
            },
            ty::Slice(element) => ShapeNode::Slice {
                elem: Box::new(self.ty(element)?),
            },
            ty::Tuple(elements) => {
                let mut elems = Vec::with_capacity(elements.len());
                for element in elements {
                    elems.push(self.ty(element)?);
                }
                ShapeNode::Tuple { elems }
            }
            ty::Param(param) => ShapeNode::Param {
                index: self.param_position(param.index),
            },
            _ => ShapeNode::Other {
                text: single_line(&with_no_trimmed_paths!(ty.to_string())),
            },
        };
        Ok(node)
    }

    /// The type a `Box`, `Rc`, `Arc` or `Cow` holds.
    fn see_through(&self, adt: AdtDef<'tcx>, args: GenericArgsRef<'tcx>) -> Option<Ty<'tcx>> {
        let did = adt.did();
        let see_through = adt.is_box()
            || [sym::Rc, sym::Arc, sym::Cow]
                .into_iter()
                .any(|name| self.tcx.is_diagnostic_item(name, did));
        if see_through {
            args.types().next()
        } else {
            None
        }
    }

    fn is_expanded(&self, adt: AdtDef<'tcx>) -> bool {
        let did = adt.did();
        did.is_local()
            || self
                .workspace_crates
                .contains(self.tcx.crate_name(did.krate).as_str())
    }

    fn adt(
        &mut self,
        ty: Ty<'tcx>,
        adt: AdtDef<'tcx>,
        args: GenericArgsRef<'tcx>,
    ) -> Result<ShapeNode, String> {
        if let Some(position) = self.expanding.iter().position(|outer| *outer == ty) {
            return Ok(ShapeNode::Recursive {
                levels: self.expanding.len() - position,
            });
        }
        self.expanding.push(ty);

        let attrs = attrs::adt_attrs(self.tcx, adt);
        let node = if adt.is_enum() {
            let mut variants = Vec::with_capacity(adt.variants().len());
            for variant in adt.variants() {
                variants.push(Variant {
                    name: variant.name.to_string(),
                    // Only an enum variant has attributes of its own: the
                    // `VariantDef` of a struct or union carries the ADT's
                    // DefId, whose attributes `adt_attrs` has already read.
                    attrs: attrs::member_attrs(self.tcx, variant.def_id),
                    fields: self.fields(variant, args)?,
                });
            }
            ShapeNode::Enum { attrs, variants }
        } else {
            let fields = self.fields(adt.non_enum_variant(), args)?;
            if adt.is_union() {
                ShapeNode::Union { attrs, fields }
            } else {
                ShapeNode::Struct { attrs, fields }
            }
        };

        self.expanding.pop();
        Ok(node)
    }

    /// A variant's fields in declaration order, those of a tuple struct or
    /// tuple variant named by their index.
    fn fields(
        &mut self,
        variant: &ty::VariantDef,
        args: GenericArgsRef<'tcx>,
    ) -> Result<Vec<Field>, String> {
        let is_tuple = variant.ctor_kind() == Some(CtorKind::Fn);
        let mut fields = Vec::with_capacity(variant.fields.len());
        for (index, field) in variant.fields.iter().enumerate() {
            let ty = normalize(self.tcx, self.typing_env, field.ty(self.tcx, args))?;
            fields.push(Field {
                name: if is_tuple {
                    FieldName::Index(index)
                } else {
                    FieldName::Name(field.name.to_string())
                },
                attrs: attrs::member_attrs(self.tcx, field.did),
                ty: self.ty(ty)?,
            });
        }
        Ok(fields)
    }

    /// The type by its path, with each generic argument other than a
    /// lifetime: a const argument is a `param` node when it is a parameter
    /// and an `other` node of its value otherwise.
    fn named(&mut self, did: DefId, args: GenericArgsRef<'tcx>) -> Result<ShapeNode, String> {
        if !TOOLCHAIN_CRATES.contains(&self.tcx.crate_name(did.krate).as_str()) {
            self.leaf_crates.insert(did.krate);
        }
        let mut nodes = Vec::new();
        for arg in args.iter() {
            match arg.kind() {
                GenericArgKind::Lifetime(_) => {}
                GenericArgKind::Type(ty) => nodes.push(self.ty(ty)?),
                GenericArgKind::Const(value) => nodes.push(match self.const_param(value) {
                    Some(index) => ShapeNode::Param { index },
                    None => ShapeNode::Other {
                        text: self.const_text(value),
                    },
                }),
            }
        }
        Ok(ShapeNode::Type {
            path: def_path(self.tcx, did),
            args: nodes,
        })
    }

    fn array_len(&self, len: Const<'tcx>) -> ArrayLen {
        if let Some(index) = self.const_param(len) {
            return ArrayLen::Text(format!("param {index}"));
        }
        match len.try_to_target_usize(self.tcx) {
            Some(value) => ArrayLen::Value(value),
            None => ArrayLen::Text(single_line(&with_no_trimmed_paths!(len.to_string()))),
        }
    }

    /// The position of the parameter `value` is, if it is one.
    fn const_param(&self, value: Const<'tcx>) -> Option<usize> {
        match value.kind() {
            ty::ConstKind::Param(param) => Some(self.param_position(param.index)),
            _ => None,
        }
    }

    /// A const argument that is not a parameter: its value when the compiler
    /// can evaluate it, and otherwise as the compiler writes it.
    fn const_text(&self, value: Const<'tcx>) -> String {
        match value.try_to_target_usize(self.tcx) {
            Some(value) => value.to_string(),
            None => single_line(&with_no_trimmed_paths!(value.to_string())),
        }
    }

    /// The position of a type or const parameter among the impl's parameters
    /// that are not lifetimes, which are left out of a shape.
    fn param_position(&self, index: u32) -> usize {
        (0..index)
            .filter(|earlier| {
                !matches!(
                    self.generics.param_at(*earlier as usize, self.tcx).kind,
                    ty::GenericParamDefKind::Lifetime
                )
            })
            .count()
    }
}

fn prim(name: &str) -> ShapeNode {
    ShapeNode::Prim {
        name: name.to_owned(),
    }
}
