//! The expansion `#[derive(Event)]` and `#[derive(Snapshot)]` share.
//!
//! A snapshot value is declared with the same machinery as an event: an impl
//! naming its path, its revision and its codec, one registry entry, and one
//! symbol claiming its path. The two derives differ only in the names below.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Ident, Lit, LitStr, Type};

use nitinol_contract::{is_within_reserved_namespace, RESERVED_NAMESPACE};
use nitinol_persistence::__private::{
    is_verbatim_event_symbol_byte, EVENT_UNIQUENESS_SYMBOL_PREFIX,
    SNAPSHOT_UNIQUENESS_SYMBOL_PREFIX,
};

/// Which declaration trait a derive writes, and the names that follow from it.
pub(crate) struct Declaration {
    /// The trait, and the derive named after it.
    trait_name: &'static str,
    /// The attribute the derive reads, and the `EventRegistryEntry`
    /// constructor its entry is built with.
    attribute: &'static str,
    /// The associated constant the path is stated in.
    path_const: &'static str,
    /// The prefix of the symbol a declaration claims its path with.
    symbol_prefix: &'static str,
}

pub(crate) const EVENT: Declaration = Declaration {
    trait_name: "Event",
    attribute: "event",
    path_const: "EVENT_TYPE",
    symbol_prefix: EVENT_UNIQUENESS_SYMBOL_PREFIX,
};

pub(crate) const SNAPSHOT: Declaration = Declaration {
    trait_name: "Snapshot",
    attribute: "snapshot",
    path_const: "SNAPSHOT_TYPE",
    symbol_prefix: SNAPSHOT_UNIQUENESS_SYMBOL_PREFIX,
};

