//! Linux raw HID: `/dev/hidrawN` found through sysfs — no libusb, no libudev.

use super::HidIo;
use crate::error::{Error, Result};
use crate::protocol::{PID, REPORT_LEN, VID};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::Duration;

/// `HID_ID=0003:00001A86:0000FE07` in the hidraw device's uevent file.
fn is_strip(uevent: &str) -> bool {
    uevent
        .lines()
        .filter_map(|l| l.strip_prefix("HID_ID="))
        .any(|id| {
            let parts: Vec<&str> = id.split(':').collect();
            let hex = |s: &str| u32::from_str_radix(s, 16).ok();
            parts.len() == 3
                && hex(parts[1]) == Some(VID.into())
                && hex(parts[2]) == Some(PID.into())
        })
}

/// USB interface number of a hidraw device (its parent is the USB interface).
fn interface_number(hid_device: &Path) -> Option<u8> {
    let real = fs::canonicalize(hid_device).ok()?;
    let text = fs::read_to_string(real.parent()?.join("bInterfaceNumber")).ok()?;
    u8::from_str_radix(text.trim(), 16).ok()
}

pub fn list_paths() -> Result<Vec<String>> {
    let dir = fs::read_dir("/sys/class/hidraw")
        .map_err(|e| Error::new(format!("/sys/class/hidraw: {e}")))?;
    let mut paths: Vec<String> = dir
        .flatten()
        .filter(|e| {
            let dev = e.path().join("device");
            let uevent = fs::read_to_string(dev.join("uevent")).unwrap_or_default();
            is_strip(&uevent) && interface_number(&dev).unwrap_or(0) == 0
        })
        .map(|e| format!("/dev/{}", e.file_name().to_string_lossy()))
        .collect();
    paths.sort();
    Ok(paths)
}

pub(super) fn open(path: &str) -> Result<Box<dyn HidIo>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| match e.kind() {
            ErrorKind::PermissionDenied => Error::new(format!(
                "open {path}: permission denied — install the udev rule (README)"
            )),
            _ => Error::new(format!("open {path}: {e}")),
        })?;
    Ok(Box::new(HidRaw(file)))
}

struct HidRaw(File);

impl HidIo for HidRaw {
    fn write_report(&mut self, r: &[u8; REPORT_LEN]) -> Result<()> {
        // Like hidapi: byte 0 is the report number (0 = unnumbered), the report follows.
        loop {
            match self.0.write(r) {
                Ok(_) => return Ok(()),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(e) => return Err(Error::new(format!("hidraw write: {e}"))),
            }
        }
    }

    fn read_report(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<usize> {
        let mut pfd = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: `pfd` is a valid pollfd for the duration of the call.
        if unsafe { libc::poll(&mut pfd, 1, ms) } <= 0 {
            return Ok(0);
        }
        match self.0.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(Error::new(format!("hidraw read: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognises_strip_uevent() {
        assert!(super::is_strip(
            "DRIVER=hid-generic\nHID_ID=0003:00001A86:0000FE07\n"
        ));
        assert!(!super::is_strip("HID_ID=0003:0000046D:0000C232"));
    }
}
