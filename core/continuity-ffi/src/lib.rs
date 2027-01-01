//! UniFFI bindings surface for the Android/iOS shells (Phase 2/3). Mirrors
//! `continuityd`'s role for desktop: a thin shell over
//! `continuity-daemon`'s engine, but talking to Kotlin/Swift instead of a
//! native GUI toolkit.
//!
//! Three callback interfaces do the cross-language talking: `InputReceiver`
//! (a computer's keyboard and mouse, see `input.rs`), `EventListener`
//! (Rust -> host language, for `SyncEvent`s) and `ClipboardProvider` (host
//! language -> Rust, since Android/iOS clipboard access has to happen in
//! Kotlin/Swift — there's no background-thread OS clipboard API to call
//! into from Rust the way desktop's `arboard` works).

use continuity_crypto::{Identity, TrustStore};
use continuity_daemon::{ClipboardBackend, EngineCommand, EngineConfig};
use continuity_proto::{
    DeviceInfo as CoreDeviceInfo, MediaCommand as CoreMediaCommand, Platform as CorePlatform,
    ScreenLockAction as CoreScreenLockAction, ScreenLockOutcome as CoreScreenLockOutcome,
};
use std::path::PathBuf;
use std::sync::Arc;

mod input;
pub use input::{FfiScreenSize, InputReceiver};

uniffi::setup_scaffolding!();

/// Routes the Rust side's `tracing` output to `logcat` on Android. Without
/// this, every `tracing::debug!`/`warn!` call in `continuity-daemon` and
/// friends goes to stdout — which doesn't exist for an Android app, so it's
/// silently discarded and there's no way to see what the engine is doing.
/// No-op on iOS (Console.app / os_log integration is a reasonable follow-up
/// but not needed yet — `print!`-based debugging has been enough there).
/// Safe to call more than once; only the first call takes effect.
#[uniffi::export]
pub fn init_android_logging() {
    #[cfg(target_os = "android")]
    {
        use std::sync::Once;
        use tracing_subscriber::prelude::*;
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            tracing_subscriber::registry()
                .with(paranoid_android::layer("continuity_ffi"))
                .init();
        });
    }
}

#[derive(uniffi::Error, Debug, thiserror::Error)]
pub enum FfiError {
    #[error("{0}")]
    Internal(String),
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct FfiDeviceInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    /// What the peer announced — gate any feature newer than v1 on this
    /// (see `continuity_proto::PROTOCOL_VERSION`), e.g. only offer
    /// lock/unlock to a peer reporting 2 or higher.
    pub protocol_version: u32,
}

impl From<CoreDeviceInfo> for FfiDeviceInfo {
    fn from(d: CoreDeviceInfo) -> Self {
        let platform = match d.platform {
            CorePlatform::MacOs => "mac_os",
            CorePlatform::Windows => "windows",
            CorePlatform::Linux => "linux",
            CorePlatform::Android => "android",
            CorePlatform::Ios => "ios",
        };
        Self {
            id: d.id,
            name: d.name,
            platform: platform.to_string(),
            protocol_version: d.protocol_version,
        }
    }
}

/// Mirrors `continuity_proto::MediaCommand` — see
/// `ContinuityEngine::send_media_command` for where the host language uses
/// this.
#[derive(uniffi::Enum, Debug, Clone, Copy)]
pub enum FfiMediaCommand {
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    /// Absolute jump, not relative — sent once when the user releases a
    /// scrub/seek gesture, not on every drag movement.
    Seek { position_ms: u64 },
}

impl From<FfiMediaCommand> for CoreMediaCommand {
    fn from(c: FfiMediaCommand) -> Self {
        match c {
            FfiMediaCommand::PlayPause => CoreMediaCommand::PlayPause,
            FfiMediaCommand::Next => CoreMediaCommand::Next,
            FfiMediaCommand::Previous => CoreMediaCommand::Previous,
            FfiMediaCommand::VolumeUp => CoreMediaCommand::VolumeUp,
            FfiMediaCommand::VolumeDown => CoreMediaCommand::VolumeDown,
            FfiMediaCommand::Seek { position_ms } => CoreMediaCommand::Seek { position_ms },
        }
    }
}

