//! Glide — keyboard-and-mouse sharing as a Continuity window shows and
//! arranges it: which device sits at which edge of this screen, keeping the
//! computer on the other side's layout facing this one's, and what each
//! placed device is up to. The sharing itself is in `input_share/`.
//!
//! **Linked layouts.** Placing a computer on the right here places this one
//! on the left there, and moving or removing either moves the other. Each
//! side keeps its own layout, in `settings.json`, with when each entry last
//! changed; on every change and every connection it tells the other
//! (`EngineCommand::SendGlideLayout`), and the newer of the two entries
//! wins. A layout is only followed from a computer this one's user allows
//! Glide, and never pushes another device off its edge.

use super::*;
use continuity_proto::GlideLayoutOutcome;

/// What a device placed at an edge is up to.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GlideState {
    /// The cursor crosses over to it.
    Ready,
    /// This computer's mouse and keyboard are over there right now.
    Over,
    /// Ready, but the other computer's own layout couldn't follow:
    /// something else is at its facing edge.
    OneWay,
    /// Asked; nobody there has answered yet.
    Waiting,
    /// Somebody there said no. Not asked again until this user does.
    Declined,
    /// It can't, for the reason in `glide_detail`.
    Blocked,
    /// Its screen is open in the viewer, which has the mouse meanwhile.
    Paused,
    NotConnected,
}

/// When the edge of this screen lights up as the mouse crosses it (see
/// cue.rs).
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum GlideCue {
    Always,
    /// The first `CUES_SHOWN` times for each device, each way: enough to
    /// learn what it means, then out of the way.
    #[default]
    FirstFew,
    Never,
}

impl GlideCue {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

const CUES_SHOWN: u32 = 3;

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(default)]
pub struct CueCounts {
    /// This computer's mouse going over there.
    pub leaving: u32,
    /// Its mouse arriving here.
    pub arriving: u32,
}

/// What the input sharing knows, as it last said (`InputShare::report`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GlideReport {
    /// The peer the mouse and keyboard are over at.
    pub over: Option<String>,
    /// Peers with a session up.
    pub ready: HashSet<String>,
    /// Peers whose screen this computer has open.
    pub paused: HashSet<String>,
    pub declined: HashSet<String>,
    /// Why a peer can't, by peer.
    pub blocked: HashMap<String, String>,
    /// Why this computer's own mouse and keyboard can't be watched.
    pub problem: Option<String>,
}

/// What's known about the other side of each layout entry. In memory only:
/// every connection says it again.
#[derive(Default)]
pub(super) struct Links {
    /// What became of this side's latest layout over there.
    outcomes: HashMap<String, GlideLayoutOutcome>,
    /// A peer's layout that couldn't be followed when it came — not allowed
    /// yet, or its edge taken.
    unfollowed: HashMap<String, (Option<ScreenEdge>, u64)>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The first protocol version whose computers keep their layouts linked.
const LINKED_LAYOUT_VERSION: u32 = 6;

impl AppSettings {
    /// Records `device` at `edge` as of `changed_at`.
    fn put_glide(&mut self, device: &str, edge: Option<ScreenEdge>, changed_at: u64) {
        match edge {
            Some(edge) => self.shared_edges.insert(device.to_string(), edge),
            None => self.shared_edges.remove(device),
        };
        self.glide_changed.insert(device.to_string(), changed_at);
    }

    /// The user here places `device` at `edge`. A device already there
    /// trades places with it, or comes off the layout if `device` wasn't on
    /// it. Returns every device whose entry changed.
    fn place(&mut self, device: &str, edge: Option<ScreenEdge>, now: u64) -> Vec<String> {
        let before = self.shared_edges.get(device).copied();
        if before == edge {
            return Vec::new();
        }
        let displaced = self.shared_edges.iter().find(|(id, at)| Some(**at) == edge && *id != device).map(|(id, _)| id.clone());
        // Later than the entry it replaces even if the other computer's
        // clock, which may have set that, runs ahead of this one's.
        let later = |settings: &Self, id: &str| now.max(settings.glide_changed.get(id).map_or(0, |at| at.saturating_add(1)));
        let at = later(self, device);
        self.put_glide(device, edge, at);
        let mut changed = vec![device.to_string()];
        if let Some(other) = displaced {
            let at = later(self, &other);
            self.put_glide(&other, before, at);
            changed.push(other);
        }
        changed
    }

