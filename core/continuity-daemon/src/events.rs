use continuity_proto::{DeviceInfo, GlideLayoutOutcome, InputEventKind, MediaCommand, NotificationInfo, NowPlayingInfo, ScreenEdge, ScreenLockAction, ScreenLockOutcome, ScreenSize};

/// Which side of an active remote-control session this device is on —
/// tells a shell which UI to show: `Controlling` gets the live screen
/// view plus input controls to send, `Controlled` gets a "you're being
/// controlled by X" indicator and an end button, nothing else (the
/// controlled side doesn't need its own screen re-rendered to itself).
/// A device can be in one session of each role with the same peer at
/// once: two computers placed at each other's edges for keyboard-and-mouse
/// sharing each control the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteControlRole {
    Controlling,
    Controlled,
}

/// Which way a file is moving, for `SyncEvent::FileTransferProgress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferDirection {
    Sending,
    Receiving,
}

/// Everything a shell (CLI, tray app, mobile UI) might want to react to.
/// The engine never blocks waiting for a shell to notice one of these —
/// where a response is actually needed (pairing confirmation), the shell
/// replies asynchronously via `EngineCommand` instead.
#[derive(Debug, Clone)]
pub enum SyncEvent {
    Listening { port: u16 },
    /// A new (untrusted) peer wants to pair. Show `code` to the user and
    /// ask them to confirm it matches what's on the peer's screen, then
    /// send back `EngineCommand::ConfirmPairing`.
    PairingRequested { peer: DeviceInfo, code: String },
    Paired { peer: DeviceInfo },
    PairingDeclined { peer_name: String },
    Connected { peer: DeviceInfo },
    Disconnected { peer_id: String, peer_name: String },
    ClipboardReceived { from_name: String },
    ClipboardBroadcast { peer_count: usize },
    FileReceiving { transfer_id: String, from_name: String, file_name: String, size_bytes: u64 },
    /// Mirrors `FileReceiving` for the outbound side — fired once the
    /// peer has accepted the offer and sending is genuinely about to
    /// start, carrying the file name/size a shell needs to label a
    /// progress row *before* the first `FileTransferProgress` for this
    /// transfer arrives (which carries neither).
    FileSending { transfer_id: String, to_name: String, file_name: String, size_bytes: u64 },
    /// Periodic progress for one transfer, sending or receiving —
    /// throttled (see `PROGRESS_EVENT_INTERVAL` in `engine.rs`) rather
    /// than emitted per-chunk, since a large file is hundreds of chunks
    /// and nothing needs UI-refresh-rate granularity. `direction` lets
    /// one shell tell its own outbound sends apart from inbound receives
    /// if it ever needs to (e.g. two progress rows open at once).
    FileTransferProgress { transfer_id: String, bytes_transferred: u64, total_bytes: u64, direction: FileTransferDirection },
    FileReceived { transfer_id: String, file_name: String, path: String },
    FileSent { transfer_id: String, file_name: String, to_name: String },
    FileTransferFailed { transfer_id: String, reason: String },
    /// A transfer over a v3 data connection lost that connection partway
    /// and is waiting to pick up where it left off — on either side, the
    /// sender retrying (or waiting for the peer to reconnect) and the
    /// receiver keeping what it has. Not an end state: the next
    /// `FileTransferProgress` for the same `transfer_id` means it resumed,
    /// and if it can't within 10 minutes it ends with `FileTransferFailed`.
    /// May fire more than once while stalled, when `reason` changes.
    FileTransferStalled { transfer_id: String, reason: String },
    Error(String),
    /// Trust store cleared and every active connection dropped, in
    /// response to `EngineCommand::Reset` — confirms it actually happened
    /// so a shell can show "All devices forgotten" rather than assuming.
    WasReset,
    /// Reflects the current pause state after `EngineCommand::SetPaused`,
    /// so a shell's own UI (tray menu label, toggle) can follow the
    /// engine's actual state instead of tracking it independently.
    PausedStateChanged { paused: bool },
    /// `EngineCommand::ReconnectPeer` had no cached address to dial — the
    /// peer has never been seen over mDNS or connected inbound since this
    /// engine started. Distinct from `Disconnected` since no connection
    /// was ever attempted.
    ReconnectFailed { peer_id: String },
    /// A connected peer's now-playing state changed (or this is the first
    /// update since connecting) — pushed unprompted by the peer, not a
    /// response to a command. `info` is the full current snapshot, not a
    /// diff.
    NowPlayingChanged { peer_id: String, peer_name: String, info: NowPlayingInfo },
    /// An untrusted (never-paired) device was seen on the network. Purely
    /// informational — the engine does *not* auto-dial or auto-pair with
    /// it; a shell shows it in a "Nearby Devices" list and the user
    /// explicitly triggers the connection with `EngineCommand::ReconnectPeer`
    /// (works the same for "connect to a never-seen device" as it does for
    /// "reconnect a previously-disconnected one" — both just need a cached
    /// address to dial). May fire more than once for the same device as
    /// mDNS re-announces it; a shell should upsert by id, not append.
    PeerDiscovered { device: DeviceInfo },
    /// A connection health heartbeat for a connected peer, so a shell can
    /// show something like "active just now" / "idle 2m" instead of just a
    /// binary connected/disconnected dot. Piggybacks on the connection's
    /// own internal keepalive ping tick (see `PING_INTERVAL` in
    /// `engine.rs`), so it fires at that same bounded rate per peer — no
    /// separate timer, no risk of flooding a host UI.
    PeerActivity { peer_id: String, seconds_since_activity: u64 },
    /// Confirms `EngineCommand::RevokeDevice` actually happened — a shell
    /// removes the peer from its own device list off this event, not off
    /// the click that sent the command (same reasoning as `WasReset`).
    WasRevoked { peer_id: String, peer_name: String },
    /// A connected peer sent `Message::Revoked` just before closing the
    /// connection — they removed *this* device from *their* trust store.
    /// This side's own trust of them is untouched (revocation doesn't
    /// propagate automatically — see `Message::Revoked`); a shell should
    /// surface this distinctly from a plain `Disconnected` (which still
    /// fires right after) so the user understands *why* the peer dropped
    /// and stopped reconnecting, rather than reading it as a network
    /// hiccup.
    RevokedByPeer { peer_id: String, peer_name: String },

