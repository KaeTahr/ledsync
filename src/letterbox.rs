//! Movie mode: find the picture inside black bars (letterbox above/below, pillarbox at
//! the sides) so the LEDs can follow the picture's edges. Pure — no I/O.
//!
//! Probes: for each screen edge, 25 thin rows (1 % of the screen each) stepping inward,
//! each split into 8 cells over the middle half of that edge. The picture starts at the
//! first row with enough lit cells (and the row after it lit too).
//!
//! Stability rules: bars must agree on opposite sides (players centre the picture), so
//! subtitles, player controls or a dark sky on one side change nothing; a side with no
//! picture within reach (fade to black) keeps its bar; and a change only takes effect
//! once it has held for [`HOLD`].

use crate::color::Rgb;
use crate::layout::{Edge, Rect};
use std::time::{Duration, Instant};

/// Rows per edge; row `r` starts `r` % into the screen, so bars up to 24 % are found.
pub const ROWS: u32 = 25;
/// Cells per row.
pub const CELLS: u32 = 8;
/// A cell is lit when any channel of its average is above this.
const LIT_LEVEL: u8 = 16;
/// A row is picture when at least this many of its cells are lit.
const MIN_LIT_CELLS: usize = 3;
/// How often to probe.
pub const PROBE_INTERVAL: Duration = Duration::from_millis(200);
/// How long new bar sizes must hold before they're used.
pub const HOLD: Duration = Duration::from_millis(500);
/// When one side of a pair shows picture right at the edge but the sides keep
/// disagreeing this long, the content isn't letterboxed any more: drop that pair's bars.
/// Long enough for player controls (shown over a film for a few seconds) to go away.
pub const UNSTICK: Duration = Duration::from_secs(5);

/// Probe order in the sample buffer.
pub const EDGES: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];

/// Bar thickness in pixels: `vertical` above and below the picture, `horizontal` left and
/// right of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bars {
    pub vertical: u32,
    pub horizontal: u32,
}

impl Bars {
    /// The picture rectangle on a `w`×`h` screen.
    pub fn picture(&self, w: u32, h: u32) -> Rect {
        let (bh, bv) = (self.horizontal.min(w / 4), self.vertical.min(h / 4));
        Rect { x: bh, y: bv, w: w - 2 * bh, h: h - 2 * bv }
    }
}

/// Probe zones (in sample-buffer order) and the 4 bands that contain them.
pub fn probes(w: u32, h: u32) -> (Vec<Rect>, Vec<Rect>) {
    // [start, end) of the r-th 1 % step of `len`.
    let step = |len: u32, r: u32| (len * r / 100, (len * (r + 1) / 100).max(len * r / 100 + 1));
    let mut zones = Vec::with_capacity(EDGES.len() * (ROWS * CELLS) as usize);
    let mut bands = Vec::with_capacity(EDGES.len());
    for side in EDGES {
        let horizontal_edge = matches!(side, Edge::Top | Edge::Bottom);
        // The middle half of the edge, split into cells.
        let (span_from, span_len) = if horizontal_edge { (w / 4, w / 2) } else { (h / 4, h / 2) };
        let (len, depth) = if horizontal_edge { (h, h * ROWS / 100) } else { (w, w * ROWS / 100) };
        for r in 0..ROWS {
            let (a, b) = step(len, r);
            // Distance from this edge → screen coordinate.
            let (from, size) = match side {
                Edge::Top | Edge::Left => (a, b - a),
                Edge::Bottom | Edge::Right => (len - b, b - a),
            };
            for c in 0..CELLS {
                let c0 = span_from + span_len * c / CELLS;
                let c1 = span_from + span_len * (c + 1) / CELLS;
                zones.push(if horizontal_edge {
                    Rect { x: c0, y: from, w: c1 - c0, h: size }
                } else {
                    Rect { x: from, y: c0, w: size, h: c1 - c0 }
                });
            }
        }
        bands.push(match side {
            Edge::Top => Rect { x: span_from, y: 0, w: span_len, h: depth },
            Edge::Bottom => Rect { x: span_from, y: h - depth, w: span_len, h: depth },
            Edge::Left => Rect { x: 0, y: span_from, w: depth, h: span_len },
            Edge::Right => Rect { x: w - depth, y: span_from, w: depth, h: span_len },
        });
    }
    (zones, bands)
}

/// Whether a probe cell counts as picture rather than bar.
pub fn is_lit(c: Rgb) -> bool {
    c.r > LIT_LEVEL || c.g > LIT_LEVEL || c.b > LIT_LEVEL
}

fn row_is_picture(cells: &[Rgb]) -> bool {
    cells.iter().filter(|&&c| is_lit(c)).count() >= MIN_LIT_CELLS
}

/// Percent from the edge where the picture starts, or `None` if there's no picture in
/// reach (all dark). One edge's samples: ROWS rows of CELLS cells, outermost first.
fn picture_start(samples: &[Rgb]) -> Option<u32> {
    let rows: Vec<bool> = samples.chunks(CELLS as usize).map(row_is_picture).collect();
    (0..ROWS - 1).find(|&r| rows[r as usize] && rows[r as usize + 1])
}

