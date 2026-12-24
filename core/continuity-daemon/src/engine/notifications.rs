//! Notification sharing: this device's notifications shown on others, and
//! others' shown here.
//!
//! Two answers have to line up before any content moves, each kept by the
//! device it belongs to and off by default: the sender's "send mine to that
//! device" and the receiver's "show that device's here". The receiver tells
//! the sender its answer (`Message::NotificationPreference`), so nothing is
//! ever sent to a device that would only throw it away. Which apps are
//! shared, and how much of each notification, is the shell's to decide
//! before it hands one over.

use super::*;
use continuity_proto::NotificationInfo;

/// The first protocol version that knows the notification messages.
const NOTIFICATIONS_VERSION: u32 = 5;

/// The longest key taken. One is only ever compared, so a longer one can't
/// be cut short; it's refused.
const MAX_KEY_BYTES: usize = 1024;
const MAX_APP_ID_CHARS: usize = 256;
const MAX_APP_NAME_CHARS: usize = 100;
const MAX_TITLE_CHARS: usize = 200;
const MAX_TEXT_CHARS: usize = 2000;

/// Notifications remembered per device. Far more than a phone shows at
/// once; only there so a misbehaving app can't grow this without limit.
const MAX_REMEMBERED: usize = 1000;

/// What a peer has been told about one of this device's notifications.
pub(super) enum Shared {
    /// It has this version, so an identical repost, which Android apps do
    /// all the time, isn't sent again.
    Showing(NotificationInfo),
    /// Gone here while the peer was away: it's told when it's back.
    GoneUntold,
}

