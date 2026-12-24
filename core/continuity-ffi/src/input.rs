//! A computer's keyboard and mouse used on this phone: the engine's
//! `RemoteControlHost` on top of whatever the host app can do (on Android,
//! an accessibility service). The pointer lives here rather than in the host
//! language, because the engine asks where it is right after each move.

use crate::FfiMouseButton;
use continuity_daemon::RemoteControlHost;
use continuity_proto::{InputEventKind, ScreenEdge};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// A screen in pixels, the way it's turned right now.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FfiScreenSize {
    pub width: u32,
    pub height: u32,
}

/// Implemented by the host app to act on a computer's keyboard and mouse.
/// Calls come one at a time, from the engine's threads, and must return
/// quickly.
#[uniffi::export(with_foreign)]
pub trait InputReceiver: Send + Sync {
    /// Why input can't be taken right now (the user hasn't turned it on),
    /// put to follow "<this phone> can't take a keyboard and mouse: ".
    /// `None` when it can.
    fn blocked(&self) -> Option<String>;
    fn screen_size(&self) -> Option<FfiScreenSize>;
    /// The last computer is gone: let go of everything held, hide the pointer.
    fn stop(&self);
    /// The pointer is now here, in whole pixels of `screen_size`.
    fn pointer_moved(&self, x: u32, y: u32);
    fn button(&self, button: FfiMouseButton, down: bool);
    /// How far to scroll, positive towards the bottom right as a finger
    /// dragging the content would move.
    fn scroll(&self, dx: f64, dy: f64);
    /// An Android `KeyEvent.KEYCODE_*`. A held key repeats its `down`.
    fn key(&self, code: u32, down: bool);
}

struct Pointer {
    x: f64,
    y: f64,
    on: FfiScreenSize,
}

pub(crate) struct InputBridge {
    receiver: Arc<dyn InputReceiver>,
    pointer: Mutex<Option<Pointer>>,
}

impl InputBridge {
    pub(crate) fn new(receiver: Arc<dyn InputReceiver>) -> Self {
        Self { receiver, pointer: Mutex::new(None) }
    }

    /// Moves the pointer to what `to` makes of where it is (`x`, `y`, and
    /// the largest of each), kept on the screen. Starts in the middle; a
    /// phone turned since the last move keeps the same relative place.
    fn move_pointer(&self, to: impl FnOnce(f64, f64, f64, f64) -> (f64, f64)) {
        let Some(size) = self.receiver.screen_size().filter(|s| s.width > 1 && s.height > 1) else { return };
        let (max_x, max_y) = (f64::from(size.width - 1), f64::from(size.height - 1));
        let mut pointer = self.pointer.lock().unwrap();
        let (x, y) = match pointer.as_ref() {
            Some(p) if p.on == size => (p.x, p.y),
            Some(p) => (p.x / f64::from(p.on.width - 1) * max_x, p.y / f64::from(p.on.height - 1) * max_y),
            None => (max_x / 2.0, max_y / 2.0),
        };
        let (x, y) = to(x, y, max_x, max_y);
        // From the network: `clamp` lets a NaN through.
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let (x, y) = (x.clamp(0.0, max_x), y.clamp(0.0, max_y));
        *pointer = Some(Pointer { x, y, on: size });
        drop(pointer);
        self.receiver.pointer_moved(x.round() as u32, y.round() as u32);
    }
}

impl RemoteControlHost for InputBridge {
    fn can_show_screen(&self) -> bool {
        false
    }

    fn input_only_blocked(&self) -> Option<String> {
        self.receiver.blocked()
    }

    fn inject(&self, event: InputEventKind) {
        match event {
            InputEventKind::MouseMove { x, y } => self.move_pointer(|_, _, max_x, max_y| (x * max_x, y * max_y)),
            InputEventKind::MouseMoveRelative { dx, dy } => self.move_pointer(|x, y, _, _| (x + dx, y + dy)),
            InputEventKind::MouseButton { button, down } => self.receiver.button(button.into(), down),
            InputEventKind::MouseScroll { delta_x, delta_y } if delta_x.is_finite() && delta_y.is_finite() => {
                self.receiver.scroll(delta_x, delta_y);
            }
            InputEventKind::MouseScroll { .. } => {}
            InputEventKind::KeyDown { code } => self.receiver.key(code, true),
            InputEventKind::KeyUp { code } => self.receiver.key(code, false),
        }
    }

