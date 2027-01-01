//! Integration test for the remote-control session lifecycle: request →
//! consent → accepted session on both sides → input relay → screen frame
//! delivery → clean end. Uses a `FakeRemoteControlHost` test double
//! (real screen capture and input injection need real OS permissions
//! this environment can't grant non-interactively — see
//! `core/continuityd/src/remote_control_mac.rs`'s own manual verification
//! for what *is* confirmed against real macOS APIs) so this test instead
//! covers what's actually testable everywhere: the engine's own session
//! bookkeeping, consent gating, and message routing, which is where the
//! real complexity (and the dedicated screen-stream connection — see
//! `handle_screen_stream_connection` in `engine.rs`) lives.
//!
//! Needs real loopback multicast (mDNS) to connect the two peers, so
//! it's a genuine integration test, not a unit test.

use continuity_crypto::{Identity, TrustStore, TrustedDevice};
use continuity_daemon::{
    ClipboardBackend, EngineCommand, EngineConfig, EngineHandle, MediaController, NoopMediaController, RemoteControlHost,
    RemoteControlRole, SyncEvent,
};
use continuity_proto::{GlideLayoutOutcome, InputEventKind, ScreenEdge, ScreenSize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

struct NoopClipboard;
impl ClipboardBackend for NoopClipboard {
    fn get_text(&self) -> Option<String> {
        None
    }
    fn set_text(&self, _text: &str) {}
}

/// Records every injected event and, once `start_capture` is called,
/// pushes a handful of fake frames before going quiet (still "capturing"
/// until `stop_capture`, just nothing further to send) — enough to prove
/// frames actually flow over the dedicated screen-stream connection
/// without needing a real screen.
#[derive(Clone, Default)]
struct FakeRemoteControlHost {
    injected: Arc<Mutex<Vec<InputEventKind>>>,
    capturing: Arc<AtomicBool>,
    /// What the engine last said about drawing the pointer into frames.
    pointer_in_frames: Arc<Mutex<Option<bool>>>,
    /// Where the fake screen's pointer is pressed against an edge, as the
    /// keyboard-and-mouse sharing test sets it.
    at_edge: Arc<Mutex<Option<(ScreenEdge, f64)>>>,
}

impl RemoteControlHost for FakeRemoteControlHost {
    fn inject(&self, event: InputEventKind) {
        self.injected.lock().unwrap().push(event);
    }

    fn start_capture(&self) -> Option<mpsc::Receiver<Vec<u8>>> {
        self.capturing.store(true, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(4);
        let capturing = self.capturing.clone();
        tokio::spawn(async move {
            let mut seq = 0u8;
            while capturing.load(Ordering::Relaxed) && seq < 5 {
                if tx.send(vec![seq; 16]).await.is_err() {
                    break;
                }
                seq += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            // Go quiet but keep `tx` alive until `stop_capture`. Letting it
            // drop here closes the stream, which the engine rightly reads
            // as capture having ended and tears the session down on its
            // own — racing the explicit end this test checks for, and
            // failing whenever the self-end happened to land while an
            // earlier step was still draining B's events.
            while capturing.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        Some(rx)
    }

    fn stop_capture(&self) {
        self.capturing.store(false, Ordering::Relaxed);
    }

    fn set_pointer_in_frames(&self, include: bool) {
        *self.pointer_in_frames.lock().unwrap() = Some(include);
    }

    fn screen_size(&self) -> Option<(u32, u32)> {
        Some((1920, 1080))
    }

    fn pointer_at_edge(&self) -> Option<(ScreenEdge, f64)> {
        *self.at_edge.lock().unwrap()
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

async fn make_engine(
    name: &str,
    identity: Identity,
    peer_id: &str,
    peer_name: &str,
    remote_control: Arc<dyn RemoteControlHost>,
) -> anyhow::Result<EngineHandle> {
    let dir = std::env::temp_dir().join(format!("continuity-test-remote-control-{name}-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&dir)?;
    let mut trust_store = TrustStore::load(dir.join("trust.json"))?;
    trust_store.trust(TrustedDevice { id: peer_id.to_string(), name: peer_name.to_string(), paired_at_unix: now_unix() })?;
    let config = EngineConfig {
        identity,
        device_name: name.to_string(),
        trust_store,
        clipboard: Arc::new(NoopClipboard),
        media: Arc::new(NoopMediaController) as Arc<dyn MediaController>,
        remote_control,
        screen_lock: Arc::new(continuity_daemon::NoopScreenLockController),
        received_files_dir: dir,
    };
    continuity_daemon::start(config).await
}

#[tokio::test]
async fn full_remote_control_session_lifecycle() {
    let a_identity = Identity::generate();
    let b_identity = Identity::generate();
    let a_id = a_identity.device_id();
    let b_id = b_identity.device_id();

    let b_host = FakeRemoteControlHost::default();
    // A never gets controlled in this test — a plain Noop is enough for
    // its side, only B's capability matters here.
    let mut a = make_engine("RemoteA", a_identity, &b_id, "RemoteB", Arc::new(continuity_daemon::NoopRemoteControlHost))
        .await
        .expect("start engine A");
    let mut b = make_engine("RemoteB", b_identity, &a_id, "RemoteA", Arc::new(b_host.clone())).await.expect("start engine B");

    // Wait for natural mDNS auto-dial to connect them first.
    let connect_deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(connect_deadline);
    loop {
        tokio::select! {
            _ = &mut connect_deadline => panic!("A and B never connected"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { break },
            Some(_) = b.events.recv() => {}
        }
    }

    a.command_sender().send(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: true }).expect("send request");

    let mut b_saw_request = false;
    let mut a_saw_started_controlling = false;
    let mut b_saw_started_controlled = false;

    // Its own generous deadline, separate from the frame-delivery wait
    // below — under real system load (this whole workspace's test suite
    // spins up several concurrent mDNS-advertising engine pairs), request/
    // accept round-tripping over the *existing* mesh connection and
    // dialing the brand new dedicated screen-stream connection are two
    // genuinely different-latency operations; sharing one budget between
    // them meant a slow-but-fine session establishment could starve the
    // frame check of the time it still legitimately needed.
    let session_deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(session_deadline);
    loop {
        if b_saw_request && a_saw_started_controlling && b_saw_started_controlled {
            break;
        }
        tokio::select! {
            _ = &mut session_deadline => break,
            Some(ev) = a.events.recv() => match ev {
                SyncEvent::RemoteControlSessionStarted { peer_id, role, .. } => {
                    assert_eq!(peer_id, b_id);
                    assert_eq!(role, RemoteControlRole::Controlling);
                    a_saw_started_controlling = true;
                }
                SyncEvent::RemoteControlDeclined { .. } => panic!("B should accept, not decline"),
                _ => {}
            },
            Some(ev) = b.events.recv() => match ev {
                SyncEvent::RemoteControlRequested { peer_id, session_id, .. } => {
                    assert_eq!(peer_id, a_id);
                    b_saw_request = true;
                    b.command_sender()
                        .send(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: a_id.clone(), accept: true })
                        .expect("send accept");
                    let _ = session_id; // engine tracks it internally; nothing else to do with it here
                }
                SyncEvent::RemoteControlSessionStarted { peer_id, role, .. } => {
                    assert_eq!(peer_id, a_id);
                    assert_eq!(role, RemoteControlRole::Controlled);
                    b_saw_started_controlled = true;
                }
                _ => {}
            }
        }
    }
    assert!(b_saw_request, "B should have seen the incoming request");
    assert!(a_saw_started_controlling, "A should see its session start as Controlling");
    assert!(b_saw_started_controlled, "B should see its session start as Controlled");
    // A is a desktop: it shows its own pointer, so B's frames go without
    // B's (a phone would get it drawn in).
    assert_eq!(*b_host.pointer_in_frames.lock().unwrap(), Some(false));

    // Fresh deadline for the screen stream specifically — this is the
    // *separate* dedicated connection (see `handle_screen_stream_connection`
    // in engine.rs), dialed only after the session above was already
    // confirmed active, so it fairly gets its own full window to connect
    // and deliver a first frame rather than whatever happened to be left
    // over from the session-establishment budget.
    let mut a_saw_frame = false;
    let frame_deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(frame_deadline);
    // A session that ends here never shows a frame; failing with its
    // reason says why (a dial-back that failed, a stream taken for a mesh
    // reconnect) instead of only that nothing came.
    while !a_saw_frame {
        tokio::select! {
            _ = &mut frame_deadline => break,
            Some(ev) = a.events.recv() => match ev {
                SyncEvent::ScreenFrameReceived { peer_id, frame, .. } => {
                    assert_eq!(peer_id, b_id);
                    assert!(!frame.is_empty(), "frame should carry real bytes");
                    a_saw_frame = true;
                }
                SyncEvent::RemoteControlSessionEnded { reason, .. } => panic!("A's session ended before a frame came: {reason:?}"),
                _ => {}
            },
            Some(ev) = b.events.recv() => {
                if let SyncEvent::RemoteControlSessionEnded { reason, .. } = ev {
                    panic!("B's session ended before A saw a frame: {reason:?}");
                }
            }
        }
    }
    assert!(a_saw_frame, "A should receive at least one screen frame from B's fake capture");

    // Input relay: A sends a mouse move, B's fake host should record it.
    a.command_sender()
        .send(EngineCommand::SendInputEvent { peer_crypto_id: b_id.clone(), event: InputEventKind::MouseMove { x: 0.5, y: 0.25 } })
        .expect("send input event");

    let injected_deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(injected_deadline);
    loop {
        if !b_host.injected.lock().unwrap().is_empty() {
            break;
        }
        tokio::select! {
            _ = &mut injected_deadline => break,
            Some(_) = a.events.recv() => {}
            Some(_) = b.events.recv() => {}
        }
    }
    let injected = b_host.injected.lock().unwrap().clone();
    assert_eq!(injected.len(), 1, "B's host should have received exactly the one input event A sent");
    assert!(matches!(injected[0], InputEventKind::MouseMove { x, y } if x == 0.5 && y == 0.25));

    // Ending the session should stop capture on B's side and tell both
    // shells it's over.
    a.command_sender().send(EngineCommand::EndRemoteControlSession { peer_crypto_id: b_id.clone() }).expect("send end");

    let mut a_saw_ended = false;
    let mut b_saw_ended = false;
    let end_deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(end_deadline);
    loop {
        if a_saw_ended && b_saw_ended {
            break;
        }
        tokio::select! {
            _ = &mut end_deadline => break,
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }) { a_saw_ended = true },
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }) { b_saw_ended = true },
        }
    }
    assert!(a_saw_ended, "A should see the session end");
    assert!(b_saw_ended, "B should see the session end");
    assert!(!b_host.capturing.load(Ordering::Relaxed), "B's capture should have been stopped");

    a.shutdown();
    b.shutdown();
}

const DECLINED: &str = "screen sharing was declined on this computer";

/// Accepts a session but never produces a frame, then reports why — what
/// the Linux host does when the desktop's own screen-sharing dialog is
/// declined or nobody answers it.
#[derive(Clone, Default)]
struct DecliningHost {
    capturing: Arc<AtomicBool>,
}

impl RemoteControlHost for DecliningHost {
    fn inject(&self, _event: InputEventKind) {}

    fn start_capture(&self) -> Option<mpsc::Receiver<Vec<u8>>> {
        self.capturing.store(true, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(tx);
        });
        Some(rx)
    }

    fn stop_capture(&self) {
        self.capturing.store(false, Ordering::Relaxed);
    }

    fn capture_failure_reason(&self) -> Option<String> {
        Some(DECLINED.to_string())
    }
}

/// Before the controlled side waited for a first frame, a capture that
/// never started left the controlling side with no explanation — or, with
/// the Linux host stuck waiting on its portal, a spinner that never ended.
#[tokio::test]
async fn a_capture_that_never_starts_tells_the_controlling_side_why() {
    let a_identity = Identity::generate();
    let b_identity = Identity::generate();
    let a_id = a_identity.device_id();
    let b_id = b_identity.device_id();

    let b_host = DecliningHost::default();
    let mut a = make_engine("DeclineA", a_identity, &b_id, "DeclineB", Arc::new(continuity_daemon::NoopRemoteControlHost))
        .await
        .expect("start engine A");
    let mut b = make_engine("DeclineB", b_identity, &a_id, "DeclineA", Arc::new(b_host.clone())).await.expect("start engine B");

    // Both sides, not just A: B is the one that has to act on the request.
    let (mut a_connected, mut b_connected) = (false, false);
    let connect_deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(connect_deadline);
    while !(a_connected && b_connected) {
        tokio::select! {
            _ = &mut connect_deadline => panic!("A and B never connected (A: {a_connected}, B: {b_connected})"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { a_connected = true },
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { b_connected = true },
        }
    }

    a.command_sender().send(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: true }).expect("send request");

    let mut a_started = false;
    let mut a_declined = false;
    let mut a_ended_reason: Option<Option<String>> = None;
    let mut a_saw_frame = false;
    let mut b_saw_request = false;
    let mut b_ended_reason: Option<Option<String>> = None;
    let deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(deadline);
    while a_ended_reason.is_none() || b_ended_reason.is_none() {
        tokio::select! {
            _ = &mut deadline => break,
            Some(ev) = a.events.recv() => match ev {
                SyncEvent::RemoteControlSessionStarted { role, .. } => {
                    assert_eq!(role, RemoteControlRole::Controlling);
                    a_started = true;
                }
                SyncEvent::RemoteControlDeclined { .. } => a_declined = true,
                SyncEvent::RemoteControlSessionEnded { reason, .. } => a_ended_reason = Some(reason),
                SyncEvent::ScreenFrameReceived { .. } => a_saw_frame = true,
                _ => {}
            },
            Some(ev) = b.events.recv() => match ev {
                SyncEvent::RemoteControlRequested { .. } => {
                    b_saw_request = true;
                    b.command_sender()
                        .send(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: a_id.clone(), accept: true })
                        .expect("send accept");
                }
                SyncEvent::RemoteControlSessionEnded { reason, .. } => b_ended_reason = Some(reason),
                _ => {}
            }
        }
    }
    assert!(
        a_started,
        "A's side of the session should start once B accepts (B saw the request: {b_saw_request}, A was declined: {a_declined}, B's end reason: {b_ended_reason:?})"
    );
    assert_eq!(a_ended_reason, Some(Some(DECLINED.to_string())), "A should learn why the session ended");
    assert_eq!(b_ended_reason, Some(Some(DECLINED.to_string())), "B's own shell should say why too");
    assert!(!a_saw_frame, "no frame was ever captured");
    assert!(!b_host.capturing.load(Ordering::Relaxed), "B's capture should have been stopped");

    a.shutdown();
    b.shutdown();
}

#[tokio::test]
async fn a_host_that_reports_unavailable_auto_declines_without_bothering_the_user() {
    let a_identity = Identity::generate();
    let b_identity = Identity::generate();
    let a_id = a_identity.device_id();
    let b_id = b_identity.device_id();

    // The default Noop host reports `is_available() == false` — matches
    // Android/iOS and a "lite" desktop build.
    let mut a = make_engine("UnavailA", a_identity, &b_id, "UnavailB", Arc::new(continuity_daemon::NoopRemoteControlHost))
        .await
        .expect("start engine A");
    let mut b = make_engine("UnavailB", b_identity, &a_id, "UnavailA", Arc::new(continuity_daemon::NoopRemoteControlHost))
        .await
        .expect("start engine B");

    let connect_deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(connect_deadline);
    loop {
        tokio::select! {
            _ = &mut connect_deadline => panic!("A and B never connected"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { break },
            Some(_) = b.events.recv() => {}
        }
    }

    a.command_sender().send(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: true }).expect("send request");

    let mut a_saw_declined = false;
    let mut b_saw_request = false;
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    loop {
        if a_saw_declined {
            break;
        }
        tokio::select! {
            _ = &mut deadline => break,
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::RemoteControlDeclined { .. }) { a_saw_declined = true },
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::RemoteControlRequested { .. }) { b_saw_request = true },
        }
    }
    assert!(a_saw_declined, "A should see the request auto-declined");
    assert!(!b_saw_request, "B's shell should never even be asked — nothing it could grant");

    a.shutdown();
    b.shutdown();
}