/// Mirrors `continuity_proto::NowPlayingInfo`. `artwork` is an empty list
/// rather than the host language's null/empty-string convention for "no
/// artwork" — decode it as an image (e.g. `BitmapFactory.decodeByteArray`
/// on Android) only when non-empty.
#[derive(uniffi::Record, Debug, Clone)]
pub struct FfiNowPlayingInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub artwork: Vec<u8>,
    pub is_playing: bool,
    /// Elapsed position, milliseconds into the current track. Already
    /// corrected for the "stale snapshot" gap in the underlying platform
    /// APIs (see `media_mac.rs`/`media_windows.rs`) — safe to treat as the
    /// real live position at the moment this event was received, not a
    /// value that needs its own platform-specific interpolation on the
    /// host side. It *will* still lag reality between updates (the
    /// now-playing watcher polls every 1.5s) — animate it forward
    /// client-side using the host's own clock for a smooth progress bar
    /// between real updates, the same anchor-timestamp approach already
    /// used for `SyncEvent::PeerActivity`'s "active Ns ago".
    pub position_ms: u64,
    /// Total track length, milliseconds — 0 if unknown (live stream, or
    /// nothing playing).
    pub duration_ms: u64,
    /// Current output/session volume, 0.0–1.0. `null` when the sending
    /// platform doesn't report a readable level (distinct from 0.0, which
    /// is "definitely muted") — a host UI should hide/disable a volume
    /// slider rather than show it pinned at zero in that case.
    pub volume_percent: Option<f32>,
}

impl From<continuity_proto::NowPlayingInfo> for FfiNowPlayingInfo {
    fn from(i: continuity_proto::NowPlayingInfo) -> Self {
        Self {
            title: i.title,
            artist: i.artist,
            album: i.album,
            artwork: i.artwork,
            is_playing: i.is_playing,
            position_ms: i.position_ms,
            duration_ms: i.duration_ms,
            volume_percent: i.volume_percent,
        }
    }
}

/// Mirrors `continuity_proto::ScreenLockAction`.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiScreenLockAction {
    Lock,
    Unlock,
}

impl From<FfiScreenLockAction> for CoreScreenLockAction {
    fn from(a: FfiScreenLockAction) -> Self {
        match a {
            FfiScreenLockAction::Lock => CoreScreenLockAction::Lock,
            FfiScreenLockAction::Unlock => CoreScreenLockAction::Unlock,
        }
    }
}

impl From<CoreScreenLockAction> for FfiScreenLockAction {
    fn from(a: CoreScreenLockAction) -> Self {
        match a {
            CoreScreenLockAction::Lock => FfiScreenLockAction::Lock,
            CoreScreenLockAction::Unlock => FfiScreenLockAction::Unlock,
        }
    }
}

/// Mirrors `continuity_proto::ScreenLockOutcome`.
#[derive(uniffi::Enum, Debug, Clone, PartialEq, Eq)]
pub enum FfiScreenLockOutcome {
    Done,
    /// The peer's user hasn't allowed this device to unlock it — tell the
    /// user where to turn that on (the peer's own tray menu).
    NotAllowed,
    Unsupported,
    Failed { reason: String },
}

impl From<CoreScreenLockOutcome> for FfiScreenLockOutcome {
    fn from(o: CoreScreenLockOutcome) -> Self {
        match o {
            CoreScreenLockOutcome::Done => FfiScreenLockOutcome::Done,
            CoreScreenLockOutcome::NotAllowed => FfiScreenLockOutcome::NotAllowed,
            CoreScreenLockOutcome::Unsupported => FfiScreenLockOutcome::Unsupported,
            CoreScreenLockOutcome::Failed { reason } => FfiScreenLockOutcome::Failed { reason },
        }
    }
}

/// Mirrors `continuity_proto::NotificationInfo`.
#[derive(uniffi::Record, Debug, Clone)]
pub struct FfiNotificationInfo {
    /// Identifies the notification on the device it's from
    /// (`StatusBarNotification.key` on Android).
    pub key: String,
    pub app_id: String,
    pub app_name: String,
    pub title: Option<String>,
    pub text: Option<String>,
    pub silent: bool,
}

impl From<continuity_proto::NotificationInfo> for FfiNotificationInfo {
    fn from(n: continuity_proto::NotificationInfo) -> Self {
        Self { key: n.key, app_id: n.app_id, app_name: n.app_name, title: n.title, text: n.text, silent: n.silent }
    }
}

impl From<FfiNotificationInfo> for continuity_proto::NotificationInfo {
    fn from(n: FfiNotificationInfo) -> Self {
        Self { key: n.key, app_id: n.app_id, app_name: n.app_name, title: n.title, text: n.text, silent: n.silent }
    }
}