/// Both sides agree (within one row): the larger. Otherwise no decision.
fn pair(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(a), Some(b)) if a.abs_diff(b) <= 1 => Some(a.max(b)),
        _ => None,
    }
}

/// Tracks the bars on one monitor over time.
#[derive(Debug)]
pub struct Detector {
    w: u32,
    h: u32,
    current: Bars,
    pending: Option<(Bars, Instant)>,
    last_probe: Option<Instant>,
    /// Since when each pair (top/bottom, left/right) has disagreed with one side lit at
    /// the edge.
    stuck_since: [Option<Instant>; 2],
}

/// The bar for one pair of opposite sides: their agreed size if they agree; 0 once one
/// side has shown picture at the edge without agreement for [`UNSTICK`]; else `current`.
fn axis(
    stuck_since: &mut Option<Instant>,
    (a, b): (Option<u32>, Option<u32>),
    current: u32,
    len: u32,
    now: Instant,
) -> u32 {
    if let Some(p) = pair(a, b) {
        *stuck_since = None;
        return len * p / 100;
    }
    if current == 0 || (a != Some(0) && b != Some(0)) {
        *stuck_since = None; // nothing to unstick, or no side shows picture at the edge
        return current;
    }
    let since = *stuck_since.get_or_insert(now);
    if now.duration_since(since) >= UNSTICK {
        0
    } else {
        current
    }
}

impl Detector {
    pub fn new(w: u32, h: u32) -> Self {
        Detector {
            w,
            h,
            current: Bars::default(),
            pending: None,
            last_probe: None,
            stuck_since: [None; 2],
        }
    }

    pub fn bars(&self) -> Bars {
        self.current
    }

    /// True when it's time for another probe pass.
    pub fn due(&self, now: Instant) -> bool {
        self.last_probe.is_none_or(|t| now.duration_since(t) >= PROBE_INTERVAL)
    }

