//! A declaration's type written as the lines of its `shape:` block.
//!
//! An ADT of the workspace is expanded without its name or module, so that
//! renaming or moving it leaves the shape as it was; a type from outside the
//! workspace is named by the path its defining crate gives it, with its
//! generic arguments beneath. References and owning pointers are see-through.

use std::collections::BTreeSet;

use rustc_middle::ty::print::with_no_trimmed_paths;
use rustc_middle::ty::{
    self, AdtDef, Const, GenericArgKind, GenericArgsRef, Generics, Ty, TyCtxt, Unnormalized,
};
use rustc_span::def_id::DefId;
use rustc_span::sym;

use niti::ShapeLine;

use crate::attrs;
use crate::paths::def_path;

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
    lines: Vec<ShapeLine>,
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
            lines: Vec::new(),
        }
    }

    /// The `shape:` lines of `ty`, which is normalized.
    pub fn shape(mut self, ty: Ty<'tcx>) -> Result<Vec<ShapeLine>, String> {
        self.ty(ty, 0)?;
        Ok(self.lines)
    }

    fn line(&mut self, depth: usize, text: &str) {
        self.lines.push(ShapeLine::new(depth, text));
    }

    fn ty(&mut self, ty: Ty<'tcx>, depth: usize) -> Result<(), String> {
        match *ty.kind() {
            ty::Bool => self.line(depth, "prim bool"),
            ty::Char => self.line(depth, "prim char"),
            ty::Int(int) => self.line(depth, &format!("prim {}", int.name_str())),
            ty::Uint(uint) => self.line(depth, &format!("prim {}", uint.name_str())),
            ty::Float(float) => self.line(depth, &format!("prim {}", float.name_str())),
            ty::Str => self.line(depth, "prim str"),
            ty::Never => self.line(depth, "prim !"),
            ty::Ref(_, inner, _) => self.ty(inner, depth)?,
            ty::Adt(adt, args) => {
                if let Some(inner) = self.see_through(adt, args) {
                    self.ty(inner, depth)?;
                } else if self.is_expanded(adt) {
                    self.adt(ty, adt, args, depth)?;
                } else {
                    self.named(adt.did(), args, depth)?;
                }
            }
            ty::Array(element, len) => {
                let len = self.const_text(len);
                self.line(depth, &format!("array {len}"));
                self.ty(element, depth + 1)?;
            }
            ty::Slice(element) => {
                self.line(depth, "slice");
                self.ty(element, depth + 1)?;
            }
            ty::Tuple(elements) => {
                self.line(depth, &format!("tuple {}", elements.len()));
                for element in elements {
                    self.ty(element, depth + 1)?;
                }
            }
            ty::Param(param) => {
                let position = self.param_position(param.index);
                self.line(depth, &format!("param {position}"));
            }
            _ => {
                let text = with_no_trimmed_paths!(ty.to_string());
                self.line(depth, &format!("other {text}"));
            }
        }
        Ok(())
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
        depth: usize,
    ) -> Result<(), String> {
        if let Some(position) = self.expanding.iter().position(|outer| *outer == ty) {
            let levels = self.expanding.len() - position;
            self.line(depth, &format!("recursive {levels}"));
            return Ok(());
        }
        self.expanding.push(ty);

        let keyword = if adt.is_enum() {
            "enum"
        } else if adt.is_union() {
            "union"
        } else {
            "struct"
        };
        self.line(depth, keyword);
        for attr in attrs::adt_lines(self.tcx, adt) {
            self.line(depth + 1, &attr);
        }
        if adt.is_enum() {
            for variant in adt.variants() {
                self.line(depth + 1, &format!("variant {}", variant.name));
                // Only an enum variant has attributes of its own: the
                // `VariantDef` of a struct or union carries the ADT's DefId,
                // whose attributes `adt_lines` has already written.
                for attr in attrs::member_lines(self.tcx, variant.def_id) {
                    self.line(depth + 2, &attr);
                }
                self.fields(variant, args, depth + 2)?;
            }
        } else {
            self.fields(adt.non_enum_variant(), args, depth + 1)?;
        }

        self.expanding.pop();
        Ok(())
    }

    /// A variant's fields in declaration order.
    fn fields(
        &mut self,
        variant: &ty::VariantDef,
        args: GenericArgsRef<'tcx>,
        depth: usize,
    ) -> Result<(), String> {
        for field in &variant.fields {
            self.line(depth, &format!("field {}", field.name));
            for attr in attrs::member_lines(self.tcx, field.did) {
                self.line(depth + 1, &attr);
            }
            let ty = normalize(self.tcx, self.typing_env, field.ty(self.tcx, args))?;
            self.ty(ty, depth + 1)?;
        }
        Ok(())
    }

    /// `type <path>`, and each generic argument other than a lifetime as
    /// `arg <position>` beneath it.
    fn named(
        &mut self,
        did: DefId,
        args: GenericArgsRef<'tcx>,
        depth: usize,
    ) -> Result<(), String> {
        self.line(depth, &format!("type {}", def_path(self.tcx, did)));
        let mut position = 0;
        for arg in args.iter() {
            match arg.kind() {
                GenericArgKind::Lifetime(_) => continue,
                GenericArgKind::Type(ty) => {
                    self.line(depth + 1, &format!("arg {position}"));
                    self.ty(ty, depth + 2)?;
                }
                GenericArgKind::Const(value) => {
                    let value = self.const_text(value);
                    self.line(depth + 1, &format!("arg {position}"));
                    self.line(depth + 2, &format!("const {value}"));
                }
            }
            position += 1;
        }
        Ok(())
    }

    fn const_text(&self, value: Const<'tcx>) -> String {
        if let ty::ConstKind::Param(param) = value.kind() {
            return format!("param {}", self.param_position(param.index));
        }
        match value.try_to_target_usize(self.tcx) {
            Some(value) => value.to_string(),
            None => with_no_trimmed_paths!(value.to_string()),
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