#[derive(uniffi::Enum, Debug, Clone)]
pub enum FfiSyncEvent {
    Listening { port: u16 },
    PairingRequested { peer: FfiDeviceInfo, code: String },
    Paired { peer: FfiDeviceInfo },
    PairingDeclined { peer_name: String },
    Connected { peer: FfiDeviceInfo },
    Disconnected { peer_id: String, peer_name: String },
    ClipboardReceived { from_name: String },
    ClipboardBroadcast { peer_count: u32 },
    FileReceiving { transfer_id: String, from_name: String, file_name: String, size_bytes: u64 },
    FileSending { transfer_id: String, to_name: String, file_name: String, size_bytes: u64 },
    FileTransferProgress { transfer_id: String, bytes_transferred: u64, total_bytes: u64, direction: FfiFileTransferDirection },
    FileReceived { transfer_id: String, file_name: String, path: String },
    FileSent { transfer_id: String, file_name: String, to_name: String },
    FileTransferFailed { transfer_id: String, reason: String },
    /// The transfer lost its connection and is waiting to resume — not an
    /// end state. The next `FileTransferProgress` for it means it resumed;
    /// if it can't within 10 minutes, `FileTransferFailed` follows.
    FileTransferStalled { transfer_id: String, reason: String },
    Error { message: String },
    WasReset,
    PausedStateChanged { paused: bool },
    ReconnectFailed { peer_id: String },
    NowPlayingChanged { peer_id: String, peer_name: String, info: FfiNowPlayingInfo },
    PeerDiscovered { device: FfiDeviceInfo },
    PeerActivity { peer_id: String, seconds_since_activity: u64 },
    WasRevoked { peer_id: String, peer_name: String },
    RevokedByPeer { peer_id: String, peer_name: String },
    RemoteControlRequested { peer_id: String, peer_name: String },
    RemoteControlDeclined { peer_id: String, peer_name: String },
    /// `screen` is false for a keyboard-and-mouse sharing session, which a
    /// phone never has (it always asks for the screen).
    RemoteControlSessionStarted { peer_id: String, peer_name: String, session_id: String, role: FfiRemoteControlRole, screen: bool },
    /// Keyboard-and-mouse sharing only (see `screen` above): never on a phone.
    PointerReachedEdge { peer_id: String, edge: String, position: f64 },
    RemoteControlSessionEnded { peer_id: String, peer_name: String, session_id: String, reason: Option<String> },
    ScreenFrameReceived { peer_id: String, frame: Vec<u8> },
    ScreenLockResult { peer_id: String, peer_name: String, action: FfiScreenLockAction, outcome: FfiScreenLockOutcome },
    ScreenLockRequested { peer_id: String, peer_name: String, action: FfiScreenLockAction, outcome: FfiScreenLockOutcome },
    UnlockPermissionChanged { peer_id: String, peer_name: String, allowed: bool },
    /// A notification from a peer whose notifications are shown here — not
    /// on a phone, which never turns that on.
    NotificationReceived { peer_id: String, peer_name: String, notification: FfiNotificationInfo },
    NotificationRemoved { peer_id: String, key: String },
    /// A peer's user dismissed one of this device's notifications there:
    /// dismiss it here as well.
    NotificationDismissed { peer_id: String, key: String },
    /// Notification sharing with one paired peer — for every one of them at
    /// startup, connected or not, and on every change. `send`: this
    /// device's go to it. `peer_shows`: whether it shows them, null until
    /// it has said.
    NotificationSharingChanged { peer_id: String, peer_name: String, send: bool, show: bool, peer_shows: Option<bool> },
    /// Whether a paired computer may use this phone with its keyboard and
    /// mouse without asking. For every paired device at startup, on every
    /// `Connected`, and whenever it changes.
    RemoteControlAllowedChanged { peer_id: String, peer_name: String, allowed: bool },
    /// Only for a device that shares its keyboard and mouse: ignore it.
    InputSharingReady { peer_id: String },
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiRemoteControlRole {
    Controlling,
    Controlled,
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiFileTransferDirection {
    Sending,
    Receiving,
}

impl From<continuity_daemon::FileTransferDirection> for FfiFileTransferDirection {
    fn from(direction: continuity_daemon::FileTransferDirection) -> Self {
        match direction {
            continuity_daemon::FileTransferDirection::Sending => FfiFileTransferDirection::Sending,
            continuity_daemon::FileTransferDirection::Receiving => FfiFileTransferDirection::Receiving,
        }
    }
}

impl From<continuity_daemon::RemoteControlRole> for FfiRemoteControlRole {
    fn from(role: continuity_daemon::RemoteControlRole) -> Self {
        match role {
            continuity_daemon::RemoteControlRole::Controlling => FfiRemoteControlRole::Controlling,
            continuity_daemon::RemoteControlRole::Controlled => FfiRemoteControlRole::Controlled,
        }
    }
}

impl From<continuity_proto::MouseButton> for FfiMouseButton {
    fn from(b: continuity_proto::MouseButton) -> Self {
        match b {
            continuity_proto::MouseButton::Left => FfiMouseButton::Left,
            continuity_proto::MouseButton::Right => FfiMouseButton::Right,
            continuity_proto::MouseButton::Middle => FfiMouseButton::Middle,
        }
    }
}

/// Mirrors `continuity_proto::InputEventKind` — see its own doc comment
/// for why key codes are the platform's own native codes, not a shared
/// cross-platform enum.
#[derive(uniffi::Enum, Debug, Clone, Copy)]
pub enum FfiInputEventKind {
    KeyDown { code: u32 },
    KeyUp { code: u32 },
    MouseMove { x: f64, y: f64 },
    MouseButton { button: FfiMouseButton, down: bool },
    MouseScroll { delta_x: f64, delta_y: f64 },
}

impl From<FfiInputEventKind> for continuity_proto::InputEventKind {
    fn from(e: FfiInputEventKind) -> Self {
        use continuity_proto::InputEventKind as I;
        match e {
            FfiInputEventKind::KeyDown { code } => I::KeyDown { code },
            FfiInputEventKind::KeyUp { code } => I::KeyUp { code },
            FfiInputEventKind::MouseMove { x, y } => I::MouseMove { x, y },
            FfiInputEventKind::MouseButton { button, down } => I::MouseButton { button: button.into(), down },
            FfiInputEventKind::MouseScroll { delta_x, delta_y } => I::MouseScroll { delta_x, delta_y },
        }
    }
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiMouseButton {
    Left,
    Right,
    Middle,
}

impl From<FfiMouseButton> for continuity_proto::MouseButton {
    fn from(b: FfiMouseButton) -> Self {
        match b {
            FfiMouseButton::Left => continuity_proto::MouseButton::Left,
            FfiMouseButton::Right => continuity_proto::MouseButton::Right,
            FfiMouseButton::Middle => continuity_proto::MouseButton::Middle,
        }
    }
}

impl FfiSyncEvent {
    /// `None` for an event only a computer has a use for.
    fn from_engine(event: continuity_daemon::SyncEvent) -> Option<Self> {
        use continuity_daemon::SyncEvent as E;
        Some(match event {
            E::Listening { port } => FfiSyncEvent::Listening { port },
            E::PairingRequested { peer, code } => FfiSyncEvent::PairingRequested { peer: peer.into(), code },
            E::Paired { peer } => FfiSyncEvent::Paired { peer: peer.into() },
            E::PairingDeclined { peer_name } => FfiSyncEvent::PairingDeclined { peer_name },
            E::Connected { peer } => FfiSyncEvent::Connected { peer: peer.into() },
            E::Disconnected { peer_id, peer_name } => FfiSyncEvent::Disconnected { peer_id, peer_name },
            E::ClipboardReceived { from_name } => FfiSyncEvent::ClipboardReceived { from_name },
            E::ClipboardBroadcast { peer_count } => FfiSyncEvent::ClipboardBroadcast { peer_count: peer_count as u32 },
            E::FileReceiving { transfer_id, from_name, file_name, size_bytes } => {
                FfiSyncEvent::FileReceiving { transfer_id, from_name, file_name, size_bytes }
            }
            E::FileSending { transfer_id, to_name, file_name, size_bytes } => {
                FfiSyncEvent::FileSending { transfer_id, to_name, file_name, size_bytes }
            }
            E::FileTransferProgress { transfer_id, bytes_transferred, total_bytes, direction } => {
                FfiSyncEvent::FileTransferProgress { transfer_id, bytes_transferred, total_bytes, direction: direction.into() }
            }
            E::FileReceived { transfer_id, file_name, path } => {
                FfiSyncEvent::FileReceived { transfer_id, file_name, path }
            }
            E::FileSent { transfer_id, file_name, to_name } => {
                FfiSyncEvent::FileSent { transfer_id, file_name, to_name }
            }
            E::FileTransferFailed { transfer_id, reason } => {
                FfiSyncEvent::FileTransferFailed { transfer_id, reason }
            }
            E::FileTransferStalled { transfer_id, reason } => FfiSyncEvent::FileTransferStalled { transfer_id, reason },
            E::Error(message) => FfiSyncEvent::Error { message },
            E::WasReset => FfiSyncEvent::WasReset,
            E::PausedStateChanged { paused } => FfiSyncEvent::PausedStateChanged { paused },
            E::ReconnectFailed { peer_id } => FfiSyncEvent::ReconnectFailed { peer_id },
            E::NowPlayingChanged { peer_id, peer_name, info } => {
                FfiSyncEvent::NowPlayingChanged { peer_id, peer_name, info: info.into() }
            }
            E::PeerDiscovered { device } => FfiSyncEvent::PeerDiscovered { device: device.into() },
            E::PeerActivity { peer_id, seconds_since_activity } => {
                FfiSyncEvent::PeerActivity { peer_id, seconds_since_activity }
            }
            E::WasRevoked { peer_id, peer_name } => FfiSyncEvent::WasRevoked { peer_id, peer_name },
            E::RevokedByPeer { peer_id, peer_name } => FfiSyncEvent::RevokedByPeer { peer_id, peer_name },
            E::RemoteControlRequested { peer_id, peer_name, .. } => FfiSyncEvent::RemoteControlRequested { peer_id, peer_name },
            E::RemoteControlDeclined { peer_id, peer_name, .. } => FfiSyncEvent::RemoteControlDeclined { peer_id, peer_name },
            E::RemoteControlSessionStarted { peer_id, peer_name, session_id, role, screen, .. } => {
                FfiSyncEvent::RemoteControlSessionStarted { peer_id, peer_name, session_id, role: role.into(), screen }
            }
            E::PointerReachedEdge { peer_id, edge, position } => {
                let edge = match edge {
                    continuity_proto::ScreenEdge::Left => "left",
                    continuity_proto::ScreenEdge::Right => "right",
                    continuity_proto::ScreenEdge::Top => "top",
                    continuity_proto::ScreenEdge::Bottom => "bottom",
                };
                FfiSyncEvent::PointerReachedEdge { peer_id, edge: edge.to_string(), position }
            }
            E::RemoteControlSessionEnded { peer_id, peer_name, session_id, reason, .. } => {
                FfiSyncEvent::RemoteControlSessionEnded { peer_id, peer_name, session_id, reason }
            }
            E::ScreenFrameReceived { peer_id, frame, .. } => FfiSyncEvent::ScreenFrameReceived { peer_id, frame },
            E::ScreenLockResult { peer_id, peer_name, action, outcome } => {
                FfiSyncEvent::ScreenLockResult { peer_id, peer_name, action: action.into(), outcome: outcome.into() }
            }
            E::ScreenLockRequested { peer_id, peer_name, action, outcome } => {
                FfiSyncEvent::ScreenLockRequested { peer_id, peer_name, action: action.into(), outcome: outcome.into() }
            }
            E::UnlockPermissionChanged { peer_id, peer_name, allowed } => {
                FfiSyncEvent::UnlockPermissionChanged { peer_id, peer_name, allowed }
            }
            E::NotificationReceived { peer_id, peer_name, notification } => {
                FfiSyncEvent::NotificationReceived { peer_id, peer_name, notification: notification.into() }
            }
            E::NotificationRemoved { peer_id, key } => FfiSyncEvent::NotificationRemoved { peer_id, key },
            E::NotificationDismissed { peer_id, key } => FfiSyncEvent::NotificationDismissed { peer_id, key },
            E::NotificationSharingChanged { peer_id, peer_name, send, show, peer_shows } => {
                FfiSyncEvent::NotificationSharingChanged { peer_id, peer_name, send, show, peer_shows }
            }
            E::RemoteControlAllowedChanged { peer_id, peer_name, allowed } => {
                FfiSyncEvent::RemoteControlAllowedChanged { peer_id, peer_name, allowed }
            }
            E::InputSharingReady { peer_id } => FfiSyncEvent::InputSharingReady { peer_id },
            // Glide's layout is between computers, and a phone's own
            // permission for it is `RemoteControlAllowedChanged`.
            E::GlideAllowedChanged { .. } | E::GlideLayoutReceived { .. } | E::GlideLayoutAnswered { .. } => return None,
        })
    }
}

/// Implemented by the host language to receive engine events (Kotlin
/// class / Swift type conforming to the generated protocol), passed to
/// `ContinuityEngine::start`.
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: FfiSyncEvent);
}

/// Implemented by the host language to bridge the platform clipboard
/// (`ClipboardManager` on Android, `UIPasteboard` on iOS) into the engine.
#[uniffi::export(with_foreign)]
pub trait ClipboardProvider: Send + Sync {
    fn get_text(&self) -> Option<String>;
    fn set_text(&self, text: String);
}

struct ClipboardBridge(Arc<dyn ClipboardProvider>);

impl ClipboardBackend for ClipboardBridge {
    fn get_text(&self) -> Option<String> {
        self.0.get_text()
    }