/// A controlled device that's also sending this one a file can dial that
/// file's data connection before its screen stream (a resume retry, or a
/// transfer starting as the session does). Both still go where they
/// belong: the screen stream isn't taken by whichever connection from that
/// device happens to arrive first. Driven by hand as the controlled side,
/// so the order is exactly that.
#[tokio::test]
async fn a_screen_stream_arriving_after_a_data_connection_still_delivers_frames() {
    use continuity_proto::{DeviceInfo, Message, Platform};

    let b_identity = Identity::generate();
    let b_id = b_identity.device_id();
    let a_identity = Identity::generate();
    let mut a = make_engine("StreamOrderA", a_identity, &b_id, "HandB", Arc::new(continuity_daemon::NoopRemoteControlHost))
        .await
        .expect("start engine A");
    let port = loop {
        match tokio::time::timeout(Duration::from_secs(5), a.events.recv()).await {
            Ok(Some(SyncEvent::Listening { port })) => break port,
            Ok(Some(_)) => continue,
            other => panic!("no Listening event: {other:?}"),
        }
    };
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let tls = continuity_crypto::generate_self_signed(&b_identity).unwrap();
    let mut mesh = continuity_net::connect(addr, &tls).await.unwrap();
    let b_device = DeviceInfo { id: b_id.clone(), name: "HandB".into(), platform: Platform::Linux, protocol_version: 3 };
    continuity_net::announce_and_identify(&mut mesh, &b_device, true).await.unwrap();

    // Next message on the mesh connection other than background chatter.
    async fn next(mesh: &mut continuity_net::Connection) -> Message {
        loop {
            match tokio::time::timeout(Duration::from_secs(10), continuity_net::read_message(mesh)).await {
                Ok(Ok(Message::Ping | Message::NowPlayingUpdate { .. } | Message::ClipboardUpdate { .. })) => continue,
                Ok(Ok(message)) => return message,
                other => panic!("nothing more from A: {other:?}"),
            }
        }
    }

    // B starts sending A a file over a data connection.
    let offer = Message::FileOffer {
        transfer_id: "00000000000000f1".into(),
        origin_device: b_id.clone(),
        file_name: "while controlled.bin".into(),
        size_bytes: 4 * 1024 * 1024,
        mime: None,
        data_channel: true,
        resume: false,
    };
    continuity_net::write_message(&mut mesh, &offer).await.unwrap();
    assert!(matches!(next(&mut mesh).await, Message::FileAccept { accepted: true, data_channel: true, .. }));

    // A asks to control B, and B accepts.
    a.send_command(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: true });
    let Message::RemoteControlRequest { session_id, .. } = next(&mut mesh).await else { panic!("expected RemoteControlRequest") };
    continuity_net::write_message(&mut mesh, &Message::RemoteControlResponse { session_id: session_id.clone(), accepted: true, screen_size: None })
        .await
        .unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(10), a.events.recv()).await {
            Ok(Some(SyncEvent::RemoteControlSessionStarted { role: RemoteControlRole::Controlling, .. })) => break,
            Ok(Some(_)) => continue,
            other => panic!("A never started controlling: {other:?}"),
        }
    }

    // The file's data connection first, then the screen stream.
    let mut data = continuity_net::connect(addr, &tls).await.unwrap();
    let handshake = Message::FileStreamHandshake { transfer_id: "00000000000000f1".into(), offset: 0 };
    continuity_net::write_message(&mut data, &handshake).await.unwrap();
    let mut screen = continuity_net::connect(addr, &tls).await.unwrap();
    continuity_net::write_message(&mut screen, &Message::ScreenStreamHandshake { session_id }).await.unwrap();
    for seq in 0..3u8 {
        continuity_net::write_frame(&mut screen, &[seq; 16]).await.unwrap();
    }

    let frame = loop {
        match tokio::time::timeout(Duration::from_secs(10), a.events.recv()).await {
            Ok(Some(SyncEvent::ScreenFrameReceived { peer_id, frame, .. })) if peer_id == b_id => break frame,
            Ok(Some(SyncEvent::RemoteControlSessionEnded { reason, .. })) => panic!("the session ended instead: {reason:?}"),
            Ok(Some(_)) => continue,
            other => panic!("A never received a screen frame: {other:?}"),
        }
    };
    assert_eq!(frame, vec![0u8; 16]);

    drop((mesh, data, screen));
    a.shutdown();
}

