//! The content type a format names: [`MediaType`].
//!
//! A declaration states its content type as a literal, so the grammar is
//! checked while the constant holding it is evaluated. The accepted shape is
//! `type "/" subtype *( ";" parameter )`: `type` and `subtype` are restricted
//! names (an ASCII alphanumeric first, then alphanumerics and `!#$&-^_.+`, 1 to
//! 127 bytes each), and a parameter is `name "=" value` with a non-empty value
//! free of control characters, optionally after one space following the `;`.
//!
//! The accepted values below are built in `const` items, so this file stops
//! compiling if `MediaType::new` stops being const-evaluable or refuses one of
//! them. The refusals are observed by calling the same constructor at run time,
//! where its refusal is a panic; the compile-time form of each refusal is the
//! crate's `compile_fail` doctests.
//!
//! Case is preserved and comparison is plain `==`: a declaration names one
//! literal and a reader compares it to another, with no normalisation between.

use std::collections::HashSet;

use nitinol_contract::MediaType;

const JSON: MediaType = MediaType::new("application/json");
const VENDOR_JSON: MediaType = MediaType::new("application/vnd.shop.order+json");
const PROTOBUF: MediaType = MediaType::new("application/protobuf");
const TEXT_WITH_CHARSET: MediaType = MediaType::new("text/plain; charset=utf-8");
const TEXT_WITH_CHARSET_NO_SPACE: MediaType = MediaType::new("text/plain;charset=utf-8");

/// A restricted name at its upper bound: 127 bytes.
const LONGEST_SUBTYPE: &str = concat!(
    "application/",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
);
/// One byte past it: 128 bytes.
const TOO_LONG_SUBTYPE: &str = concat!(
    "application/",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
);
const LONGEST_TYPE: &str = concat!(
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "/json",
);
const TOO_LONG_TYPE: &str = concat!(
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "/json",
);

const LONGEST_SUBTYPE_ACCEPTED: MediaType = MediaType::new(LONGEST_SUBTYPE);
const LONGEST_TYPE_ACCEPTED: MediaType = MediaType::new(LONGEST_TYPE);

#[test]
fn the_length_fixtures_sit_on_either_side_of_the_bound() {
    assert_eq!(LONGEST_SUBTYPE.len() - "application/".len(), 127);
    assert_eq!(TOO_LONG_SUBTYPE.len() - "application/".len(), 128);
    assert_eq!(LONGEST_TYPE.len() - "/json".len(), 127);
    assert_eq!(TOO_LONG_TYPE.len() - "/json".len(), 128);
}

// Accepted, and carried through unchanged

/// Given each accepted literal, When it is built in a `const`, Then `as_str`
/// returns the literal byte for byte — nothing is trimmed, lowercased or
/// reordered.
#[test]
fn an_accepted_media_type_is_carried_through_verbatim() {
    for (built, literal) in [
        (JSON, "application/json"),
        (VENDOR_JSON, "application/vnd.shop.order+json"),
        (PROTOBUF, "application/protobuf"),
        (TEXT_WITH_CHARSET, "text/plain; charset=utf-8"),
        (TEXT_WITH_CHARSET_NO_SPACE, "text/plain;charset=utf-8"),
        (LONGEST_SUBTYPE_ACCEPTED, LONGEST_SUBTYPE),
        (LONGEST_TYPE_ACCEPTED, LONGEST_TYPE),
    ] {
        assert_eq!(built.as_str(), literal);
    }
}

/// Given every byte a restricted name may hold after its first, When a subtype
/// is made of them, Then it is accepted.
#[test]
fn a_restricted_name_admits_every_symbol_the_grammar_lists() {
    let built = MediaType::new("application/x!#$&-^_.+z");
    assert_eq!(built.as_str(), "application/x!#$&-^_.+z");
}

/// Given an accepted media type, When it is displayed, Then the rendering is
/// the same string `as_str` returns.
#[test]
fn display_is_the_literal() {
    for built in [JSON, VENDOR_JSON, PROTOBUF, TEXT_WITH_CHARSET] {
        assert_eq!(built.to_string(), built.as_str());
    }
}

/// Given two literals that differ only in case, When compared, Then they are
/// two values — case is preserved and comparison is plain `==`.
#[test]
fn case_is_preserved_and_compared_as_written() {
    let upper = MediaType::new("Application/JSON");

    assert_eq!(upper.as_str(), "Application/JSON");
    assert_ne!(upper, JSON);
    assert_eq!(MediaType::new("application/json"), JSON);
}