    /// A paired peer wants to remotely control this device's keyboard,
    /// mouse, and screen. Distinct from `PairingRequested` — being
    /// already paired only proves identity, this is a fresh, separate
    /// consent step every time. Show a clear prompt (who's asking, what
    /// they'd be able to do) and answer with `EngineCommand::
    /// RespondToRemoteControlRequest`. If this device's `RemoteControlHost`
    /// reports itself unavailable (`is_available() == false` — Android/
    /// iOS, Linux, or a "lite" build), the engine auto-declines before
    /// this event is ever emitted, so a shell only ever sees this when
    /// accepting is actually possible.
    ///
    /// `screen` is false when only the keyboard and mouse are asked for
    /// (Glide): a shell that asks about that in its own words answers with
    /// `EngineCommand::RespondToGlideRequest`.
    RemoteControlRequested { peer_id: String, peer_name: String, session_id: String, screen: bool },
    /// This device's own `EngineCommand::RequestRemoteControl` was
    /// declined by the peer (or the peer has no remote-control capability
    /// at all and auto-declined). `screen` is what had been asked for.
    RemoteControlDeclined { peer_id: String, peer_name: String, screen: bool },
    /// A session is now active — on the controlling side, once the peer
    /// accepts; on the controlled side, immediately after the local user
    /// approves (no need to wait on a round trip to know it's "really"
    /// started, unlike the controlling side). A shell keys its remote-
    /// control UI off this event, not off the click/accept that led to
    /// it.
    /// `screen` is false for a keyboard-and-mouse sharing session (see
    /// `EngineCommand::RequestRemoteControl`): no frames will come, the
    /// controlling shell forwards its own mouse and keyboard instead.
    /// `screen_size` is the controlled screen's size in pixels when that
    /// side said (v4), on the controlling side only.
    RemoteControlSessionStarted {
        peer_id: String,
        peer_name: String,
        session_id: String,
        role: RemoteControlRole,
        screen: bool,
        screen_size: Option<ScreenSize>,
    },
    /// Controlling side: the pointer on `peer_id`'s screen has been pushed
    /// against `edge` of it by this device's `MouseMoveRelative`s, at
    /// `position` along it. For a shell that took its user's mouse when the
    /// cursor left this screen, this is where the cursor comes back.
    PointerReachedEdge { peer_id: String, edge: ScreenEdge, position: f64 },
    /// A session ended — the peer explicitly ended it, this side ended
    /// it, the connection dropped mid-session, or (controlled side only)
    /// screen capture failed to start right after accepting. `reason` is
    /// `None` for a clean, expected end (either side's own `EndSession`
    /// command); `Some(...)` when it ended because something went wrong,
    /// so a shell can distinguish "you clicked End" from "this broke."
    /// `role` and `screen` as in `RemoteControlSessionStarted`.
    RemoteControlSessionEnded {
        peer_id: String,
        peer_name: String,
        session_id: String,
        reason: Option<String>,
        role: RemoteControlRole,
        screen: bool,
    },
    /// One still-JPEG-encoded frame of the controlled peer's screen, for
    /// the controlling side's live view. Pushed as fast as the controlled
    /// side's `RemoteControlHost::
    /// start_capture` produces them — a shell decodes and displays each
    /// one as it arrives; there's no buffering/ordering guarantee beyond
    /// "arrives over one TCP connection," so a shell should just always
    /// show the latest one, not queue a backlog.
    ScreenFrameReceived { peer_id: String, session_id: String, frame: Vec<u8> },
    /// The answer to this device's own `EngineCommand::RequestScreenLock`.
    ScreenLockResult { peer_id: String, peer_name: String, action: ScreenLockAction, outcome: ScreenLockOutcome },
    /// A peer asked to lock or unlock *this* device's screen, and this is
    /// what happened — emitted for refusals too, not just successes. A
    /// shell should always tell the local user about an unlock (it's the
    /// one thing here that happens without anyone at this device saying
    /// yes in the moment), and especially about a refused one, which is
    /// either a peer that needs to be allowed first or someone trying
    /// something they shouldn't.
    ScreenLockRequested { peer_id: String, peer_name: String, action: ScreenLockAction, outcome: ScreenLockOutcome },
    /// Current remote-unlock permission for one paired peer — emitted once
    /// per already-allowed peer at startup (so a shell can list, and turn
    /// off, a permission for a device that isn't even connected right
    /// now, e.g. a lost phone), on every `Connected`, and after every
    /// `EngineCommand::SetUnlockAllowed`. Only emitted at all when this
    /// device's `ScreenLockController` is available, since there's
    /// nothing to allow otherwise.
    UnlockPermissionChanged { peer_id: String, peer_name: String, allowed: bool },
    /// A notification appeared on a peer whose notifications are shown here,
    /// or one shown earlier changed (same `key`).
    NotificationReceived { peer_id: String, peer_name: String, notification: NotificationInfo },
    /// It's gone from the peer: take it away here too.
    NotificationRemoved { peer_id: String, key: String },
    /// A peer's user dismissed one of *this* device's notifications there.
    NotificationDismissed { peer_id: String, key: String },
    /// Notification sharing with one paired peer: whether this device's are
    /// sent to it (`send`), whether its own are shown here (`show`), and
    /// whether it says it shows this device's (`peer_shows`, `None` until it
    /// has said so, and for good from a peer older than v5). Emitted
    /// for every paired peer at startup, on every `Connected`, and on any
    /// change.
    NotificationSharingChanged { peer_id: String, peer_name: String, send: bool, show: bool, peer_shows: Option<bool> },
    /// Whether one paired peer may control this device without asking first.
    /// Emitted for every paired peer at startup, on every `Connected`, and
    /// whenever it's set; only when this device can be controlled at all.
    RemoteControlAllowedChanged { peer_id: String, peer_name: String, allowed: bool },
    /// A peer would now take this device's keyboard and mouse
    /// (`Message::InputSharingReady`).
    InputSharingReady { peer_id: String },
    /// Whether one paired peer may use this device's keyboard and mouse
    /// through Glide without asking (`TrustStore::is_glide_allowed`).
    /// Emitted when `RemoteControlAllowedChanged` is, and whenever it's set.
    GlideAllowedChanged { peer_id: String, allowed: bool },
    /// A peer said where it has placed this device (`Message::GlideLayout`).
    /// A shell with a layout of its own follows it if `allowed` — this
    /// device's user allows the peer Glide — and answers with
    /// `EngineCommand::AnswerGlideLayout`.
    GlideLayoutReceived { peer_id: String, edge: Option<ScreenEdge>, changed_at: u64, allowed: bool },
    /// What a peer did with this device's `EngineCommand::SendGlideLayout`.
    GlideLayoutAnswered { peer_id: String, changed_at: u64, outcome: GlideLayoutOutcome },
}