/// Keyboard-and-mouse sharing: a session without the screen. B never
/// captures, A learns B's screen size, A's relative moves are injected, and
/// when B's pointer reaches an edge A hears which one — once, not once per
/// move while it stays there.
#[tokio::test]
async fn an_input_only_session_relays_moves_and_reports_edges_without_capturing() {
    let a_identity = Identity::generate();
    let b_identity = Identity::generate();
    let a_id = a_identity.device_id();
    let b_id = b_identity.device_id();

    let b_host = FakeRemoteControlHost::default();
    let mut a = make_engine("InputA", a_identity, &b_id, "InputB", Arc::new(continuity_daemon::NoopRemoteControlHost))
        .await
        .expect("start engine A");
    let mut b = make_engine("InputB", b_identity, &a_id, "InputA", Arc::new(b_host.clone())).await.expect("start engine B");

    let connect_deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(connect_deadline);
    loop {
        tokio::select! {
            _ = &mut connect_deadline => panic!("A and B never connected"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { break },
            Some(_) = b.events.recv() => {}
        }
    }

    a.send_command(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: false });

    let mut a_started = None;
    let mut b_started = false;
    let session_deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(session_deadline);
    while a_started.is_none() || !b_started {
        tokio::select! {
            _ = &mut session_deadline => break,
            Some(ev) = a.events.recv() => match ev {
                SyncEvent::RemoteControlSessionStarted { peer_id, role, screen, screen_size, .. } => {
                    assert_eq!((peer_id, role, screen), (b_id.clone(), RemoteControlRole::Controlling, false));
                    a_started = Some(screen_size);
                }
                SyncEvent::RemoteControlDeclined { .. } => panic!("B should accept, not decline"),
                SyncEvent::RemoteControlSessionEnded { reason, .. } => panic!("A's session ended: {reason:?}"),
                _ => {}
            },
            Some(ev) = b.events.recv() => match ev {
                SyncEvent::RemoteControlRequested { peer_id, .. } => {
                    assert_eq!(peer_id, a_id);
                    b.send_command(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: a_id.clone(), accept: true });
                }
                SyncEvent::RemoteControlSessionStarted { role, screen, .. } => {
                    assert_eq!((role, screen), (RemoteControlRole::Controlled, false));
                    b_started = true;
                }
                _ => {}
            }
        }
    }
    assert_eq!(a_started, Some(Some(ScreenSize { width: 1920, height: 1080 })), "A learns B's screen size");
    assert!(b_started);
    assert!(!b_host.capturing.load(Ordering::Relaxed), "no screen was asked for, so nothing is captured");

    // Moves are injected; nothing is said about edges while the pointer
    // isn't at one.
    a.send_command(EngineCommand::SendInputEvent { peer_crypto_id: b_id.clone(), event: InputEventKind::MouseMoveRelative { dx: 10.0, dy: -4.0 } });
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    while b_host.injected.lock().unwrap().is_empty() {
        tokio::select! {
            _ = &mut deadline => panic!("B never injected the move"),
            // The injection isn't an event on either side: look again soon.
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            Some(ev) = a.events.recv() => assert!(!matches!(ev, SyncEvent::PointerReachedEdge { .. }), "not at an edge yet"),
            Some(_) = b.events.recv() => {}
        }
    }
    assert!(matches!(b_host.injected.lock().unwrap()[0], InputEventKind::MouseMoveRelative { dx, dy } if dx == 10.0 && dy == -4.0));

    // Now the pointer is against the right edge: the next move reports it,
    // and a further move while it stays there doesn't.
    *b_host.at_edge.lock().unwrap() = Some((ScreenEdge::Right, 0.4));
    for _ in 0..2 {
        a.send_command(EngineCommand::SendInputEvent { peer_crypto_id: b_id.clone(), event: InputEventKind::MouseMoveRelative { dx: 5.0, dy: 0.0 } });
    }
    let mut edges = Vec::new();
    let deadline = tokio::time::sleep(Duration::from_secs(4));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => break,
            Some(ev) = a.events.recv() => if let SyncEvent::PointerReachedEdge { peer_id, edge, position } = ev {
                assert_eq!(peer_id, b_id);
                edges.push((edge, position));
            },
            Some(_) = b.events.recv() => {}
        }
    }
    assert_eq!(edges, vec![(ScreenEdge::Right, 0.4)], "reported once, on arrival");
    assert_eq!(b_host.injected.lock().unwrap().len(), 3);

    a.send_command(EngineCommand::EndRemoteControlSession { peer_crypto_id: b_id.clone() });
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    let mut b_ended = false;
    while !b_ended {
        tokio::select! {
            _ = &mut deadline => panic!("B never saw the session end"),
            Some(_) = a.events.recv() => {}
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }) { b_ended = true },
        }
    }
    a.shutdown();
    b.shutdown();
}

