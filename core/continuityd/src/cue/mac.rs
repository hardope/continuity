//! The cue on macOS: one clear window over the main screen, holding a
//! gradient layer at the edge and the label. Main thread only, as AppKit
//! is; the fading is Core Animation's, so nothing here runs meanwhile.

use super::{glow, glow_place, label_place, Cue, Place, GLOW, GLOW_FOR, LABEL_FOR, LABEL_PADDING};
use continuity_proto::ScreenEdge;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSScreen, NSStatusWindowLevel, NSTextField, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGWindowBounds, kCGWindowLayer, CGDisplayBounds, CGMainDisplayID, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo,
    CGWindowListOption,
};
use objc2_foundation::{NSArray, NSNumber, NSString};
use objc2_quartz_core::{CAGradientLayer, CAKeyframeAnimation, CALayer, CAMediaTiming};
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    /// The one up, and its number.
    static WINDOW: RefCell<(u64, Option<Retained<NSWindow>>)> = const { RefCell::new((0, None)) };
}

/// Shows `cue` in place of any still there. Returns its number, and how
/// long until `hide` should take it away.
pub fn show(cue: &Cue) -> Option<(u64, Duration)> {
    let mtm = MainThreadMarker::new()?;
    let screen = NSScreen::screens(mtm).firstObject()?;
    let motion = !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), screen.frame(), NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false)
    };
    // SAFETY: kept by `WINDOW`, not by AppKit.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    window.setLevel(NSStatusWindowLevel);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenNone,
    );
    window.setContentView(Some(&content(cue, screen.frame().size, motion, mtm)));
    window.orderFrontRegardless();
    let number = WINDOW.with_borrow_mut(|(number, up)| {
        if let Some(previous) = up.replace(window) {
            previous.orderOut(None);
        }
        *number += 1;
        *number
    });
    Some((number, if cue.label.is_some() { LABEL_FOR } else { GLOW_FOR }))
}

/// Takes the cue with this number away, unless a newer one already has.
pub fn hide(number: u64) {
    WINDOW.with_borrow_mut(|(latest, up)| {
        if *latest == number {
            if let Some(window) = up.take() {
                window.orderOut(None);
            }
        }
    });
}

/// `place`, measured from the top left, in AppKit's coordinates.
fn rect(place: Place, screen: CGSize) -> CGRect {
    CGRect::new(CGPoint::new(place.x, screen.height - place.y - place.height), CGSize::new(place.width, place.height))
}

fn content(cue: &Cue, screen: CGSize, motion: bool, mtm: MainThreadMarker) -> Retained<NSView> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), CGRect::new(CGPoint::ZERO, screen));
    view.setWantsLayer(true);
    let size = (screen.width, screen.height);

    let gradient = CAGradientLayer::new();
    gradient.setFrame(rect(glow_place(cue.edge, size, 1.0), screen));
    const STOPS: usize = 8;
    let [red, green, blue] = GLOW.map(|channel| CGFloat::from(channel) / 255.0);
    let colors: Vec<Retained<AnyObject>> = (0..=STOPS)
        .map(|stop| NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, glow(stop as f64 / STOPS as f64)).CGColor())
        // SAFETY: a CGColor is an object, and what `colors` holds.
        .map(|color| unsafe { Retained::cast_unchecked(Retained::from(color)) })
        .collect();
    unsafe { gradient.setColors(Some(&NSArray::from_retained_slice(&colors))) };
    // From the edge inwards; a layer's own y goes up, like AppKit's.
    let (start, end) = match cue.edge {
        ScreenEdge::Left => ((0.0, 0.5), (1.0, 0.5)),
        ScreenEdge::Right => ((1.0, 0.5), (0.0, 0.5)),
        ScreenEdge::Top => ((0.5, 1.0), (0.5, 0.0)),
        ScreenEdge::Bottom => ((0.5, 0.0), (0.5, 1.0)),
    };
    gradient.setStartPoint(CGPoint::new(start.0, start.1));
    gradient.setEndPoint(CGPoint::new(end.0, end.1));
    if let Some(layer) = view.layer() {
        layer.addSublayer(&gradient);
    }
    appear(&gradient, GLOW_FOR, motion);

    if let Some(text) = &cue.label {
        let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
        field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        field.setTextColor(Some(&NSColor::whiteColor()));
        field.sizeToFit();
        let text_size = field.frame().size;
        let size_of_label = (text_size.width + 2.0 * LABEL_PADDING.0, text_size.height + 2.0 * LABEL_PADDING.1);
        let pill = NSView::initWithFrame(NSView::alloc(mtm), rect(label_place(cue.edge, cue.along, size, size_of_label, 1.0), screen));
        pill.setWantsLayer(true);
        field.setFrameOrigin(CGPoint::new(LABEL_PADDING.0, LABEL_PADDING.1));
        pill.addSubview(&field);
        view.addSubview(&pill);
        if let Some(layer) = pill.layer() {
            layer.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(0.09, 0.09, 0.1, 0.94).CGColor()));
            layer.setCornerRadius(size_of_label.1 / 2.0);
            appear(&layer, LABEL_FOR, motion);
        }
    }
    view
}