/// The `SyncEvent::FileTransferFailed` reason for a transfer cancelled on
/// this device (`EngineCommand::CancelTransfer`) — what a shell can check
/// to not announce, as a failure, something the user just did. (The other
/// device gets "Cancelled on '<this device>'", which is news to it.)
pub const TRANSFER_CANCELLED: &str = "Cancelled";

/// Requests a shell makes of the engine. Sent over the channel returned by
/// `EngineHandle::commands`.
#[derive(Debug, Clone)]
pub enum EngineCommand {
    ConfirmPairing { peer_crypto_id: String, accept: bool },
    SendFile { peer_crypto_id: String, path: String },
    /// Where files received from now on are saved — offers that arrive
    /// after this; a transfer already under way (or waiting to resume)
    /// finishes where it started. Creates the directory if it's missing.
    /// If it can't be created or written to, emits `SyncEvent::Error` and
    /// keeps the previous directory.
    SetReceivedFilesDir { path: String },
    /// Stops a file transfer under way, sending or receiving (`transfer_id`
    /// from its `FileSending`/`FileReceiving`). The other device is told
    /// when it understands that (v3) and stops too; the receiving side
    /// deletes what it has of the file. Both report it with
    /// `SyncEvent::FileTransferFailed`. An id that's finished or unknown
    /// does nothing.
    CancelTransfer { transfer_id: String },
    /// Clears the trust store and disconnects every active peer, as if
    /// freshly installed. Every previously paired device will need to be
    /// paired again.
    Reset,
    /// Temporarily stops accepting new connections, dialing discovered
    /// peers, and syncing the clipboard (in either direction), without
    /// shutting the engine down — existing connections stay open but go
    /// idle. Toggle back with `SetPaused(false)`.
    SetPaused(bool),
    /// Drops the active connection to one specific peer without touching
    /// the trust store — unlike `Reset`, they stay paired and can be
    /// reconnected. The disconnect sticks (neither side will silently
    /// reconnect) until `ReconnectPeer` is sent for the same id.
    DisconnectPeer { peer_crypto_id: String },
    /// Dials a peer using its last-known network address — either to
    /// reconnect one previously dropped with `DisconnectPeer`, or to
    /// connect to an untrusted device for the first time after the user
    /// picks it from a `PeerDiscovered` "Nearby Devices" list (dialing an
    /// untrusted peer runs the normal pairing handshake on both ends, same
    /// as any other first connection). A no-op (well, emits
    /// `ReconnectFailed`) if the engine has never seen that peer's
    /// address — e.g. it hasn't been on the network since this engine
    /// started.
    ReconnectPeer { peer_crypto_id: String },
    /// Fire-and-forget remote-control command to a connected peer's media
    /// playback — no acknowledgement, and only acted on by a peer whose
    /// shell wires in a real `MediaController` (macOS only for now; every
    /// other platform's `NoopMediaController` silently drops it).
    SendMediaCommand { peer_crypto_id: String, command: MediaCommand },
    /// Re-issues an mDNS query right now instead of waiting for the
    /// background querier's own timer — for a manual "Refresh" action when
    /// a device that should be nearby isn't showing up (a missed
    /// broadcast/multicast hiccup, not something this can diagnose or fix
    /// on its own, just retry sooner than the automatic interval would).
    RefreshDiscovery,
    /// Sent internally by the network-interface watcher when the host's
    /// set of local IP addresses changes (Wi-Fi network switch, VPN
    /// connect/disconnect, cable plugged/unplugged) — the same signal
    /// `RefreshDiscovery` gives a user-initiated button for, but firing on
    /// its own instead of waiting for either the user or the periodic
    /// reconnect ticker to notice. Also prompts the mDNS browse task to
    /// recreate its `ServiceDaemon`, since a `ServiceDaemon` created before
    /// a network change can keep multicasting on an interface that no
    /// longer exists instead of the new one.
    NetworkChanged,
    /// Forgets one specific paired device — unlike `Reset` (which forgets
    /// everyone), this removes just `peer_crypto_id` from the trust store.
    /// If currently connected, sends `Message::Revoked` first (best
    /// effort — the peer might not receive it if the connection is
    /// already half-dead) and then force-closes the connection
    /// immediately, rather than leaving it open until it happens to drop
    /// on its own. The peer's own trust of this device is untouched; if
    /// they're still nearby afterward, mDNS will surface them again as an
    /// untrusted `PeerDiscovered`, same as any other never-paired device.
    RevokeDevice { peer_crypto_id: String },