pub(crate) fn expand(declaration: &Declaration, input: DeriveInput) -> syn::Result<TokenStream> {
    let DeclarationAttrs {
        family,
        codec,
        revision,
    } = extract_attrs(declaration, &input)?;
    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    // A union has no `Codec` a caller could name and no identity to derive from
    // its shape, so it is refused rather than expanded over.
    if let Data::Union(_) = &input.data {
        return Err(syn::Error::new_spanned(
            ident,
            format!(
                "#[derive({})] does not support unions",
                declaration.trait_name
            ),
        ));
    }

    let trait_ident = Ident::new(declaration.trait_name, proc_macro2::Span::call_site());
    let path_const = Ident::new(declaration.path_const, proc_macro2::Span::call_site());
    let entry_constructor = Ident::new(declaration.attribute, proc_macro2::Span::call_site());
    let static_kind = declaration.attribute.to_uppercase();

    // The canonical path is one literal: the family's segments followed by the
    // type name, or the type name alone under an empty family.
    let path_literal = if family.value().is_empty() {
        quote! { stringify!(#ident) }
    } else {
        quote! { concat!(#family, ".", stringify!(#ident)) }
    };
    let path = quote! { ::nitinol::contract::EventType::new(#path_literal) };

    // Stated only when the attribute names it, so an omitted revision is the
    // trait's default rather than a second statement of it.
    let revision_item = revision.as_ref().map(|revision| {
        quote! { const REVISION: u32 = #revision; }
    });

    // The entry is a non-generic `static`, so it cannot read `Self::REVISION`
    // or `<Codec as Codec<Self>>` of a generic declaration: the revision is the
    // literal the attribute named (1, the trait's default, when it named none)
    // and the content type is read from the codec type's `Format`, which takes
    // no type parameter.
    let entry_revision = revision.unwrap_or_else(|| Literal::u32_unsuffixed(1));

    // One declaration, one path: a row of an enum carries this too, and which
    // arm it holds is the payload's to say.
    let entry = format_ident!("_NITINOL_{}_REGISTRY_{}", static_kind, ident);
    let registry_entry = quote! {
        #[::nitinol::__private::linkme::distributed_slice(::nitinol::persistence::EVENT_REGISTRY)]
        #[linkme(crate = ::nitinol::__private::linkme)]
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        static #entry: ::nitinol::contract::EventRegistryEntry =
            ::nitinol::contract::EventRegistryEntry::#entry_constructor(
                concat!(module_path!(), "::", stringify!(#ident)),
                #path,
                #entry_revision,
                <#codec as ::nitinol::contract::Format>::CONTENT_TYPE,
            );
    };

    // One symbol per canonical path, so a second declaration of the same path
    // is a definition rustc or the linker already refuses. `#[used]` is what
    // keeps it in the object file a declaration that claims nothing else of the
    // binary still has to be caught through.
    let claim = format_ident!("_NITINOL_{}_CLAIM_{}", static_kind, ident);
    let symbol = uniqueness_symbol(
        declaration.symbol_prefix,
        &canonical_path(&family.value(), &ident.to_string()),
    );
    let path_claim = quote! {
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        #[used]
        #[export_name = #symbol]
        static #claim: u8 = 0;
    };

    Ok(quote! {
        impl #impl_generics ::nitinol::contract::#trait_ident for #ident #ty_generics #where_clause {
            const #path_const: &'static ::nitinol::contract::EventType = #path;

            #revision_item

            type Codec = #codec;
        }

        #registry_entry

        #path_claim
    })
}

/// The canonical path the expansion's literal spells: the family's segments
/// followed by the type name, or the type name alone under an empty family.
fn canonical_path(family: &str, type_name: &str) -> String {
    if family.is_empty() {
        type_name.to_owned()
    } else {
        format!("{family}.{type_name}")
    }
}

/// The symbol a declaration claims its canonical path with.
///
/// The prefixes and the verbatim byte set belong to `nitinol-persistence`,
/// which is also where the encoding and its injectivity are written down; what
/// is here is the escape that rule leaves to the caller. A byte outside the set
/// is written as `..` and two hex digits, which no path produces on its own: a
/// canonical path has no consecutive dots.
fn uniqueness_symbol(prefix: &str, path: &str) -> String {
    let mut symbol = String::from(prefix);
    for byte in path.bytes() {
        if is_verbatim_event_symbol_byte(byte) {
            symbol.push(byte as char);
        } else {
            symbol.push_str("..");
            symbol.push_str(&format!("{byte:02X}"));
        }
    }

    symbol
}

/// What the declaration attribute states for the derive to write its impl.
struct DeclarationAttrs {
    family: LitStr,
    codec: Type,
    /// The revision the attribute named, as the unsuffixed literal written into
    /// the expansion.
    revision: Option<Literal>,
}

/// Extracts the mandatory `family` and `codec` keys and the optional `revision`
/// key of the declaration attribute, refusing a family that names the
/// framework's reserved namespace and a revision that is not a positive integer.
///
/// A missing key, a non-string family, a reserved family or a bad revision is a
/// hard error (Fail Fast): the derive never falls back to a default family,
/// never lets a user declaration take an identity `nitinol`'s own records
/// answer to, and never invents a codec — stable Rust has no associated-type
/// defaults, so an omitted `codec` would otherwise be reported as a missing
/// associated type rather than as the attribute the author left out.
fn extract_attrs(declaration: &Declaration, input: &DeriveInput) -> syn::Result<DeclarationAttrs> {
    let Declaration {
        trait_name,
        attribute,
        ..
    } = declaration;
    let mut family: Option<LitStr> = None;
    let mut codec: Option<Type> = None;
    let mut revision: Option<Literal> = None;

    for attr in &input.attrs {
        if !attr.path().is_ident(attribute) {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("family") {
                let value = meta.value()?;
                return match value.parse::<Lit>()? {
                    Lit::Str(lit) => {
                        family = Some(lit);
                        Ok(())
                    }
                    other => Err(syn::Error::new_spanned(
                        other,
                        format!("expected a string literal for `#[{attribute}(family = \"...\")]`"),
                    )),
                };
            }
            if meta.path.is_ident("codec") {
                codec = Some(meta.value()?.parse::<Type>()?);
                return Ok(());
            }
            if meta.path.is_ident("revision") {
                revision = Some(parse_revision(attribute, meta.value()?.parse::<Lit>()?)?);
                return Ok(());
            }
            Err(meta.error(format!(
                "unknown `{attribute}` attribute key; expected `family`, `codec` or `revision`"
            )))
        })?;
    }

    let family = family.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            format!(
                "#[derive({trait_name})] requires a `#[{attribute}(family = \"...\")]` attribute"
            ),
        )
    })?;

    if is_within_reserved_namespace(&family.value()) {
        return Err(syn::Error::new_spanned(
            &family,
            format!(
                "`family` is within the `{RESERVED_NAMESPACE}` reserved namespace, \
                 which is reserved for framework events"
            ),
        ));
    }

    let codec = codec.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            format!("#[derive({trait_name})] requires a `#[{attribute}(codec = ...)]` attribute"),
        )
    })?;

    Ok(DeclarationAttrs {
        family,
        codec,
        revision,
    })
}