    fn start_capture(&self) -> Option<mpsc::Receiver<Vec<u8>>> {
        None
    }

    fn stop_capture(&self) {}

    fn start_input_only(&self) -> Result<(), String> {
        self.receiver.blocked().map_or(Ok(()), Err)
    }

    fn stop_input_only(&self) {
        *self.pointer.lock().unwrap() = None;
        self.receiver.stop();
    }

    /// The user turned it off, here or in the system's settings.
    fn input_only_failure(&self) -> Option<String> {
        self.receiver.blocked()
    }

    fn screen_size(&self) -> Option<(u32, u32)> {
        self.receiver.screen_size().map(|s| (s.width, s.height))
    }

    fn pointer_at_edge(&self) -> Option<(ScreenEdge, f64)> {
        let pointer = self.pointer.lock().unwrap();
        let p = pointer.as_ref()?;
        let (max_x, max_y) = (f64::from(p.on.width - 1), f64::from(p.on.height - 1));
        // Within a pixel, and sides before top and bottom, as on the desktops.
        if p.x <= 1.0 {
            Some((ScreenEdge::Left, p.y / max_y))
        } else if p.x >= max_x - 1.0 {
            Some((ScreenEdge::Right, p.y / max_y))
        } else if p.y <= 1.0 {
            Some((ScreenEdge::Top, p.x / max_x))
        } else if p.y >= max_y - 1.0 {
            Some((ScreenEdge::Bottom, p.x / max_x))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Phone {
        size: Mutex<FfiScreenSize>,
        at: Mutex<Vec<(u32, u32)>>,
    }

    impl InputReceiver for Phone {
        fn blocked(&self) -> Option<String> {
            None
        }
        fn screen_size(&self) -> Option<FfiScreenSize> {
            Some(*self.size.lock().unwrap())
        }
        fn stop(&self) {}
        fn pointer_moved(&self, x: u32, y: u32) {
            self.at.lock().unwrap().push((x, y));
        }
        fn button(&self, _button: FfiMouseButton, _down: bool) {}
        fn scroll(&self, _dx: f64, _dy: f64) {}
        fn key(&self, _code: u32, _down: bool) {}
    }

    fn phone() -> (Arc<Phone>, InputBridge) {
        let phone = Arc::new(Phone { size: Mutex::new(FfiScreenSize { width: 1001, height: 2001 }), at: Mutex::default() });
        (phone.clone(), InputBridge::new(phone))
    }

    #[test]
    fn the_pointer_arrives_moves_and_stops_at_the_edges() {
        let (phone, bridge) = phone();
        assert_eq!(bridge.pointer_at_edge(), None, "not here yet");
        bridge.inject(InputEventKind::MouseMove { x: 0.004, y: 0.5 });
        assert_eq!(bridge.pointer_at_edge(), None, "arrives clear of the edge");
        bridge.inject(InputEventKind::MouseMoveRelative { dx: -50.0, dy: 500.0 });
        assert_eq!(bridge.pointer_at_edge(), Some((ScreenEdge::Left, 0.75)));
        bridge.inject(InputEventKind::MouseMoveRelative { dx: 500.0, dy: 9999.0 });
        assert_eq!(bridge.pointer_at_edge(), Some((ScreenEdge::Bottom, 0.5)));
        assert_eq!(*phone.at.lock().unwrap(), [(4, 1000), (0, 1500), (500, 2000)]);
    }

    #[test]
    fn turning_the_phone_keeps_the_pointers_relative_place() {
        let (phone, bridge) = phone();
        bridge.inject(InputEventKind::MouseMove { x: 0.25, y: 0.75 });
        *phone.size.lock().unwrap() = FfiScreenSize { width: 2001, height: 1001 };
        bridge.inject(InputEventKind::MouseMoveRelative { dx: 1.0, dy: 0.0 });
        assert_eq!(phone.at.lock().unwrap().last(), Some(&(501, 750)));
    }

    #[test]
    fn nonsense_from_the_network_moves_nothing() {
        let (phone, bridge) = phone();
        bridge.inject(InputEventKind::MouseMoveRelative { dx: f64::NAN, dy: 1.0 });
        bridge.inject(InputEventKind::MouseMove { x: f64::INFINITY, y: 0.0 });
        assert!(phone.at.lock().unwrap().is_empty());
        assert_eq!(bridge.pointer_at_edge(), None);
    }
}
