//! Other devices' notifications, shown as this computer's own (see
//! Notification sharing in docs/protocol.md). The engine has already checked
//! that this device's are shown here, and `ControlState::admit_notification`
//! that its app isn't muted.
//!
//! Each platform's backend posts under an id of ours, so a changed
//! notification replaces the old one and one that's gone from its device can
//! be taken away here, and reports the user dismissing one. All of it runs on
//! a thread of the backend's own: nothing here waits.
//!
//! What's in a notification is never logged.

use continuity_daemon::EngineCommand;
use continuity_proto::NotificationInfo;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tokio::sync::mpsc::UnboundedSender;

#[cfg(target_os = "linux")]
#[path = "phone_notifications/linux.rs"]
mod backend;
#[cfg(target_os = "macos")]
#[path = "phone_notifications/mac.rs"]
mod backend;
#[cfg(target_os = "windows")]
#[path = "phone_notifications/windows.rs"]
mod backend;

/// One notification, ready for a backend to show.
pub struct Post {
    /// Stable for one device's one notification; short enough for a Windows
    /// toast tag.
    pub id: String,
    /// "WhatsApp · Pixel 8"
    pub source: String,
    pub title: Option<String>,
    pub text: String,
    pub silent: bool,
    /// Called if the user dismisses it here.
    pub on_dismiss: Box<dyn FnOnce() + Send>,
}

/// Mirrored notifications that may still be up, by device: key to id.
#[derive(Default)]
pub struct PhoneNotifications {
    shown: Mutex<HashMap<String, HashSet<String>>>,
}

fn id_for(peer_id: &str, key: &str) -> String {
    continuity_crypto::content_hash(format!("{peer_id}\0{key}").as_bytes())[..32].to_string()
}

/// A notification whose device shares only which app it's from has no title
/// or text.
fn lines(title: Option<String>, text: Option<String>) -> (Option<String>, String) {
    match (title, text) {
        (title, Some(text)) => (title, text),
        (Some(title), None) => (None, title),
        (None, None) => (None, "New notification".to_string()),
    }
}

impl PhoneNotifications {
    pub fn show(&self, peer_id: &str, peer_name: &str, info: NotificationInfo, commands: UnboundedSender<EngineCommand>) {
        let id = id_for(peer_id, &info.key);
        self.shown.lock().unwrap().entry(peer_id.to_string()).or_default().insert(info.key.clone());
        let (title, text) = lines(info.title, info.text);
        let (peer_crypto_id, key) = (peer_id.to_string(), info.key);
        backend::post(Post {
            id,
            source: format!("{} · {peer_name}", info.app_name),
            title,
            text,
            silent: info.silent,
            on_dismiss: Box::new(move || {
                let _ = commands.send(EngineCommand::DismissNotification { peer_crypto_id, key });
            }),
        });
    }

    pub fn remove(&self, peer_id: &str, key: &str) {
        let was_shown = self.shown.lock().unwrap().get_mut(peer_id).is_some_and(|keys| keys.remove(key));
        if was_shown {
            backend::withdraw(id_for(peer_id, key));
        }
    }

    /// Everything from one device: it's been forgotten, or its notifications
    /// turned off here.
    pub fn remove_all_from(&self, peer_id: &str) {
        for key in self.shown.lock().unwrap().remove(peer_id).unwrap_or_default() {
            backend::withdraw(id_for(peer_id, &key));
        }
    }

    pub fn remove_all(&self) {
        let peers: Vec<String> = self.shown.lock().unwrap().keys().cloned().collect();
        for peer in peers {
            self.remove_all_from(&peer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_stable_short_and_per_device() {
        assert_eq!(id_for("a", "k"), id_for("a", "k"));
        assert_ne!(id_for("a", "k"), id_for("b", "k"));
        assert_eq!(id_for("a", "k").len(), 32);
    }

    #[test]
    fn a_notification_always_has_something_to_say() {
        assert_eq!(lines(Some("Ada".into()), Some("hi".into())), (Some("Ada".into()), "hi".into()));
        assert_eq!(lines(Some("Ada".into()), None), (None, "Ada".into()));
        assert_eq!(lines(None, None), (None, "New notification".into()));
    }
}
