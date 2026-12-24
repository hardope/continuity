//! Integration test for notification sharing: nothing is sent until the
//! sender shares with that device *and* the receiver shows them; an
//! identical repost isn't sent twice; removals and dismissals travel; a
//! device can't dismiss what it was never sent; and turning either side off
//! stops it at once.
//!
//! Needs real loopback multicast (mDNS) to connect the two peers.

use continuity_crypto::{Identity, TrustStore, TrustedDevice};
use continuity_daemon::{
    ClipboardBackend, EngineCommand, EngineConfig, EngineHandle, NoopMediaController, NoopRemoteControlHost, NoopScreenLockController, SyncEvent,
};
use continuity_proto::NotificationInfo;
use std::sync::Arc;
use std::time::Duration;

fn now_nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
}

struct NoClipboard;
impl ClipboardBackend for NoClipboard {
    fn get_text(&self) -> Option<String> {
        None
    }
    fn set_text(&self, _text: &str) {}
}

async fn make_engine(name: &str, identity: Identity, peer_id: &str, dir: &std::path::Path) -> EngineHandle {
    let mut trust_store = TrustStore::load(dir.join(format!("{name}.json"))).unwrap();
    trust_store.trust(TrustedDevice { id: peer_id.into(), name: "peer".into(), paired_at_unix: 0 }).unwrap();
    continuity_daemon::start(EngineConfig {
        identity,
        device_name: name.into(),
        trust_store,
        clipboard: Arc::new(NoClipboard),
        media: Arc::new(NoopMediaController),
        remote_control: Arc::new(NoopRemoteControlHost),
        screen_lock: Arc::new(NoopScreenLockController),
        received_files_dir: dir.to_path_buf(),
    })
    .await
    .unwrap()
}

async fn wait_for(engine: &mut EngineHandle, what: &str, mut pred: impl FnMut(&SyncEvent) -> bool) -> SyncEvent {
    let found = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let event = engine.events.recv().await.expect("engine event channel closed");
            if pred(&event) {
                return event;
            }
        }
    });
    found.await.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

fn note(key: &str, text: &str) -> NotificationInfo {
    NotificationInfo { key: key.into(), app_id: "com.chat".into(), app_name: "Chat".into(), title: Some("Ada".into()), text: Some(text.into()), silent: false }
}

/// The next notification to reach `engine` — so sending a marker after
/// something that must not arrive proves it didn't: messages keep their
/// order on the one connection.
async fn next_text(engine: &mut EngineHandle) -> String {
    match wait_for(engine, "a notification", |e| matches!(e, SyncEvent::NotificationReceived { .. })).await {
        SyncEvent::NotificationReceived { notification, .. } => notification.text.unwrap(),
        _ => unreachable!(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn notifications_are_shared_only_when_both_devices_say_so() {
    let dir = std::env::temp_dir().join(format!("continuity-test-notifications-{}", now_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let (phone_identity, pc_identity) = (Identity::generate(), Identity::generate());
    let (phone_id, pc_id) = (phone_identity.device_id(), pc_identity.device_id());
    let mut phone = make_engine("phone", phone_identity, &pc_id, &dir).await;
    let mut pc = make_engine("pc", pc_identity, &phone_id, &dir).await;
    let share = |engine: &EngineHandle, key: &str, text: &str| engine.send_command(EngineCommand::ShareNotification { notification: note(key, text) });
    let peer_shows = |shows: bool| move |e: &SyncEvent| matches!(e, SyncEvent::NotificationSharingChanged { peer_shows: Some(s), .. } if *s == shows);

    // The PC says no by default, and the phone hears it.
    wait_for(&mut phone, "the PC's answer", peer_shows(false)).await;
    phone.send_command(EngineCommand::SetSendNotifications { peer_crypto_id: pc_id.clone(), send: true });
    share(&phone, "early", "before the PC shows them");

    pc.send_command(EngineCommand::SetShowNotifications { peer_crypto_id: phone_id.clone(), show: true });
    wait_for(&mut phone, "the PC's new answer", peer_shows(true)).await;
    phone.send_command(EngineCommand::SetSendNotifications { peer_crypto_id: pc_id.clone(), send: false });
    share(&phone, "unsent", "while the phone doesn't share");
    phone.send_command(EngineCommand::SetSendNotifications { peer_crypto_id: pc_id.clone(), send: true });

    share(&phone, "a", "first");
    share(&phone, "a", "first");
    share(&phone, "a", "changed");
    assert_eq!(next_text(&mut pc).await, "first", "nothing before both agreed");
    assert_eq!(next_text(&mut pc).await, "changed", "an identical repost isn't sent again");

    // Gone from the phone: gone from the PC.
    phone.send_command(EngineCommand::NotificationGone { key: "a".into() });
    wait_for(&mut pc, "the removal", |e| matches!(e, SyncEvent::NotificationRemoved { key, .. } if key == "a")).await;

    // The PC can dismiss what it was sent, and nothing else.
    share(&phone, "b", "second");
    assert_eq!(next_text(&mut pc).await, "second");
    for key in ["never-sent", "b"] {
        pc.send_command(EngineCommand::DismissNotification { peer_crypto_id: phone_id.clone(), key: key.into() });
    }
    match wait_for(&mut phone, "a dismissal", |e| matches!(e, SyncEvent::NotificationDismissed { .. })).await {
        SyncEvent::NotificationDismissed { key, .. } => assert_eq!(key, "b"),
        _ => unreachable!(),
    }

    // Turning sharing off on the phone takes back what's showing.
    share(&phone, "c", "third");
    assert_eq!(next_text(&mut pc).await, "third");
    phone.send_command(EngineCommand::SetSendNotifications { peer_crypto_id: pc_id.clone(), send: false });
    wait_for(&mut pc, "the takeback", |e| matches!(e, SyncEvent::NotificationRemoved { key, .. } if key == "c")).await;

    // And off on the PC stops the phone sending.
    phone.send_command(EngineCommand::SetSendNotifications { peer_crypto_id: pc_id.clone(), send: true });
    pc.send_command(EngineCommand::SetShowNotifications { peer_crypto_id: phone_id.clone(), show: false });
    wait_for(&mut phone, "the PC's no", peer_shows(false)).await;
    share(&phone, "d", "refused");
    pc.send_command(EngineCommand::SetShowNotifications { peer_crypto_id: phone_id.clone(), show: true });
    wait_for(&mut phone, "the PC's yes", peer_shows(true)).await;
    share(&phone, "e", "last");
    assert_eq!(next_text(&mut pc).await, "last");

    phone.shutdown();
    pc.shutdown();
}
