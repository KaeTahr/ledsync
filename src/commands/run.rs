//! `ledsync run` — the screen sync loop.

use super::frame_loop;
use crate::capture::{self, Capture};
use crate::color::{Rgb, ScreenFilter, Smoother};
use crate::config::Config;
use crate::error::Result;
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
}

impl Synced {
    fn new(target: Configured, smoothing: f32) -> Result<Self> {
        let layout = target.cfg.layout();
        let mut capture = capture::open(&target.cfg.display)?;
        let (w, h) = capture.size();
        capture.set_regions(layout.zones(w, h), layout.bands(w, h));
        let n = layout.led_count() as usize;
        println!(
            "strip {} ← monitor {} ({w}x{h}, {n} LEDs)",
            target.cfg.name(),
            target.cfg.display
        );
        Ok(Synced {
            target,
            capture,
            smoother: Smoother::new(smoothing, n),
            sampled: vec![Rgb::BLACK; n],
            leds: Vec::with_capacity(n),
            sent: Vec::new(),
            last_send: Instant::now(),
            capture_errors: Backoff(Instant::now()),
            strip_errors: Backoff(Instant::now()),
        })
    }

    fn tick(&mut self, filter: &ScreenFilter) {
        if let Err(e) = self.capture.sample(&mut self.sampled) {
            if self.capture_errors.ready() {
                eprintln!("capture ({}): {e}", self.target.cfg.display);
                self.capture_errors.wait();
            }
        }
        self.smoother.apply(&self.sampled, &mut self.leds);
        self.leds.iter_mut().for_each(|c| *c = filter.apply(*c));
        let unchanged = self.leds == self.sent && self.last_send.elapsed() < KEEP_ALIVE;
        if unchanged || !self.strip_errors.ready() {
            return;
        }
        if let Err(e) = self.target.strip.send_leds(&self.leds) {
            eprintln!("strip {}: {e} — reconnecting", self.target.cfg.name());
            match session::reconnect(&self.target.cfg) {
                Some(strip) => self.target.strip = strip,
                None => self.strip_errors.wait(),
            }
            return;
        }
        self.sent.clone_from(&self.leds);
        self.last_send = Instant::now();
    }
}

pub fn run(path: &str, limit: Option<Duration>) -> Result<()> {
    let config = Config::load(path)?;
    let filter = config.screen_filter();
    let mut synced = session::open_configured(&config)?
        .into_iter()
        .map(|t| Synced::new(t, config.smoothing as f32))
        .collect::<Result<Vec<_>>>()?;
    println!("running at {} fps — Ctrl+C to stop", config.fps);
    let result = frame_loop(config.fps, limit, |_| {
        synced.iter_mut().for_each(|s| s.tick(&filter));
        Ok(())
    });
    for s in &mut synced {
        let _ = s.target.strip.off();
    }
    println!("stopped, LEDs off");
    result
}