    fn set_text(&self, text: &str) {
        self.0.set_text(text.to_string());
    }
}

/// A running engine instance, owned by the host language for the lifetime
/// of the app/service. Holds its own tokio runtime — the host platform's
/// own threading model (Android foreground service thread, iOS app
/// process) doesn't need to know tokio exists.
#[derive(uniffi::Object)]
pub struct ContinuityEngine {
    commands: tokio::sync::mpsc::UnboundedSender<EngineCommand>,
    _runtime: tokio::runtime::Runtime,
}

#[uniffi::export]
impl ContinuityEngine {
    /// `identity_der` and `data_dir` are supplied by the host app rather
    /// than derived here, unlike the desktop shells — Android and iOS have
    /// no OS-level keychain reachable from Rust and no ambient "app config
    /// directory" convention the `directories` crate can guess at, so the
    /// host provides both: `identity_der` is PKCS8 bytes the host persists
    /// in Android Keystore-backed storage or the real iOS Keychain (create
    /// one on first run with `generate_identity_der()`), and `data_dir` is
    /// the app's own sandboxed storage directory (`Context.filesDir` /
    /// `FileManager` application support URL). With `input`, computers can
    /// use this phone with their keyboard and mouse; `None` (iOS) declines
    /// them.
    #[uniffi::constructor]
    pub fn start(
        identity_der: Vec<u8>,
        profile: String,
        device_name: String,
        data_dir: String,
        received_files_dir: String,
        clipboard: Arc<dyn ClipboardProvider>,
        listener: Arc<dyn EventListener>,
        input: Option<Arc<dyn InputReceiver>>,
    ) -> Result<Arc<Self>, FfiError> {
        let runtime = tokio::runtime::Runtime::new()
            .map_err(|e| FfiError::Internal(format!("couldn't start tokio runtime: {e}")))?;

        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        runtime.spawn(async move {
            let setup = async {
                let identity = Identity::from_pkcs8_der(&identity_der).map_err(|e| e.to_string())?;
                let trust_store_path =
                    PathBuf::from(&data_dir).join(format!("trusted_devices.{profile}.json"));
                let trust_store = TrustStore::load(trust_store_path).map_err(|e| e.to_string())?;
                let config = EngineConfig {
                    identity,
                    device_name,
                    trust_store,
                    clipboard: Arc::new(ClipboardBridge(clipboard)),
                    // Mobile only sends media commands (see
                    // ContinuityEngine::send_media_command below), it
                    // doesn't need to act on receiving one.
                    media: Arc::new(continuity_daemon::NoopMediaController),
                    // A phone's screen is never shown to anyone: the engine
                    // itself declines a request for it, with either host.
                    remote_control: match input {
                        Some(receiver) => Arc::new(input::InputBridge::new(receiver)),
                        None => Arc::new(continuity_daemon::NoopRemoteControlHost),
                    },
                    // Same reasoning as `remote_control` above: a phone
                    // asks a desktop to lock/unlock, never the other way
                    // around, so an inbound request here is answered
                    // `Unsupported` by the engine itself.
                    screen_lock: Arc::new(continuity_daemon::NoopScreenLockController),
                    received_files_dir: PathBuf::from(received_files_dir),
                };
                continuity_daemon::start(config).await.map_err(|e| e.to_string())
            };

            match setup.await {
                Ok(mut engine) => {
                    tracing::debug!("engine setup complete, forwarding events to host listener");
                    let _ = ready_tx.send(Ok(engine.command_sender()));
                    forward_events(&mut engine.events, listener.as_ref()).await;
                    tracing::warn!("event forwarding loop ended (engine event channel closed)");
                }
                Err(e) => {
                    tracing::warn!("engine setup failed: {e}");
                    let _ = ready_tx.send(Err(e));
                }
            }
        });

        let commands = ready_rx
            .recv()
            .map_err(|_| FfiError::Internal("engine task exited before starting".to_string()))?
            .map_err(FfiError::Internal)?;

        Ok(Arc::new(Self {
            commands,
            _runtime: runtime,
        }))
    }

