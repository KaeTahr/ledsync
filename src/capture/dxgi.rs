//! Windows capture via DXGI Desktop Duplication.
//!
//! Each frame, only the edge bands are copied from the GPU into a full-size staging
//! texture (same positions), so zones can use monitor coordinates directly.

use super::{average_bgrx, find_monitor, Capture, Monitor, Regions};
use crate::color::Rgb;
use crate::error::{Context, Error, Result};
use crate::layout::Rect;
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;

/// Every desktop-attached output with the adapter it belongs to.
fn outputs() -> Result<Vec<(IDXGIAdapter1, IDXGIOutput, Monitor)>> {
    let mut found = Vec::new();
    // SAFETY: plain COM call with no arguments; returns an owned interface.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.context("DXGI factory")?;
    // SAFETY: `factory` is a valid interface; an index past the end returns an error.
    for a in (0..).map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok()) {
        // SAFETY: `a` is a valid adapter; an index past the end returns an error.
        for o in (0..).map_while(|j| unsafe { a.EnumOutputs(j) }.ok()) {
            // SAFETY: `o` is a valid output; the description is returned by value.
            let d = unsafe { o.GetDesc() }.context("output description")?;
            if !d.AttachedToDesktop.as_bool() {
                continue;
            }
            let r = d.DesktopCoordinates;
            let monitor = Monitor {
                name: String::from_utf16_lossy(&d.DeviceName).trim_end_matches('\0').to_string(),
                x: r.left,
                y: r.top,
                w: r.right.abs_diff(r.left),
                h: r.bottom.abs_diff(r.top),
                primary: r.left == 0 && r.top == 0,
            };
            found.push((a.clone(), o, monitor));
        }
    }
    Ok(found)
}

pub fn monitors() -> Result<Vec<Monitor>> {
    Ok(outputs()?.into_iter().map(|(_, _, m)| m).collect())
}

pub fn open(display: &str) -> Result<Box<dyn Capture>> {
    let all = outputs()?;
    let list: Vec<Monitor> = all.iter().map(|(_, _, m)| m.clone()).collect();
    let want = find_monitor(&list, display).ok_or(format!("no monitor '{display}'"))?;
    let (adapter, output, _) =
        all.into_iter().find(|(_, _, m)| *m == want).ok_or("monitor disappeared")?;
    let (mut device, mut ctx) = (None, None);
    // SAFETY: out-pointers are valid locals; the adapter outlives the call.
    let created = unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )
    };
    created.context("D3D11 device")?;
    let mut capture = Dxgi {
        device: device.ok_or("no D3D11 device")?,
        ctx: ctx.ok_or("no D3D11 context")?,
        output: output.cast().context("IDXGIOutput1")?,
        dup: None,
        staging: None,
        size: (0, 0),
        leds: Regions::default(),
        probes: Regions::default(),
    };
    capture.duplication()?; // sets the real frame size
    Ok(Box::new(capture))
}

/// A staging texture mapped for CPU reads; unmapped when dropped, on every path.
struct Mapped<'a> {
    ctx: &'a ID3D11DeviceContext,
    tex: &'a ID3D11Texture2D,
    data: *const u8,
    len: usize,
    /// Bytes per row.
    stride: usize,
}

impl<'a> Mapped<'a> {
    /// Map `tex`, a staging texture, for reading.
    fn new(ctx: &'a ID3D11DeviceContext, tex: &'a ID3D11Texture2D) -> Result<Self> {
        let (_, height) = texture_size(tex);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `tex` is a CPU-readable staging texture; `m` is a valid out-pointer.
        unsafe { ctx.Map(tex, 0, D3D11_MAP_READ, 0, Some(&mut m)) }
            .context("map staging texture")?;
        let stride = m.RowPitch as usize;
        Ok(Mapped { ctx, tex, data: m.pData.cast(), len: stride * height as usize, stride })
    }

    /// The mapped pixels; borrowed from `self`, so they can't outlive the mapping.
    fn bytes(&self) -> &[u8] {
        // SAFETY: while mapped, `data` points to RowPitch × (the texture's own height)
        // readable bytes, and `len` was computed from exactly those two values.
        unsafe { std::slice::from_raw_parts(self.data, self.len) }
    }
}

impl Drop for Mapped<'_> {
    fn drop(&mut self) {
        // SAFETY: mapped in `new`, and unmapped only here.
        unsafe { self.ctx.Unmap(self.tex, 0) };
    }
}

