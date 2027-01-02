//! What the tray icon looks like right now: gray while syncing is paused,
//! and a badge for what's going on that's worth knowing without opening
//! anything. Hovering it says the same in words (not on Linux, whose tray
//! has no tooltips).

use crate::render_icon_rgba;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// Files on their way, either direction.
    Files,
    /// This computer's mouse is over at another device.
    MouseAway,
    /// A screen session, in either role.
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub paused: bool,
    /// The one that matters most, when several things are going on.
    pub badge: Option<Badge>,
    pub tooltip: String,
}

/// What there is to show.
#[derive(Default)]
pub struct Now<'a> {
    /// A screen session, in words.
    pub remote: Option<&'a str>,
    /// The device this computer's mouse is over at.
    pub mouse_at: Option<&'a str>,
    /// Files on their way, in words.
    pub transfers: Option<&'a str>,
    pub paused: bool,
    pub connected: usize,
}

impl Look {
    pub fn of(now: &Now) -> Self {
        let badge = match now {
            Now { remote: Some(_), .. } => Some(Badge::Remote),
            Now { mouse_at: Some(_), .. } => Some(Badge::MouseAway),
            Now { transfers: Some(_), .. } => Some(Badge::Files),
            _ => None,
        };
        let mut lines = Vec::new();
        if let Some(remote) = now.remote {
            lines.push(remote.to_string());
        } else if let Some(name) = now.mouse_at {
            lines.push(format!("Controlling {name} · {} twice to return", crate::CONTROL_KEY));
        }
        lines.extend(now.transfers.map(str::to_string));
        if now.paused {
            lines.push("Syncing is paused".to_string());
        }
        if lines.is_empty() {
            lines.push(match now.connected {
                0 => "Continuity".to_string(),
                count => format!("Continuity · {count} connected"),
            });
        }
        Self { paused: now.paused, badge, tooltip: lines.join("\n") }
    }

    pub fn icon(&self) -> tray_icon::Icon {
        const SIZE: u32 = 64;
        tray_icon::Icon::from_rgba(self.render(SIZE), SIZE, SIZE).expect("generated icon buffer is well-formed")
    }

    fn render(&self, size: u32) -> Vec<u8> {
        let mut rgba = render_icon_rgba(size);
        if self.paused {
            for pixel in rgba.chunks_mut(4).filter(|pixel| pixel[3] > 0) {
                pixel[..3].copy_from_slice(&[0x90, 0x90, 0x97]);
            }
        }
        if let Some(badge) = self.badge {
            draw_badge(&mut rgba, size, badge);
        }
        rgba
    }
}

// In the mark's own 100-unit square (see `render_icon_rgba`).
const CENTER: (f32, f32) = (76.0, 76.0);
const RADIUS: f32 = 21.0;
/// Cleared around the badge, so it stands apart from the mark on a taskbar
/// of any color.
const GAP: f32 = 6.0;

/// A colored disc in the bottom-right corner, with a small sign on it.
fn draw_badge(rgba: &mut [u8], size: u32, badge: Badge) {
    let (disc, sign): ([f32; 3], [f32; 3]) = match badge {
        Badge::Files => ([96.0, 205.0, 255.0], [0.0, 26.0, 40.0]),
        Badge::MouseAway => ([255.0, 176.0, 74.0], [32.0, 18.0, 0.0]),
        Badge::Remote => ([239.0, 68.0, 68.0], [239.0, 68.0, 68.0]),
    };
    const SAMPLES: u32 = 4;
    for y in 0..size {
        for x in 0..size {
            let (mut cleared, mut on_disc, mut on_sign) = (0u32, 0u32, 0u32);
            for sample in 0..SAMPLES * SAMPLES {
                let at = |pixel: u32, step: u32| (pixel as f32 + (step as f32 + 0.5) / SAMPLES as f32) * 100.0 / size as f32;
                let (px, py) = (at(x, sample % SAMPLES) - CENTER.0, at(y, sample / SAMPLES) - CENTER.1);
                let from_center = px.hypot(py);
                cleared += u32::from(from_center <= RADIUS + GAP);
                if from_center <= RADIUS {
                    on_disc += 1;
                    on_sign += u32::from(is_sign(badge, px, py));
                }
            }
            if cleared == 0 {
                continue;
            }
            let share = |count: u32| count as f32 / (SAMPLES * SAMPLES) as f32;
            let pixel = &mut rgba[((y * size + x) * 4) as usize..][..4];
            let under = f32::from(pixel[3]) / 255.0 * (1.0 - share(cleared));
            let over = share(on_disc);
            let alpha = over + under * (1.0 - over);
            for channel in 0..3 {
                let badge_color = if on_disc == 0 { 0.0 } else { disc[channel] + (sign[channel] - disc[channel]) * on_sign as f32 / on_disc as f32 };
                let mixed = if alpha == 0.0 { 0.0 } else { (badge_color * over + f32::from(pixel[channel]) * under * (1.0 - over)) / alpha };
                pixel[channel] = mixed.round() as u8;
            }
            pixel[3] = (alpha * 255.0).round() as u8;
        }
    }
}

