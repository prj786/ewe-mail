//! The engine's events (§3.3) as [`Message::Event`]: the account list, a
//! folder or its counts changed, new mail. A window registers its back end
//! once ([`register`]); the subscription reads that back end's broadcast.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use ewe::iced::Subscription;
use ewe::iced::futures::Stream;
use mail_core::api::Api;
use tokio::sync::broadcast::error::RecvError;

use crate::app::Message;

fn apis() -> &'static Mutex<HashMap<u64, Api>> {
    static A: OnceLock<Mutex<HashMap<u64, Api>>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Remember a window's back end; the key goes to [`subscription`]. `None`
/// (no back end): 0, which listens to nothing.
pub fn register(api: Option<Api>) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let Some(api) = api else { return 0 };
    let key = NEXT.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut a) = apis().lock() {
        a.insert(key, api);
    }
    key
}

fn stream(key: &u64) -> impl Stream<Item = Message> + Send + use<> {
    let rx = apis()
        .lock()
        .ok()
        .and_then(|a| a.get(key).cloned())
        .and_then(|api| api.events());
    ewe::iced::futures::stream::unfold(rx, |rx| async move {
        let mut rx = rx?;
        loop {
            match rx.recv().await {
                Ok(e) => return Some((Message::Event(e), Some(rx))),
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
            }
        }
    })
}

/// The events of the back end registered under `key`.
pub fn subscription(key: u64) -> Subscription<Message> {
    if key == 0 {
        return Subscription::none();
    }
    Subscription::run_with(key, stream)
}
