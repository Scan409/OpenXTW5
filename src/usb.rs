//! Native Windows WinUSB driver for XTW-5 Hardware Programmer.
//! Optimized for speed (zero-alloc loops, time-throttled UI progress, FF-skip)
//! and SOP8 clip stability (FlushPipe, chunk retry on transient errors).

use crate::chip_db::ChipRecord;
use crate::protocol::{build_packet, op, parse_packet, write_packet_into};
use std::ffi::CString;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsA,
    SetupDiGetDeviceInterfaceDetailA, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_A,
};
use windows_sys::Win32::Devices::Usb::{
    WinUsb_FlushPipe, WinUsb_Free, WinUsb_Initialize, WinUsb_QueryInterfaceSettings,
    WinUsb_QueryPipe, WinUsb_ReadPipe, WinUsb_SetPipePolicy, WinUsb_WritePipe,
    PIPE_TRANSFER_TIMEOUT, USB_INTERFACE_DESCRIPTOR, WINUSB_INTERFACE_HANDLE,
    WINUSB_PIPE_INFORMATION,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileA, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};

// {F1347262-9770-2022-1013-103410341034}
const XTW5_GUID: GUID = GUID {
    data1: 0xF1347262,
    data2: 0x9770,
    data3: 0x2022,
    data4: [0x10, 0x13, 0x10, 0x34, 0x10, 0x34, 0x10, 0x34],
};

const USBD_PIPE_TYPE_BULK: i32 = 2;
const DEFAULT_TIMEOUT_MS: u32 = 2000;
const PROGRESS_INTERVAL_MS: u128 = 80;
const MAX_CHUNK_RETRIES: u8 = 2;

#[derive(Clone, Debug, Default)]
pub struct DeviceInfo {
    pub name: String,
    pub hw_version: String,
    pub serial: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct DetectResult {
    pub family: u8,
    pub jedec: [u8; 3],
    pub ch1_ok: bool,
    pub ch2_ok: bool,
}

pub struct Xtw5Device {
    file_handle: HANDLE,
    winusb_handle: WINUSB_INTERFACE_HANDLE,
    pipe_out: u8,
    pipe_in: u8,
}

unsafe impl Send for Xtw5Device {}

impl Drop for Xtw5Device {
    fn drop(&mut self) {
        unsafe {
            if !self.winusb_handle.is_null() {
                WinUsb_Free(self.winusb_handle);
                self.winusb_handle = null_mut();
            }
            if !self.file_handle.is_null() && self.file_handle != INVALID_HANDLE_VALUE {
                CloseHandle(self.file_handle);
                self.file_handle = INVALID_HANDLE_VALUE;
            }
        }
    }
}

impl Xtw5Device {
    /// Fast PnP presence check via SetupAPI without opening the USB handle.
    pub fn is_present() -> bool {
        Self::find_device_path().is_some()
    }