    /// Follows `peer` having placed this computer at `edge` of its screen.
    /// `None`: this side's entry is the newer one, which the peer follows.
    fn follow(&mut self, peer: &str, edge: Option<ScreenEdge>, changed_at: u64) -> Option<GlideLayoutOutcome> {
        let wanted = edge.map(ScreenEdge::opposite);
        let current = self.shared_edges.get(peer).copied();
        let ours = self.glide_changed.get(peer).copied().or(current.map(|_| 0));
        if current == wanted {
            if ours.map_or(true, |ours| changed_at > ours) {
                self.glide_changed.insert(peer.to_string(), changed_at);
            }
            return Some(GlideLayoutOutcome::Linked);
        }
        if ours.is_some_and(|ours| ours >= changed_at) {
            return None;
        }
        if wanted.is_some() && self.shared_edges.iter().any(|(id, at)| Some(*at) == wanted && id != peer) {
            return Some(GlideLayoutOutcome::EdgeTaken);
        }
        self.put_glide(peer, wanted, changed_at);
        Some(GlideLayoutOutcome::Linked)
    }
}

impl ControlState {
    /// Whether this computer can draw over other apps, which the cue needs.
    /// A Wayland app can't put a window at a screen's edge.
    pub(super) fn can_show_cues() -> bool {
        Self::can_share_input() && !cfg!(target_os = "linux")
    }

    /// Choosing First few times starts the count again.
    pub(super) fn set_glide_cue(&self, cue: GlideCue) -> Result<(), String> {
        if !Self::can_show_cues() {
            return Err("This computer can't light up the edge of the screen.".to_string());
        }
        self.change_settings(|settings| {
            if settings.glide_cue != cue {
                settings.glide_cues_shown.clear();
            }
            settings.glide_cue = cue;
        })?;
        self.bump();
        Ok(())
    }

    /// The mouse is crossing to `peer`, or from it: whether the edge lights
    /// up, and if so whether it says what's going on as well (only ever the
    /// first few times). Counts it as shown.
    #[cfg_attr(any(not(feature = "remote-control"), target_os = "linux"), allow(dead_code))]
    pub fn take_cue(&self, peer: &str, arriving: bool) -> Option<bool> {
        let cue = self.settings.lock().unwrap().glide_cue;
        if cue == GlideCue::Never {
            return None;
        }
        let mut new = false;
        let counted = self.change_settings(|settings| {
            let counts = settings.glide_cues_shown.get(peer).copied().unwrap_or_default();
            new = if arriving { counts.arriving } else { counts.leaving } < CUES_SHOWN;
            if new {
                let counts = settings.glide_cues_shown.entry(peer.to_string()).or_default();
                *(if arriving { &mut counts.arriving } else { &mut counts.leaving }) += 1;
            }
        });
        if let Err(e) = counted {
            tracing::debug!("couldn't count a Glide cue: {e}");
        }
        (new || cue == GlideCue::Always).then_some(new)
    }

    /// The edge another computer's mouse just arrived at, from where it put
    /// the pointer (0 to 1 each way), and the device placed there. In a
    /// corner, the edge with a device wins.
    #[cfg_attr(any(not(feature = "remote-control"), target_os = "linux"), allow(dead_code))]
    pub fn arrival_edge(&self, x: f64, y: f64) -> Option<(ScreenEdge, Option<String>)> {
        let near = |gap: f64| gap < 0.02;
        let mut edges = vec![(x, ScreenEdge::Left), (1.0 - x, ScreenEdge::Right), (y, ScreenEdge::Top), (1.0 - y, ScreenEdge::Bottom)];
        edges.retain(|(gap, _)| near(*gap));
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let placed = self.active_edges();
        let at = |edge: ScreenEdge| placed.iter().find(|(_, at)| **at == edge).map(|(id, _)| id.clone());
        let taken = edges.iter().find_map(|(_, edge)| Some((*edge, Some(at(*edge)?))));
        taken.or_else(|| edges.first().map(|(_, edge)| (*edge, None)))
    }