    pub fn confirm_pairing(&self, peer_id: String, accept: bool) {
        let _ = self.commands.send(EngineCommand::ConfirmPairing {
            peer_crypto_id: peer_id,
            accept,
        });
    }

    pub fn send_file(&self, peer_id: String, path: String) {
        let _ = self.commands.send(EngineCommand::SendFile {
            peer_crypto_id: peer_id,
            path,
        });
    }

    /// Where files received from now on are saved (the `received_files_dir`
    /// passed to `start` until then). A transfer already under way finishes
    /// where it started. The directory is created if missing; if it can't
    /// be used, `FfiSyncEvent::Error` says why and the previous one stays.
    pub fn set_received_files_dir(&self, path: String) {
        let _ = self.commands.send(EngineCommand::SetReceivedFilesDir { path });
    }

    /// Stops a file transfer under way, sending or receiving — the
    /// `transfer_id` from its `FileSending`/`FileReceiving`. The other
    /// device stops too when it can, and both report it with
    /// `FfiSyncEvent::FileTransferFailed`.
    pub fn cancel_transfer(&self, transfer_id: String) {
        let _ = self.commands.send(EngineCommand::CancelTransfer { transfer_id });
    }

    /// Clears every paired device and disconnects all active peers — the
    /// host app should confirm with the user before calling this, there's
    /// no undo.
    pub fn reset(&self) {
        let _ = self.commands.send(EngineCommand::Reset);
    }

