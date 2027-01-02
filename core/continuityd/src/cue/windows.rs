//! The cue on Windows: a layered window each for the glow and the label,
//! drawn here pixel by pixel and handed to the system with their own
//! transparency (`UpdateLayeredWindow`), on a thread of its own that fades
//! them and ends with them.

use super::{fade, glow, glow_place, label_place, Cue, Place, GLOW, GLOW_FOR, LABEL_FOR, LABEL_PADDING};
use continuity_proto::ScreenEdge;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush, GetMonitorInfoW, GetTextExtentPoint32W, MonitorFromPoint,
    SelectObject, SetBkMode, SetTextColor, TextOutW, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassW, ShowWindow, SystemParametersInfoW,
    UpdateLayeredWindow, MSG, PM_REMOVE, SPI_GETCLIENTAREAANIMATION, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// The latest cue's number: an older one still up makes way for it.
static LATEST: AtomicU64 = AtomicU64::new(0);

const FRAME: Duration = Duration::from_millis(16);

/// Shows `cue`. It takes itself away again.
pub fn show(cue: Cue) {
    let number = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let spawned = std::thread::Builder::new().name("cue".to_string()).spawn(move || {
        // SAFETY: every handle made in there is this thread's own.
        if let Err(e) = unsafe { run(&cue, number) } {
            tracing::debug!("couldn't light up the edge of the screen: {e}");
        }
    });
    if let Err(e) = spawned {
        tracing::debug!("couldn't start the thread for a cue: {e}");
    }
}

/// Whether a game, a video or a presentation has the whole screen.
pub fn full_screen_app_in_front() -> bool {
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&state))
}

unsafe fn run(cue: &Cue, number: u64) -> windows::core::Result<()> {
    let at = cue.at.map_or(POINT::default(), |(x, y)| POINT { x: x as i32, y: y as i32 });
    let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let area = info.rcMonitor;
    let (mut dpi, mut dpi_y) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
    let scale = f64::from(dpi) / 96.0;
    let screen = (f64::from(area.right - area.left), f64::from(area.bottom - area.top));
    let mut motion = BOOL(1);
    let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(std::ptr::from_mut(&mut motion).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));

    let place = glow_place(cue.edge, screen, scale);
    let mut parts = vec![(Layered::new(place, (area.left, area.top), |picture| draw_glow(picture, cue.edge))?, GLOW_FOR)];
    if let Some(text) = &cue.label {
        let text = Text::draw(text, scale)?;
        let size = (f64::from(text.width) + 2.0 * LABEL_PADDING.0 * scale, f64::from(text.height) + 2.0 * LABEL_PADDING.1 * scale);
        let place = label_place(cue.edge, cue.along, screen, size, scale);
        parts.push((Layered::new(place, (area.left, area.top), |picture| draw_label(picture, &text))?, LABEL_FOR));
    }

    let started = Instant::now();
    while !parts.is_empty() && LATEST.load(Ordering::SeqCst) == number {
        for (part, duration) in &parts {
            part.set_opacity(fade(started.elapsed().as_secs_f64() / duration.as_secs_f64(), motion.as_bool()))?;
        }
        let mut message = MSG::default();
        while PeekMessageW(&mut message, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        std::thread::sleep(FRAME);
        parts.retain(|(_, duration)| started.elapsed() < *duration);
    }
    Ok(())
}

/// Pixels to draw in, premultiplied BGRA from the top left.
struct Picture<'a> {
    width: i32,
    height: i32,
    pixels: &'a mut [u8],
}

impl Picture<'_> {
    /// Fills it with what `color` says of each pixel: red, green, blue and
    /// how opaque, from 0 to 1.
    fn fill(&mut self, color: impl Fn(i32, i32) -> ([f64; 3], f64)) {
        for (index, pixel) in self.pixels.chunks_exact_mut(4).enumerate() {
            let index = index as i32;
            let ([red, green, blue], alpha) = color(index % self.width, index / self.width);
            for (byte, value) in pixel.iter_mut().zip([blue, green, red, 255.0]) {
                *byte = (value * alpha.clamp(0.0, 1.0)).round() as u8;
            }
        }
    }
}

fn draw_glow(picture: &mut Picture, edge: ScreenEdge) {
    let (width, height) = (f64::from(picture.width), f64::from(picture.height));
    picture.fill(|x, y| {
        let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let depth = match edge {
            ScreenEdge::Left => x / width,
            ScreenEdge::Right => 1.0 - x / width,
            ScreenEdge::Top => y / height,
            ScreenEdge::Bottom => 1.0 - y / height,
        };
        (GLOW.map(f64::from), glow(depth))
    });
}

