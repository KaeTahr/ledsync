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
    let reply = conn.randr_get_monitors(root, true).context("RandR")?.reply().context("RandR")?;
    reply
        .monitors
        .into_iter()
        .map(|m| {
            let name = conn.get_atom_name(m.name).context("atom")?.reply().context("atom")?;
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
    let shm = conn.shm_query_version().ok().and_then(|c| c.reply().ok()).is_some();
    Ok(Box::new(X11 { conn, root, monitor, leds: BandSet::new(shm), probes: BandSet::new(shm) }))
}

/// One shared-memory buffer, sized for one band.
struct Segment {
    seg: shm::Seg,
    addr: *mut u8,
    len: usize,
}

/// Create a SysV segment of `len` bytes, attached by us and by the X server.
///
/// Once `shmget` succeeds, every path marks the id for removal (so the segment goes away
/// when both sides have detached), and every error path after `shmat` detaches it.
fn alloc_segment(conn: &RustConnection, len: usize) -> Result<Segment> {
    // SAFETY: plain syscall; no pointers involved.
    let id = unsafe { libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600) };
    if id < 0 {
        return Err(Error::new("shmget failed"));
    }
    // SAFETY: `id` is the segment just created; a null address lets the kernel choose.
    let addr = unsafe { libc::shmat(id, std::ptr::null(), 0) };
    // The X server attaches by id, so the id must stay valid until its attach is done.
    let attached = if addr as isize == -1 {
        Err(Error::new("shmat failed"))
    } else {
        attach_to_server(conn, id)
    };
    // SAFETY: `id` is ours; IPC_RMID with a null buffer only marks it for removal.
    unsafe { libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()) };
    match attached {
        Ok(seg) => Ok(Segment { seg, addr: addr.cast(), len }),
        Err(e) => {
            if addr as isize != -1 {
                // SAFETY: `addr` came from a successful shmat and is detached only here.
                unsafe { libc::shmdt(addr) };
            }
            Err(e)
        }
    }
}

/// Have the X server attach segment `id`; returns the X11 name for it.
fn attach_to_server(conn: &RustConnection, id: libc::c_int) -> Result<shm::Seg> {
    let seg = conn.generate_id().context("X11 id")?;
    let shmid = u32::try_from(id).context("shm id")?;
    conn.shm_attach(seg, shmid, false).context("shm attach")?.check().context("shm attach")?;
    Ok(seg)
}

/// One set of regions read together (the LED zones, or the movie-mode probes), with its
/// own shared-memory buffers so changing one set never disturbs the other.
struct BandSet {
    zones: Vec<Rect>,
    bands: Vec<Rect>,
    /// Index of the band each zone lies in.
    zone_band: Vec<usize>,
    segments: Vec<Segment>,
    /// Band pixels when shared memory is unavailable.
    fallback: Vec<Vec<u8>>,
    shm: bool,
}

impl BandSet {
    fn new(shm: bool) -> Self {
        BandSet {
            zones: Vec::new(),
            bands: Vec::new(),
            zone_band: Vec::new(),
            segments: Vec::new(),
            fallback: Vec::new(),
            shm,
        }
    }

    fn free(&mut self, conn: &RustConnection) {
        for s in self.segments.drain(..) {
            let _ = conn.shm_detach(s.seg);
            // SAFETY: addr came from shmat and is detached exactly once.
            unsafe { libc::shmdt(s.addr as *const libc::c_void) };
        }
        let _ = conn.flush();
    }

    fn set(&mut self, conn: &RustConnection, zones: Vec<Rect>, bands: Vec<Rect>) {
        self.free(conn);
        self.zone_band =
            zones.iter().map(|z| bands.iter().position(|b| b.contains(z)).unwrap_or(0)).collect();
        for b in &bands {
            if !self.shm {
                break;
            }
            match alloc_segment(conn, (b.w * b.h * 4) as usize) {
                Ok(s) => self.segments.push(s),
                Err(_) => {
                    self.free(conn);
                    self.shm = false; // e.g. a remote display: use GetImage
                }
            }
        }
        self.zones = zones;
        self.bands = bands;
    }

    /// Fetch every band (into its segment, or into `fallback` without SHM).
    fn grab(&mut self, conn: &RustConnection, root: Window, origin: (i16, i16)) -> Result<()> {
        self.fallback.clear();
        for (i, b) in self.bands.iter().enumerate() {
            let (x, y) = (origin.0 + b.x as i16, origin.1 + b.y as i16);
            let (w, h) = (b.w as u16, b.h as u16);
            if self.shm {
                let fmt = ImageFormat::Z_PIXMAP.into();
                conn.shm_get_image(root, x, y, w, h, !0, fmt, self.segments[i].seg, 0)
                    .context("shm get image")?
                    .reply()
                    .context("shm get image")?;
            } else {
                let r = conn.get_image(ImageFormat::Z_PIXMAP, root, x, y, w, h, !0);
                self.fallback.push(r.context("get image")?.reply().context("get image")?.data);
            }
        }
        Ok(())
    }

    /// Pixels of band `i` from the last grab.
    fn pixels(&self, i: usize) -> &[u8] {
        if self.shm {
            let s = &self.segments[i];
            // SAFETY: the segment stays attached (and `len` bytes long) until `free`.
            unsafe { std::slice::from_raw_parts(s.addr, s.len) }
        } else {
            &self.fallback[i]
        }
    }

    /// Average every zone of the last grab into `out`.
    fn average_into(&self, out: &mut [Rgb]) {
        for ((o, z), &bi) in out.iter_mut().zip(&self.zones).zip(&self.zone_band) {
            let b = self.bands[bi];
            let local = Rect { x: z.x - b.x, y: z.y - b.y, w: z.w, h: z.h };
            *o = average_bgrx(self.pixels(bi), b.w as usize * 4, local);
        }
    }
}

struct X11 {
    conn: RustConnection,
    root: Window,
    monitor: Monitor,
    leds: BandSet,
    probes: BandSet,
}

impl Drop for X11 {
    fn drop(&mut self) {
        self.leds.free(&self.conn);
        self.probes.free(&self.conn);
    }
}

impl Capture for X11 {
    fn size(&self) -> (u32, u32) {
        (self.monitor.w, self.monitor.h)
    }

    fn set_regions(&mut self, zones: Vec<Rect>, bands: Vec<Rect>) {
        self.leds.set(&self.conn, zones, bands);
    }

    fn set_probes(&mut self, zones: Vec<Rect>, bands: Vec<Rect>) {
        self.probes.set(&self.conn, zones, bands);
    }

    fn sample(&mut self, out: &mut [Rgb], probes: Option<&mut [Rgb]>) -> Result<bool> {
        let origin = (self.monitor.x as i16, self.monitor.y as i16);
        self.leds.grab(&self.conn, self.root, origin)?;
        self.leds.average_into(out);
        if let Some(p) = probes {
            self.probes.grab(&self.conn, self.root, origin)?;
            self.probes.average_into(p);
        }
        Ok(true)
    }
}
