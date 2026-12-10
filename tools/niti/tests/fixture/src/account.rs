use nitinol::contract::{Event, EventType};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct AccountOpened {
    pub holder: String,
    pub balance: u64,
}

impl Event for AccountOpened {
    const EVENT_TYPE: &'static EventType = EventType::new("fixture.account.opened");

    type Codec = crate::FixtureCodec;
}
