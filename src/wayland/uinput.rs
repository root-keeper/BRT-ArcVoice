// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 ByReT (FqU)

//! Persistent `/dev/uinput` virtual keyboard for Wayland `Ctrl+V` / `Ctrl+Shift+V` injection.

use anyhow::{Context, Result};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::thread;
use std::time::Duration;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const SYN_REPORT: u16 = 0;
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_V: u16 = 47;

// Linux ioctl numbers for /dev/uinput on x86-64.
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

#[repr(C)]
struct UinputSetup {
    id_bustype: u16,
    id_vendor: u16,
    id_product: u16,
    id_version: u16,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

/// Persistent virtual keyboard backed by `/dev/uinput`.
pub struct VirtualKeyboard {
    file: File,
}

impl VirtualKeyboard {
    /// Open and register the virtual keyboard device.
    ///
    /// Returns `Ok(None)` when `/dev/uinput` is missing or access is denied (graceful `CopyOnly` fallback).
    pub fn try_open() -> Result<Option<Self>> {
        let file = match OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
        {
            Ok(f) => f,
            Err(err)
                if err.kind() == std::io::ErrorKind::PermissionDenied
                    || err.kind() == std::io::ErrorKind::NotFound =>
            {
                log::info!("uinput unavailable ({err}); falling back to clipboard-only mode");
                return Ok(None);
            }
            Err(err) => return Err(err).context("open /dev/uinput"),
        };

        let fd = file.as_raw_fd();
        // SAFETY: fd is a valid open /dev/uinput descriptor and ioctl args match the Linux uinput ABI.
        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int) < 0 {
                return Err(std::io::Error::last_os_error()).context("UI_SET_EVBIT");
            }
            for key in [KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_V] {
                if libc::ioctl(fd, UI_SET_KEYBIT, key as libc::c_int) < 0 {
                    return Err(std::io::Error::last_os_error()).context("UI_SET_KEYBIT");
                }
            }

            let mut name = [0u8; 80];
            let label = b"ArcVoice Virtual Keyboard";
            name[..label.len()].copy_from_slice(label);
            let setup = UinputSetup {
                id_bustype: 0x03, // BUS_USB
                id_vendor: 0x1234,
                id_product: 0x5678,
                id_version: 1,
                name,
                ff_effects_max: 0,
            };
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 {
                return Err(std::io::Error::last_os_error()).context("UI_DEV_SETUP");
            }
            if libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err(std::io::Error::last_os_error()).context("UI_DEV_CREATE");
            }
        }

        // Allow udev/libinput/compositor to register the new virtual keyboard device.
        thread::sleep(Duration::from_millis(80));
        log::info!("uinput virtual keyboard initialized");
        Ok(Some(Self { file }))
    }

    fn emit(&mut self, type_: u16, code: u16, value: i32) -> Result<()> {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        // SAFETY: InputEvent is #[repr(C)] with no uninitialized padding bytes.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent).cast::<u8>(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        self.file.write_all(bytes).context("write input_event")?;
        Ok(())
    }

    /// Inject `Ctrl+V` (or `Ctrl+Shift+V` when `with_shift` is true).
    pub fn send_paste(&mut self, with_shift: bool) -> Result<()> {
        self.emit(EV_KEY, KEY_LEFTCTRL, 1)?;
        if with_shift {
            self.emit(EV_KEY, KEY_LEFTSHIFT, 1)?;
        }
        self.emit(EV_SYN, SYN_REPORT, 0)?;
        thread::sleep(Duration::from_millis(15));

        self.emit(EV_KEY, KEY_V, 1)?;
        self.emit(EV_SYN, SYN_REPORT, 0)?;
        thread::sleep(Duration::from_millis(25));

        self.emit(EV_KEY, KEY_V, 0)?;
        if with_shift {
            self.emit(EV_KEY, KEY_LEFTSHIFT, 0)?;
        }
        self.emit(EV_KEY, KEY_LEFTCTRL, 0)?;
        self.emit(EV_SYN, SYN_REPORT, 0)?;
        Ok(())
    }
}

impl Drop for VirtualKeyboard {
    fn drop(&mut self) {
        // SAFETY: destroying the virtual device created by this struct before closing fd.
        unsafe {
            let _ = libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}
