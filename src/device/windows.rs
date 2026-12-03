//! Windows raw HID via hidapi's pure-Rust Windows backend.

use super::HidIo;
use crate::error::{Context, Result};
use crate::protocol::{MANUFACTURER, PID, REPORT_LEN, VID};
use hidapi::{HidApi, HidDevice};
use std::ffi::CString;
use std::time::Duration;

pub fn list_paths() -> Result<Vec<String>> {
    let api = HidApi::new().context("HID init")?;
    let mut paths: Vec<String> = api
        .device_list()
        .filter(|d| {
            d.vendor_id() == VID
                && d.product_id() == PID
                && d.interface_number() == 0
                && d.manufacturer_string().is_none_or(|m| m == MANUFACTURER)
        })
        .map(|d| d.path().to_string_lossy().into_owned())
        .collect();
    paths.sort();
    paths.dedup();
    Ok(paths)
}

pub(super) fn open(path: &str) -> Result<Box<dyn HidIo>> {
    let api = HidApi::new().context("HID init")?;
    let cpath = CString::new(path).context(path)?;
    let dev = api.open_path(&cpath).context(format!("open {path}"))?;
    Ok(Box::new(Hid(dev)))
}

struct Hid(HidDevice);

impl HidIo for Hid {
    fn write_report(&mut self, r: &[u8; REPORT_LEN]) -> Result<()> {
        self.0.write(r).map(drop).context("HID write")
    }

    fn read_report(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<usize> {
        self.0
            .read_timeout(buf, timeout.as_millis() as i32)
            .context("HID read")
    }
}
