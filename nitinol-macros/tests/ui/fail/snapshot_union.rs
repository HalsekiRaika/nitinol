//! `#[derive(Snapshot)]` supports structs and enums only, as `#[derive(Event)]`
//! does: a union is refused at the derive.

use nitinol::contract::Snapshot;

#[derive(Snapshot)]
#[snapshot(family = "u", codec = ())]
union Bad {
    a: u32,
    b: u32,
}

fn main() {}
