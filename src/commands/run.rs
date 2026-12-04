//! `ledsync run` — the screen sync loop.

use super::frame_loop;
use crate::capture::{self, Capture, Regions};
use crate::color::{Rgb, ScreenFilter, Smoother};
use crate::config::Config;
use crate::error::Result;
use crate::layout::Rect;
use crate::letterbox::{self, Detector};
use crate::session::{self, Configured};
use std::fmt::Arguments;
use std::io::Write;
use std::time::{Duration, Instant};

/// Print a status line while syncing. Write errors are ignored: once the terminal is gone
/// (closed launcher, SIGHUP) `println!` would panic and abort before the LEDs go off.
fn note(msg: Arguments) {
    let _ = writeln!(std::io::stdout(), "{msg}");
}

/// Like [`note`], for problems (stderr).
fn warn(msg: Arguments) {
    let _ = writeln!(std::io::stderr(), "{msg}");
}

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

/// Movie mode state for one monitor: the bar detector and its probe samples.
struct Movie {
    detector: Detector,
    samples: Vec<Rgb>,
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
    movie: Option<Movie>,
}

impl Synced {
    fn new(target: Configured, config: &Config) -> Result<Self> {
        let capture = capture::open(&target.cfg.display)?;
        let n = target.cfg.layout().led_count() as usize;
        let mut s = Synced {
            target,
            capture,
            #[allow(clippy::cast_possible_truncation)] // 0–0.95; f32 is plenty
            smoother: Smoother::new(config.smoothing as f32, n),
            sampled: vec![Rgb::BLACK; n],
            leds: Vec::with_capacity(n),
            sent: Vec::new(),
            last_send: Instant::now(),
            capture_errors: Backoff(Instant::now()),
            strip_errors: Backoff(Instant::now()),
            size: (0, 0),
            movie: config
                .movie
                .then(|| Movie { detector: Detector::new(0, 0), samples: Vec::new() }),
        };
        s.fit_to_monitor();
        Ok(s)
    }

    /// (Re)compute everything that depends on the monitor's size: the LED zones (around
    /// the whole screen to start with) and, in movie mode, the probes and the detector.
    fn fit_to_monitor(&mut self) {
        let (w, h) = self.capture.size();
        self.size = (w, h);
        if let Some(movie) = &mut self.movie {
            let (zones, bands) = letterbox::probes(w, h);
            movie.samples = vec![Rgb::BLACK; zones.len()];
            movie.detector = Detector::new(w, h);
            self.capture.set_probes(Regions { zones, bands });
        }
        self.lay_out(Rect::screen(w, h));
        let (name, display) = (self.target.cfg.name(), &self.target.cfg.display);
        let leds = self.target.cfg.layout().led_count();
        note(format_args!("strip {name} ← monitor {display} ({w}x{h}, {leds} LEDs)"));
    }

    /// Put the LED zones around `area`: the whole screen, or the picture inside bars.
    fn lay_out(&mut self, area: Rect) {
        let layout = self.target.cfg.layout();
        self.capture.set_regions(Regions { zones: layout.zones(area), bands: layout.bands(area) });
    }

    /// Sample the screen, probing for black bars too when movie mode wants a probe.
    fn sample(&mut self) {
        let now = Instant::now();
        let probe = self.movie.as_mut().filter(|m| m.detector.due(now));
        let probing = probe.is_some();
        let result = match probe {
            Some(m) => self.capture.sample(&mut self.sampled, Some(&mut m.samples)),
            None => self.capture.sample(&mut self.sampled, None),
        };
        match result {
            // Only a real new frame feeds the detector, so a static screen doesn't
            // count towards the hold time.
            Ok(true) if probing => self.update_bars(now),
            Ok(_) => {}
            Err(e) if self.capture_errors.ready() => {
                warn(format_args!("capture ({}): {e}", self.target.cfg.display));
                self.capture_errors.wait();
            }
            Err(_) => {}
        }
    }

    /// Feed the latest probe pass to the detector; re-lay the LEDs when the bars change.
    fn update_bars(&mut self, now: Instant) {
        let Some(movie) = &mut self.movie else { return };
        let Some(bars) = movie.detector.update(&movie.samples, now) else { return };
        let (w, h) = self.size;
        let percent = |px: u32, of: u32| (px * 100 + of / 2) / of.max(1); // rounded
        note(format_args!(
            "{} bars: top/bottom {} px ({}%), left/right {} px ({}%)",
            self.target.cfg.display,
            bars.vertical,
            percent(bars.vertical, h),
            bars.horizontal,
            percent(bars.horizontal, w)
        ));
        self.lay_out(bars.picture(w, h));
    }

    fn tick(&mut self, config: &Config, filter: &ScreenFilter) {
        self.sample();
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
            warn(format_args!("strip {}: {e} — reconnecting", self.target.cfg.name()));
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
        .map(|t| Synced::new(t, config))
        .collect::<Result<Vec<_>>>()?;
    let movie = if config.movie { ", movie mode" } else { "" };
    println!("syncing at {} fps{movie} — close this window or press Ctrl+C to stop", config.fps);
    let result = frame_loop(config.fps, limit, |_| {
        synced.iter_mut().for_each(|s| s.tick(config, &filter));
        Ok(())
    });
    session::turn_off(synced.iter_mut().map(|s| &mut s.target));
    println!("stopped, LEDs off");
    result
}