/// Width and height of `tex`.
fn texture_size(tex: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is a valid local the call fills in.
    unsafe { tex.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}

struct Dxgi {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    output: IDXGIOutput1,
    /// Recreated after ACCESS_LOST (mode change, UAC prompt, fullscreen switch).
    dup: Option<IDXGIOutputDuplication>,
    staging: Option<ID3D11Texture2D>,
    /// Frame size as the duplication delivers it (not DPI-scaled desktop coordinates).
    size: (u32, u32),
    leds: Regions,
    probes: Regions,
}

impl Dxgi {
    fn duplication(&mut self) -> Result<IDXGIOutputDuplication> {
        if let Some(dup) = &self.dup {
            return Ok(dup.clone());
        }
        // SAFETY: device and output are valid COM objects owned by self.
        let dup =
            unsafe { self.output.DuplicateOutput(&self.device) }.context("duplicate output")?;
        // SAFETY: `dup` was just created and is valid.
        let desc = unsafe { dup.GetDesc() };
        self.size = (desc.ModeDesc.Width, desc.ModeDesc.Height);
        self.staging = None; // the mode may have changed since the last duplication
        self.dup = Some(dup.clone());
        Ok(dup)
    }

    /// CPU-readable texture matching the frame's format and size.
    fn staging_for(&mut self, frame: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        if let Some(t) = &self.staging {
            return Ok(t.clone());
        }
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `desc` is a valid local the call fills in.
        unsafe { frame.GetDesc(&mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        desc.MipLevels = 1;
        desc.ArraySize = 1;
        let mut tex = None;
        // SAFETY: `desc` describes a valid staging texture; `tex` is a valid out-pointer.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex)) }
            .context("staging texture")?;
        self.staging = tex;
        self.staging.clone().ok_or_else(|| Error::new("no staging texture"))
    }

    /// Copy `bands` of `frame` into the same places in `staging` (made from `frame`'s
    /// description, so the two have the same size). A band that doesn't fit is skipped.
    fn copy_bands(&self, staging: &ID3D11Texture2D, frame: &ID3D11Texture2D, bands: &[Rect]) {
        let (w, h) = texture_size(staging);
        let texture = Rect::screen(w, h);
        for b in bands.iter().filter(|b| texture.contains(b)) {
            let src = D3D11_BOX {
                left: b.x,
                top: b.y,
                front: 0,
                right: b.x + b.w,
                bottom: b.y + b.h,
                back: 1,
            };
            // SAFETY: both textures share format and size, and the box lies inside them.
            unsafe {
                self.ctx.CopySubresourceRegion(staging, 0, b.x, b.y, 0, frame, 0, Some(&src))
            };
        }
    }

    /// Copy the LED bands (and the probe bands, if asked) of `frame` to the CPU and
    /// average each zone.
    fn read_frame(
        &mut self,
        frame: &ID3D11Texture2D,
        out: &mut [Rgb],
        probes: Option<&mut [Rgb]>,
    ) -> Result<()> {
        let staging = self.staging_for(frame)?;
        self.copy_bands(&staging, frame, &self.leds.bands);
        if probes.is_some() {
            self.copy_bands(&staging, frame, &self.probes.bands);
        }
        let mapped = Mapped::new(&self.ctx, &staging)?;
        let (buf, stride) = (mapped.bytes(), mapped.stride);
        let average = |out: &mut [Rgb], zones: &[Rect]| {
            out.iter_mut().zip(zones).for_each(|(o, z)| *o = average_bgrx(buf, stride, *z));
        };
        average(out, &self.leds.zones);
        if let Some(p) = probes {
            average(p, &self.probes.zones);
        }
        Ok(())
    }
}

impl Capture for Dxgi {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn set_regions(&mut self, leds: Regions) {
        self.leds = leds;
    }

    fn set_probes(&mut self, probes: Regions) {
        self.probes = probes;
    }

    fn sample(&mut self, out: &mut [Rgb], probes: Option<&mut [Rgb]>) -> Result<bool> {
        let size_before = self.size;
        let dup = self.duplication()?;
        if self.size != size_before {
            // The mode changed: the regions were built for the old size. Skip this frame so
            // the caller can see the new size() and refit first.
            return Ok(false);
        }
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: out-pointers are valid locals; a timeout of 0 never blocks.
        if let Err(e) = unsafe { dup.AcquireNextFrame(0, &mut info, &mut resource) } {
            if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                return Ok(false);
            }
            self.dup = None;
            return if e.code() == DXGI_ERROR_ACCESS_LOST {
                Ok(false)
            } else {
                Err(e).context("acquire frame")
            };
        }
        // LastPresentTime == 0: only the mouse pointer moved.
        let result = match resource {
            Some(r) if info.LastPresentTime != 0 => r
                .cast::<ID3D11Texture2D>()
                .context("frame texture")
                .and_then(|tex| self.read_frame(&tex, out, probes))
                .map(|()| true),
            _ => Ok(false),
        };
        // SAFETY: the frame was acquired above and is released exactly once.
        let _ = unsafe { dup.ReleaseFrame() };
        result
    }
}