/// Has `layer` come and go within `duration`, and stay gone.
fn appear(layer: &CALayer, duration: Duration, motion: bool) {
    let numbers = |values: &[f64]| NSArray::from_retained_slice(&values.iter().map(|value| NSNumber::new_f64(*value)).collect::<Vec<_>>());
    let animation = CAKeyframeAnimation::animationWithKeyPath(Some(&NSString::from_str("opacity")));
    let (values, times): (&[f64], &[f64]) = if motion { (&[0.0, 1.0, 1.0, 0.0], &[0.0, 0.15, 0.6, 1.0]) } else { (&[1.0, 1.0], &[0.0, 1.0]) };
    // SAFETY: numbers are what a key path to an opacity takes.
    unsafe { animation.setValues(Some(numbers(values).cast_unchecked())) };
    animation.setKeyTimes(Some(&numbers(times)));
    animation.setDuration(duration.as_secs_f64());
    layer.setOpacity(0.0);
    layer.addAnimation_forKey(&animation, None);
}

/// Whether an app fills the main screen: an ordinary window reaches its
/// sides and its bottom, and the menu bar isn't showing. (Window bounds
/// need no permission, unlike their titles and contents.)
pub fn full_screen_app_in_front() -> bool {
    /// Where the menu bar's window is.
    const MENU_BAR_LAYER: i32 = 24;
    /// A full-screen window starts below the camera on a Mac that has one
    /// in its screen.
    const TALLEST_NOTCH: f64 = 45.0;
    let screen = CGDisplayBounds(CGMainDisplayID());
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(windows) = CGWindowListCopyWindowInfo(options, 0) else { return false };
    let mut filled = false;
    for index in 0..windows.count() {
        // SAFETY: the list holds dictionaries keyed by strings.
        let Some(window) = (unsafe { (windows.value_at_index(index) as *const CFDictionary<CFString, objc2_core_foundation::CFType>).as_ref() }) else { continue };
        let Some(layer) = window.get(unsafe { kCGWindowLayer }).and_then(|layer| layer.downcast::<CFNumber>().ok()).and_then(|layer| layer.as_i32()) else {
            continue;
        };
        let mut bounds = CGRect::ZERO;
        let Some(dictionary) = window.get(unsafe { kCGWindowBounds }).and_then(|bounds| -> Option<CFRetained<CFDictionary>> { bounds.downcast().ok() }) else {
            continue;
        };
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&dictionary), &mut bounds) } {
            continue;
        }
        let as_wide = bounds.origin.x <= screen.origin.x && bounds.origin.x + bounds.size.width >= screen.origin.x + screen.size.width;
        if layer == MENU_BAR_LAYER && as_wide && bounds.origin.y == screen.origin.y {
            return false;
        }
        let as_tall = bounds.origin.y <= screen.origin.y + TALLEST_NOTCH && bounds.origin.y + bounds.size.height >= screen.origin.y + screen.size.height;
        filled |= layer == 0 && as_wide && as_tall;
    }
    filled
}
