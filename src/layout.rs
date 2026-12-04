//! Where each LED sits around the screen, and which screen area it samples. Pure.
//!
//! Strip order (SyncLight "installation method 0"): from the bottom-left corner up the
//! left edge, left→right across the top, down the right edge, then right→left along the
//! bottom. `reverse` flips the whole order.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    /// The whole `w`×`h` screen.
    pub const fn screen(w: u32, h: u32) -> Rect {
        Rect { x: 0, y: 0, w, h }
    }

    pub fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x
            && o.y >= self.y
            && o.x + o.w <= self.x + self.w
            && o.y + o.h <= self.y + self.h
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub reverse: bool,
    /// How far into the screen each LED samples, as a fraction of width/height.
    pub depth: f32,
}

/// A screen edge: where an LED sits, or which side movie mode probes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

impl Layout {
    pub fn led_count(&self) -> u32 {
        self.left + self.top + self.right + self.bottom
    }

    /// Edge of every LED, in strip order.
    pub fn edges(&self) -> Vec<Edge> {
        let mut v = Vec::with_capacity(self.led_count() as usize);
        for (edge, n) in [
            (Edge::Left, self.left),
            (Edge::Top, self.top),
            (Edge::Right, self.right),
            (Edge::Bottom, self.bottom),
        ] {
            v.extend(std::iter::repeat_n(edge, n as usize));
        }
        if self.reverse {
            v.reverse();
        }
        v
    }

    /// Sampling depth in pixels (horizontal, vertical) inside `area`.
    #[allow(clippy::cast_possible_truncation)] // a fraction (≤ 0.5) of a u32 size
    fn depth_px(&self, area: Rect) -> (u32, u32) {
        let d = self.depth.clamp(0.01, 0.5);
        (((area.w as f32 * d) as u32).max(1), ((area.h as f32 * d) as u32).max(1))
    }

    /// One sample rectangle per LED, in strip order, around the edges of `area` — the
    /// whole screen, or the picture inside black bars.
    pub fn zones(&self, area: Rect) -> Vec<Rect> {
        let Rect { x: ax, y: ay, w, h } = area;
        let (dx, dy) = self.depth_px(area);
        // i-th of n equal segments of [0, len)
        let seg = |len: u32, n: u32, i: u32| {
            let a = len * i / n;
            let b = (len * (i + 1) / n).max(a + 1).min(len);
            (a, b - a)
        };
        let mut z = Vec::with_capacity(self.led_count() as usize);
        for i in (0..self.left).rev() {
            let (y, hh) = seg(h, self.left, i);
            z.push(Rect { x: ax, y: ay + y, w: dx, h: hh });
        }
        for i in 0..self.top {
            let (x, ww) = seg(w, self.top, i);
            z.push(Rect { x: ax + x, y: ay, w: ww, h: dy });
        }
        for i in 0..self.right {
            let (y, hh) = seg(h, self.right, i);
            z.push(Rect { x: ax + w - dx, y: ay + y, w: dx, h: hh });
        }
        for i in (0..self.bottom).rev() {
            let (x, ww) = seg(w, self.bottom, i);
            z.push(Rect { x: ax + x, y: ay + h - dy, w: ww, h: dy });
        }
        if self.reverse {
            z.reverse();
        }
        z
    }

    /// The edge bands (one per used edge) that contain every zone — the only parts
    /// of the screen a capture backend needs to read.
    pub fn bands(&self, area: Rect) -> Vec<Rect> {
        let Rect { x, y, w, h } = area;
        let (dx, dy) = self.depth_px(area);
        [
            (self.left, Rect { x, y, w: dx, h }),
            (self.top, Rect { x, y, w, h: dy }),
            (self.right, Rect { x: x + w - dx, y, w: dx, h }),
            (self.bottom, Rect { x, y: y + h - dy, w, h: dy }),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(_, r)| r)
        .collect()
    }
}

/// Split `n` LEDs over left/top/right for a screen aspect ratio — SyncLight's
/// formula: top = n·a/(a+2), the rest shared equally by the sides.
#[allow(clippy::cast_possible_truncation)] // top ≤ n
pub fn default_split(n: u32, aspect: f32) -> (u32, u32, u32) {
    let top = (n as f32 * aspect / (aspect + 2.0)).round() as u32;
    let side = n.saturating_sub(top) / 2;
    (side, n - 2 * side, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::screen(1920, 1080);

    fn layout() -> Layout {
        Layout { left: 14, top: 26, right: 14, bottom: 0, reverse: false, depth: 0.1 }
    }

    #[test]
    fn zones_walk_clockwise_from_bottom_left() {
        let z = layout().zones(SCREEN);
        assert_eq!(z.len(), 54);
        assert_eq!((z[0].x, z[0].y + z[0].h), (0, 1080)); // bottom of left edge
        assert_eq!(z[13].y, 0); // top of left edge
        assert_eq!(z[14], Rect { x: 0, y: 0, w: 73, h: 108 }); // start of top edge
        assert_eq!(z[39].x + z[39].w, 1920); // end of top edge
        assert_eq!((z[40].y, z[40].x), (0, 1920 - 192)); // right edge starts at the top
        assert_eq!(z[53].y + z[53].h, 1080);
    }

    #[test]
    fn every_zone_lies_in_a_band() {
        let l = layout();
        let bands = l.bands(SCREEN);
        assert_eq!(bands.len(), 3);
        assert!(l.zones(SCREEN).iter().all(|z| bands.iter().any(|b| b.contains(z))));
    }

    #[test]
    fn zones_follow_the_picture_inside_bars() {
        // 2.39:1 film on 1920×1080: 138 px bars top and bottom.
        let picture = Rect { x: 0, y: 138, w: 1920, h: 804 };
        let l = layout();
        let z = l.zones(picture);
        assert!(z.iter().all(|r| picture.contains(r)));
        assert_eq!(z[14].y, 138); // top LEDs start at the picture, not the bar
        assert_eq!(z[0].y + z[0].h, 138 + 804); // left strip ends where the picture ends
        let bands = l.bands(picture);
        assert!(z.iter().all(|r| bands.iter().any(|b| b.contains(r))));
    }

    #[test]
    fn reverse_flips_order() {
        let mut r = layout();
        r.reverse = true;
        assert_eq!(layout().zones(SCREEN)[0], r.zones(SCREEN)[53]);
        assert_eq!(r.edges()[0], Edge::Right);
    }

    #[test]
    fn edges_follow_counts() {
        let e = layout().edges();
        assert_eq!((e[0], e[14], e[40]), (Edge::Left, Edge::Top, Edge::Right));
    }

    #[test]
    fn default_split_for_54_on_16_9() {
        assert_eq!(default_split(54, 16.0 / 9.0), (14, 26, 14));
    }
}