    /// Temporarily stop syncing (new connections, dialing, clipboard) in
    /// either direction, without stopping the engine or foreground
    /// service. Call again with `false` to resume.
    pub fn set_paused(&self, paused: bool) {
        let _ = self.commands.send(EngineCommand::SetPaused(paused));
    }

    /// Drops the connection to one specific peer without forgetting it —
    /// unlike `reset`, it stays paired and `reconnect_peer` can bring it
    /// back. Sticks until then; the peer won't silently reconnect on its
    /// own (from either side) in the meantime.
    pub fn disconnect_peer(&self, peer_id: String) {
        let _ = self.commands.send(EngineCommand::DisconnectPeer { peer_crypto_id: peer_id });
    }

    /// Re-dials a peer previously dropped with `disconnect_peer`. Emits
    /// `FfiSyncEvent::ReconnectFailed` (not an error return — this is
    /// fire-and-forget like every other command) if the engine has no
    /// cached address for that peer, e.g. it hasn't been seen on the
    /// network since this engine started.
    pub fn reconnect_peer(&self, peer_id: String) {
        let _ = self.commands.send(EngineCommand::ReconnectPeer { peer_crypto_id: peer_id });
    }

    /// Remote-controls a transport command on `peer_id`'s currently-playing
    /// media. Fire-and-forget — only acted on if the receiving peer is
    /// macOS (the only platform with a real `MediaController` today);
    /// every other platform silently ignores it.
    pub fn send_media_command(&self, peer_id: String, command: FfiMediaCommand) {
        let _ = self.commands.send(EngineCommand::SendMediaCommand {
            peer_crypto_id: peer_id,
            command: command.into(),
        });
    }