    /// Asks a connected, trusted peer for permission to remotely control
    /// its keyboard, mouse, and screen. The engine generates and tracks
    /// the session id internally — a shell only ever deals with
    /// `peer_crypto_id`, never the id itself, for every remote-control
    /// command below too. Emits `SyncEvent::RemoteControlDeclined` if the
    /// peer says no (or can't at all); `SyncEvent::
    /// RemoteControlSessionStarted` once accepted.
    ///
    /// `screen: false` asks for keyboard-and-mouse sharing only: the peer
    /// injects what this device sends but never captures or streams its
    /// screen (and so needs no screen-recording permission). The shell then
    /// forwards its own mouse as `InputEventKind::MouseMoveRelative` and
    /// takes the cursor back on `SyncEvent::PointerReachedEdge`. Only
    /// meaningful with a v4 peer; an older one takes it as a request for
    /// the screen.
    ///
    /// One controlling session per peer: a request while one is pending or
    /// up is ignored — except that asking for the screen ends a
    /// keyboard-and-mouse sharing session with that peer first, since that
    /// one only sits idle until the cursor crosses over.
    RequestRemoteControl { peer_crypto_id: String, screen: bool },
    /// Answers an inbound `SyncEvent::RemoteControlRequested` from
    /// `peer_crypto_id`. Accepting starts local screen capture
    /// immediately (via this device's `RemoteControlHost`) and dials the
    /// peer back on a dedicated connection for the screen stream — if
    /// capture fails to start, the session ends right away with a reason
    /// rather than accepting into a session that can never actually send
    /// frames.
    ///
    /// Accepting remembers the yes for next time: for the screen and
    /// everything with it, or — when only the keyboard and mouse had been
    /// asked for, by a device that could ask for more — for Glide alone.
    RespondToRemoteControlRequest { peer_crypto_id: String, accept: bool },
    /// Answers a request for the keyboard and mouse alone, and never one for
    /// the screen that came in while the question was up.
    RespondToGlideRequest { peer_crypto_id: String, accept: bool },
    /// Sends one input event to inject on `peer_crypto_id`, which must
    /// have an active session with this device *in the `Controlling`
    /// role* — silently dropped otherwise (there's nothing to inject
    /// into, or this side isn't the one meant to be sending). Fire-and-
    /// forget, like `SendMediaCommand` — a real-time input stream has no
    /// use for a per-event acknowledgement.
    SendInputEvent { peer_crypto_id: String, event: InputEventKind },
    /// Ends this device's session controlling `peer_crypto_id`, or, with
    /// none, the session in which `peer_crypto_id` controls this device —
    /// the controlling side stopping cleanly and the controlled side
    /// revoking access mid-session both go through this same command. A
    /// no-op if no session is active with that peer.
    EndRemoteControlSession { peer_crypto_id: String },
    /// Asks `peer_crypto_id` to lock or unlock its screen. The answer
    /// comes back as `SyncEvent::ScreenLockResult`. Only send this to a
    /// peer that announced `protocol_version >= 2` — a v1 peer doesn't
    /// know this message and drops the connection on it (see
    /// `continuity_proto::PROTOCOL_VERSION`); the engine itself doesn't
    /// guard against that, a shell decides which buttons to show.
    RequestScreenLock { peer_crypto_id: String, action: ScreenLockAction },
    /// Turns remote unlock of *this* device on or off for one paired peer
    /// (see `TrustStore::set_unlock_allowed`). The shell is responsible for
    /// confirming with the local user before turning it on.
    SetUnlockAllowed { peer_crypto_id: String, allowed: bool },
    /// Sets or clears the remembered "allowed to control this device"
    /// answer for one paired peer (see `TrustStore::set_remote_control_allowed`)
    /// — cleared, that peer's next remote-control request asks again.
    /// Confirmed by `SyncEvent::RemoteControlAllowedChanged`.
    SetRemoteControlAllowed { peer_crypto_id: String, allowed: bool },
    /// Puts `text` on one peer's clipboard — a targeted, one-off version of
    /// the clipboard sync that normally broadcasts to everyone, for
    /// "share this text to that device" (a link shared from a phone's
    /// share sheet, say). Goes out as an ordinary `ClipboardUpdate`, so
    /// even a v1 peer understands it.
    SendText { peer_crypto_id: String, text: String },
    /// Sends one of this device's notifications to every connected peer
    /// that's both allowed to have them and shows them. The shell has
    /// already left out what its user doesn't share.
    ShareNotification { notification: NotificationInfo },
    /// That notification is gone from this device. Any key can be given;
    /// ones never shared are ignored.
    NotificationGone { key: String },
    /// The user dismissed a peer's notification on this device.
    DismissNotification { peer_crypto_id: String, key: String },
    /// Whether this device's notifications are sent to one paired peer.
    /// Turned off, the ones it's showing are taken back.
    SetSendNotifications { peer_crypto_id: String, send: bool },
    /// Whether one paired peer's notifications are shown on this device.
    SetShowNotifications { peer_crypto_id: String, show: bool },
    /// This device would now take a keyboard and mouse when it wouldn't
    /// before: tells one connected peer, or all of them (`None`).
    AnnounceInputSharingReady { peer_crypto_id: Option<String> },
    /// Sets or clears one paired peer's permission to use this device with
    /// its keyboard and mouse (`TrustStore::set_glide_allowed`). Cleared, its
    /// Glide session ends; set, it's told it can ask again. Confirmed by
    /// `SyncEvent::GlideAllowedChanged`.
    SetGlideAllowed { peer_crypto_id: String, allowed: bool },
    /// Glide as a whole on this device, on until told otherwise. Off, every
    /// peer's Glide session here ends and new ones are turned away with a
    /// reason, unasked; on again, the peers are told.
    SetGlideEnabled(bool),
    /// Ends every session in which a peer uses this device with its keyboard
    /// and mouse through Glide, which brings their cursors home. Nothing is
    /// wrong, so they ask for a new one soon after.
    SendGlideHome,
    /// Tells a connected v6 peer where it's placed (`Message::GlideLayout`).
    /// Ignored for any other.
    SendGlideLayout { peer_crypto_id: String, edge: Option<ScreenEdge>, changed_at: u64 },
    /// Answers `SyncEvent::GlideLayoutReceived`.
    AnswerGlideLayout { peer_crypto_id: String, changed_at: u64, outcome: GlideLayoutOutcome },
}
