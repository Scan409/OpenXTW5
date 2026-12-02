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

            let timeout = DEFAULT_TIMEOUT_MS;
            for pipe in [pipe_in, pipe_out] {
                WinUsb_SetPipePolicy(
                    h_winusb,
                    pipe,
                    PIPE_TRANSFER_TIMEOUT,
                    std::mem::size_of::<u32>() as u32,
                    &timeout as *const u32 as *const _,
                );
            }
            WinUsb_FlushPipe(h_winusb, pipe_in);

            Ok(Self {
                file_handle: h_file,
                winusb_handle: h_winusb,
                pipe_out,
                pipe_in,
            })
        }
    }

    fn flush_in(&self) {
        unsafe {
            WinUsb_FlushPipe(self.winusb_handle, self.pipe_in);
        }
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
        let n = self.read_raw(&mut rx)?;
        let (_, resp_payload) = parse_packet(&rx[..n])?;
        Ok(resp_payload.to_vec())
    }

    pub fn get_info(&self) -> Result<DeviceInfo, String> {
        let parse_str = |b: Vec<u8>| {
            let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
            String::from_utf8_lossy(&b[..end]).trim().to_string()
        };
        let name = parse_str(self.transceive(op::DEV_INFO, &[])?);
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

    /// 25-series Chip Erase: Op32(0, type, 0xFF) -> 10ms -> Op32(0, type, 0x00) -> poll Op32(0, type, 0x01) until 0x55
    pub fn erase_chip<F>(&self, chip: &ChipRecord, cancel: &AtomicBool, mut on_progress: F) -> Result<(), String>
    where
        F: FnMut(f32, String),
    {
        self.set_chip_params(chip)?;
        let _ = self.set_work_state(1);

        let res = (|| -> Result<(), String> {
            let _ = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0xFF])?;
            thread::sleep(Duration::from_millis(10));
            let _ = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0x00])?;

            let start = Instant::now();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
                thread::sleep(Duration::from_millis(150));
                let p = self.transceive(op::CHIP_ERASE, &[0, chip.chip_type, 0x01])?;
                let elapsed = start.elapsed().as_secs_f32();
                if !p.is_empty() && p[0] == 0x55 {
                    on_progress(1.0, format!("Erase complete ({:.1}s)", elapsed));
                    return Ok(());
                }
                if elapsed > 180.0 {
                    return Err("Chip erase timeout (>180s)".into());
                }
                on_progress((elapsed / 35.0).min(0.95), format!("Erasing... ({:.1}s)", elapsed));
            }
        })();

        let _ = self.set_work_state(if res.is_ok() { 0 } else { 3 });
        res
    }

    /// 25-series High-Speed Read: Op34 (4KB chunks) + Raw Bulk IN with zero-alloc buffer and chunk retry.
    pub fn read_chip<F>(&self, chip: &ChipRecord, cancel: &AtomicBool, mut on_progress: F) -> Result<Vec<u8>, String>
    where
        F: FnMut(f32, String),
    {
        self.set_chip_params(chip)?;
        let _ = self.set_work_state(1);

        let total = chip.capacity as usize;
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
                            self.flush_in();
                            thread::sleep(Duration::from_millis(5));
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
        let _ = self.set_work_state(1);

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
                let chunk = 1024usize;
                let copy_len = (total - offset).min(chunk);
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
                            let _ = parse_packet(&rx_buf[..n])?;
                            Ok(())
                        })();
                        match ok_chunk {
                            Ok(()) => break,
                            Err(_e) if attempt < MAX_CHUNK_RETRIES => {
                                attempt += 1;
                                self.flush_in();
                                thread::sleep(Duration::from_millis(5));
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
            // Allow final 256B flash page write cycle to settle
            thread::sleep(Duration::from_millis(5));
            Ok(())
        })();

        let _ = self.set_work_state(if res.is_ok() { 0 } else { 3 });
        res.map(|()| (written_bytes, skipped_bytes))
    }
}