/// Waits until both engines have seen the other connect.
async fn connect_both(a: &mut EngineHandle, b: &mut EngineHandle) {
    let (mut a_connected, mut b_connected) = (false, false);
    let deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(deadline);
    while !(a_connected && b_connected) {
        tokio::select! {
            _ = &mut deadline => panic!("A and B never connected"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { a_connected = true },
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::Connected { .. }) { b_connected = true },
        }
    }
}

/// Two computers placed at each other's edges each keep a keyboard-and-mouse
/// sharing session open controlling the other: both directions at once,
/// even when both ask at the same moment, and ending one leaves the other.
/// **Real bug fixed here** (see `remote_control_sessions` in `engine.rs`):
/// sessions were kept one per peer, so the second direction never started —
/// and when both asked at once, neither did.
#[tokio::test]
async fn two_computers_can_share_with_each_other_at_once() {
    let a_identity = Identity::generate();
    let b_identity = Identity::generate();
    let a_id = a_identity.device_id();
    let b_id = b_identity.device_id();

    let a_host = FakeRemoteControlHost::default();
    let b_host = FakeRemoteControlHost::default();
    let mut a = make_engine("BothA", a_identity, &b_id, "BothB", Arc::new(a_host.clone())).await.expect("start engine A");
    let mut b = make_engine("BothB", b_identity, &a_id, "BothA", Arc::new(b_host.clone())).await.expect("start engine B");
    connect_both(&mut a, &mut b).await;

    // Both ask at the same moment.
    a.send_command(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: false });
    b.send_command(EngineCommand::RequestRemoteControl { peer_crypto_id: a_id.clone(), screen: false });

    let mut a_roles = Vec::new();
    let mut b_roles = Vec::new();
    let deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(deadline);
    while a_roles.len() < 2 || b_roles.len() < 2 {
        tokio::select! {
            _ = &mut deadline => panic!("not every session started: A {a_roles:?}, B {b_roles:?}"),
            Some(ev) = a.events.recv() => match ev {
                SyncEvent::RemoteControlRequested { .. } => a.send_command(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: b_id.clone(), accept: true }),
                SyncEvent::RemoteControlSessionStarted { role, screen: false, .. } => a_roles.push(role),
                SyncEvent::RemoteControlDeclined { .. } => panic!("B declined A"),
                SyncEvent::RemoteControlSessionEnded { reason, .. } => panic!("one of A's sessions ended: {reason:?}"),
                _ => {}
            },
            Some(ev) = b.events.recv() => match ev {
                SyncEvent::RemoteControlRequested { .. } => b.send_command(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: a_id.clone(), accept: true }),
                SyncEvent::RemoteControlSessionStarted { role, screen: false, .. } => b_roles.push(role),
                SyncEvent::RemoteControlDeclined { .. } => panic!("A declined B"),
                SyncEvent::RemoteControlSessionEnded { reason, .. } => panic!("one of B's sessions ended: {reason:?}"),
                _ => {}
            },
        }
    }
    for roles in [&mut a_roles, &mut b_roles] {
        roles.sort_by_key(|role| *role == RemoteControlRole::Controlled);
        assert_eq!(*roles, vec![RemoteControlRole::Controlling, RemoteControlRole::Controlled]);
    }

    // Input goes both ways.
    a.send_command(EngineCommand::SendInputEvent { peer_crypto_id: b_id.clone(), event: InputEventKind::MouseMoveRelative { dx: 1.0, dy: 0.0 } });
    b.send_command(EngineCommand::SendInputEvent { peer_crypto_id: a_id.clone(), event: InputEventKind::MouseMoveRelative { dx: 0.0, dy: 2.0 } });
    let injected = |host: &FakeRemoteControlHost| host.injected.lock().unwrap().len();
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    while injected(&a_host) < 1 || injected(&b_host) < 1 {
        tokio::select! {
            _ = &mut deadline => panic!("input didn't go both ways: A injected {}, B {}", injected(&a_host), injected(&b_host)),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            Some(_) = a.events.recv() => {}
            Some(_) = b.events.recv() => {}
        }
    }

    // A stops controlling B; B still controls A.
    a.send_command(EngineCommand::EndRemoteControlSession { peer_crypto_id: b_id.clone() });
    let (mut a_ended, mut b_ended) = (false, false);
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    while !(a_ended && b_ended) {
        tokio::select! {
            _ = &mut deadline => panic!("the end of A's control of B wasn't seen on both sides"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }) { a_ended = true },
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }) { b_ended = true },
        }
    }
    let before = injected(&a_host);
    b.send_command(EngineCommand::SendInputEvent { peer_crypto_id: a_id.clone(), event: InputEventKind::MouseMoveRelative { dx: 3.0, dy: 0.0 } });
    a.send_command(EngineCommand::SendInputEvent { peer_crypto_id: b_id.clone(), event: InputEventKind::MouseMoveRelative { dx: 4.0, dy: 0.0 } });
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    while injected(&a_host) == before {
        tokio::select! {
            _ = &mut deadline => panic!("B's control of A ended along with A's of B"),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            Some(ev) = a.events.recv() => assert!(!matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }), "B's session with A ended"),
            Some(ev) = b.events.recv() => assert!(!matches!(ev, SyncEvent::RemoteControlSessionEnded { .. }), "B's session with A ended"),
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(injected(&b_host), 1, "A's control of B is over: its move wasn't injected");
    a.shutdown();
    b.shutdown();
}