    /// Which edge each device is placed at right now — none while Glide is
    /// off, which keeps the layout for later.
    #[cfg_attr(not(feature = "remote-control"), allow(dead_code))]
    pub fn active_edges(&self) -> HashMap<String, ScreenEdge> {
        let settings = self.settings.lock().unwrap();
        if settings.glide_off { HashMap::new() } else { settings.shared_edges.clone() }
    }

    pub fn glide_enabled(&self) -> bool {
        !self.settings.lock().unwrap().glide_off
    }

    /// Whether `peer_id` may come here with its keyboard and mouse.
    pub fn glide_allowed(&self, peer_id: &str) -> bool {
        TrustStore::load(self.trust_path.clone()).is_ok_and(|trust| trust.is_glide_allowed(peer_id))
    }

    /// Takes in what the input sharing says; windows hear of it only if it
    /// changed.
    #[cfg_attr(not(feature = "remote-control"), allow(dead_code))]
    pub fn set_glide_report(&self, report: GlideReport) {
        let mut live = self.live.lock().unwrap();
        if live.glide == report {
            return;
        }
        live.glide = report;
        live.generation += 1;
        drop(live);
        self.changed.notify_all();
    }

    /// The devices the window has asked to ask again since last time.
    #[cfg_attr(not(feature = "remote-control"), allow(dead_code))]
    pub fn take_glide_asks(&self) -> Vec<String> {
        std::mem::take(&mut self.live.lock().unwrap().glide_asks)
    }

    fn is_phone(&self, peer: &str) -> bool {
        matches!(self.live.lock().unwrap().platforms.get(peer), Some(Platform::Android | Platform::Ios))
    }

    /// Changes the settings with `change` and saves them; nothing changes if
    /// that fails.
    fn change_settings<T>(&self, change: impl FnOnce(&mut AppSettings) -> T) -> Result<T, String> {
        let mut settings = self.settings.lock().unwrap();
        let mut changed = settings.clone();
        let result = change(&mut changed);
        if changed != *settings {
            if let Some(path) = &self.settings_path {
                changed.save(path).map_err(|e| format!("Couldn't save the change: {e}"))?;
            }
            *settings = changed;
        }
        Ok(result)
    }

    fn glide_changed(&self) {
        if let Some(callback) = self.shared_edges_changed.lock().unwrap().as_ref() {
            callback();
        }
        self.bump();
    }

    pub(super) fn set_glide_enabled(&self, enabled: bool, commands: &UnboundedSender<EngineCommand>) -> Result<(), String> {
        if !Self::can_share_input() {
            return Err("This build of Continuity doesn't have Glide.".to_string());
        }
        self.change_settings(|settings| settings.glide_off = !enabled)?;
        let _ = commands.send(EngineCommand::SetGlideEnabled(enabled));
        self.glide_changed();
        Ok(())
    }

    /// Places `device` at `edge` (or takes it off) and saves it. Only a
    /// paired device, and only where sharing is possible at all. Placing a
    /// computer also allows it Glide, since its layout will face this one's
    /// and its mouse come here the same way; the window says so.
    pub(super) fn set_shared_edge(&self, device: &str, edge: Option<ScreenEdge>, commands: &UnboundedSender<EngineCommand>) -> Result<(), String> {
        if !Self::can_share_input() {
            return Err("Glide isn't available on this computer.".to_string());
        }
        let trust = TrustStore::load(self.trust_path.clone()).map_err(|e| format!("couldn't read the paired devices: {e}"))?;
        if !trust.is_trusted(device) {
            return Err("That device isn't paired.".to_string());
        }
        let changed = self.change_settings(|settings| settings.place(device, edge, now_ms()))?;
        for peer in &changed {
            self.live.lock().unwrap().links.outcomes.remove(peer);
            self.send_layout(peer, commands);
        }
        if edge.is_some() && !self.is_phone(device) && !trust.is_glide_allowed(device) {
            let _ = commands.send(EngineCommand::SetGlideAllowed { peer_crypto_id: device.to_string(), allowed: true });
        }
        // An edge may have come free for a computer that wanted it.
        self.follow_waiting(None, commands);
        self.glide_changed();
        Ok(())
    }

