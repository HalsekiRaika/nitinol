//! Where the store's unsigned numbers meet signed columns: its `u64` numbering
//! a `BIGINT` column, and a row's `u32` revision an `INTEGER` one.
//!
//! The ranges do not coincide, and a conversion that wrapped or saturated
//! would silently change which event a sequence number names, or which wire
//! shape a revision does. Every crossing goes through here and every one that
//! cannot be made fails.

/// A number does not survive the crossing between the store's numbering and a
/// signed column.
#[derive(Debug, thiserror::Error)]
pub(super) enum OutOfRange {
    #[error("{name} is {value}, which is past the largest value a BIGINT column holds")]
    PastBigint { name: &'static str, value: u64 },
    #[error("{name} is {value}, which is past the largest value an INTEGER column holds")]
    PastInteger { name: &'static str, value: u32 },
    #[error("the {name} column holds {value}, and the store numbers upwards from zero")]
    Negative { name: &'static str, value: i64 },
}

pub(super) fn to_bigint(name: &'static str, value: u64) -> Result<i64, OutOfRange> {
    i64::try_from(value).map_err(|_| OutOfRange::PastBigint { name, value })
}

pub(super) fn from_bigint(name: &'static str, value: i64) -> Result<u64, OutOfRange> {
    u64::try_from(value).map_err(|_| OutOfRange::Negative { name, value })
}

pub(super) fn to_integer(name: &'static str, value: u32) -> Result<i32, OutOfRange> {
    i32::try_from(value).map_err(|_| OutOfRange::PastInteger { name, value })
}

pub(super) fn from_integer(name: &'static str, value: i32) -> Result<u32, OutOfRange> {
    u32::try_from(value).map_err(|_| OutOfRange::Negative {
        name,
        value: i64::from(value),
    })
}

#[cfg(test)]
mod tests {
    use super::{from_bigint, from_integer, to_bigint, to_integer, OutOfRange};

    #[test]
    fn a_number_a_bigint_column_holds_crosses_in_both_directions() {
        let largest = u64::try_from(i64::MAX).expect("i64::MAX is not negative");

        assert!(matches!(to_bigint("sequence", 0), Ok(0)));
        assert!(matches!(to_bigint("sequence", largest), Ok(i64::MAX)));
        assert!(matches!(from_bigint("sequence", 0), Ok(0)));
        assert_eq!(
            from_bigint("sequence", i64::MAX).expect("i64::MAX is a sequence a stream can reach"),
            largest
        );
    }

    #[test]
    fn a_number_past_the_column_fails_rather_than_wrapping() {
        let past = u64::try_from(i64::MAX).expect("i64::MAX is not negative") + 1;

        assert!(matches!(
            to_bigint("sequence", past),
            Err(OutOfRange::PastBigint { .. })
        ));
    }

    #[test]
    fn a_negative_column_value_is_no_sequence() {
        assert!(matches!(
            from_bigint("global_sequence", -1),
            Err(OutOfRange::Negative { .. })
        ));
    }

    #[test]
    fn a_revision_an_integer_column_holds_crosses_in_both_directions() {
        let largest = u32::try_from(i32::MAX).expect("i32::MAX is not negative");

        assert!(matches!(to_integer("revision", 1), Ok(1)));
        assert!(matches!(to_integer("revision", largest), Ok(i32::MAX)));
        assert!(matches!(from_integer("revision", 1), Ok(1)));
        assert!(matches!(from_integer("revision", i32::MAX), Ok(n) if n == largest));
    }

    #[test]
    fn a_revision_past_the_column_fails_rather_than_wrapping() {
        let past = u32::try_from(i32::MAX).expect("i32::MAX is not negative") + 1;

        assert!(matches!(
            to_integer("revision", past),
            Err(OutOfRange::PastInteger { .. })
        ));
        assert!(matches!(
            from_integer("revision", -1),
            Err(OutOfRange::Negative { .. })
        ));
    }
}
