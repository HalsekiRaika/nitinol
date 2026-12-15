//! The attributes a shape records: derive helper attributes, such as
//! `#[serde(...)]` and `#[prost(...)]`, and the built-in `repr`. Their meaning
//! is not interpreted; a change to any of them changes the shape.

use rustc_abi::{IntegerType, ReprOptions};
use rustc_ast::token::Delimiter;
use rustc_ast_pretty::pprust;
use rustc_attr_ir::{AttrArgs, AttrItem, Attribute};
use rustc_middle::ty::{AdtDef, TyCtxt};
use rustc_span::def_id::DefId;

use niti_internal::single_line;

/// The derive helpers of nitinol's own derives, which state the declaration
/// rather than its wire shape.
const OWN_DERIVE_HELPERS: [&str; 2] = ["event", "snapshot"];

/// An ADT's own attributes, each as its tokens on one line, sorted.
pub fn adt_attrs(tcx: TyCtxt<'_>, adt: AdtDef<'_>) -> Vec<String> {
    let mut attrs = derive_helpers(tcx, adt.did());
    if let Some(repr) = repr(&adt.repr()) {
        attrs.push(repr);
    }
    attrs.sort();
    attrs
}

/// A variant's or a field's attributes, each as its tokens on one line,
/// sorted.
pub fn member_attrs(tcx: TyCtxt<'_>, did: DefId) -> Vec<String> {
    let mut attrs = derive_helpers(tcx, did);
    attrs.sort();
    attrs
}

fn derive_helpers(tcx: TyCtxt<'_>, did: DefId) -> Vec<String> {
    // The compiler keeps derive helper attributes, and writes them into the
    // crate metadata, only as raw attributes, which this is the way to read.
    #[allow(deprecated)]
    let attrs = tcx.get_all_attrs(did);
    attrs
        .iter()
        .filter_map(|attr| match attr {
            Attribute::DeriveHelper(item) if !is_own_derive_helper(item) => {
                Some(single_line(&item_tokens(item)))
            }
            _ => None,
        })
        .collect()
}

fn is_own_derive_helper(item: &AttrItem) -> bool {
    matches!(
        item.path.segments.as_ref(),
        [name] if OWN_DERIVE_HELPERS.contains(&name.as_str())
    )
}

fn item_tokens(item: &AttrItem) -> String {
    let path = item
        .path
        .segments
        .iter()
        .map(|segment| segment.as_str())
        .collect::<Vec<_>>()
        .join("::");
    match &item.args {
        AttrArgs::Empty => path,
        AttrArgs::Delimited(args) => {
            let tokens = pprust::tts_to_string(&args.tokens);
            match args.delim {
                Delimiter::Bracket => format!("{path}[{tokens}]"),
                Delimiter::Brace => format!("{path}{{{tokens}}}"),
                Delimiter::Parenthesis | Delimiter::Invisible(_) => format!("{path}({tokens})"),
            }
        }
        AttrArgs::Eq { expr, .. } => format!("{path} = {}", expr.as_token_lit()),
    }
}

/// `repr(...)` from the representation the compiler settled on, which is
/// what a crate depending on the ADT's crate sees as well: the `repr`
/// attribute itself is not kept in the crate metadata.
fn repr(repr: &ReprOptions) -> Option<String> {
    let mut hints = Vec::new();
    if repr.c() {
        hints.push("C".to_owned());
    }
    if repr.transparent() {
        hints.push("transparent".to_owned());
    }
    if repr.simd() {
        hints.push("simd".to_owned());
    }
    if let Some(int) = repr.int {
        hints.push(integer_name(int));
    }
    if let Some(align) = repr.align {
        hints.push(format!("align({})", align.bytes()));
    }
    if let Some(pack) = repr.pack {
        hints.push(format!("packed({})", pack.bytes()));
    }
    if hints.is_empty() {
        None
    } else {
        Some(format!("repr({})", hints.join(", ")))
    }
}

fn integer_name(int: IntegerType) -> String {
    let (signed, bits) = match int {
        IntegerType::Pointer(signed) => return if signed { "isize" } else { "usize" }.to_owned(),
        IntegerType::Fixed(integer, signed) => (signed, integer.size().bits()),
    };
    format!("{}{bits}", if signed { 'i' } else { 'u' })
}