/// Accepts keyboard-and-mouse sharing, then — like the Linux host whose
/// desktop dialog is declined after the session was accepted — reports
/// that its input can't be injected after all.
#[derive(Clone, Default)]
struct FailingLaterHost {
    failure: Arc<Mutex<Option<String>>>,
    stopped: Arc<AtomicBool>,
}

impl RemoteControlHost for FailingLaterHost {
    fn inject(&self, _event: InputEventKind) {}
    fn start_capture(&self) -> Option<mpsc::Receiver<Vec<u8>>> {
        None
    }
    fn stop_capture(&self) {}
    fn stop_input_only(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
    fn input_only_failure(&self) -> Option<String> {
        self.failure.lock().unwrap().clone()
    }
}

/// A host that can't inject after all ends its sharing sessions, with its
/// reason, instead of silently dropping everything sent to it. **Real bug
/// fixed here**: nothing did, and the controlling computer's cursor
/// vanished into a computer that ignored it.
#[tokio::test]
async fn a_host_that_stops_injecting_ends_its_sharing_sessions_with_why() {
    let a_identity = Identity::generate();
    let b_identity = Identity::generate();
    let a_id = a_identity.device_id();
    let b_id = b_identity.device_id();

    let b_host = FailingLaterHost::default();
    let mut a = make_engine("FailA", a_identity, &b_id, "FailB", Arc::new(continuity_daemon::NoopRemoteControlHost)).await.expect("start engine A");
    let mut b = make_engine("FailB", b_identity, &a_id, "FailA", Arc::new(b_host.clone())).await.expect("start engine B");
    connect_both(&mut a, &mut b).await;

    a.send_command(EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen: false });
    let deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => panic!("the session never started"),
            Some(ev) = a.events.recv() => if matches!(ev, SyncEvent::RemoteControlSessionStarted { .. }) { break },
            Some(ev) = b.events.recv() => if matches!(ev, SyncEvent::RemoteControlRequested { .. }) {
                b.send_command(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: a_id.clone(), accept: true });
            },
        }
    }

    *b_host.failure.lock().unwrap() = Some("the desktop said no".to_string());
    let deadline = tokio::time::sleep(Duration::from_secs(8));
    tokio::pin!(deadline);
    let reason = loop {
        tokio::select! {
            _ = &mut deadline => panic!("A's session never ended"),
            Some(ev) = a.events.recv() => if let SyncEvent::RemoteControlSessionEnded { reason, .. } = ev { break reason },
            Some(_) = b.events.recv() => {}
        }
    };
    assert!(reason.as_deref().is_some_and(|reason| reason.contains("FailB can't use Glide: the desktop said no")), "{reason:?}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(b_host.stopped.load(Ordering::Relaxed), "the last sharing session gone, the host stopped too");
    a.shutdown();
    b.shutdown();
}