fn cut(text: String, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

/// Applied on both sides: a peer isn't trusted to have kept to it.
fn bounded(info: NotificationInfo) -> Option<NotificationInfo> {
    if info.key.is_empty() || info.key.len() > MAX_KEY_BYTES || info.app_id.chars().count() > MAX_APP_ID_CHARS {
        return None;
    }
    let filled = |text: Option<String>, max| text.filter(|t| !t.trim().is_empty()).map(|t| cut(t, max));
    Some(NotificationInfo {
        app_name: cut(info.app_name, MAX_APP_NAME_CHARS),
        title: filled(info.title, MAX_TITLE_CHARS),
        text: filled(info.text, MAX_TEXT_CHARS),
        ..info
    })
}

/// The channel to a peer that's connected and has said it shows this
/// device's notifications.
fn sender_if_showing(state: &SharedState, peer_id: &str) -> Option<mpsc::UnboundedSender<Message>> {
    if state.peers_showing_notifications.lock().unwrap().get(peer_id) != Some(&true) {
        return None;
    }
    state.peer_senders.lock().unwrap().get(peer_id).cloned()
}

pub(super) fn share(state: &SharedState, info: NotificationInfo) {
    if state.paused.load(Ordering::Relaxed) {
        return;
    }
    let Some(info) = bounded(info) else { return };
    let recipients = state.trust_store.lock().unwrap().notification_recipients();
    for peer_id in recipients {
        let Some(tx) = sender_if_showing(state, &peer_id) else { continue };
        let mut all = state.shared_notifications.lock().unwrap();
        let shared = all.entry(peer_id).or_default();
        if matches!(shared.get(&info.key), Some(Shared::Showing(shown)) if *shown == info) {
            continue;
        }
        if shared.len() >= MAX_REMEMBERED && !shared.contains_key(&info.key) {
            continue;
        }
        if tx.send(Message::NotificationPosted { notification: info.clone() }).is_ok() {
            shared.insert(info.key.clone(), Shared::Showing(info.clone()));
        }
    }
}

/// A notification is gone from this device. Works while paused too: it
/// carries no content, and leaves nothing stale on the other screen.
pub(super) fn gone(state: &SharedState, key: &str) {
    let mut all = state.shared_notifications.lock().unwrap();
    for (peer_id, shared) in all.iter_mut() {
        if !shared.contains_key(key) {
            continue;
        }
        let told = sender_if_showing(state, peer_id).is_some_and(|tx| tx.send(Message::NotificationRemoved { key: key.to_string() }).is_ok());
        if told {
            shared.remove(key);
        } else {
            shared.insert(key.to_string(), Shared::GoneUntold);
        }
    }
}

/// The local user dismissed a peer's notification here.
pub(super) fn dismiss(state: &SharedState, peer_id: &str, key: String) {
    if state.trust_store.lock().unwrap().shows_notifications_from(peer_id) && speaks_notifications(state, peer_id) {
        if let Some(tx) = state.peer_senders.lock().unwrap().get(peer_id) {
            let _ = tx.send(Message::NotificationDismiss { key });
        }
    }
}

fn speaks_notifications(state: &SharedState, peer_id: &str) -> bool {
    state.peer_protocol_versions.lock().unwrap().get(peer_id).is_some_and(|v| *v >= NOTIFICATIONS_VERSION)
}

pub(super) fn set_send(state: &SharedState, peer_id: &str, send: bool) {
    let saved = state.trust_store.lock().unwrap().set_sends_notifications_to(peer_id, send);
    if let Err(e) = saved {
        tracing::warn!("couldn't persist notification sharing for '{peer_id}': {e}");
        state.emit(SyncEvent::Error(format!("Couldn't save the notification setting: {e}")));
    }
    if !send {
        // Takes back what's on its screen, too.
        let shared = state.shared_notifications.lock().unwrap().remove(peer_id);
        if let (Some(shared), Some(tx)) = (shared, sender_if_showing(state, peer_id)) {
            for key in shared.into_keys() {
                let _ = tx.send(Message::NotificationRemoved { key });
            }
        }
    }
    emit_sharing(state, peer_id);
}

pub(super) fn set_show(state: &SharedState, peer_id: &str, show: bool) {
    let saved = state.trust_store.lock().unwrap().set_shows_notifications_from(peer_id, show);
    if let Err(e) = saved {
        tracing::warn!("couldn't persist showing notifications from '{peer_id}': {e}");
        state.emit(SyncEvent::Error(format!("Couldn't save the notification setting: {e}")));
    }
    send_preference(state, peer_id);
    emit_sharing(state, peer_id);
}

fn send_preference(state: &SharedState, peer_id: &str) {
    if !speaks_notifications(state, peer_id) {
        return;
    }
    let show = state.trust_store.lock().unwrap().shows_notifications_from(peer_id);
    if let Some(tx) = state.peer_senders.lock().unwrap().get(peer_id) {
        let _ = tx.send(Message::NotificationPreference { show });
    }
}

/// Once a peer's connection is up. What it answered on an earlier
/// connection no longer counts: it says so again on this one.
pub(super) fn on_connected(state: &SharedState, peer_id: &str) {
    state.peers_showing_notifications.lock().unwrap().remove(peer_id);
    send_preference(state, peer_id);
    emit_sharing(state, peer_id);
}

/// A forgotten peer, or with `None` every one of them.
pub(super) fn forget(state: &SharedState, peer_id: Option<&str>) {
    // `shared_notifications` first, the order `gone` takes them in.
    let mut shared = state.shared_notifications.lock().unwrap();
    let mut showing = state.peers_showing_notifications.lock().unwrap();
    match peer_id {
        Some(id) => {
            showing.remove(id);
            shared.remove(id);
        }
        None => {
            showing.clear();
            shared.clear();
        }
    }
}

pub(super) fn on_preference(state: &SharedState, peer_id: &str, show: bool) {
    state.peers_showing_notifications.lock().unwrap().insert(peer_id.to_string(), show);
    {
        let mut all = state.shared_notifications.lock().unwrap();
        if !show {
            // It clears its own screen of them.
            all.remove(peer_id);
        } else if let (Some(shared), Some(tx)) = (all.get_mut(peer_id), sender_if_showing(state, peer_id)) {
            shared.retain(|key, what| match what {
                Shared::Showing(_) => true,
                Shared::GoneUntold => tx.send(Message::NotificationRemoved { key: key.clone() }).is_err(),
            });
        }
    }
    emit_sharing(state, peer_id);
}

pub(super) fn on_posted(state: &SharedState, peer: &DeviceInfo, info: NotificationInfo) {
    if state.paused.load(Ordering::Relaxed) || !state.trust_store.lock().unwrap().shows_notifications_from(&peer.id) {
        return;
    }
    if let Some(notification) = bounded(info) {
        state.emit(SyncEvent::NotificationReceived { peer_id: peer.id.clone(), peer_name: peer.name.clone(), notification });
    }
}

/// A peer's user dismissed one of this device's notifications over there.
/// Only one that peer was actually sent: it can't clear anything else.
pub(super) fn on_dismiss(state: &SharedState, peer_id: &str, key: String) {
    let was_showing = {
        let mut all = state.shared_notifications.lock().unwrap();
        matches!(all.get_mut(peer_id).and_then(|shared| shared.remove(&key)), Some(Shared::Showing(_)))
    };
    if was_showing {
        state.emit(SyncEvent::NotificationDismissed { peer_id: peer_id.to_string(), key });
    }
}

fn emit_sharing(state: &SharedState, peer_id: &str) {
    let (peer_name, send, show) = {
        let trust = state.trust_store.lock().unwrap();
        let Some(device) = trust.get(peer_id) else { return };
        (device.name.clone(), trust.sends_notifications_to(peer_id), trust.shows_notifications_from(peer_id))
    };
    let peer_shows = state.peers_showing_notifications.lock().unwrap().get(peer_id).copied();
    state.emit(SyncEvent::NotificationSharingChanged { peer_id: peer_id.to_string(), peer_name, send, show, peer_shows });
}

/// Every paired device's settings at startup, so a shell can list the ones
/// that aren't connected as well.
pub(super) fn emit_all_sharing(state: &SharedState) {
    let ids: Vec<String> = state.trust_store.lock().unwrap().list().map(|d| d.id.clone()).collect();
    for id in ids {
        emit_sharing(state, &id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(text: &str) -> NotificationInfo {
        NotificationInfo { key: "k".into(), app_id: "app".into(), app_name: "App".into(), title: Some("  ".into()), text: Some(text.into()), silent: false }
    }

    #[test]
    fn long_text_is_cut_between_characters_and_blank_fields_are_dropped() {
        let cut = bounded(info(&"é".repeat(5000))).unwrap();
        assert_eq!(cut.text.unwrap().chars().count(), MAX_TEXT_CHARS + 1);
        assert_eq!(cut.title, None);
        assert_eq!(bounded(info("short")).unwrap().text.as_deref(), Some("short"));
    }

    #[test]
    fn a_missing_or_oversized_key_is_refused() {
        assert!(bounded(NotificationInfo { key: String::new(), ..info("x") }).is_none());
        assert!(bounded(NotificationInfo { key: "k".repeat(MAX_KEY_BYTES + 1), ..info("x") }).is_none());
    }
}