/// White text on a dark pill.
fn draw_label(picture: &mut Picture, text: &Text) {
    let (width, height) = (f64::from(picture.width), f64::from(picture.height));
    let radius = height / 2.0;
    let (left, top) = ((picture.width - text.width) / 2, (picture.height - text.height) / 2);
    picture.fill(|x, y| {
        let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let from_middle = (px - px.clamp(radius, (width - radius).max(radius))).hypot(py - radius);
        let pill = (radius - from_middle + 0.5).clamp(0.0, 1.0) * 0.94;
        let ink = text.at(x - left, y - top);
        let back = [23.0, 23.0, 26.0];
        (back.map(|channel: f64| channel + (255.0 - channel) * ink), pill)
    });
}

/// How much ink each pixel of a line of text has.
struct Text {
    width: i32,
    height: i32,
    ink: Vec<u8>,
}

impl Text {
    /// GDI draws it white on black, and its brightness is the ink.
    unsafe fn draw(text: &str, scale: f64) -> windows::core::Result<Self> {
        let text: Vec<u16> = text.encode_utf16().collect();
        let canvas = Canvas::new(1, 1)?;
        let font = Gdi(HGDIOBJ(
            CreateFontW(
                -(13.0 * scale).round() as i32, 0, 0, 0, 400, 0, 0, 0,
                DEFAULT_CHARSET.0.into(), OUT_DEFAULT_PRECIS.0.into(), CLIP_DEFAULT_PRECIS.0.into(), ANTIALIASED_QUALITY.0.into(), 0,
                w!("Segoe UI"),
            )
            .0,
        ));
        let mut size = SIZE::default();
        let before = SelectObject(canvas.dc, font.0);
        let measured = GetTextExtentPoint32W(canvas.dc, &text, &mut size).ok();
        SelectObject(canvas.dc, before);
        measured?;

        let mut canvas = Canvas::new(size.cx.max(1), size.cy.max(1))?;
        let before = SelectObject(canvas.dc, font.0);
        SetBkMode(canvas.dc, TRANSPARENT);
        SetTextColor(canvas.dc, COLORREF(0x00ff_ffff));
        let drawn = TextOutW(canvas.dc, 0, 0, &text).ok();
        let _ = GdiFlush();
        SelectObject(canvas.dc, before);
        drawn?;
        let (width, height) = (canvas.width, canvas.height);
        let ink = canvas.picture().pixels.chunks_exact(4).map(|pixel| pixel[0].max(pixel[1]).max(pixel[2])).collect();
        Ok(Self { width, height, ink })
    }

    fn at(&self, x: i32, y: i32) -> f64 {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return 0.0;
        }
        f64::from(self.ink[(y * self.width + x) as usize]) / 255.0
    }
}

struct Gdi(HGDIOBJ);

impl Drop for Gdi {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0) };
    }
}

/// A bitmap of this size, and a device context to draw in it with.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Canvas {
    unsafe fn new(width: i32, height: i32) -> windows::core::Result<Self> {
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(HDC::default(), &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0)?;
        let dc = CreateCompatibleDC(HDC::default());
        let before = SelectObject(dc, HGDIOBJ(bitmap.0));
        Ok(Self { dc, bitmap, before, bits: bits.cast(), width, height })
    }

    fn picture(&mut self) -> Picture<'_> {
        // SAFETY: the bitmap's own memory, 4 bytes a pixel, for as long as it's there.
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize * 4) };
        Picture { width: self.width, height: self.height, pixels }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A picture on the screen that clicks go through.
struct Layered {
    window: HWND,
    canvas: Canvas,
    at: POINT,
}

impl Layered {
    /// `place` is from the monitor's top left corner, which is at `origin`.
    unsafe fn new(place: Place, origin: (i32, i32), draw: impl FnOnce(&mut Picture)) -> windows::core::Result<Self> {
        let mut canvas = Canvas::new((place.width.round() as i32).max(1), (place.height.round() as i32).max(1))?;
        draw(&mut canvas.picture());
        let _ = GdiFlush();
        let at = POINT { x: origin.0 + place.x.round() as i32, y: origin.1 + place.y.round() as i32 };
        let instance = HINSTANCE(GetModuleHandleW(PCWSTR::null())?.0);
        let class = w!("ContinuityCue");
        // Fails once it's registered, which is fine.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class, ..Default::default() });
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            PCWSTR::null(),
            WS_POPUP,
            at.x,
            at.y,
            canvas.width,
            canvas.height,
            HWND::default(),
            None,
            instance,
            None,
        )?;
        let layered = Self { window, canvas, at };
        layered.set_opacity(0.0)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(layered)
    }

    unsafe fn set_opacity(&self, opacity: f64) -> windows::core::Result<()> {
        let size = SIZE { cx: self.canvas.width, cy: self.canvas.height };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(self.window, HDC::default(), Some(&self.at), Some(&size), self.canvas.dc, Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)
    }
}

impl Drop for Layered {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(window, message, w, l)
}