/// Whether a point, from the badge's center, is on its sign: an arrow down
/// for files, a mouse pointer, nothing for a screen session.
fn is_sign(badge: Badge, x: f32, y: f32) -> bool {
    match badge {
        Badge::Files => (x.abs() <= 3.0 && (-12.0..=2.0).contains(&y)) || ((0.0..=12.0).contains(&y) && x.abs() <= 12.0 - y),
        Badge::MouseAway => {
            const POINTER: [(f32, f32); 7] = [(-7.0, -13.0), (-7.0, 10.0), (-1.5, 5.0), (2.5, 13.0), (7.0, 11.0), (3.5, 3.5), (11.0, 3.5)];
            inside(&POINTER, x, y)
        }
        Badge::Remote => false,
    }
}

fn inside(polygon: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut previous = polygon[polygon.len() - 1];
    for &point in polygon {
        if (point.1 > y) != (previous.1 > y) && x < (previous.0 - point.0) * (y - point.1) / (previous.1 - point.1) + point.0 {
            inside = !inside;
        }
        previous = point;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_important_thing_gets_the_badge() {
        let all = Now { remote: Some("'Pixel 8' is controlling this PC"), mouse_at: Some("Studio Mac"), transfers: Some("Sending 'a' · 4%"), paused: true, connected: 2 };
        let look = Look::of(&all);
        assert_eq!(look.badge, Some(Badge::Remote));
        assert!(look.paused);
        assert_eq!(look.tooltip, "'Pixel 8' is controlling this PC\nSending 'a' · 4%\nSyncing is paused");

        let look = Look::of(&Now { remote: None, ..all });
        assert_eq!(look.badge, Some(Badge::MouseAway));
        assert!(look.tooltip.starts_with("Controlling Studio Mac · "));

        assert_eq!(Look::of(&Now { transfers: Some("x"), ..Now::default() }).badge, Some(Badge::Files));
        assert_eq!(Look::of(&Now { connected: 2, ..Now::default() }), Look { paused: false, badge: None, tooltip: "Continuity · 2 connected".to_string() });
        assert_eq!(Look::of(&Now::default()).tooltip, "Continuity");
    }

    #[test]
    fn a_badge_stands_apart_from_the_mark_and_stays_on_the_icon() {
        for badge in [Badge::Files, Badge::MouseAway, Badge::Remote] {
            let rgba = Look { paused: false, badge: Some(badge), tooltip: String::new() }.render(100);
            let pixel = |x: usize, y: usize| &rgba[(y * 100 + x) * 4..][..4];
            assert_eq!(pixel(76, 58)[3], 255, "{badge:?}: on the disc");
            assert_eq!(pixel(76, 54)[3], 0, "{badge:?}: the gap around it");
            assert_eq!(pixel(99, 76)[3], 0, "{badge:?}: not cut off by the edge");
        }
    }

    // To look at: `LOOKS_OUT=<file>.png cargo test -p continuityd tray_looks -- --ignored`
    #[test]
    #[ignore]
    fn write_the_tray_looks() {
        const TILE: u32 = 128;
        let looks = [(false, None), (true, None), (false, Some(Badge::Files)), (false, Some(Badge::MouseAway)), (false, Some(Badge::Remote)), (true, Some(Badge::Files))];
        let width = TILE * looks.len() as u32;
        let mut sheet = vec![255u8; (width * TILE * 2 * 4) as usize];
        for (column, (paused, badge)) in looks.into_iter().enumerate() {
            // Big on a dark taskbar above; on a light one below, at 20 pixels.
            for (row, size, back) in [(0, 96u32, 0x18), (1, 20u32, 0xe9)] {
                let icon = Look { paused, badge, tooltip: String::new() }.render(size);
                let margin = (TILE - size) / 2;
                for y in 0..TILE {
                    for x in 0..TILE {
                        let over = x.checked_sub(margin).zip(y.checked_sub(margin)).filter(|&(x, y)| x < size && y < size);
                        let pixel = over.map_or([0; 4], |(x, y)| icon[((y * size + x) * 4) as usize..][..4].try_into().unwrap());
                        let at = (((row * TILE + y) * width + column as u32 * TILE + x) * 4) as usize;
                        for c in 0..3 {
                            sheet[at + c] = ((u32::from(pixel[c]) * u32::from(pixel[3]) + back * (255 - u32::from(pixel[3]))) / 255) as u8;
                        }
                    }
                }
            }
        }
        std::fs::write(std::env::var("LOOKS_OUT").unwrap(), crate::encode_png(&sheet, width, TILE * 2)).unwrap();
    }
}