    pub(super) fn glide_setup_seen(&self) -> Result<(), String> {
        self.change_settings(|settings| settings.glide_setup_seen = true)?;
        self.bump();
        Ok(())
    }

    pub(super) fn ask_for_glide(&self, device: &str) {
        self.live.lock().unwrap().glide_asks.push(device.to_string());
        self.glide_changed();
    }

    /// Tells `peer` where it's placed here, if it has ever been.
    fn send_layout(&self, peer: &str, commands: &UnboundedSender<EngineCommand>) {
        if self.is_phone(peer) {
            return;
        }
        let (edge, changed_at) = {
            let settings = self.settings.lock().unwrap();
            (settings.shared_edges.get(peer).copied(), settings.glide_changed.get(peer).copied())
        };
        if edge.is_none() && changed_at.is_none() {
            return;
        }
        let _ = commands.send(EngineCommand::SendGlideLayout { peer_crypto_id: peer.to_string(), edge, changed_at: changed_at.unwrap_or(0) });
    }

    /// Follows a peer's layout and answers it. Whether anything here moved.
    fn follow_layout(&self, peer: &str, edge: Option<ScreenEdge>, changed_at: u64, commands: &UnboundedSender<EngineCommand>) -> bool {
        let before = self.settings.lock().unwrap().shared_edges.get(peer).copied();
        let outcome = match self.change_settings(|settings| settings.follow(peer, edge, changed_at)) {
            Ok(outcome) => outcome,
            Err(e) => return { tracing::warn!("couldn't follow a computer's Glide layout: {e}"); false },
        };
        {
            let mut live = self.live.lock().unwrap();
            if outcome == Some(GlideLayoutOutcome::EdgeTaken) {
                live.links.unfollowed.insert(peer.to_string(), (edge, changed_at));
            } else {
                live.links.unfollowed.remove(peer);
            }
            if outcome == Some(GlideLayoutOutcome::Linked) {
                live.links.outcomes.insert(peer.to_string(), GlideLayoutOutcome::Linked);
            }
        }
        if let Some(outcome) = outcome {
            let _ = commands.send(EngineCommand::AnswerGlideLayout { peer_crypto_id: peer.to_string(), changed_at, outcome });
        }
        before != self.settings.lock().unwrap().shared_edges.get(peer).copied()
    }

    /// Tries the layouts that couldn't be followed before again: `only`
    /// one peer's, or all from peers allowed Glide.
    fn follow_waiting(&self, only: Option<&str>, commands: &UnboundedSender<EngineCommand>) -> bool {
        let waiting: Vec<(String, (Option<ScreenEdge>, u64))> = {
            let live = self.live.lock().unwrap();
            live.links.unfollowed.iter().filter(|(peer, _)| only.map_or(true, |only| only == peer.as_str())).map(|(peer, layout)| (peer.clone(), *layout)).collect()
        };
        let mut moved = false;
        for (peer, (edge, changed_at)) in waiting {
            if only.is_some() || self.glide_allowed(&peer) {
                moved |= self.follow_layout(&peer, edge, changed_at, commands);
            }
        }
        moved
    }