/// A phone: takes a keyboard and mouse once its user has turned that on,
/// and never shows its screen.
#[derive(Clone, Default)]
struct PhoneHost {
    on: Arc<AtomicBool>,
}

impl RemoteControlHost for PhoneHost {
    fn can_show_screen(&self) -> bool {
        false
    }
    fn input_only_blocked(&self) -> Option<String> {
        (!self.on.load(Ordering::Relaxed)).then(|| "turn it on there".to_string())
    }
    fn inject(&self, _event: InputEventKind) {}
    fn start_capture(&self) -> Option<mpsc::Receiver<Vec<u8>>> {
        None
    }
    fn stop_capture(&self) {}
}

/// The next event of A's that `wanted` picks out, while B's must never be a
/// question for its user unless `b_may_be_asked`.
async fn next_of_a(a: &mut EngineHandle, b: &mut EngineHandle, what: &str, b_may_be_asked: bool, wanted: impl Fn(&SyncEvent) -> bool) -> SyncEvent {
    let deadline = tokio::time::sleep(Duration::from_secs(10));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => panic!("A never saw {what}"),
            Some(ev) = a.events.recv() => if wanted(&ev) { return ev },
            Some(ev) = b.events.recv() => if let SyncEvent::RemoteControlRequested { peer_id, .. } = ev {
                assert!(b_may_be_asked, "the phone's user was asked about something it can't do");
                b.send_command(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: peer_id, accept: true });
            }
        }
    }
}

