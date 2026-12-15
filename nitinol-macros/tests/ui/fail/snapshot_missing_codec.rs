//! `#[snapshot(codec = ...)]` is mandatory, as `#[event(codec = ...)]` is: a
//! snapshot value names the format it is written in, and the derive says which
//! attribute was left out rather than leaving the trait system to report a
//! missing associated type.

use nitinol::contract::Snapshot;

#[derive(Snapshot)]
#[snapshot(family = "shop.order.snapshot")]
struct OrderState(u64);

fn main() {}
