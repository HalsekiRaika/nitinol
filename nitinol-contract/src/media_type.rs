use std::fmt;

/// The longest a type, a subtype or a parameter name may be.
const RESTRICTED_NAME_MAX_LEN: usize = 127;

/// The content type a format writes its bytes in, such as `application/json`.
///
/// The accepted shape is `type "/" subtype *( ";" parameter )`. `type` and
/// `subtype` are restricted names: an ASCII letter or digit, then letters,
/// digits and `!#$&-^_.+`, 1 to 127 bytes in all. A parameter is
/// `name "=" value`, where the name is a restricted name and the value is
/// non-empty, free of control characters and runs to the next `;`; one space
/// may follow the `;`. Case is preserved and two values compare equal only
/// when they are the same string.
///
/// This is a type of its own rather than one from the `mime` crate for three
/// reasons. It is constructible in `const`, which is where a declaration states
/// its content type. It adds no dependency to a crate that only defines domain
/// types. And it takes on no responsibility for parsing arbitrary input: a
/// declaration states a literal, and parsing a string read back from storage is
/// the job of whatever tool reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MediaType(&'static str);

impl MediaType {
    /// Creates a `MediaType` from a literal.
    ///
    /// # Panics
    ///
    /// Panics when `s` is not of the shape described on [`MediaType`]. In a
    /// `const` or `static` that is a compile error, so a declaration cannot
    /// name a malformed content type.
    pub const fn new(s: &'static str) -> Self {
        let bytes = s.as_bytes();

        let type_end = restricted_name_end(bytes, 0);
        if type_end == 0 {
            panic!("a media type must begin with a type, led by an ASCII letter or digit");
        }
        if type_end > RESTRICTED_NAME_MAX_LEN {
            panic!("a media type's type must not be longer than 127 bytes");
        }
        if type_end == bytes.len() || bytes[type_end] != b'/' {
            panic!("a media type's type must be followed by `/` and a subtype");
        }

        let subtype_start = type_end + 1;
        let subtype_end = restricted_name_end(bytes, subtype_start);
        if subtype_end == subtype_start {
            panic!("a media type's subtype must be present and led by an ASCII letter or digit");
        }
        if subtype_end - subtype_start > RESTRICTED_NAME_MAX_LEN {
            panic!("a media type's subtype must not be longer than 127 bytes");
        }

        let mut at = subtype_end;
        while at < bytes.len() {
            if bytes[at] != b';' {
                panic!("a media type's subtype may be followed only by `;` and a parameter");
            }
            at += 1;
            if at < bytes.len() && bytes[at] == b' ' {
                at += 1;
            }

            let name_end = restricted_name_end(bytes, at);
            if name_end == at {
                panic!("a media type parameter must have a name led by an ASCII letter or digit");
            }
            if name_end - at > RESTRICTED_NAME_MAX_LEN {
                panic!("a media type parameter's name must not be longer than 127 bytes");
            }
            if name_end == bytes.len() || bytes[name_end] != b'=' {
                panic!("a media type parameter must be written `name=value`");
            }

            let value_start = name_end + 1;
            let mut value_end = value_start;
            while value_end < bytes.len() && bytes[value_end] != b';' {
                if bytes[value_end].is_ascii_control() {
                    panic!("a media type parameter's value must not contain a control character");
                }
                value_end += 1;
            }
            if value_end == value_start {
                panic!("a media type parameter's value must not be empty");
            }
            at = value_end;
        }

        Self(s)
    }

    /// Returns the literal this media type was built from.
    pub const fn as_str(&self) -> &'static str {
        self.0
    }

    /// Returns `type/subtype`, without any parameter.
    pub fn essence(&self) -> &'static str {
        match self.0.split_once(';') {
            Some((essence, _parameters)) => essence,
            None => self.0,
        }
    }

    /// Returns the structured syntax suffix of the subtype: `json` for
    /// `application/vnd.shop.order+json`, and `None` for a subtype without a
    /// `+` or one that ends in it.
    pub fn structured_suffix(&self) -> Option<&'static str> {
        let (_type, subtype) = self
            .essence()
            .split_once('/')
            .expect("`MediaType::new` admits only values with a `/` between type and subtype");
        match subtype.rsplit_once('+') {
            Some((_, suffix)) if !suffix.is_empty() => Some(suffix),
            _ => None,
        }
    }
}

impl fmt::Display for MediaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Where the restricted name starting at `start` ends: `start` itself when no
/// name begins there.
const fn restricted_name_end(bytes: &[u8], start: usize) -> usize {
    if start >= bytes.len() || !bytes[start].is_ascii_alphanumeric() {
        return start;
    }
    let mut end = start + 1;
    while end < bytes.len() && is_restricted_name_byte(bytes[end]) {
        end += 1;
    }
    end
}

const fn is_restricted_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#' | b'$' | b'&' | b'-' | b'^' | b'_' | b'.' | b'+'
        )
}

#[cfg(doctest)]
mod compile_fail_fixtures {
    /// The refusals, in the form a declaration meets them: a compile error while
    /// the constant is evaluated.
    ///
    /// ```compile_fail
    /// static EMPTY: nitinol_contract::MediaType = nitinol_contract::MediaType::new("");
    /// ```
    ///
    /// ```compile_fail
    /// static NO_SLASH: nitinol_contract::MediaType =
    ///     nitinol_contract::MediaType::new("applicationjson");
    /// ```
    ///
    /// ```compile_fail
    /// static EMPTY_SUBTYPE: nitinol_contract::MediaType =
    ///     nitinol_contract::MediaType::new("application/");
    /// ```
    ///
    /// ```compile_fail
    /// static SPACE: nitinol_contract::MediaType =
    ///     nitinol_contract::MediaType::new("application/ json");
    /// ```
    ///
    /// ```compile_fail
    /// static LEADING_SYMBOL: nitinol_contract::MediaType =
    ///     nitinol_contract::MediaType::new("+application/json");
    /// ```
    ///
    /// ```compile_fail
    /// static LONG_SUBTYPE: nitinol_contract::MediaType = nitinol_contract::MediaType::new(concat!(
    ///     "application/",
    ///     "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ///     "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    /// ));
    /// ```
    fn a_malformed_media_type_is_refused_at_compile_time() {}
}
