//! WhatsApp link state shared between the bot (writer) and the web admin page (reader).

use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Default, PartialEq)]
pub enum LinkState {
    #[default]
    Starting,
    /// QR payload to render; rotates about every 20 seconds.
    Qr(String),
    /// 8-character code for "link with phone number".
    PairCode(String),
    Connected,
    LoggedOut,
}

#[derive(Clone, Default)]
pub struct Link(Arc<RwLock<LinkState>>);

impl Link {
    pub fn get(&self) -> LinkState {
        self.0.read().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn set(&self, state: LinkState) {
        if let Ok(mut s) = self.0.write() {
            *s = state;
        }
    }
}