    /// Feed one probe pass (samples in [`probes`] order). Returns the new bars when they
    /// change. A pass of any other size is ignored.
    pub fn update(&mut self, samples: &[Rgb], now: Instant) -> Option<Bars> {
        self.last_probe = Some(now);
        let per_edge = (ROWS * CELLS) as usize;
        if samples.len() != EDGES.len() * per_edge {
            return None;
        }
        let starts: Vec<Option<u32>> = samples.chunks(per_edge).map(picture_start).collect();
        let [top, bottom, left, right] = starts[..] else {
            return None;
        };
        let [v_since, h_since] = &mut self.stuck_since;
        let seen = Bars {
            vertical: axis(v_since, (top, bottom), self.current.vertical, self.h, now),
            horizontal: axis(h_since, (left, right), self.current.horizontal, self.w, now),
        };
        if seen == self.current {
            self.pending = None;
            return None;
        }
        match self.pending {
            Some((p, since)) if p == seen => {
                if now.duration_since(since) >= HOLD {
                    self.current = seen;
                    self.pending = None;
                    return Some(seen);
                }
            }
            _ => self.pending = Some((seen, now)),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 1920;
    const H: u32 = 1080;
    const PICTURE: Rgb = Rgb::new(180, 120, 60);
    const BLACK: Rgb = Rgb::BLACK;
    const WHITE: Rgb = Rgb::new(230, 230, 230);

    /// Probe samples for a screen drawn by `img(x, y)` (sampled at each zone's centre).
    fn render(img: impl Fn(u32, u32) -> Rgb) -> Vec<Rgb> {
        probes(W, H).0.iter().map(|z| img(z.x + z.w / 2, z.y + z.h / 2)).collect()
    }

    /// Letterbox: bars of `bar` px above and below.
    fn letterbox(bar: u32) -> impl Fn(u32, u32) -> Rgb {
        move |_, y| if y < bar || y >= H - bar { BLACK } else { PICTURE }
    }

    /// Feed the same screen long enough to pass the hold time; return the final bars.
    fn settle(d: &mut Detector, samples: &[Rgb], start: Instant) -> Bars {
        for i in 0..5 {
            d.update(samples, start + PROBE_INTERVAL * i);
        }
        d.bars()
    }

    #[test]
    fn probes_fit_inside_their_bands() {
        let (zones, bands) = probes(W, H);
        assert_eq!(zones.len(), (4 * ROWS * CELLS) as usize);
        let per_edge = (ROWS * CELLS) as usize;
        for (i, z) in zones.iter().enumerate() {
            assert!(bands[i / per_edge].contains(z), "zone {i} {z:?}");
        }
    }

    #[test]
    fn finds_2_39_letterbox() {
        // 2.39:1 on 16:9 → bars of 12.8 % (138 px).
        let mut d = Detector::new(W, H);
        let bars = settle(&mut d, &render(letterbox(138)), Instant::now());
        assert!((12..=13).contains(&(bars.vertical * 100 / H)), "{bars:?}");
        assert_eq!(bars.horizontal, 0);
        let p = bars.picture(W, H);
        assert!(p.y >= 129 && p.y <= 141 && p.y + p.h <= H - 129);
    }

    #[test]
    fn bars_reset_after_a_film_ends_into_lopsided_content() {
        let mut d = Detector::new(W, H);
        let t = Instant::now();
        assert_ne!(settle(&mut d, &render(letterbox(138)), t), Bars::default());
        // A game: dark sky in the top 20 %, lit HUD down to the bottom edge.
        let game = |_, y: u32| if y < H / 5 { BLACK } else { PICTURE };
        let s = render(game);
        let later = t + Duration::from_secs(10);
        // Within UNSTICK the old bars stay…
        assert_ne!(settle(&mut d, &s, later), Bars::default());
        // …after it, plus the hold time, they're gone.
        for i in 0..=40 {
            d.update(&s, later + PROBE_INTERVAL * i);
        }
        assert_eq!(d.bars().vertical, 0);
    }

    #[test]
    fn finds_pillarbox() {
        // 4:3 on 16:9 → 240 px bars left and right (12.5 %).
        let img = |x: u32, _| if !(240..W - 240).contains(&x) { BLACK } else { PICTURE };
        let bars = settle(&mut Detector::new(W, H), &render(img), Instant::now());
        assert!((12..=13).contains(&(bars.horizontal * 100 / W)), "{bars:?}");
        assert_eq!(bars.vertical, 0);
    }

    #[test]
    fn change_waits_for_the_hold_time() {
        let mut d = Detector::new(W, H);
        let s = render(letterbox(138));
        let t = Instant::now();
        assert_eq!(d.update(&s, t), None);
        assert_eq!(d.update(&s, t + Duration::from_millis(300)), None);
        assert!(d.update(&s, t + HOLD).is_some());
    }

    #[test]
    fn subtitles_in_the_bottom_bar_change_nothing() {
        let mut d = Detector::new(W, H);
        let t = Instant::now();
        let base = settle(&mut d, &render(letterbox(138)), t);
        // Two centred lines of white text inside the bottom bar, 40 % of the width.
        let subs = |x: u32, y: u32| {
            let in_text = (H - 100..H - 40).contains(&y) && (W * 3 / 10..W * 7 / 10).contains(&x);
            if in_text {
                WHITE
            } else {
                letterbox(138)(x, y)
            }
        };
        assert_eq!(settle(&mut d, &render(subs), t + Duration::from_secs(2)), base);
    }

    #[test]
    fn player_controls_across_the_bottom_change_nothing() {
        let mut d = Detector::new(W, H);
        let t = Instant::now();
        let base = settle(&mut d, &render(letterbox(138)), t);
        let controls = |x: u32, y: u32| if y >= H - 60 { WHITE } else { letterbox(138)(x, y) };
        assert_eq!(settle(&mut d, &render(controls), t + Duration::from_secs(2)), base);
    }

    #[test]
    fn dark_sky_over_a_lit_ground_is_not_a_bar() {
        let sky = |_, y: u32| if y < H / 5 { BLACK } else { PICTURE };
        let bars = settle(&mut Detector::new(W, H), &render(sky), Instant::now());
        assert_eq!(bars, Bars::default());
    }

    #[test]
    fn fade_to_black_keeps_the_bars() {
        let mut d = Detector::new(W, H);
        let t = Instant::now();
        let base = settle(&mut d, &render(letterbox(138)), t);
        assert_ne!(base, Bars::default());
        assert_eq!(settle(&mut d, &render(|_, _| BLACK), t + Duration::from_secs(2)), base);
    }

    #[test]
    fn bars_go_away_when_the_film_ends() {
        let mut d = Detector::new(W, H);
        let t = Instant::now();
        settle(&mut d, &render(letterbox(138)), t);
        let full = settle(&mut d, &render(|_, _| PICTURE), t + Duration::from_secs(2));
        assert_eq!(full, Bars::default());
    }

    #[test]
    fn probes_are_due_every_interval() {
        let mut d = Detector::new(W, H);
        let t = Instant::now();
        assert!(d.due(t));
        d.update(&render(|_, _| PICTURE), t);
        assert!(!d.due(t + Duration::from_millis(100)));
        assert!(d.due(t + PROBE_INTERVAL));
    }

    #[test]
    fn a_probe_pass_of_the_wrong_size_is_ignored() {
        let mut d = Detector::new(1920, 1080);
        // One row short; only the last row there is lit, so the search reaches the end.
        let mut short = vec![Rgb::BLACK; (EDGES.len() * (ROWS * CELLS) as usize) - 8];
        let n = short.len();
        short[n - 8..].fill(Rgb::new(200, 200, 200));
        assert_eq!(d.update(&short, Instant::now()), None);
    }
}