#[tokio::test]
async fn a_phone_takes_input_once_turned_on_but_never_shows_its_screen() {
    let (a_identity, b_identity) = (Identity::generate(), Identity::generate());
    let (a_id, b_id) = (a_identity.device_id(), b_identity.device_id());
    let phone = PhoneHost::default();
    let mut a = make_engine("PhoneTestPc", a_identity, &b_id, "Phone", Arc::new(FakeRemoteControlHost::default())).await.expect("start engine A");
    let mut b = make_engine("Phone", b_identity, &a_id, "PhoneTestPc", Arc::new(phone.clone())).await.expect("start engine B");
    connect_both(&mut a, &mut b).await;
    let request = |screen| EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen };
    let declined = |ev: &SyncEvent| matches!(ev, SyncEvent::RemoteControlDeclined { .. });

    // Turned off there: A hears why, and nobody is asked.
    a.send_command(request(false));
    let ended = next_of_a(&mut a, &mut b, "why the phone won't", false, |ev| matches!(ev, SyncEvent::RemoteControlSessionEnded { .. })).await;
    let SyncEvent::RemoteControlSessionEnded { reason, .. } = ended else { unreachable!() };
    assert_eq!(reason.as_deref(), Some("Phone can't use Glide: turn it on there"));

    // Turned on: A is told, and asks again.
    phone.on.store(true, Ordering::Relaxed);
    b.send_command(EngineCommand::AnnounceInputSharingReady { peer_crypto_id: None });
    next_of_a(&mut a, &mut b, "that the phone is ready", false, |ev| matches!(ev, SyncEvent::InputSharingReady { peer_id } if *peer_id == b_id)).await;

    // Its screen is still not on offer, whatever its user would say.
    a.send_command(request(true));
    next_of_a(&mut a, &mut b, "the screen declined", false, declined).await;

    a.send_command(request(false));
    next_of_a(&mut a, &mut b, "the session", true, |ev| matches!(ev, SyncEvent::RemoteControlSessionStarted { screen: false, .. })).await;

    a.shutdown();
    b.shutdown();
}

