//! A snapshot path follows the event grammar, reserved namespace included: a
//! family inside `nitinol` is refused at the attribute.

use nitinol::contract::Snapshot;

#[derive(Snapshot)]
#[snapshot(family = "nitinol.saga", codec = ())]
struct Bad(u64);

fn main() {}
