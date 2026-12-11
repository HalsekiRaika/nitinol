//! Functions whose bodies decide bytes, one of each form `[lock] functions`
//! names: a free function, an associated function and a method of a trait
//! implementation. `to_wire` is what `encode_amount` calls, and is not
//! declared itself.

use serde::{Serialize, Serializer};

/// A sum of money in cents.
pub struct Money(pub u64);

impl Money {
    /// The amount in big-endian order, as the ledger stores it.
    pub fn to_bytes(&self) -> [u8; 8] {
        self.0.to_be_bytes()
    }
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("Money", &self.0)
    }
}

/// The bytes an amount travels as.
pub fn encode_amount(amount: u64) -> Vec<u8> {
    to_wire(amount, 8)
}

fn to_wire(amount: u64, width: usize) -> Vec<u8> {
    amount.to_le_bytes()[..width].to_vec()
}