/// Reads `revision = N`: an integer literal of at least 1.
fn parse_revision(attribute: &str, lit: Lit) -> syn::Result<Literal> {
    let Lit::Int(lit) = lit else {
        return Err(syn::Error::new_spanned(
            lit,
            format!("expected an integer literal for `#[{attribute}(revision = N)]`"),
        ));
    };
    match lit.base10_parse::<u32>()? {
        0 => Err(syn::Error::new_spanned(
            lit,
            "a revision is numbered from 1; `revision = 0` is not a revision",
        )),
        revision => Ok(Literal::u32_unsuffixed(revision)),
    }
}

#[cfg(test)]
mod uniqueness_symbol_tests {
    use super::{canonical_path, is_verbatim_event_symbol_byte, uniqueness_symbol};
    use nitinol_persistence::__private::{
        EVENT_UNIQUENESS_SYMBOL_PREFIX, SNAPSHOT_UNIQUENESS_SYMBOL_PREFIX,
    };

    fn event_symbol(family: &str, type_name: &str) -> String {
        uniqueness_symbol(
            EVENT_UNIQUENESS_SYMBOL_PREFIX,
            &canonical_path(family, type_name),
        )
    }

    /// The whole point of the symbol: two declarations get one name only when
    /// they are written down as one path. A sanitizer folding `.` onto `_`
    /// would name these two the same thing, and one of them would never be
    /// built.
    #[test]
    fn two_families_a_dot_apart_are_named_apart() {
        assert_ne!(
            event_symbol("shop.registry.sub", "Leaf"),
            event_symbol("shop.registry_sub", "Leaf"),
        );
    }

    /// A family may hold bytes a symbol cannot. They are escaped rather than
    /// dropped or folded, so the separators they sit beside stay separators and
    /// the neighbours a naive sanitizer would collapse them onto stay apart.
    #[test]
    fn a_byte_outside_the_verbatim_set_is_escaped_and_stays_distinct() {
        let escaped = event_symbol("shop-1.order", "Opened");

        assert_eq!(escaped, "_nitinol_event_shop..2D1.order.Opened");
        assert_ne!(escaped, event_symbol("shop.1.order", "Opened"));
        assert_ne!(escaped, event_symbol("shop_1.order", "Opened"));
    }

    /// The symbol reaches a linker, so it holds only the bytes one accepts:
    /// ASCII alphanumerics, `_` and `.`, whatever the family was written with.
    #[test]
    fn every_byte_of_a_symbol_is_one_a_linker_accepts() {
        let symbol = event_symbol("shop-1.ordre\u{300}s", "Opened");

        assert!(
            symbol.bytes().all(is_verbatim_event_symbol_byte),
            "a family may be written with any byte a string literal holds, and none of them \
             reaches the symbol unescaped. It produced {symbol:?}"
        );
    }

    /// An empty family is a supported value, and the path it produces is the
    /// type name alone — not a leading separator the encoding would carry into
    /// the symbol.
    #[test]
    fn an_empty_family_is_named_by_the_type_name_alone() {
        assert_eq!(
            event_symbol("", "Incremented"),
            "_nitinol_event_Incremented",
        );
    }

    /// A snapshot value claims its path under a prefix of its own and the same
    /// encoding, so one path declared once as an event and once as a snapshot
    /// is two symbols.
    #[test]
    fn a_snapshot_path_is_claimed_apart_from_the_same_event_path() {
        let snapshot = uniqueness_symbol(
            SNAPSHOT_UNIQUENESS_SYMBOL_PREFIX,
            &canonical_path("shop-1", "State"),
        );

        assert_eq!(snapshot, "_nitinol_snapshot_shop..2D1.State");
        assert_ne!(snapshot, event_symbol("shop-1", "State"));
    }
}