    /// Re-queries mDNS right now for a manual "Refresh" action, instead of
    /// waiting for the background querier's own timer — for when a device
    /// that should be nearby isn't showing up yet.
    pub fn refresh_discovery(&self) {
        let _ = self.commands.send(EngineCommand::RefreshDiscovery);
    }

    /// Forgets one specific paired device and closes its connection now —
    /// unlike `reset`, every other paired device is untouched. There's no
    /// undo; the host app should confirm with the user before calling
    /// this, same as `reset`.
    pub fn revoke_device(&self, peer_id: String) {
        let _ = self.commands.send(EngineCommand::RevokeDevice { peer_crypto_id: peer_id });
    }

    /// Asks a connected, trusted peer for permission to control its
    /// keyboard, mouse, and screen. Only meaningful against a desktop
    /// peer — a phone doesn't show its screen and always declines. Emits
    /// `FfiSyncEvent::RemoteControlDeclined` if refused,
    /// `FfiSyncEvent::RemoteControlSessionStarted` once accepted, after
    /// which `FfiSyncEvent::ScreenFrameReceived` starts arriving and
    /// `send_input_event` starts having an effect.
    pub fn request_remote_control(&self, peer_id: String) {
        // A phone always wants the picture; keyboard-and-mouse sharing is a
        // desktop's (it has a mouse to share).
        let _ = self.commands.send(EngineCommand::RequestRemoteControl { peer_crypto_id: peer_id, screen: true });
    }

    /// Answers an inbound `FfiSyncEvent::RemoteControlRequested` from
    /// `peer_id`: a computer that would like to use this phone with its
    /// keyboard and mouse. Yes is remembered; see
    /// `set_remote_control_allowed`.
    pub fn respond_to_remote_control_request(&self, peer_id: String, accept: bool) {
        let _ = self.commands.send(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: peer_id, accept });
    }

    /// Sends one input event to `peer_id`, which must have an active
    /// session with this device in the controlling role — silently
    /// dropped otherwise. Fire-and-forget, like `send_media_command`; a
    /// live input stream has no use for a per-event acknowledgement, and
    /// waiting on one would only add latency to exactly the interaction
    /// "low latency" is supposed to mean.
    pub fn send_input_event(&self, peer_id: String, event: FfiInputEventKind) {
        let _ = self.commands.send(EngineCommand::SendInputEvent { peer_crypto_id: peer_id, event: event.into() });
    }

    /// Ends whichever remote-control session is active with `peer_id`,
    /// regardless of which role this device is playing in it. A no-op if
    /// none is active.
    pub fn end_remote_control_session(&self, peer_id: String) {
        let _ = self.commands.send(EngineCommand::EndRemoteControlSession { peer_crypto_id: peer_id });
    }

    /// Whether `peer_id` may use this phone with its keyboard and mouse
    /// without asking. Turning it off doesn't end a session already going
    /// (`end_remote_control_session` does). Confirmed by
    /// `FfiSyncEvent::RemoteControlAllowedChanged`.
    pub fn set_remote_control_allowed(&self, peer_id: String, allowed: bool) {
        let _ = self.commands.send(EngineCommand::SetRemoteControlAllowed { peer_crypto_id: peer_id, allowed });
    }

    /// This phone would now take a keyboard and mouse when it wouldn't
    /// before, so a computer that has it placed can ask again right away:
    /// tells `peer_id`, or every connected computer when it's `None`.
    pub fn announce_input_sharing_ready(&self, peer_id: Option<String>) {
        let _ = self.commands.send(EngineCommand::AnnounceInputSharingReady { peer_crypto_id: peer_id });
    }

