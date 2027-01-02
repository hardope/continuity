//! The cue when a mouse crosses between two computers (see input_share/): the
//! edge of the screen it goes through glows for half a second, and the first
//! few times a label says which device the mouse went to and how to get it
//! back. Drawn over whatever is on the screen and never in the way of it: clicks
//! go through, and nothing is shown over a full-screen app.
//!
//! Both computers light up the edge the mouse goes through; only the one
//! whose mouse it is has the label. Whether a cue is due is
//! `ControlState::take_cue`'s to say. macOS and Windows only: on Wayland an app can't put a window at
//! the edge of the screen, and nothing is shown there.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use mac::{full_screen_app_in_front, hide, show};
#[cfg(target_os = "windows")]
pub use self::windows::{full_screen_app_in_front, show};

use continuity_proto::ScreenEdge;
use std::time::Duration;

pub struct Cue {
    pub edge: ScreenEdge,
    /// How far along that edge the mouse crossed, from 0 to 1.
    pub along: f64,
    pub label: Option<String>,
    /// Somewhere on the screen it crossed from, in Windows's own pixels;
    /// `None` is the main screen.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub at: Option<(f64, f64)>,
}

/// How long each part is there, fading in and out included.
pub const GLOW_FOR: Duration = Duration::from_millis(550);
pub const LABEL_FOR: Duration = Duration::from_millis(2200);

/// The glow's depth into the screen, and the label's distance from the edge,
/// at a scale of 1.
const GLOW_DEPTH: f64 = 26.0;
const LABEL_GAP: f64 = 34.0;
/// Around the label's text.
const LABEL_PADDING: (f64, f64) = (16.0, 9.0);

const GLOW: [u8; 3] = [0x60, 0xcd, 0xff];

/// How strong the glow is, from 0 to 1, `depth` of the way in from the edge.
fn glow(depth: f64) -> f64 {
    0.85 * (1.0 - depth.clamp(0.0, 1.0)).powi(2)
}

/// How opaque a part is `at` of the way through its time. Without motion
/// it's simply there and then gone.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn fade(at: f64, motion: bool) -> f64 {
    match at {
        at if !(0.0..1.0).contains(&at) => 0.0,
        _ if !motion => 1.0,
        at if at < 0.15 => at / 0.15,
        at if at > 0.6 => (1.0 - at) / 0.4,
        _ => 1.0,
    }
}

/// Where the glow goes on a screen of this size, and where a label of
/// `label` size does: x, y, width and height from the top left.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn glow_place(edge: ScreenEdge, screen: (f64, f64), scale: f64) -> Place {
    let depth = GLOW_DEPTH * scale;
    match edge {
        ScreenEdge::Left => Place { x: 0.0, y: 0.0, width: depth, height: screen.1 },
        ScreenEdge::Right => Place { x: screen.0 - depth, y: 0.0, width: depth, height: screen.1 },
        ScreenEdge::Top => Place { x: 0.0, y: 0.0, width: screen.0, height: depth },
        ScreenEdge::Bottom => Place { x: 0.0, y: screen.1 - depth, width: screen.0, height: depth },
    }
}

/// Beside where the mouse crossed, kept whole on the screen.
fn label_place(edge: ScreenEdge, along: f64, screen: (f64, f64), label: (f64, f64), scale: f64) -> Place {
    let gap = LABEL_GAP * scale;
    let along = |extent: f64, size: f64| (along.clamp(0.0, 1.0) * extent - size / 2.0).min(extent - size - gap).max(gap);
    let (x, y) = match edge {
        ScreenEdge::Left => (gap, along(screen.1, label.1)),
        ScreenEdge::Right => (screen.0 - label.0 - gap, along(screen.1, label.1)),
        ScreenEdge::Top => (along(screen.0, label.0), gap),
        ScreenEdge::Bottom => (along(screen.0, label.0), screen.1 - label.1 - gap),
    };
    Place { x, y, width: label.0, height: label.1 }
}

pub fn leaving_label(name: &str) -> String {
    format!("Controlling {name}  ·  {} twice to return", crate::CONTROL_KEY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_stays_whole_on_the_screen() {
        let (screen, label) = ((1440.0, 900.0), (300.0, 36.0));
        for edge in [ScreenEdge::Left, ScreenEdge::Right, ScreenEdge::Top, ScreenEdge::Bottom] {
            for along in [0.0, 0.5, 1.0, f64::INFINITY] {
                let at = label_place(edge, along, screen, label, 1.0);
                assert!(at.x >= LABEL_GAP && at.y >= LABEL_GAP, "{edge:?} at {along}: {at:?}");
                assert!(at.x + at.width <= screen.0 - LABEL_GAP && at.y + at.height <= screen.1 - LABEL_GAP, "{edge:?} at {along}: {at:?}");
            }
        }
        assert_eq!(label_place(ScreenEdge::Right, 0.5, screen, label, 1.0).y, 432.0, "beside where it crossed");
    }

    #[test]
    fn a_cue_fades_out_and_ends() {
        assert_eq!(fade(0.0, true), 0.0);
        assert_eq!(fade(0.5, true), 1.0);
        assert!(fade(0.9, true) < 0.5);
        assert_eq!(fade(1.0, true), 0.0);
        assert_eq!(fade(0.0, false), 1.0, "no fading without motion");
        assert_eq!(fade(1.0, false), 0.0);
        assert!(glow(0.0) > glow(0.5) && glow(1.0) == 0.0);
    }
}
