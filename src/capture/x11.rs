//! Linux capture for X11: reads only the edge bands of one RandR monitor through
//! MIT-SHM shared memory, falling back to plain GetImage (e.g. on remote displays).

use super::{average_bgrx, find_monitor, Capture, Monitor};
use crate::color::Rgb;
use crate::error::{Context, Error, Result};
use crate::layout::Rect;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, Window};
use x11rb::rust_connection::RustConnection;

fn connect() -> Result<(RustConnection, Window)> {
    let (conn, screen) = x11rb::connect(None).context("X11 connect")?;
    let root = conn.setup().roots[screen].root;
    Ok((conn, root))
}

fn list(conn: &RustConnection, root: Window) -> Result<Vec<Monitor>> {
    let reply = conn
        .randr_get_monitors(root, true)
        .context("RandR")?
        .reply()
        .context("RandR")?;
    reply
        .monitors
        .into_iter()
        .map(|m| {
            let name = conn
                .get_atom_name(m.name)
                .context("atom")?
                .reply()
                .context("atom")?;
            Ok(Monitor {
                name: String::from_utf8_lossy(&name.name).into_owned(),
                x: m.x.into(),
                y: m.y.into(),
                w: m.width.into(),
                h: m.height.into(),
                primary: m.primary,
            })
        })
        .collect()
}

pub fn monitors() -> Result<Vec<Monitor>> {
    let (conn, root) = connect()?;
    list(&conn, root)
}

pub fn open(display: &str) -> Result<Box<dyn Capture>> {
    let (conn, root) = connect()?;
    let monitor =
        find_monitor(&list(&conn, root)?, display).ok_or(format!("no monitor '{display}'"))?;
    let use_shm = conn
        .shm_query_version()
        .ok()
        .and_then(|c| c.reply().ok())
        .is_some();
    Ok(Box::new(X11 {
        conn,
        root,
        monitor,
        zones: Vec::new(),
        bands: Vec::new(),
        zone_band: Vec::new(),
        segments: Vec::new(),
        fallback: Vec::new(),
        use_shm,
    }))
}

/// One shared-memory buffer, sized for one band.
struct Segment {
    seg: shm::Seg,
    addr: *mut u8,
    len: usize,
}

struct X11 {
    conn: RustConnection,
    root: Window,
    monitor: Monitor,
    zones: Vec<Rect>,
    bands: Vec<Rect>,
    /// Index of the band each zone lies in.
    zone_band: Vec<usize>,
    segments: Vec<Segment>,
    /// Band pixels when shared memory is unavailable.
    fallback: Vec<Vec<u8>>,
    use_shm: bool,
}

impl X11 {
    fn free_segments(&mut self) {
        for s in self.segments.drain(..) {
            let _ = self.conn.shm_detach(s.seg);
            // SAFETY: addr came from shmat and is detached exactly once.
            unsafe { libc::shmdt(s.addr as *const libc::c_void) };
        }
        let _ = self.conn.flush();
    }

    fn alloc_segment(&self, len: usize) -> Result<Segment> {
        // SAFETY: standard SysV shm lifecycle; the id is marked for removal right after
        // attaching, so the segment disappears once both we and the X server detach.
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return Err(Error::new("shmget failed"));
            }
            let addr = libc::shmat(id, std::ptr::null(), 0);
            if addr as isize == -1 {
                libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
                return Err(Error::new("shmat failed"));
            }
            let seg = self.conn.generate_id().context("X11 id")?;
            let attached = self
                .conn
                .shm_attach(seg, id as u32, false)
                .context("shm attach")
                .and_then(|c| c.check().context("shm attach"));
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
            if let Err(e) = attached {
                libc::shmdt(addr);
                return Err(e);
            }
            Ok(Segment {
                seg,
                addr: addr as *mut u8,
                len,
            })
        }
    }

    /// Fetch every band into its shared-memory segment (or `fallback` without SHM).
    fn grab_bands(&mut self) -> Result<()> {
        let (mx, my) = (self.monitor.x as i16, self.monitor.y as i16);
        self.fallback.clear();
        for (i, b) in self.bands.iter().enumerate() {
            let (x, y, w, h) = (mx + b.x as i16, my + b.y as i16, b.w as u16, b.h as u16);
            if self.use_shm {
                let fmt = ImageFormat::Z_PIXMAP.into();
                self.conn
                    .shm_get_image(self.root, x, y, w, h, !0, fmt, self.segments[i].seg, 0)
                    .context("shm get image")?
                    .reply()
                    .context("shm get image")?;
            } else {
                let r = self
                    .conn
                    .get_image(ImageFormat::Z_PIXMAP, self.root, x, y, w, h, !0);
                self.fallback
                    .push(r.context("get image")?.reply().context("get image")?.data);
            }
        }
        Ok(())
    }

    /// Pixels of band `i` from the last grab.
    fn band_pixels(&self, i: usize) -> &[u8] {
        if self.use_shm {
            let s = &self.segments[i];
            // SAFETY: the segment stays attached (and `len` bytes long) while self lives.
            unsafe { std::slice::from_raw_parts(s.addr, s.len) }
        } else {
            &self.fallback[i]
        }
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        self.free_segments();
    }
}

impl Capture for X11 {
    fn size(&self) -> (u32, u32) {
        (self.monitor.w, self.monitor.h)
    }

    fn set_regions(&mut self, zones: Vec<Rect>, bands: Vec<Rect>) {
        self.free_segments();
        self.zone_band = zones
            .iter()
            .map(|z| bands.iter().position(|b| b.contains(z)).unwrap_or(0))
            .collect();
        for b in &bands {
            if !self.use_shm {
                break;
            }
            match self.alloc_segment((b.w * b.h * 4) as usize) {
                Ok(s) => self.segments.push(s),
                Err(_) => {
                    self.free_segments();
                    self.use_shm = false;
                }
            }
        }
        self.zones = zones;
        self.bands = bands;
    }

    fn sample(&mut self, out: &mut [Rgb]) -> Result<bool> {
        self.grab_bands()?;
        for ((o, z), &bi) in out.iter_mut().zip(&self.zones).zip(&self.zone_band) {
            let b = self.bands[bi];
            let local = Rect {
                x: z.x - b.x,
                y: z.y - b.y,
                w: z.w,
                h: z.h,
            };
            *o = average_bgrx(self.band_pixels(bi), b.w as usize * 4, local);
        }
        Ok(true)
    }
}