/// Given the derived value traits, When a media type is copied and hashed, Then
/// equal literals land on one key and different literals on two.
#[test]
fn a_media_type_is_a_copyable_hashable_value() {
    let copied = JSON;
    let set: HashSet<MediaType> = [JSON, copied, PROTOBUF].into_iter().collect();

    assert_eq!(set.len(), 2);
    assert!(set.contains(&MediaType::new("application/json")));
}

// essence and structured_suffix

/// Given a media type with parameters, When its essence is read, Then it is
/// `type/subtype` with every parameter (and the `;` before it) dropped.
#[test]
fn the_essence_drops_the_parameters() {
    assert_eq!(TEXT_WITH_CHARSET.essence(), "text/plain");
    assert_eq!(TEXT_WITH_CHARSET_NO_SPACE.essence(), "text/plain");
}

/// Given a media type without parameters, When its essence is read, Then it is
/// the whole literal.
#[test]
fn the_essence_of_a_bare_media_type_is_itself() {
    assert_eq!(JSON.essence(), "application/json");
    assert_eq!(VENDOR_JSON.essence(), "application/vnd.shop.order+json");
}

/// Given a subtype ending in `+json`, When its structured suffix is read, Then
/// it is `json` — without the `+`.
#[test]
fn a_structured_suffix_is_the_part_after_the_plus() {
    assert_eq!(VENDOR_JSON.structured_suffix(), Some("json"));
}

/// Given a subtype with no `+`, When its structured suffix is read, Then there
/// is none — `application/json` is JSON by its subtype, not by a suffix.
#[test]
fn a_subtype_without_a_plus_has_no_structured_suffix() {
    assert_eq!(JSON.structured_suffix(), None);
    assert_eq!(PROTOBUF.structured_suffix(), None);
    assert_eq!(TEXT_WITH_CHARSET.structured_suffix(), None);
}

/// Given a suffixed subtype followed by parameters, When its structured suffix
/// is read, Then the parameters are not part of it.
#[test]
fn a_structured_suffix_stops_at_the_parameters() {
    let built = MediaType::new("application/vnd.shop.order+json; charset=utf-8");

    assert_eq!(built.structured_suffix(), Some("json"));
    assert_eq!(built.essence(), "application/vnd.shop.order+json");
}

// Refused

#[test]
#[should_panic]
fn the_empty_string_is_refused() {
    let _ = MediaType::new("");
}

#[test]
#[should_panic]
fn a_value_without_a_slash_is_refused() {
    let _ = MediaType::new("applicationjson");
}

#[test]
#[should_panic]
fn an_empty_subtype_is_refused() {
    let _ = MediaType::new("application/");
}

#[test]
#[should_panic]
fn an_empty_type_is_refused() {
    let _ = MediaType::new("/json");
}

#[test]
#[should_panic]
fn an_embedded_space_is_refused() {
    let _ = MediaType::new("application/ json");
}

#[test]
#[should_panic]
fn a_leading_symbol_is_refused() {
    let _ = MediaType::new("+application/json");
}

#[test]
#[should_panic]
fn a_subtype_led_by_a_symbol_is_refused() {
    let _ = MediaType::new("application/+json");
}

#[test]
#[should_panic]
fn a_subtype_of_128_bytes_is_refused() {
    let _ = MediaType::new(TOO_LONG_SUBTYPE);
}

#[test]
#[should_panic]
fn a_type_of_128_bytes_is_refused() {
    let _ = MediaType::new(TOO_LONG_TYPE);
}

#[test]
#[should_panic]
fn a_second_slash_is_refused() {
    let _ = MediaType::new("application/vnd/json");
}

#[test]
#[should_panic]
fn a_parameter_without_a_value_is_refused() {
    let _ = MediaType::new("text/plain; charset=");
}

#[test]
#[should_panic]
fn a_parameter_without_an_equals_sign_is_refused() {
    let _ = MediaType::new("text/plain; charset");
}

#[test]
#[should_panic]
fn a_parameter_value_with_a_control_character_is_refused() {
    let _ = MediaType::new("text/plain; charset=utf\t8");
}

#[test]
#[should_panic]
fn two_spaces_after_the_semicolon_are_refused() {
    let _ = MediaType::new("text/plain;  charset=utf-8");
}

#[test]
#[should_panic]
fn a_trailing_semicolon_is_refused() {
    let _ = MediaType::new("application/json;");
}