    /// The layout's half of an engine event. After `observe`, which keeps
    /// the platforms this goes by.
    pub fn observe_glide(&self, event: &SyncEvent, commands: &UnboundedSender<EngineCommand>) {
        if !Self::can_share_input() {
            return;
        }
        let moved = match event {
            SyncEvent::Connected { peer } => {
                let mut live = self.live.lock().unwrap();
                live.links.outcomes.remove(&peer.id);
                live.links.unfollowed.remove(&peer.id);
                if peer.protocol_version >= LINKED_LAYOUT_VERSION {
                    live.unlinked.remove(&peer.id);
                } else {
                    live.unlinked.insert(peer.id.clone());
                }
                drop(live);
                self.send_layout(&peer.id, commands);
                false
            }
            SyncEvent::GlideLayoutReceived { peer_id, edge, changed_at, allowed: true } => self.follow_layout(peer_id, *edge, *changed_at, commands),
            SyncEvent::GlideLayoutReceived { peer_id, edge, changed_at, allowed: false } => {
                // Kept for when its user is allowed (see below).
                self.live.lock().unwrap().links.unfollowed.insert(peer_id.clone(), (*edge, *changed_at));
                let _ = commands.send(EngineCommand::AnswerGlideLayout {
                    peer_crypto_id: peer_id.clone(),
                    changed_at: *changed_at,
                    outcome: GlideLayoutOutcome::NotAllowed,
                });
                false
            }
            SyncEvent::GlideAllowedChanged { peer_id, allowed: true } => self.follow_waiting(Some(peer_id), commands),
            SyncEvent::GlideLayoutAnswered { peer_id, changed_at, outcome } => {
                // An answer to an older layout than the latest says nothing.
                if self.settings.lock().unwrap().glide_changed.get(peer_id).copied().unwrap_or(0) == *changed_at {
                    self.live.lock().unwrap().links.outcomes.insert(peer_id.clone(), *outcome);
                    self.bump();
                }
                false
            }
            // Forgotten with the device, either way round.
            SyncEvent::WasRevoked { peer_id, .. } => self.forget_glide(Some(peer_id)),
            SyncEvent::WasReset => self.forget_glide(None),
            _ => false,
        };
        if moved {
            self.glide_changed();
        }
    }