    /// Asks `peer_id` to lock or unlock its screen; the answer arrives as
    /// `FfiSyncEvent::ScreenLockResult`. Only call this for a peer whose
    /// `FfiDeviceInfo.protocol_version` is 2 or higher — an older peer
    /// doesn't know the message and drops the connection on it.
    pub fn request_screen_lock(&self, peer_id: String, action: FfiScreenLockAction) {
        let _ = self.commands.send(EngineCommand::RequestScreenLock { peer_crypto_id: peer_id, action: action.into() });
    }

    /// Turns remote unlock of *this* device on/off for one peer. Exposed
    /// for symmetry like `respond_to_remote_control_request` — a phone
    /// wires in `NoopScreenLockController`, so there's nothing to unlock
    /// here today.
    pub fn set_unlock_allowed(&self, peer_id: String, allowed: bool) {
        let _ = self.commands.send(EngineCommand::SetUnlockAllowed { peer_crypto_id: peer_id, allowed });
    }

    /// Shares one of this device's notifications with every connected peer
    /// that's allowed to have them (`set_send_notifications`) and shows
    /// them. Leave out beforehand whatever the user doesn't share. Called
    /// again with the same `key` when it changes; an identical one isn't
    /// sent twice.
    pub fn share_notification(&self, notification: FfiNotificationInfo) {
        let _ = self.commands.send(EngineCommand::ShareNotification { notification: notification.into() });
    }

    /// That notification is gone from this device. Fine to call for every
    /// one that goes: keys never shared are ignored.
    pub fn notification_gone(&self, key: String) {
        let _ = self.commands.send(EngineCommand::NotificationGone { key });
    }

    /// Whether this device's notifications are sent to `peer_id`. Confirmed
    /// by `FfiSyncEvent::NotificationSharingChanged`.
    pub fn set_send_notifications(&self, peer_id: String, send: bool) {
        let _ = self.commands.send(EngineCommand::SetSendNotifications { peer_crypto_id: peer_id, send });
    }

    /// Puts `text` on one peer's clipboard — for sharing a link or a
    /// snippet of text to a specific device from the system share sheet.
    /// Works with any peer, including older ones (it's an ordinary
    /// clipboard update on the wire).
    pub fn send_text(&self, peer_id: String, text: String) {
        let _ = self.commands.send(EngineCommand::SendText { peer_crypto_id: peer_id, text });
    }
}

/// Hands every engine event to the host, one at a time (`on_event` is a
/// synchronous call into Kotlin/Swift). Screen frames are the exception:
/// of the frames queued at any moment only the newest is handed over, since
/// the host can't show the older ones any more. **Real bug fixed here**: a
/// frame arrives up to thirty times a second and each was handed over in
/// turn, so a host that decoded them more slowly than that fell further
/// behind with every frame, the picture lagging more and more, with the
/// queue — and the memory for it — growing without bound.
async fn forward_events(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<continuity_daemon::SyncEvent>,
    listener: &dyn EventListener,
) {
    use continuity_daemon::SyncEvent;
    while let Some(event) = events.recv().await {
        let mut pending_frame = None;
        let hand_over = |event: SyncEvent| {
            if let Some(event) = FfiSyncEvent::from_engine(event) {
                listener.on_event(event);
            }
        };
        let deliver = |event: SyncEvent, pending_frame: &mut Option<SyncEvent>| {
            if matches!(event, SyncEvent::ScreenFrameReceived { .. }) {
                // Replaces an older frame nobody has seen yet.
                *pending_frame = Some(event);
            } else {
                if let Some(frame) = pending_frame.take() {
                    hand_over(frame);
                }
                hand_over(event);
            }
        };
        deliver(event, &mut pending_frame);
        // Whatever else is already waiting, before any of it has to wait
        // for the host to come back from the first.
        while let Ok(next) = events.try_recv() {
            deliver(next, &mut pending_frame);
        }
        if let Some(frame) = pending_frame {
            hand_over(frame);
        }
    }
}

/// Generates a fresh identity's PKCS8 DER bytes. Call once on first run;
/// the host app persists the result (Android Keystore-backed storage, iOS
/// Keychain) and passes it back into `ContinuityEngine::start` and
/// `device_id_for` on every subsequent run — losing these bytes means
/// losing the device's identity and every pairing made with it.
#[uniffi::export]
pub fn generate_identity_der() -> Result<Vec<u8>, FfiError> {
    Identity::generate()
        .to_pkcs8_der()
        .map_err(|e| FfiError::Internal(e.to_string()))
}

/// Hex-encoded device id for the given identity bytes — lets a host app
/// show "this device" without starting the full engine.
#[uniffi::export]
pub fn device_id_for(identity_der: Vec<u8>) -> Result<String, FfiError> {
    Identity::from_pkcs8_der(&identity_der)
        .map(|identity| identity.device_id())
        .map_err(|e| FfiError::Internal(e.to_string()))
}
