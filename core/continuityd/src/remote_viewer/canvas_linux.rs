//! The viewer's picture on Linux: a GTK drawing area inside the window.
//!
//! **Real bug fixed here**: the picture used to be put straight on the
//! window's Wayland surface (`softbuffer`), as on the other platforms. But
//! that surface is GTK's: GTK commits buffers of its own to it, with the
//! title bar and shadow in them, sized and timed its own way. On GNOME the
//! viewer's never counted as painted, and the render watchdog ended the
//! session five seconds after it began. Drawn by GTK, in GTK's own drawing
//! pass, there's one owner. It's also GTK that decides when to draw: a window
//! on another workspace isn't drawn at all until it's looked at, so no
//! watchdog runs here.

use super::{FrameInbox, Placement, ReadyFrame, BACKGROUND};
use gtk::cairo;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Default)]
struct Picture {
    /// The newest frame, as cairo takes it, and its size in pixels.
    frame: Option<(cairo::ImageSurface, (u32, u32))>,
    /// Where it was last drawn, in the area's physical pixels.
    placement: Option<Placement>,
}

pub(super) struct Canvas {
    area: gtk::DrawingArea,
    picture: Rc<RefCell<Picture>>,
}

impl Canvas {
    /// Fills `container` with the picture. `inbox` is told the size frames
    /// should be, now and as it changes.
    pub(super) fn new(container: &gtk::Box, inbox: Arc<FrameInbox>) -> Self {
        let area = gtk::DrawingArea::new();
        let picture = Rc::new(RefCell::new(Picture::default()));
        area.connect_draw({
            let picture = picture.clone();
            move |area, cr| {
                let size = physical_size(area);
                inbox.set_target(size);
                draw(cr, size, area.scale_factor(), &mut picture.borrow_mut());
                gtk::glib::Propagation::Proceed
            }
        });
        container.pack_start(&area, true, true, 0);
        area.show();
        Self { area, picture }
    }

    pub(super) fn show(&self, frame: ReadyFrame) {
        self.picture.borrow_mut().frame = image_surface(&frame).map(|surface| (surface, (frame.width, frame.height)));
        self.redraw();
    }

    /// GTK draws at its next chance, however often it's asked until then.
    pub(super) fn redraw(&self) {
        self.area.queue_draw();
    }

    pub(super) fn placement(&self) -> Option<Placement> {
        self.picture.borrow().placement
    }

    /// Where the pointer is on the area, in the physical pixels `placement`
    /// is in. tao's positions are measured from whichever part of the window
    /// is under the pointer, the title bar included.
    pub(super) fn pointer(&self) -> Option<(f64, f64)> {
        let device = self.area.display().default_seat()?.pointer()?;
        let (_, x, y, _) = self.area.window()?.device_position(&device);
        let scale = f64::from(self.area.scale_factor());
        Some((f64::from(x) * scale, f64::from(y) * scale))
    }
}

fn physical_size(area: &gtk::DrawingArea) -> (u32, u32) {
    let scale = area.scale_factor();
    ((area.allocated_width() * scale).max(0) as u32, (area.allocated_height() * scale).max(0) as u32)
}

/// 0RGB pixels are cairo's `Rgb24` exactly, native byte order and all.
fn image_surface(frame: &ReadyFrame) -> Option<cairo::ImageSurface> {
    let bytes: Vec<u8> = frame.pixels.iter().flat_map(|pixel| pixel.to_ne_bytes()).collect();
    let (width, height) = (i32::try_from(frame.width).ok()?, i32::try_from(frame.height).ok()?);
    cairo::ImageSurface::create_for_data(bytes, cairo::Format::Rgb24, width, height, width.checked_mul(4)?)
        .map_err(|e| tracing::warn!("couldn't prepare a frame to draw: {e}"))
        .ok()
}

/// Draws the picture centered on `size` physical pixels, one frame pixel to
/// each, `scale` of them to a GTK pixel.
fn draw(cr: &cairo::Context, size: (u32, u32), scale: i32, picture: &mut Picture) {
    let channel = |shift: u32| f64::from((BACKGROUND >> shift) & 0xff) / 255.0;
    cr.set_source_rgb(channel(16), channel(8), channel(0));
    let _ = cr.paint();
    picture.placement = picture.frame.as_ref().map(|(_, frame)| Placement::centered(size, *frame));
    let (Some((surface, _)), Some(at)) = (&picture.frame, picture.placement) else { return };
    cr.scale(1.0 / f64::from(scale.max(1)), 1.0 / f64::from(scale.max(1)));
    if let Err(e) = cr.set_source_surface(surface, at.x as f64, at.y as f64).and_then(|()| cr.paint()) {
        tracing::warn!("couldn't draw a frame: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(mut surface: cairo::ImageSurface) -> Vec<u32> {
        surface.flush();
        let data = surface.data().unwrap();
        data.chunks_exact(4).map(|p| u32::from_ne_bytes(p.try_into().unwrap()) & 0x00ff_ffff).collect()
    }

    fn frame(width: u32, height: u32) -> ReadyFrame {
        ReadyFrame { width, height, pixels: (1..=width * height).map(|n| n * 0x01_0203).collect() }
    }

    #[test]
    fn a_frame_is_drawn_centered_pixel_for_pixel() {
        let target = cairo::ImageSurface::create(cairo::Format::Rgb24, 4, 3).unwrap();
        let mut picture = Picture { frame: Some((image_surface(&frame(2, 1)).unwrap(), (2, 1))), placement: None };
        let cr = cairo::Context::new(&target).unwrap();
        draw(&cr, (4, 3), 1, &mut picture);
        drop(cr);
        let b = BACKGROUND;
        assert_eq!(pixels(target), [b, b, b, b, b, 0x01_0203, 0x02_0406, b, b, b, b, b]);
        assert_eq!(picture.placement, Some(Placement::centered((4, 3), (2, 1))));
    }

    #[test]
    fn on_a_scaled_display_a_frame_pixel_is_still_one_pixel() {
        let target = cairo::ImageSurface::create(cairo::Format::Rgb24, 4, 2).unwrap();
        target.set_device_scale(2.0, 2.0);
        let mut picture = Picture { frame: Some((image_surface(&frame(4, 2)).unwrap(), (4, 2))), placement: None };
        let cr = cairo::Context::new(&target).unwrap();
        draw(&cr, (4, 2), 2, &mut picture);
        drop(cr);
        assert_eq!(pixels(target), frame(4, 2).pixels);
    }

    /// The whole path in a real GTK window. Needs a display: CI runs it
    /// under a virtual one.
    #[test]
    #[ignore]
    fn gtk_draws_the_picture_in_a_window() {
        gtk::init().expect("a display");
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(320, 200);
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.add(&container);
        window.show_all();
        let inbox = Arc::new(FrameInbox::new((0, 0)));
        let canvas = Canvas::new(&container, inbox);
        canvas.show(frame(32, 20));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while canvas.placement().is_none() && std::time::Instant::now() < deadline {
            gtk::main_iteration_do(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let size = physical_size(&canvas.area);
        assert!(size.0 >= 320 && size.1 >= 200, "the picture fills the window, not {size:?}");
        assert_eq!(canvas.placement(), Some(Placement::centered(size, (32, 20))));
    }
}