/// Glide has a yes of its own. Allowing it starts the session, is remembered
/// without asking again, and never lets the same device see the screen —
/// even when it asks for that while the question about Glide is still up.
/// Turning it off ends the session with a reason, turning it on invites the
/// other device back, and the layouts travel both ways.
#[tokio::test]
async fn glide_is_allowed_apart_from_the_screen_and_can_be_turned_off() {
    let (a_identity, b_identity) = (Identity::generate(), Identity::generate());
    let (a_id, b_id) = (a_identity.device_id(), b_identity.device_id());
    let mut a = make_engine("GlideA", a_identity, &b_id, "GlideB", Arc::new(FakeRemoteControlHost::default())).await.expect("start engine A");
    let mut b = make_engine("GlideB", b_identity, &a_id, "GlideA", Arc::new(FakeRemoteControlHost::default())).await.expect("start engine B");
    connect_both(&mut a, &mut b).await;
    let request = |screen| EngineCommand::RequestRemoteControl { peer_crypto_id: b_id.clone(), screen };
    async fn next(engine: &mut EngineHandle, what: &str, wanted: impl Fn(&SyncEvent) -> bool) -> SyncEvent {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let event = engine.events.recv().await.expect("engine running");
                if wanted(&event) {
                    return event;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("never saw {what}"))
    }

    // Not allowed yet: the layout arrives, marked so.
    a.send_command(EngineCommand::SendGlideLayout { peer_crypto_id: b_id.clone(), edge: Some(ScreenEdge::Right), changed_at: 5 });
    next(&mut b, "the layout, not allowed", |ev| {
        matches!(ev, SyncEvent::GlideLayoutReceived { edge: Some(ScreenEdge::Right), changed_at: 5, allowed: false, .. })
    })
    .await;

    // Glide asked for, then the screen; only Glide is said yes to.
    a.send_command(request(false));
    next(&mut b, "the Glide question", |ev| matches!(ev, SyncEvent::RemoteControlRequested { screen: false, .. })).await;
    a.send_command(request(true));
    next(&mut b, "the screen question", |ev| matches!(ev, SyncEvent::RemoteControlRequested { screen: true, .. })).await;
    b.send_command(EngineCommand::RespondToGlideRequest { peer_crypto_id: a_id.clone(), accept: true });
    next(&mut b, "Glide allowed", |ev| matches!(ev, SyncEvent::GlideAllowedChanged { allowed: true, .. })).await;
    b.send_command(EngineCommand::RespondToRemoteControlRequest { peer_crypto_id: a_id.clone(), accept: false });
    let declined = next(&mut a, "the screen declined", |ev| {
        matches!(ev, SyncEvent::RemoteControlDeclined { .. } | SyncEvent::RemoteControlSessionStarted { .. })
    })
    .await;
    assert!(matches!(declined, SyncEvent::RemoteControlDeclined { screen: true, .. }), "{declined:?}");

    // Remembered: no question this time, and the screen still asks.
    a.send_command(request(false));
    next(&mut a, "the remembered yes", |ev| matches!(ev, SyncEvent::RemoteControlSessionStarted { screen: false, .. })).await;
    a.send_command(EngineCommand::SendGlideLayout { peer_crypto_id: b_id.clone(), edge: None, changed_at: 6 });
    next(&mut b, "the layout, allowed, unasked", |ev| {
        assert!(!matches!(ev, SyncEvent::RemoteControlRequested { .. }), "asked again");
        matches!(ev, SyncEvent::GlideLayoutReceived { edge: None, changed_at: 6, allowed: true, .. })
    })
    .await;
    b.send_command(EngineCommand::AnswerGlideLayout { peer_crypto_id: a_id.clone(), changed_at: 6, outcome: GlideLayoutOutcome::Linked });
    next(&mut a, "the answer", |ev| matches!(ev, SyncEvent::GlideLayoutAnswered { changed_at: 6, outcome: GlideLayoutOutcome::Linked, .. })).await;

    // Off: the session ends with why, and a new request isn't put to anyone.
    b.send_command(EngineCommand::SetGlideEnabled(false));
    let why = |ev: &SyncEvent| matches!(ev, SyncEvent::RemoteControlSessionEnded { reason: Some(reason), screen: false, .. } if reason == "Glide is turned off on GlideB");
    next(&mut a, "why it ended", why).await;
    a.send_command(request(false));
    next(&mut a, "why it can't start", why).await;
    b.send_command(EngineCommand::SetGlideEnabled(true));
    next(&mut a, "the invitation back", |ev| matches!(ev, SyncEvent::InputSharingReady { .. })).await;

    // No longer allowed: ended, and asked about again.
    a.send_command(request(false));
    next(&mut a, "the session back", |ev| matches!(ev, SyncEvent::RemoteControlSessionStarted { screen: false, .. })).await;
    b.send_command(EngineCommand::SetGlideAllowed { peer_crypto_id: a_id.clone(), allowed: false });
    next(&mut a, "the session ended", |ev| matches!(ev, SyncEvent::RemoteControlSessionEnded { reason: Some(_), .. })).await;
    a.send_command(request(false));
    next(&mut b, "the question again", |ev| matches!(ev, SyncEvent::RemoteControlRequested { screen: false, .. })).await;

    a.shutdown();
    b.shutdown();
}
