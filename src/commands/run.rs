//! `ledsync run` — the screen sync loop.

use super::frame_loop;
use crate::capture::{self, Capture};
use crate::color::{Rgb, ScreenFilter, Smoother};
use crate::config::Config;
use crate::error::Result;
use crate::layout::Rect;
use crate::session::{self, Configured};
use std::time::{Duration, Instant};

/// Resend unchanged frames this often so the strip never falls back to its own effect.
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// After a failure, wait this long before retrying (and before reporting again).
const RETRY: Duration = Duration::from_secs(1);

/// "Not before" gate used to rate-limit retries and error messages.
struct Backoff(Instant);

impl Backoff {
    fn ready(&self) -> bool {
        Instant::now() >= self.0
    }
    fn wait(&mut self) {
        self.0 = Instant::now() + RETRY;
    }
}

/// One strip with its monitor capture and per-frame buffers.
struct Synced {
    target: Configured,
    capture: Box<dyn Capture>,
    smoother: Smoother,
    sampled: Vec<Rgb>,
    leds: Vec<Rgb>,
    sent: Vec<Rgb>,
    last_send: Instant,
    capture_errors: Backoff,
    strip_errors: Backoff,
    /// Monitor size the zones were computed for.
    size: (u32, u32),
}

impl Synced {
    fn new(target: Configured, smoothing: f32) -> Result<Self> {
        let capture = capture::open(&target.cfg.display)?;
        let n = target.cfg.layout().led_count() as usize;
        let mut s = Synced {
            target,
            capture,
            smoother: Smoother::new(smoothing, n),
            sampled: vec![Rgb::BLACK; n],
            leds: Vec::with_capacity(n),
            sent: Vec::new(),
            last_send: Instant::now(),
            capture_errors: Backoff(Instant::now()),
            strip_errors: Backoff(Instant::now()),
            size: (0, 0),
        };
        s.fit_to_monitor();
        Ok(s)
    }

    /// (Re)compute the LED zones for the monitor's current size.
    fn fit_to_monitor(&mut self) {
        let layout = self.target.cfg.layout();
        let (w, h) = self.capture.size();
        let screen = Rect::screen(w, h);
        self.capture.set_regions(layout.zones(screen), layout.bands(screen));
        self.size = (w, h);
        let (name, display) = (self.target.cfg.name(), &self.target.cfg.display);
        println!("strip {name} ← monitor {display} ({w}x{h}, {} LEDs)", layout.led_count());
    }

    fn tick(&mut self, config: &Config, filter: &ScreenFilter) {
        if let Err(e) = self.capture.sample(&mut self.sampled, None) {
            if self.capture_errors.ready() {
                eprintln!("capture ({}): {e}", self.target.cfg.display);
                self.capture_errors.wait();
            }
        }
        if self.capture.size() != self.size {
            self.fit_to_monitor(); // resolution changed mid-run
        }
        self.smoother.apply(&self.sampled, &mut self.leds);
        self.leds.iter_mut().for_each(|c| *c = filter.apply(*c));
        let unchanged = self.leds == self.sent && self.last_send.elapsed() < KEEP_ALIVE;
        if unchanged || !self.strip_errors.ready() {
            return;
        }
        if let Err(e) = self.target.strip.send_leds(&self.leds) {
            eprintln!("strip {}: {e} — reconnecting", self.target.cfg.name());
            match session::reconnect(config, &self.target.cfg) {
                Some(strip) => self.target.strip = strip,
                None => self.strip_errors.wait(),
            }
            return;
        }
        self.sent.clone_from(&self.leds);
        self.last_send = Instant::now();
    }
}

/// `ledsync run`: screen sync, whatever `mode` the config says.
pub fn run(path: &str, limit: Option<Duration>) -> Result<()> {
    sync(&Config::load(path)?, limit)
}

/// The screen sync loop, until stopped or `limit`; LEDs off at the end.
pub fn sync(config: &Config, limit: Option<Duration>) -> Result<()> {
    let filter = config.screen_filter();
    let mut synced = session::open_configured(config)?
        .into_iter()
        .map(|t| Synced::new(t, config.smoothing as f32))
        .collect::<Result<Vec<_>>>()?;
    println!("syncing at {} fps — close this window or press Ctrl+C to stop", config.fps);
    let result = frame_loop(config.fps, limit, |_| {
        synced.iter_mut().for_each(|s| s.tick(config, &filter));
        Ok(())
    });
    for s in &mut synced {
        let _ = s.target.strip.off();
    }
    println!("stopped, LEDs off");
    result
}