    pub fn open() -> Result<Self, String> {
        let path = Self::find_device_path().ok_or_else(|| "XTW-5 USB device not found".to_string())?;
        let c_path = CString::new(path).map_err(|e| e.to_string())?;

        unsafe {
            let h_file = CreateFileA(
                c_path.as_ptr() as *const u8,
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if h_file.is_null() || h_file == INVALID_HANDLE_VALUE {
                return Err("Failed to open XTW-5 device handle (is another app using it?)".into());
            }

            let mut h_winusb: WINUSB_INTERFACE_HANDLE = null_mut();
            if WinUsb_Initialize(h_file, &mut h_winusb) == 0 {
                CloseHandle(h_file);
                return Err("WinUsb_Initialize failed".into());
            }

            let mut pipe_out: u8 = 0x02;
            let mut pipe_in: u8 = 0x81;
            let mut if_desc: USB_INTERFACE_DESCRIPTOR = std::mem::zeroed();
            if WinUsb_QueryInterfaceSettings(h_winusb, 0, &mut if_desc) != 0 {
                for idx in 0..if_desc.bNumEndpoints {
                    let mut pinfo: WINUSB_PIPE_INFORMATION = std::mem::zeroed();
                    if WinUsb_QueryPipe(h_winusb, 0, idx, &mut pinfo) != 0
                        && pinfo.PipeType == USBD_PIPE_TYPE_BULK
                    {
                        if pinfo.PipeId & 0x80 != 0 {
                            pipe_in = pinfo.PipeId;
                        } else {
                            pipe_out = pinfo.PipeId;
                        }
                    }
                }
            }

            let dev = Self {
                file_handle: h_file,
                winusb_handle: h_winusb,
                pipe_out,
                pipe_in,
            };
            dev.set_timeout(pipe_in, DEFAULT_TIMEOUT_MS);
            dev.set_timeout(pipe_out, DEFAULT_TIMEOUT_MS);
            WinUsb_FlushPipe(h_winusb, pipe_in);
            Ok(dev)
        }
    }

    fn set_timeout(&self, pipe: u8, ms: u32) {
        unsafe {
            WinUsb_SetPipePolicy(
                self.winusb_handle,
                pipe,
                PIPE_TRANSFER_TIMEOUT,
                std::mem::size_of::<u32>() as u32,
                &ms as *const u32 as *const _,
            );
        }
    }

    /// After a failed exchange: throw away its late reply so it cannot be taken for the next one.
    /// The device answers in order, so the reply to a new speed query (code 0x38) means nothing older is on its way.
    fn resync(&self) -> Result<(), String> {
        let mut junk = [0u8; 4096];
        for _ in 0..2 {
            self.set_timeout(self.pipe_in, 100);
            let start = Instant::now();
            while start.elapsed().as_secs() < 2 && self.read_raw(&mut junk).is_ok() {}
            self.set_timeout(self.pipe_in, DEFAULT_TIMEOUT_MS);
            self.write_raw(&build_packet(op::SET_SPI_SPEED, &[0x0A]))?;
            while let Ok(n) = self.read_raw(&mut junk) {
                if matches!(parse_packet(&junk[..n]), Ok((0x38, _))) {
                    return Ok(());
                }
            }
        }
        Err("XTW-5 stopped responding (reconnect the USB cable)".into())
    }

    fn find_device_path() -> Option<String> {
        unsafe {
            let hdev = SetupDiGetClassDevsA(
                &XTW5_GUID,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if hdev == 0 || hdev == -1 {
                return None;
            }

            let mut if_data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            if_data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;

            let mut result = None;
            if SetupDiEnumDeviceInterfaces(hdev, null(), &XTW5_GUID, 0, &mut if_data) != 0 {
                let mut req_size: u32 = 0;
                SetupDiGetDeviceInterfaceDetailA(
                    hdev,
                    &if_data,
                    null_mut(),
                    0,
                    &mut req_size,
                    null_mut(),
                );
                if req_size > 0 {
                    let mut buf = vec![0u8; req_size as usize];
                    let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_A;
                    (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_A>() as u32;
                    if SetupDiGetDeviceInterfaceDetailA(
                        hdev,
                        &if_data,
                        detail,
                        req_size,
                        null_mut(),
                        null_mut(),
                    ) != 0
                    {
                        let path_ptr = (*detail).DevicePath.as_ptr() as *const i8;
                        let s = std::ffi::CStr::from_ptr(path_ptr).to_string_lossy().into_owned();
                        result = Some(if s.starts_with(r"\\") { s } else { format!(r"\\?\{}", s) });
                    }
                }
            }

            SetupDiDestroyDeviceInfoList(hdev);
            result
        }
    }

    #[inline]
    fn write_raw(&self, data: &[u8]) -> Result<usize, String> {
        let mut written: u32 = 0;
        let ok = unsafe {
            WinUsb_WritePipe(
                self.winusb_handle,
                self.pipe_out,
                data.as_ptr(),
                data.len() as u32,
                &mut written,
                null_mut(),
            )
        };
        if ok == 0 || written as usize != data.len() {
            return Err(format!("WinUsb_WritePipe failed ({}/{})", written, data.len()));
        }
        Ok(written as usize)
    }

    #[inline]
    fn read_raw(&self, buf: &mut [u8]) -> Result<usize, String> {
        let mut read_len: u32 = 0;
        let ok = unsafe {
            WinUsb_ReadPipe(
                self.winusb_handle,
                self.pipe_in,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read_len,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err("WinUsb_ReadPipe timeout/error".into());
        }
        Ok(read_len as usize)
    }

    pub fn transceive(&self, opcode: u8, payload: &[u8]) -> Result<Vec<u8>, String> {
        let tx = build_packet(opcode, payload);
        self.write_raw(&tx)?;
        thread::sleep(Duration::from_millis(1));
        let mut rx = [0u8; 512];
        let res = self
            .read_raw(&mut rx)
            .and_then(|n| parse_packet(&rx[..n]).map(|(_, p)| p.to_vec()));
        if res.is_err() {
            let _ = self.resync();
        }
        res
    }

    pub fn get_info(&self) -> Result<DeviceInfo, String> {
        let parse_str = |b: Vec<u8>| {
            let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
            String::from_utf8_lossy(&b[..end]).trim().to_string()
        };
        // The first try can meet data left over from a program that quit mid-read; transceive clears it
        let name = self.transceive(op::DEV_INFO, &[]).or_else(|_| self.transceive(op::DEV_INFO, &[]))?;
        let name = parse_str(name);
        let hw_version = parse_str(self.transceive(op::HW_VERSION, &[])?);
        let serial = parse_str(self.transceive(op::DEV_SERIAL, &[])?);
        Ok(DeviceInfo { name, hw_version, serial })
    }

    pub fn set_work_state(&self, state: u16) -> Result<(), String> {
        let _ = self.transceive(op::WORK_STATE, &state.to_be_bytes())?;
        Ok(())
    }

    pub fn set_spi_speed(&self, speed_idx: u8) -> Result<(), String> {
        let _ = self.transceive(op::SET_SPI_SPEED, &[speed_idx])?;
        Ok(())
    }

    /// Query persisted SPI clock setting from programmer (`Op 0x3A` with payload `0x0A`).
    pub fn get_spi_speed(&self) -> Result<u8, String> {
        let p = self.transceive(op::SET_SPI_SPEED, &[0x0A])?;
        p.first()
            .copied()
            .ok_or_else(|| "Empty SPI speed query response".into())
    }

    pub fn set_chip_params(&self, chip: &ChipRecord) -> Result<(), String> {
        let mut p = [0u8; 10];
        p[0] = chip.chip_type;
        p[1] = chip.voltage_code();
        p[2] = chip.p1;
        p[3] = chip.p2;
        p[4..6].copy_from_slice(&chip.page_size.to_be_bytes());
        p[6..10].copy_from_slice(&chip.capacity.to_be_bytes());
        let _ = self.transceive(op::SET_CHIP_PARAMS, &p)?;
        Ok(())
    }

    pub fn detect_chip(&self) -> Result<DetectResult, String> {
        let p = self.transceive(op::DETECT_CHIP, &[])?;
        if p.len() < 6 {
            return Err("No chip detected (empty socket or SOP8 clip contact)".into());
        }
        let jedec = [p[1], p[2], p[3]];
        if jedec == [0x00, 0x00, 0x00] || jedec == [0xFF, 0xFF, 0xFF] {
            return Err("No chip detected (bus idle 00/FF - check clip contact)".into());
        }
        Ok(DetectResult {
            family: p[0],
            jedec,
            ch1_ok: p[4] == 0x00,
            ch2_ok: p[5] == 0x00,
        })
    }

    /// 25-series Chip Erase: Op32(0, type, 0xFF) -> 10ms -> Op32(0, type, 0x00) -> poll Op32(0, type, 0x01) until 0x55.
    /// If an SPI25 chip with `p1 & 0x20 == 0` (0x60 erase) stays idle (`0x55`) immediately on start,
    /// retries once with `p1 | 0x20` (0xC7 Bulk Erase) for chips like Spansion S25FL128P that ignore 0x60.
    pub fn erase_chip<F>(&self, chip: &ChipRecord, cancel: &AtomicBool, mut on_progress: F) -> Result<(), String>
    where
        F: FnMut(f32, String),
    {
        self.set_chip_params(chip)?;
        self.set_work_state(1)?;

        let res = (|| -> Result<bool, String> {
            let mut used_c7_fallback = false;
            let start_erase = || -> Result<bool, String> {
                let _ = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0xFF])?;
                thread::sleep(Duration::from_millis(10));
                let mut r = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0x00])?;
                if r.first() == Some(&0xFF) {
                    r = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0x00])?;
                }
                Ok(r.first() == Some(&0x55))
            };

            let mut start_was_idle = start_erase()?;
            let mut start = Instant::now();
            let mut polls = 0u32;
            loop {
                thread::sleep(Duration::from_millis(150));
                let p = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0x01])?;
                polls += 1;
                let elapsed = start.elapsed().as_secs_f32();
                // A running chip erase cannot be aborted (measured: it runs to the end), so Stop has to wait for it
                let cancelled = cancel.load(Ordering::Relaxed);
                if !p.is_empty() && p[0] == 0x55 {
                    if cancelled {
                        return Err(if polls == 1 {
                            "Cancelled by user".into()
                        } else {
                            "Cancelled by user, but a chip erase cannot be interrupted: the whole chip was erased".into()
                        });
                    }
                    if !used_c7_fallback
                        && polls == 1
                        && start_was_idle
                        && chip.chip_type == 1
                        && (chip.p1 & 0x20) == 0
                    {
                        // Chip ignored default 0x60 erase; retry once with p1 |= 0x20 (0xC7 Bulk Erase)
                        used_c7_fallback = true;
                        let mut alt = chip.clone();
                        alt.p1 |= 0x20;
                        on_progress(0.02, "Retrying erase with 0xC7...".into());
                        self.set_chip_params(&alt)?;
                        start_was_idle = start_erase()?;
                        start = Instant::now();
                        polls = 0;
                        continue;
                    }
                    let suffix = if used_c7_fallback { " [0xC7]" } else { "" };
                    on_progress(1.0, format!("Erase complete{} ({:.1}s)", suffix, elapsed));
                    return Ok(polls == 1);
                }
                if elapsed > 600.0 {
                    return Err("Chip erase timeout (>600s)".into());
                }
                let note = if cancelled { " - cannot be interrupted, waiting for the chip to finish" } else { "" };
                on_progress((elapsed / 35.0).min(0.95), format!("Erasing... ({:.1}s){}", elapsed, note));
            }
        })();

        let _ = self.set_work_state(if res.is_ok() { 0 } else { 3 });
        // Idle at the very first poll: either a tiny fast chip or one that ignored the erase (write-protected)
        if res? {
            let data = self.read_chip(chip, cancel, |p, s| on_progress(p, format!("Checking erase: {}", s)))?;
            if let Some(i) = data.iter().position(|&b| b != 0xFF) {
                return Err(format!(
                    "Erase FAILED: the chip ignored the erase command (0x{:02X} at 0x{:08X}) — check write protection",
                    data[i], i
                ));
            }
        }
        Ok(())
    }

    /// 25-series High-Speed Read: Op34 (4KB chunks) + Raw Bulk IN with zero-alloc buffer and chunk retry.
    pub fn read_chip<F>(&self, chip: &ChipRecord, cancel: &AtomicBool, on_progress: F) -> Result<Vec<u8>, String>
    where
        F: FnMut(f32, String),
    {
        self.read_range(chip, chip.capacity as usize, cancel, on_progress)
    }

    /// Read the first `len` bytes of the chip (clamped to `chip.capacity`), speeding up partial verifies.
    pub fn read_range<F>(
        &self,
        chip: &ChipRecord,
        len: usize,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<Vec<u8>, String>
    where
        F: FnMut(f32, String),
    {
        self.set_chip_params(chip)?;
        self.set_work_state(1)?;

        let total = len.min(chip.capacity as usize);
        if total == 0 {
            let _ = self.set_work_state(0);
            return Ok(Vec::new());
        }
        let mut out = vec![0u8; total];
        let mut tx_buf = Vec::with_capacity(24);
        let start = Instant::now();
        let mut last_ui = Instant::now();

        let res = (|| -> Result<(), String> {
            let mut offset = 0usize;
            while offset < total {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
                let chunk = (total - offset).min(4096);
                let mut hdr = [0u8; 12];
                hdr[0] = 0; // CH1
                hdr[1] = chip.chip_type;
                hdr[2..6].copy_from_slice(&(offset as u32).to_be_bytes());
                hdr[6..10].copy_from_slice(&(total as u32).to_be_bytes());
                hdr[10..12].copy_from_slice(&(chunk as u16).to_be_bytes());
                write_packet_into(&mut tx_buf, op::READ_MEM, &hdr);

                let mut attempt = 0u8;
                loop {
                    let ok_chunk = (|| -> Result<(), String> {
                        self.write_raw(&tx_buf)?;
                        let mut got = 0usize;
                        while got < chunk {
                            let n = self.read_raw(&mut out[offset + got..offset + chunk])?;
                            if n == 0 {
                                return Err(format!("Short read at 0x{:08X}", offset + got));
                            }
                            got += n;
                        }
                        Ok(())
                    })();

                    match ok_chunk {
                        Ok(()) => break,
                        Err(_e) if attempt < MAX_CHUNK_RETRIES => {
                            attempt += 1;
                            self.resync()?;
                        }
                        Err(e) => return Err(e),
                    }
                }

                offset += chunk;
                if offset == total || last_ui.elapsed().as_millis() >= PROGRESS_INTERVAL_MS {
                    last_ui = Instant::now();
                    let secs = start.elapsed().as_secs_f32().max(0.001);
                    let kbps = (offset as f32 / 1024.0) / secs;
                    on_progress(
                        offset as f32 / total as f32,
                        format!("{} / {} KB ({:.1} KB/s)", offset / 1024, total / 1024, kbps),
                    );
                }
            }
            Ok(())
        })();

        let _ = self.set_work_state(if res.is_ok() { 0 } else { 3 });
        res.map(|()| out)
    }

    /// 25-series High-Speed Write: Op35 (1KB chunks) + ACK.
    /// `skip_ff`: skip 1KB blocks that are all 0xFF (safe only when writing onto a freshly erased chip).
    pub fn write_chip<F>(
        &self,
        chip: &ChipRecord,
        data: &[u8],
        skip_ff: bool,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<(usize, usize), String>
    where
        F: FnMut(f32, String),
    {
        if data.is_empty() {
            return Err("Buffer is empty (nothing to write)".into());
        }
        if data.len() > chip.capacity as usize {
            return Err(format!(
                "File size ({} B) exceeds chip capacity ({} B)",
                data.len(),
                chip.capacity
            ));
        }
        self.set_chip_params(chip)?;
        self.set_work_state(1)?;

        let total = data.len();
        let start = Instant::now();
        let mut last_ui = Instant::now();
        let mut payload = Vec::with_capacity(12 + 1024);
        let mut tx_buf = Vec::with_capacity(1050);
        let mut rx_buf = [0u8; 512];
        let mut written_bytes = 0usize;
        let mut skipped_bytes = 0usize;

        let res = (|| -> Result<(), String> {
            let mut offset = 0usize;
            while offset < total {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
                let max_chunk = 1024usize.min(chip.capacity as usize);
                let copy_len = (total - offset).min(max_chunk);
                let chunk = if offset + max_chunk <= chip.capacity as usize {
                    max_chunk
                } else {
                    copy_len
                };
                let slice = &data[offset..offset + copy_len];

                if skip_ff && slice.iter().all(|&b| b == 0xFF) {
                    skipped_bytes += copy_len;
                    offset += copy_len;
                } else {
                    payload.clear();
                    payload.push(0); // CH1
                    payload.push(chip.chip_type);
                    payload.extend_from_slice(&(offset as u32).to_be_bytes());
                    payload.extend_from_slice(&(total as u32).to_be_bytes());
                    payload.extend_from_slice(&(chunk as u16).to_be_bytes());
                    payload.extend_from_slice(slice);
                    if copy_len < chunk {
                        payload.resize(12 + chunk, 0xFF);
                    }
                    write_packet_into(&mut tx_buf, op::WRITE_MEM, &payload);

                    let mut attempt = 0u8;
                    loop {
                        let ok_chunk = (|| -> Result<(), String> {
                            self.write_raw(&tx_buf)?;
                            let n = self.read_raw(&mut rx_buf)?;
                            let (_, ack) = parse_packet(&rx_buf[..n])?;
                            if !ack.is_empty() && ack[0] != 0x00 {
                                return Err(format!(
                                    "Write ACK error 0x{:02X} at 0x{:08X}",
                                    ack[0], offset
                                ));
                            }
                            Ok(())
                        })();
                        match ok_chunk {
                            Ok(()) => break,
                            Err(_e) if attempt < MAX_CHUNK_RETRIES => {
                                attempt += 1;
                                self.resync()?;
                            }
                            Err(e) => return Err(e),
                        }
                    }

                    written_bytes += copy_len;
                    offset += copy_len;
                }

                if offset == total || last_ui.elapsed().as_millis() >= PROGRESS_INTERVAL_MS {
                    last_ui = Instant::now();
                    let secs = start.elapsed().as_secs_f32().max(0.001);
                    let kbps = (offset as f32 / 1024.0) / secs;
                    on_progress(
                        offset as f32 / total as f32,
                        format!("{} / {} KB ({:.1} KB/s)", offset / 1024, total / 1024, kbps),
                    );
                }
            }
            // Allow final 256B flash page write cycle to settle, then prime XTW-5's read pipeline
            // with a 16B dummy Op 0x34 (avoids firmware quirk returning ~0.8ms of 0xFF at ~1134B on immediate 4KB verify).
            thread::sleep(Duration::from_millis(5));
            let mut dummy_hdr = [0u8; 12];
            dummy_hdr[0] = 0;
            dummy_hdr[1] = chip.chip_type;
            dummy_hdr[6..10].copy_from_slice(&16u32.to_be_bytes());
            dummy_hdr[10..12].copy_from_slice(&16u16.to_be_bytes());
            write_packet_into(&mut tx_buf, op::READ_MEM, &dummy_hdr);
            if self.write_raw(&tx_buf).is_ok() && self.read_raw(&mut rx_buf[..16]).is_err() {
                self.resync()?;
            }
            Ok(())
        })();

        let _ = self.set_work_state(if res.is_ok() { 0 } else { 3 });
        res.map(|()| (written_bytes, skipped_bytes))
    }
}

#[cfg(test)]
mod hw_tests {
    use super::*;
    use crate::protocol::crc32_ieee;

    /// Full live hardware E2E test on a mounted test chip (run with `-- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn live_hw_e2e_detect_erase_write_verify_saferead() {
        let cancel = AtomicBool::new(false);
        let dev = Xtw5Device::open().expect("XTW-5 not connected");
        let info = dev.get_info().expect("get_info failed");
        assert!(!info.name.starts_with("BOOT"), "Device in BOOT mode: {}", info.name);
        println!("Connected: {} | HW: {} | S/N: {}", info.name, info.hw_version, info.serial);

        let orig_spd = dev.get_spi_speed().expect("get_spi_speed failed");
        dev.set_spi_speed(2).expect("set 9MHz failed");
        assert_eq!(dev.get_spi_speed().unwrap(), 2);

        let det = dev.detect_chip().expect("detect_chip failed");
        println!("Detected JEDEC: {:02X} {:02X} {:02X}", det.jedec[0], det.jedec[1], det.jedec[2]);
        let db = crate::chip_db::ChipDb::load_embedded().expect("embedded chip DB");
        let matches: Vec<&ChipRecord> = db.chips.iter().filter(|c| c.jedec == Some(det.jedec)).collect();
        let chip = crate::chip_db::pick_best_jedec_match(&matches, det.jedec, None)
            .expect("test chip not in DB: voltage unknown")
            .clone();
        println!("DB match: {} {} ({})", chip.manuf, chip.name, chip.voltage_label());

        // Never erase someone's data: go on only if the chip is blank or holds this test's own pattern
        let old = dev.read_chip(&chip, &cancel, |_, _| {}).expect("read before erase failed");
        let blank = |d: &[u8]| d.iter().all(|&b| b == 0xFF);
        assert!(
            blank(&old) || (crc32_ieee(&old[..16384]) == 0x41BD_4DCA && blank(&old[16384..])),
            "STOPPED before erase: the mounted chip holds data that is not from this test"
        );

        // 1. Erase chip
        dev.erase_chip(&chip, &cancel, |_, _| {}).expect("erase_chip failed");
        // 2. Verify first 16KB is blank (0xFF)
        let blank16k = dev.read_range(&chip, 16384, &cancel, |_, _| {}).expect("read blank failed");
        assert!(blank16k.iter().all(|&b| b == 0xFF), "Chip not blank after erase!");

        // 3. Write 16KB pattern (mix of data + 4KB all-0xFF hole to test skip_ff)
        let mut pat = vec![0xFFu8; 16384];
        for i in 0..4096 {
            pat[i] = ((i * 37 + 13) & 0xFF) as u8;
        }
        // 4096..8192 stays 0xFF (should be skipped by skip_ff=true!)
        for i in 8192..16384 {
            pat[i] = ((i ^ 0xA5) & 0xFF) as u8;
        }
        let (written, skipped) = dev
            .write_chip(&chip, &pat, true, &cancel, |_, _| {})
            .expect("write_chip failed");
        assert_eq!(written, 12288);
        assert_eq!(skipped, 4096);

        // 4. Verify & Safe Read x2 cross-check
        let pass1 = dev.read_range(&chip, pat.len(), &cancel, |_, _| {}).expect("read pass1 failed");
        let pass2 = dev.read_range(&chip, pat.len(), &cancel, |_, _| {}).expect("read pass2 failed");
        assert_eq!(pass1, pat, "Verify mismatch vs written pattern!");
        assert_eq!(pass1, pass2, "Safe Read x2 mismatch!");

        // 5. Plain Write (skip_ff=false) into the still-0xFF 4096..8192 region + Verify
        for i in 4096..8192 {
            pat[i] = ((i * 19 + 7) & 0xFF) as u8;
        }
        let (w2, s2) = dev
            .write_chip(&chip, &pat, false, &cancel, |_, _| {})
            .expect("plain write_chip (skip_ff=false) failed");
        assert_eq!(w2, 16384);
        assert_eq!(s2, 0);
        let verify_plain = dev.read_range(&chip, pat.len(), &cancel, |_, _| {}).expect("read plain verify failed");
        assert_eq!(verify_plain, pat, "Plain Write (skip_ff=false) verify mismatch!");

        println!(
            "E2E PASSED: Erase, Blank, Auto(skip_ff=true: 12KB+4KB skipped), Safe Read x2, Plain Write(skip_ff=false: 16KB), Verify 0 mismatches (CRC32 {:08X})",
            crc32_ieee(&verify_plain)
        );

        let _ = dev.set_spi_speed(orig_spd);
    }
}