    fn forget_glide(&self, device: Option<&str>) -> bool {
        self.change_settings(|settings| match device {
            Some(device) => {
                settings.glide_changed.remove(device);
                settings.shared_edges.remove(device).is_some()
            }
            None => {
                settings.glide_changed.clear();
                !std::mem::take(&mut settings.shared_edges).is_empty()
            }
        })
        .unwrap_or_else(|e| {
            tracing::warn!("couldn't forget a device's place: {e}");
            false
        })
    }
}

/// What the window shows for a placed device, and the line that goes with it.
pub(super) fn state_of(live: &Live, id: &str, name: &str, connected: bool) -> (GlideState, Option<String>) {
    let report = &live.glide;
    if !connected {
        return (GlideState::NotConnected, None);
    }
    if report.over.as_deref() == Some(id) {
        return (GlideState::Over, None);
    }
    if report.paused.contains(id) {
        return (GlideState::Paused, None);
    }
    if let Some(why) = report.blocked.get(id) {
        return (GlideState::Blocked, Some(why.clone()));
    }
    if report.declined.contains(id) {
        return (GlideState::Declined, None);
    }
    if !report.ready.contains(id) {
        return (GlideState::Waiting, None);
    }
    if live.links.outcomes.get(id) == Some(&GlideLayoutOutcome::EdgeTaken) {
        return (GlideState::OneWay, None);
    }
    let phone = matches!(live.platforms.get(id), Some(Platform::Android | Platform::Ios));
    let older = live.unlinked.contains(id) && !phone;
    (GlideState::Ready, older.then(|| format!("{name} has an older Continuity: to come back here with its own mouse, place this computer there too.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ScreenEdge::*;

    fn placed(entries: &[(&str, ScreenEdge, u64)]) -> AppSettings {
        let mut settings = AppSettings::default();
        for (id, edge, at) in entries {
            settings.put_glide(id, Some(*edge), *at);
        }
        settings
    }

    #[test]
    fn placing_on_a_taken_edge_trades_places_or_takes_the_other_off() {
        let mut s = placed(&[("pc", Right, 1), ("linux", Left, 1)]);
        assert_eq!(s.place("pc", Some(Left), 10), ["pc", "linux"]);
        assert_eq!((s.shared_edges["pc"], s.shared_edges["linux"]), (Left, Right));
        assert_eq!(s.place("new", Some(Left), 11), ["new", "pc"]);
        assert_eq!(s.shared_edges.get("pc"), None);
        assert_eq!(s.glide_changed["pc"], 11, "its removal is remembered, to tell it");
        assert!(s.place("new", Some(Left), 12).is_empty(), "nothing changed");
    }

    #[test]
    fn a_change_is_later_than_what_it_replaces_whatever_the_clocks_say() {
        let mut s = placed(&[("pc", Right, 1_000)]);
        s.place("pc", Some(Top), 5);
        assert_eq!(s.glide_changed["pc"], 1_001);
    }

    #[test]
    fn the_newer_side_of_a_layout_wins() {
        let mut s = AppSettings::default();
        assert_eq!(s.follow("mac", Some(Right), 5), Some(GlideLayoutOutcome::Linked));
        assert_eq!(s.shared_edges["mac"], Left, "the facing edge");
        assert_eq!(s.follow("mac", Some(Top), 4), None, "older: ours stands");
        assert_eq!(s.shared_edges["mac"], Left);
        assert_eq!(s.follow("mac", Some(Top), 6), Some(GlideLayoutOutcome::Linked));
        assert_eq!(s.shared_edges["mac"], Bottom);
        assert_eq!(s.follow("mac", None, 7), Some(GlideLayoutOutcome::Linked));
        assert!(s.shared_edges.is_empty(), "taken off there, off here");
        assert_eq!(s.follow("mac", Some(Right), 6), None, "and an old one doesn't bring it back");
    }

    #[test]
    fn following_never_pushes_another_device_off() {
        let mut s = placed(&[("linux", Left, 1)]);
        assert_eq!(s.follow("mac", Some(Right), 5), Some(GlideLayoutOutcome::EdgeTaken));
        assert_eq!(s.shared_edges.len(), 1);
        assert!(!s.glide_changed.contains_key("mac"), "not taken as followed");
        s.place("linux", None, 6);
        assert_eq!(s.follow("mac", Some(Right), 5), Some(GlideLayoutOutcome::Linked));
    }

    #[test]
    fn layouts_from_before_linking_are_left_as_they_were() {
        let mut s = AppSettings::default();
        s.shared_edges.insert("mac".into(), Top);
        assert_eq!(s.follow("mac", Some(Right), 0), None);
        assert_eq!(s.shared_edges["mac"], Top);
        assert_eq!(AppSettings::default().follow("mac", Some(Right), 0), Some(GlideLayoutOutcome::Linked), "nothing here: followed");
    }

    /// Two computers' settings passing each other's messages.
    #[test]
    fn two_computers_that_changed_apart_agree_once_they_meet() {
        let (mut a, mut b) = (placed(&[("b", Right, 1)]), placed(&[("a", Left, 1)]));
        a.place("b", Some(Top), 50);
        b.place("a", Some(Right), 60);
        let from_a = (a.shared_edges.get("b").copied(), a.glide_changed["b"]);
        let from_b = (b.shared_edges.get("a").copied(), b.glide_changed["a"]);
        assert_eq!(b.follow("a", from_a.0, from_a.1), None);
        assert_eq!(a.follow("b", from_b.0, from_b.1), Some(GlideLayoutOutcome::Linked));
        assert_eq!((a.shared_edges["b"], b.shared_edges["a"]), (Left, Right));
    }

    /// One computer: its control state and the commands it has sent.
    struct Computer {
        id: &'static str,
        control: Arc<ControlState>,
        commands: UnboundedSender<EngineCommand>,
        sent: tokio::sync::mpsc::UnboundedReceiver<EngineCommand>,
        trust: PathBuf,
        _dir: tempfile::TempDir,
    }

    fn computer(id: &'static str, peers: &[&str]) -> Computer {
        let dir = tempfile::tempdir().unwrap();
        let trust = dir.path().join("trust.json");
        let mut store = TrustStore::load(trust.clone()).unwrap();
        for peer in peers {
            store.trust(continuity_crypto::TrustedDevice { id: peer.to_string(), name: peer.to_string(), paired_at_unix: 0 }).unwrap();
        }
        let device = ThisDevice { name: id.into(), id: id.into(), platform: Platform::MacOs, version: String::new() };
        let control = ControlState::new(device, trust.clone(), dir.path().into(), None, Some(dir.path().join("settings.json")), AppSettings::default());
        let (commands, sent) = tokio::sync::mpsc::unbounded_channel();
        Computer { id, control, commands, sent, trust, _dir: dir }
    }

    impl Computer {
        fn sees(&self, event: SyncEvent) {
            self.control.observe(&event);
            self.control.observe_glide(&event, &self.commands);
        }

        fn meets(&self, peer: &str, protocol_version: u32) {
            let peer = continuity_proto::DeviceInfo { id: peer.into(), name: peer.into(), platform: Platform::Windows, protocol_version };
            self.sees(SyncEvent::Connected { peer });
        }

        fn allow(&self, peer: &str) {
            TrustStore::load(self.trust.clone()).unwrap().set_glide_allowed(peer, true).unwrap();
            self.sees(SyncEvent::GlideAllowedChanged { peer_id: peer.into(), allowed: true });
        }

        fn place(&self, device: &str, edge: Option<ScreenEdge>) {
            self.control.apply(ControlOp::SetSharedEdge { device: device.into(), edge }, &self.commands).unwrap();
        }

        fn at(&self, device: &str) -> Option<ScreenEdge> {
            self.control.active_edges().get(device).copied()
        }
    }

    /// What the engines do: carry each side's commands over as the other's
    /// events, until neither has anything more to say.
    fn exchange(a: &mut Computer, b: &mut Computer) {
        for _ in 0..50 {
            let mut quiet = true;
            for swap in [false, true] {
                let (from, to) = if swap { (&mut *b, &mut *a) } else { (&mut *a, &mut *b) };
                while let Ok(command) = from.sent.try_recv() {
                    quiet = false;
                    let peer_id = from.id.to_string();
                    match command {
                        EngineCommand::SendGlideLayout { peer_crypto_id, edge, changed_at } if peer_crypto_id == to.id => {
                            let allowed = to.control.glide_allowed(from.id);
                            to.sees(SyncEvent::GlideLayoutReceived { peer_id, edge, changed_at, allowed });
                        }
                        EngineCommand::AnswerGlideLayout { peer_crypto_id, changed_at, outcome } if peer_crypto_id == to.id => {
                            to.sees(SyncEvent::GlideLayoutAnswered { peer_id, changed_at, outcome });
                        }
                        EngineCommand::SetGlideAllowed { peer_crypto_id, allowed: true } => from.allow(&peer_crypto_id),
                        _ => {}
                    }
                }
            }
            if quiet {
                return;
            }
        }
        panic!("the two computers never stopped talking about their layouts");
    }

    #[test]
    #[cfg(all(feature = "remote-control", not(target_os = "linux")))]
    fn the_cue_shows_the_first_few_times_unless_told_otherwise() {
        let a = computer("a", &["b", "c"]);
        let cues = |peer: &str, arriving| (0..5).map(|_| a.control.take_cue(peer, arriving)).collect::<Vec<_>>();
        let choose = |cue| a.control.apply(ControlOp::SetGlideCue { cue }, &a.commands).unwrap();
        let (shown, over) = (Some(true), None);
        assert_eq!(a.control.status().glide_cue, Some(GlideCue::FirstFew));
        assert_eq!(cues("b", false), [shown, shown, shown, over, over]);
        assert_eq!(cues("b", true), [shown, shown, shown, over, over], "its mouse coming here is counted apart");
        assert_eq!(cues("c", false), [shown, shown, shown, over, over], "and so is each device");
        choose(GlideCue::FirstFew);
        assert_eq!(cues("b", false), [over; 5], "choosing what's already chosen changes nothing");

        choose(GlideCue::Always);
        assert_eq!(cues("b", false), [shown, shown, shown, Some(false), Some(false)], "always the glow, the label only at first");
        choose(GlideCue::Never);
        assert_eq!(cues("b", false), [over; 5]);
        choose(GlideCue::FirstFew);
        assert_eq!(cues("b", false)[0], shown, "chosen again, it starts again");

        let saved = AppSettings::load(&a.trust.with_file_name("settings.json"));
        assert_eq!(saved.glide_cues_shown["b"], CueCounts { leaving: 3, arriving: 0 });
        a.control.forget_records(Some("b"));
        assert_eq!(cues("b", false)[0], shown, "forgotten with its device");
    }

    #[test]
    #[cfg(feature = "remote-control")]
    fn a_mouse_arrives_at_the_edge_its_computer_is_placed_at() {
        let a = computer("a", &["b"]);
        assert_eq!(a.control.arrival_edge(0.003, 0.4), Some((Left, None)));
        assert_eq!(a.control.arrival_edge(0.5, 0.5), None, "not at an edge");
        a.place("b", Some(Left));
        assert_eq!(a.control.arrival_edge(0.003, 0.0), Some((Left, Some("b".to_string()))), "in the corner, not the top");
        assert_eq!(a.control.arrival_edge(0.4, 0.998), Some((Bottom, None)));
    }

    fn ready(computer: &Computer, peer: &str) -> GlideState {
        computer.control.set_glide_report(GlideReport { ready: HashSet::from([peer.to_string()]), ..Default::default() });
        computer.control.status().devices.iter().find(|d| d.id == peer).unwrap().glide_state.unwrap()
    }

    #[test]
    fn a_layout_waits_for_a_yes_then_follows_every_change_either_way() {
        if !ControlState::can_share_input() {
            return;
        }
        let (mut a, mut b) = (computer("a", &["b"]), computer("b", &["a"]));
        a.meets("b", 6);
        b.meets("a", 6);
        a.place("b", Some(Right));
        exchange(&mut a, &mut b);
        assert_eq!(b.at("a"), None, "nobody there has said yes");
        assert!(a.control.glide_allowed("b"), "placing it lets it come here");

        b.allow("a");
        exchange(&mut a, &mut b);
        assert_eq!(b.at("a"), Some(Left));
        assert_eq!(ready(&a, "b"), GlideState::Ready);

        b.place("a", Some(Top));
        exchange(&mut a, &mut b);
        assert_eq!(a.at("b"), Some(Bottom), "moved there, moved here");
        b.place("a", None);
        exchange(&mut a, &mut b);
        assert_eq!(a.at("b"), None, "taken off there, off here");
    }

    #[test]
    fn a_taken_edge_works_one_way_until_it_comes_free() {
        if !ControlState::can_share_input() {
            return;
        }
        let (mut a, mut b) = (computer("a", &["b"]), computer("b", &["a", "linux"]));
        b.allow("a");
        b.place("linux", Some(Left));
        a.meets("b", 6);
        b.meets("a", 6);
        a.place("b", Some(Right));
        exchange(&mut a, &mut b);
        assert_eq!((b.at("a"), b.at("linux")), (None, Some(Left)));
        assert_eq!(ready(&a, "b"), GlideState::OneWay);

        b.place("linux", Some(Right));
        exchange(&mut a, &mut b);
        assert_eq!(b.at("a"), Some(Left), "its edge came free");
        assert_eq!(ready(&a, "b"), GlideState::Ready);
    }

    #[test]
    fn turned_off_it_keeps_the_layout_and_an_older_computer_is_pointed_out() {
        if !ControlState::can_share_input() {
            return;
        }
        let a = computer("a", &["b"]);
        a.meets("b", 5);
        a.place("b", Some(Right));
        assert_eq!(ready(&a, "b"), GlideState::Ready);
        assert!(a.control.status().devices[0].glide_detail.as_deref().is_some_and(|d| d.contains("older")));

        a.control.apply(ControlOp::SetGlideEnabled { enabled: false }, &a.commands).unwrap();
        let status = a.control.status();
        assert!(!status.glide_enabled && a.control.active_edges().is_empty());
        assert_eq!((status.devices[0].shared_edge, status.devices[0].glide_state), (Some(Right), None));
        a.control.apply(ControlOp::SetGlideEnabled { enabled: true }, &a.commands).unwrap();
        assert_eq!(a.at("b"), Some(Right));
        a.sees(SyncEvent::WasRevoked { peer_id: "b".into(), peer_name: "b".into() });
        assert_eq!(a.at("b"), None, "forgotten with the device");
    }
}
