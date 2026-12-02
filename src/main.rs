#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chip_db;
mod i18n;
mod icons;
mod protocol;
mod usb;

use chip_db::{parse_jedec_input, ChipDb, ChipRecord};
use eframe::egui::{
    self, text::LayoutJob, Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Rounding, Stroke, TextFormat, TextStyle, Vec2,
};
use i18n::Lang;
use icons::{icon_button, IconKind};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use usb::{DeviceInfo, Xtw5Device};

const SPEEDS: &[(&str, u8)] = &[
    ("9 MHz", 2),
    ("4.5 MHz", 3),
    ("2.25 MHz (SOP8)", 4),
    ("1.125 MHz (SOP8)", 5),
];

const CAPACITIES: &[(&str, u32)] = &[
    ("64 KB (512 Kbit)", 64 * 1024),
    ("128 KB (1 Mbit)", 128 * 1024),
    ("256 KB (2 Mbit)", 256 * 1024),
    ("512 KB (4 Mbit)", 512 * 1024),
    ("1 MB (8 Mbit)", 1024 * 1024),
    ("2 MB (16 Mbit)", 2 * 1024 * 1024),
    ("4 MB (32 Mbit)", 4 * 1024 * 1024),
    ("8 MB (64 Mbit)", 8 * 1024 * 1024),
    ("16 MB (128 Mbit)", 16 * 1024 * 1024),
    ("32 MB (256 Mbit)", 32 * 1024 * 1024),
    ("64 MB (512 Mbit)", 64 * 1024 * 1024),
    ("128 MB (1 Gbit)", 128 * 1024 * 1024),
    ("256 MB (2 Gbit)", 256 * 1024 * 1024),
];

const VOLTAGES: &[(&str, u16)] = &[
    ("3.3V (3300 mV)", 3300),
    ("1.8V (1800 mV)", 1800),
    ("5.0V (5000 mV)", 5000),
];

const PAGE_SIZES: &[u16] = &[256, 512];

struct ChipEditorState {
    /// None = Add new chip, Some((orig_manuf, orig_name)) = Edit existing chip
    editing_key: Option<(String, String)>,
    manuf: String,
    name: String,
    capacity: u32,
    page_size: u16,
    voltage_mv: u16,
    jedec_hex: String,
    error: Option<String>,
}

#[derive(Clone, Copy)]
struct AutoOptions {
    erase: bool,
    blank: bool,
    write: bool,
    verify: bool,
    skip_ff: bool,
}

impl Default for AutoOptions {
    fn default() -> Self {
        Self {
            erase: true,
            blank: false,
            write: true,
            verify: true,
            skip_ff: true,
        }
    }
}

#[derive(Clone, Copy)]
struct Theme {
    dark: bool,
    bg: Color32,
    card_bg: Color32,
    sub_bg: Color32,
    border: Color32,
    header_bg: Color32,
    zebra_bg: Color32,
    offset_col: Color32,
    byte_ff: Color32,
    byte_00: Color32,
    byte_data: Color32,
    ascii_col: Color32,
    muted: Color32,
    ok_col: Color32,
    err_col: Color32,
    log_col: Color32,
    checksum_col: Color32,
}

impl Theme {
    fn light() -> Self {
        Self {
            dark: false,
            bg: Color32::from_rgb(243, 245, 249),
            card_bg: Color32::WHITE,
            sub_bg: Color32::from_rgb(249, 250, 252),
            border: Color32::from_rgb(216, 221, 230),
            header_bg: Color32::from_rgb(238, 242, 248),
            zebra_bg: Color32::from_rgb(247, 249, 252),
            offset_col: Color32::from_rgb(0, 0, 185),
            byte_ff: Color32::from_rgb(160, 168, 180),
            byte_00: Color32::from_rgb(85, 100, 128),
            byte_data: Color32::from_rgb(18, 22, 30),
            ascii_col: Color32::from_rgb(35, 45, 58),
            muted: Color32::from_rgb(105, 115, 130),
            ok_col: Color32::from_rgb(22, 135, 55),
            err_col: Color32::from_rgb(195, 38, 38),
            log_col: Color32::from_rgb(50, 60, 74),
            checksum_col: Color32::from_rgb(20, 82, 175),
        }
    }

    fn dark() -> Self {
        Self {
            dark: true,
            bg: Color32::from_rgb(24, 26, 31),
            card_bg: Color32::from_rgb(32, 35, 42),
            sub_bg: Color32::from_rgb(27, 30, 36),
            border: Color32::from_rgb(54, 60, 72),
            header_bg: Color32::from_rgb(38, 43, 52),
            zebra_bg: Color32::from_rgb(36, 40, 48),
            offset_col: Color32::from_rgb(110, 175, 255),
            byte_ff: Color32::from_rgb(95, 102, 116),
            byte_00: Color32::from_rgb(130, 155, 190),
            byte_data: Color32::from_rgb(232, 236, 244),
            ascii_col: Color32::from_rgb(155, 215, 145),
            muted: Color32::from_rgb(142, 150, 166),
            ok_col: Color32::from_rgb(78, 205, 112),
            err_col: Color32::from_rgb(245, 100, 100),
            log_col: Color32::from_rgb(205, 212, 224),
            checksum_col: Color32::from_rgb(115, 185, 255),
        }
    }

    fn card(&self) -> Frame {
        Frame::none()
            .fill(self.card_bg)
            .stroke(Stroke::new(1.0_f32, self.border))
            .rounding(Rounding::same(6.0))
            .inner_margin(Margin::same(10.0))
    }
}

enum WorkerMsg {
    Progress(f32, String),
    Log(String),
    Detected(ChipRecord, [u8; 3]),
    ReadDone(Vec<u8>),
    Done(Result<String, String>),
}

struct OpenXtw5App {
    lang: Lang,
    dark_mode: bool,
    auto_opts: AutoOptions,

    db: ChipDb,
    db_path: PathBuf,
    vendors: Vec<String>,
    selected_vendor: String,
    search_query: String,
    filtered_indices: Vec<usize>,
    last_filter_key: (String, String),
    selected_chip: Option<ChipRecord>,
    last_detected_jedec: Option<[u8; 3]>,
    chip_editor: Option<ChipEditorState>,
    confirm_delete: bool,
    selected_speed: usize,

    dev_info: Option<DeviceInfo>,
    buffer: Vec<u8>,
    checksum: u32,
    goto_input: String,
    scroll_to_row: Option<usize>,

    busy: bool,
    progress: f32,
    progress_text: String,
    logs: Vec<String>,
    cancel_flag: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<WorkerMsg>>,
}

impl OpenXtw5App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        apply_visuals(&cc.egui_ctx, false);

        let mut logs = Vec::new();
        let db_path = ChipDb::default_save_path();
        let db = match ChipDb::find_default_path() {
            Some(path) => match ChipDb::load(&path) {
                Ok(d) => {
                    logs.push(format!(
                        "DB loaded: {} chips ({} SPI25, data/mdb.yg)",
                        d.total_count(),
                        d.chips.len()
                    ));
                    d
                }
                Err(e) => {
                    logs.push(format!("[ERR] DB load error: {}", e));
                    ChipDb::empty()
                }
            },
            None => {
                logs.push("[INFO] data/mdb.yg not found — use '+ Add' to create your chip DB".into());
                ChipDb::empty()
            }
        };

        let vendor_set: BTreeSet<String> = db.chips.iter().map(|c| c.manuf.clone()).collect();
        let vendors: Vec<String> = vendor_set.into_iter().collect();
        let filtered_indices: Vec<usize> = (0..db.chips.len()).collect();

        let default_chip = db
            .chips
            .iter()
            .find(|c| c.name == "MX25L12873F")
            .cloned()
            .or_else(|| db.chips.first().cloned());

        let mut app = Self {
            lang: Lang::Ko,
            dark_mode: false,
            auto_opts: AutoOptions::default(),
            db,
            db_path,
            filtered_indices,
            vendors,
            selected_vendor: String::new(),
            search_query: String::new(),
            last_filter_key: (String::new(), String::new()),
            selected_chip: default_chip,
            last_detected_jedec: None,
            chip_editor: None,
            confirm_delete: false,
            selected_speed: 0, // 9 MHz default
            dev_info: None,
            buffer: vec![0xFF; 4096],
            checksum: 0x000FF000,
            goto_input: String::new(),
            scroll_to_row: None,
            busy: false,
            progress: 0.0,
            progress_text: String::new(),
            logs,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            rx: None,
        };
        app.try_connect();
        app
    }

    fn rebuild_db_views(&mut self) {
        let vendor_set: BTreeSet<String> = self.db.chips.iter().map(|c| c.manuf.clone()).collect();
        self.vendors = vendor_set.into_iter().collect();
        if !self.selected_vendor.is_empty() && !self.vendors.contains(&self.selected_vendor) {
            self.selected_vendor.clear();
        }
        // Invalidate filter cache so refresh_filter_if_needed recomputes immediately
        self.last_filter_key = ("\x00".into(), "\x00".into());
        self.refresh_filter_if_needed();
    }

    fn open_add_chip_modal(&mut self) {
        let default_manuf = self
            .selected_vendor
            .clone();
        let default_jedec = self
            .last_detected_jedec
            .map(|j| format!("{:02X} {:02X} {:02X}", j[0], j[1], j[2]))
            .unwrap_or_default();
        let default_cap = self
            .last_detected_jedec
            .map(|j| ChipRecord::generic_25_from_jedec(j).capacity)
            .unwrap_or(16 * 1024 * 1024);
        self.chip_editor = Some(ChipEditorState {
            editing_key: None,
            manuf: default_manuf,
            name: String::new(),
            capacity: default_cap,
            page_size: 256,
            voltage_mv: 3300,
            jedec_hex: default_jedec,
            error: None,
        });
    }

    fn open_edit_chip_modal(&mut self) {
        let Some(c) = self.selected_chip.clone() else {
            return;
        };
        let jedec_hex = c
            .jedec
            .map(|j| format!("{:02X} {:02X} {:02X}", j[0], j[1], j[2]))
            .unwrap_or_default();
        let voltage_mv = match c.voltage_code() {
            1 => 1800,
            2 => 5000,
            _ => 3300,
        };
        self.chip_editor = Some(ChipEditorState {
            editing_key: Some((c.manuf.clone(), c.name.clone())),
            manuf: c.manuf,
            name: c.name,
            capacity: c.capacity,
            page_size: c.page_size,
            voltage_mv,
            jedec_hex,
            error: None,
        });
    }

    fn save_chip_from_editor(&mut self) {
        let Some(ed) = self.chip_editor.as_mut() else {
            return;
        };
        let jedec = match parse_jedec_input(&ed.jedec_hex) {
            Ok(j) => j,
            Err(e) => {
                ed.error = Some(e);
                return;
            }
        };
        let new_manuf = ed.manuf.trim().to_uppercase();
        let new_name = ed.name.trim().to_string();
        let editing_key = ed.editing_key.clone();

        // Check duplicate (manuf, name) unless editing that same entry
        let dup = self.db.chips.iter().any(|c| {
            c.manuf.eq_ignore_ascii_case(&new_manuf)
                && c.name.eq_ignore_ascii_case(&new_name)
                && editing_key.as_ref() != Some(&(c.manuf.clone(), c.name.clone()))
        });
        if dup {
            ed.error = Some(format!("Chip {} {} already exists in DB", new_manuf, new_name));
            return;
        }

        let updated_chip = if let Some((orig_m, orig_n)) = editing_key {
            if let Some(existing) = self
                .db
                .chips
                .iter_mut()
                .find(|c| c.manuf == orig_m && c.name == orig_n)
            {
                if let Err(e) = existing.update_spi25(
                    &new_manuf,
                    &new_name,
                    ed.capacity,
                    ed.page_size,
                    ed.voltage_mv,
                    jedec,
                ) {
                    ed.error = Some(e);
                    return;
                }
                existing.clone()
            } else {
                match ChipRecord::new_spi25(
                    &new_manuf,
                    &new_name,
                    ed.capacity,
                    ed.page_size,
                    ed.voltage_mv,
                    jedec,
                ) {
                    Ok(rec) => {
                        self.db.chips.push(rec.clone());
                        rec
                    }
                    Err(e) => {
                        ed.error = Some(e);
                        return;
                    }
                }
            }
        } else {
            match ChipRecord::new_spi25(
                &new_manuf,
                &new_name,
                ed.capacity,
                ed.page_size,
                ed.voltage_mv,
                jedec,
            ) {
                Ok(rec) => {
                    self.db.chips.push(rec.clone());
                    rec
                }
                Err(e) => {
                    ed.error = Some(e);
                    return;
                }
            }
        };

        if let Err(e) = self.db.save(&self.db_path) {
            if let Some(ed) = self.chip_editor.as_mut() {
                ed.error = Some(e);
            }
            return;
        }

        self.chip_editor = None;
        self.selected_vendor = updated_chip.manuf.clone();
        self.search_query.clear();
        self.selected_chip = Some(updated_chip.clone());
        self.rebuild_db_views();
        self.log(format!(
            "[OK] Saved to DB: {} {} ({}, {}, JEDEC {})",
            updated_chip.manuf,
            updated_chip.name,
            updated_chip.capacity_label(),
            updated_chip.voltage_label(),
            updated_chip.jedec_hex()
        ));
    }

    fn delete_selected_chip(&mut self) {
        let Some(sel) = self.selected_chip.clone() else {
            return;
        };
        let before = self.db.chips.len();
        self.db
            .chips
            .retain(|c| !(c.manuf == sel.manuf && c.name == sel.name));
        if self.db.chips.len() == before {
            return;
        }
        if let Err(e) = self.db.save(&self.db_path) {
            self.log(format!("[ERR] DB save failed: {}", e));
            return;
        }
        self.selected_chip = self.db.chips.first().cloned();
        self.rebuild_db_views();
        self.log(format!("[OK] Deleted from DB: {} {}", sel.manuf, sel.name));
    }

    fn refresh_filter_if_needed(&mut self) {
        let key = (self.selected_vendor.clone(), self.search_query.trim().to_uppercase());
        if key == self.last_filter_key {
            return;
        }
        self.last_filter_key = key.clone();
        let (vendor, q) = key;
        self.filtered_indices.clear();
        for (i, c) in self.db.chips.iter().enumerate() {
            if !vendor.is_empty() && c.manuf != vendor {
                continue;
            }
            if !q.is_empty()
                && !c.name.to_uppercase().contains(&q)
                && !c.manuf.contains(&q)
                && !c.jedec_hex().contains(&q)
            {
                continue;
            }
            self.filtered_indices.push(i);
        }
    }

    fn log(&mut self, msg: impl Into<String>) {
        self.logs.push(msg.into());
        if self.logs.len() > 200 {
            self.logs.drain(0..50);
        }
    }

    fn set_buffer(&mut self, data: Vec<u8>) {
        let mut sum: u32 = 0;
        for &b in &data {
            sum = sum.wrapping_add(b as u32);
        }
        self.checksum = sum;
        self.buffer = data;
    }

    fn format_size(bytes: usize) -> String {
        if bytes >= 1024 * 1024 {
            format!("{:.2} MB ({} B)", bytes as f64 / (1024.0 * 1024.0), bytes)
        } else if bytes >= 1024 {
            format!("{:.1} KB ({} B)", bytes as f64 / 1024.0, bytes)
        } else {
            format!("{} B", bytes)
        }
    }

    fn try_connect(&mut self) {
        match Xtw5Device::open() {
            Ok(dev) => match dev.get_info() {
                Ok(info) => {
                    if info.name.starts_with("BOOT") {
                        self.log(format!(
                            "[ERR] Device is in BOOTLOADER mode ({})! Replug USB or recover via XTW-5.exe.",
                            info.name
                        ));
                        self.dev_info = None;
                        return;
                    }
                    let _ = dev.set_spi_speed(SPEEDS[self.selected_speed].1);
                    self.log(format!(
                        "[OK] Connected: {} (HW: {}, S/N: {})",
                        info.name, info.hw_version, info.serial
                    ));
                    self.dev_info = Some(info);
                }
                Err(e) => {
                    self.dev_info = None;
                    self.log(format!("[ERR] Device query failed: {}", e));
                }
            },
            Err(e) => {
                self.dev_info = None;
                self.log(format!("[ERR] {}", e));
            }
        }
    }

    fn spawn_task<F>(&mut self, ctx: egui::Context, task: F)
    where
        F: FnOnce(mpsc::Sender<WorkerMsg>, Arc<AtomicBool>) + Send + 'static,
    {
        if self.busy {
            return;
        }
        self.busy = true;
        self.progress = 0.0;
        self.progress_text.clear();
        self.cancel_flag.store(false, Ordering::Relaxed);
        let cancel = self.cancel_flag.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            task(tx, cancel);
            ctx.request_repaint();
        });
    }

    fn start_detect(&mut self, ctx: egui::Context) {
        let db_clone = self.db.chips.clone();
        let cur_sel = self.selected_chip.clone();
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx, move |tx, _| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                let det = dev.detect_chip()?;
                let matches: Vec<&ChipRecord> =
                    db_clone.iter().filter(|c| c.jedec == Some(det.jedec)).collect();
                let has_1v8 = matches.iter().any(|c| c.voltage_code() == 1);
                let has_3v3 = matches.iter().any(|c| c.voltage_code() == 0);
                if has_1v8 && has_3v3 {
                    let _ = tx.send(WorkerMsg::Log(format!(
                        "[WARN] JEDEC {:02X} {:02X} {:02X} has both 1.8V and 3.3V variants — verify chip voltage before Write/Erase!",
                        det.jedec[0], det.jedec[1], det.jedec[2]
                    )));
                }
                // Keep currently selected model if it matches the detected JEDEC ID; otherwise pick first match
                let chip = cur_sel
                    .and_then(|s| {
                        matches
                            .iter()
                            .find(|c| c.manuf == s.manuf && c.name == s.name)
                            .copied()
                    })
                    .or_else(|| matches.first().copied())
                    .cloned()
                    .unwrap_or_else(|| ChipRecord::generic_25_from_jedec(det.jedec));
                let _ = dev.set_chip_params(&chip);
                let msg = format!(
                    "Detected: {} {} [JEDEC {:02X} {:02X} {:02X}] {} ({})",
                    chip.manuf,
                    chip.name,
                    det.jedec[0],
                    det.jedec[1],
                    det.jedec[2],
                    chip.capacity_label(),
                    chip.voltage_label()
                );
                let _ = tx.send(WorkerMsg::Detected(chip, det.jedec));
                Ok(msg)
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_read(&mut self, ctx: egui::Context) {
        let Some(chip) = self.selected_chip.clone() else {
            self.log("[ERR] Select or detect a chip first.");
            return;
        };
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                let data = dev.read_chip(&chip, &cancel, |p, s| {
                    let _ = tx.send(WorkerMsg::Progress(p, format!("Read: {}", s)));
                    ctx.request_repaint();
                })?;
                let len = data.len();
                let _ = tx.send(WorkerMsg::ReadDone(data));
                Ok(format!("Read complete ({} KB)", len / 1024))
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_blank_check(&mut self, ctx: egui::Context) {
        let Some(chip) = self.selected_chip.clone() else {
            self.log("[ERR] Select or detect a chip first.");
            return;
        };
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                let data = dev.read_chip(&chip, &cancel, |p, s| {
                    let _ = tx.send(WorkerMsg::Progress(p, format!("Blank: {}", s)));
                    ctx.request_repaint();
                })?;
                if let Some((idx, &b)) = data.iter().enumerate().find(|(_, &x)| x != 0xFF) {
                    Err(format!("Not blank! First non-FF byte 0x{:02X} at 0x{:08X}", b, idx))
                } else {
                    Ok("Blank check PASSED (all 0xFF)".into())
                }
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_erase(&mut self, ctx: egui::Context) {
        let Some(chip) = self.selected_chip.clone() else {
            self.log("[ERR] Select or detect a chip first.");
            return;
        };
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                dev.erase_chip(&chip, &cancel, |p, s| {
                    let _ = tx.send(WorkerMsg::Progress(p, s));
                    ctx.request_repaint();
                })?;
                Ok("Chip erase complete".into())
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_write(&mut self, ctx: egui::Context) {
        let Some(chip) = self.selected_chip.clone() else {
            self.log("[ERR] Select or detect a chip first.");
            return;
        };
        if self.buffer.is_empty() {
            self.log("[ERR] Buffer is empty.");
            return;
        }
        if self.buffer.len() > chip.capacity as usize {
            self.log(format!(
                "[ERR] Buffer ({} B) exceeds chip capacity ({} B).",
                self.buffer.len(),
                chip.capacity
            ));
            return;
        }
        let data = self.buffer.clone();
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                let (written, _) = dev.write_chip(&chip, &data, false, &cancel, |p, s| {
                    let _ = tx.send(WorkerMsg::Progress(p, format!("Write: {}", s)));
                    ctx.request_repaint();
                })?;
                Ok(format!("Write complete ({} bytes)", written))
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_verify(&mut self, ctx: egui::Context) {
        let Some(chip) = self.selected_chip.clone() else {
            self.log("[ERR] Select or detect a chip first.");
            return;
        };
        if self.buffer.is_empty() {
            self.log("[ERR] Buffer is empty.");
            return;
        }
        if self.buffer.len() > chip.capacity as usize {
            self.log(format!(
                "[ERR] Buffer ({} B) exceeds chip capacity ({} B).",
                self.buffer.len(),
                chip.capacity
            ));
            return;
        }
        let expected = self.buffer.clone();
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                let actual = dev.read_chip(&chip, &cancel, |p, s| {
                    let _ = tx.send(WorkerMsg::Progress(p, format!("Verify: {}", s)));
                    ctx.request_repaint();
                })?;
                if expected.len() > actual.len() {
                    return Err(format!(
                        "Verify FAILED: buffer ({} B) > chip ({} B)",
                        expected.len(),
                        actual.len()
                    ));
                }
                for i in 0..expected.len() {
                    if actual[i] != expected[i] {
                        return Err(format!(
                            "Verify FAILED at 0x{:08X}: expected 0x{:02X}, read 0x{:02X}",
                            i, expected[i], actual[i]
                        ));
                    }
                }
                Ok(format!("Verify PASSED (100% match, {} bytes)", expected.len()))
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_auto(&mut self, ctx: egui::Context) {
        let Some(chip) = self.selected_chip.clone() else {
            self.log("[ERR] Select or detect a chip first.");
            return;
        };
        let opts = self.auto_opts;
        let total_steps =
            opts.erase as u8 + opts.blank as u8 + opts.write as u8 + opts.verify as u8;
        if total_steps == 0 {
            self.log("[ERR] Select at least one Auto option (Erase/Blank/Write/Verify).");
            return;
        }
        if (opts.write || opts.verify) && self.buffer.is_empty() {
            self.log("[ERR] Buffer is empty.");
            return;
        }
        if (opts.write || opts.verify) && self.buffer.len() > chip.capacity as usize {
            self.log(format!(
                "[ERR] Buffer ({} B) exceeds chip capacity ({} B).",
                self.buffer.len(),
                chip.capacity
            ));
            return;
        }
        let expected = self.buffer.clone();
        let speed = SPEEDS[self.selected_speed].1;

        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);

                let step_weight = 1.0 / (total_steps as f32);
                let mut cur_step = 0u8;
                let mut summary = Vec::new();

                if opts.erase {
                    cur_step += 1;
                    let base = (cur_step - 1) as f32 * step_weight;
                    let _ = tx.send(WorkerMsg::Log(format!("[Auto {}/{}] Erasing...", cur_step, total_steps)));
                    dev.erase_chip(&chip, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(base + p * step_weight, s));
                        ctx.request_repaint();
                    })?;
                    summary.push("Erase");
                }

                if opts.blank {
                    cur_step += 1;
                    let base = (cur_step - 1) as f32 * step_weight;
                    let _ = tx.send(WorkerMsg::Log(format!("[Auto {}/{}] Blank Check...", cur_step, total_steps)));
                    let actual = dev.read_chip(&chip, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(base + p * step_weight, format!("Blank: {}", s)));
                        ctx.request_repaint();
                    })?;
                    if let Some((idx, &b)) = actual.iter().enumerate().find(|(_, &x)| x != 0xFF) {
                        return Err(format!("Blank FAILED: 0x{:02X} at 0x{:08X}", b, idx));
                    }
                    summary.push("Blank");
                }

                if opts.write {
                    cur_step += 1;
                    let base = (cur_step - 1) as f32 * step_weight;
                    // Only allow 0xFF block skip if Erase or Blank confirmed the chip is clean
                    let safe_skip_ff = opts.skip_ff && (opts.erase || opts.blank);
                    let _ = tx.send(WorkerMsg::Log(format!(
                        "[Auto {}/{}] Writing (skip_ff={})...",
                        cur_step, total_steps, safe_skip_ff
                    )));
                    let (written, skipped) = dev.write_chip(&chip, &expected, safe_skip_ff, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(base + p * step_weight, format!("Write: {}", s)));
                        ctx.request_repaint();
                    })?;
                    if skipped > 0 {
                        let _ = tx.send(WorkerMsg::Log(format!(
                            "  -> Wrote {} KB, skipped {} KB of 0xFF",
                            written / 1024,
                            skipped / 1024
                        )));
                    }
                    summary.push("Write");
                }

                if opts.verify {
                    cur_step += 1;
                    let base = (cur_step - 1) as f32 * step_weight;
                    let _ = tx.send(WorkerMsg::Log(format!("[Auto {}/{}] Verifying...", cur_step, total_steps)));
                    let actual = dev.read_chip(&chip, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(base + p * step_weight, format!("Verify: {}", s)));
                        ctx.request_repaint();
                    })?;
                    let check_len = expected.len().min(actual.len());
                    for i in 0..check_len {
                        if actual[i] != expected[i] {
                            return Err(format!(
                                "Verify FAILED at 0x{:08X}: expected 0x{:02X}, read 0x{:02X}",
                                i, expected[i], actual[i]
                            ));
                        }
                    }
                    summary.push("Verify");
                }

                Ok(format!("Auto PASSED ({})", summary.join(" + ")))
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn poll_worker(&mut self) {
        let mut finished = false;
        let mut pending_logs: Vec<String> = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    WorkerMsg::Progress(p, s) => {
                        self.progress = p;
                        self.progress_text = s;
                    }
                    WorkerMsg::Log(s) => pending_logs.push(s),
                    WorkerMsg::Detected(chip, jedec) => {
                        self.last_detected_jedec = Some(jedec);
                        if self.vendors.contains(&chip.manuf) {
                            self.selected_vendor = chip.manuf.clone();
                        } else {
                            self.selected_vendor.clear();
                        }
                        self.search_query.clear();
                        self.selected_chip = Some(chip);
                    }
                    WorkerMsg::ReadDone(data) => {
                        let mut sum: u32 = 0;
                        for &b in &data {
                            sum = sum.wrapping_add(b as u32);
                        }
                        self.checksum = sum;
                        self.buffer = data;
                    }
                    WorkerMsg::Done(res) => {
                        finished = true;
                        match res {
                            Ok(m) => {
                                self.progress = 1.0;
                                self.progress_text = m.clone();
                                pending_logs.push(format!("[OK] {}", m));
                            }
                            Err(e) => {
                                self.progress_text = e.clone();
                                pending_logs.push(format!("[ERR] {}", e));
                            }
                        }
                    }
                }
            }
        }
        for s in pending_logs {
            self.log(s);
        }
        if finished {
            self.busy = false;
            self.rx = None;
        }
    }
}

impl eframe::App for OpenXtw5App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker();
        self.refresh_filter_if_needed();
        let t = self.lang.t();
        let th = if self.dark_mode { Theme::dark() } else { Theme::light() };

        // 1. Top Icon Toolbar + Auto Flash Options Strip
        egui::TopBottomPanel::top("toolbar")
            .frame(
                Frame::none()
                    .fill(th.bg)
                    .stroke(Stroke::new(1.0_f32, th.border))
                    .inner_margin(Margin::symmetric(12.0, 8.0)),
            )
            .show(ctx, |ui| {
                // Row 1: Graphical Icon Buttons + Theme/Lang toggles
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    if icon_button(ui, IconKind::Open, t.open, !self.busy, th.dark, None).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("ROM/Binary", &["bin", "rom", "cap"])
                            .pick_file()
                        {
                            match std::fs::read(&path) {
                                Ok(data) => {
                                    self.log(format!(
                                        "[OK] Opened: {} ({} bytes)",
                                        path.display(),
                                        data.len()
                                    ));
                                    self.set_buffer(data);
                                }
                                Err(e) => self.log(format!("[ERR] Open error: {}", e)),
                            }
                        }
                    }
                    if icon_button(ui, IconKind::Save, t.save, !self.busy, th.dark, None).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("dump.bin")
                            .add_filter("Binary", &["bin"])
                            .save_file()
                        {
                            match std::fs::write(&path, &self.buffer) {
                                Ok(()) => self.log(format!(
                                    "[OK] Saved: {} ({} bytes)",
                                    path.display(),
                                    self.buffer.len()
                                )),
                                Err(e) => self.log(format!("[ERR] Save error: {}", e)),
                            }
                        }
                    }

                    ui.separator();

                    if icon_button(
                        ui,
                        IconKind::Detect,
                        t.detect,
                        !self.busy,
                        th.dark,
                        Some(Color32::from_rgb(28, 118, 210)),
                    )
                    .clicked()
                    {
                        self.start_detect(ctx.clone());
                    }
                    if icon_button(ui, IconKind::Read, t.read, !self.busy, th.dark, None).clicked() {
                        self.start_read(ctx.clone());
                    }
                    if icon_button(ui, IconKind::Blank, t.blank, !self.busy, th.dark, None).clicked() {
                        self.start_blank_check(ctx.clone());
                    }
                    if icon_button(ui, IconKind::Erase, t.erase, !self.busy, th.dark, None).clicked() {
                        self.start_erase(ctx.clone());
                    }
                    if icon_button(ui, IconKind::Write, t.write, !self.busy, th.dark, None).clicked() {
                        self.start_write(ctx.clone());
                    }
                    if icon_button(ui, IconKind::Verify, t.verify, !self.busy, th.dark, None).clicked() {
                        self.start_verify(ctx.clone());
                    }

                    ui.separator();

                    if icon_button(
                        ui,
                        IconKind::Auto,
                        t.auto,
                        !self.busy,
                        th.dark,
                        Some(Color32::from_rgb(34, 139, 60)),
                    )
                    .clicked()
                    {
                        self.start_auto(ctx.clone());
                    }
                    if icon_button(
                        ui,
                        IconKind::Stop,
                        t.stop,
                        self.busy,
                        th.dark,
                        Some(Color32::from_rgb(200, 48, 48)),
                    )
                    .clicked()
                    {
                        self.cancel_flag.store(true, Ordering::Relaxed);
                    }

                    // Right side: Dark/Light toggle + Language toggle
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.selectable_label(self.lang == Lang::En, "English").clicked() {
                            self.lang = Lang::En;
                        }
                        ui.label(RichText::new("|").color(th.muted));
                        if ui.selectable_label(self.lang == Lang::Ko, "한국어").clicked() {
                            self.lang = Lang::Ko;
                        }
                        ui.separator();
                        let mode_lbl = if self.dark_mode { t.light_mode } else { t.dark_mode };
                        if ui.button(mode_lbl).clicked() {
                            self.dark_mode = !self.dark_mode;
                            apply_visuals(ctx, self.dark_mode);
                        }
                    });
                });

                ui.add_space(6.0);

                // Row 2: Auto Flash Option Checkboxes (individual selection)
                Frame::none()
                    .fill(th.card_bg)
                    .stroke(Stroke::new(1.0_f32, th.border))
                    .rounding(Rounding::same(4.0))
                    .inner_margin(Margin::symmetric(10.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.label(RichText::new(format!("{}:", t.auto_opts)).strong().size(12.5));
                            ui.add_enabled_ui(!self.busy, |ui| {
                                ui.checkbox(&mut self.auto_opts.erase, t.erase);
                                ui.checkbox(&mut self.auto_opts.blank, t.blank);
                                ui.checkbox(&mut self.auto_opts.write, t.write);
                                ui.checkbox(&mut self.auto_opts.verify, t.verify);
                                ui.separator();
                                ui.checkbox(&mut self.auto_opts.skip_ff, t.skip_ff);
                            });
                        });
                    });
            });

        // 2. Bottom Status Bar + Console Log (CheckSum right-aligned FIRST -> never clips!)
        egui::TopBottomPanel::bottom("bottom_panel")
            .resizable(true)
            .default_height(140.0)
            .min_height(95.0)
            .frame(
                Frame::none()
                    .fill(th.bg)
                    .stroke(Stroke::new(1.0_f32, th.border))
                    .inner_margin(Margin::symmetric(12.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}: {:08X}H", t.checksum, self.checksum))
                                .font(FontId::monospace(13.0))
                                .strong()
                                .color(th.checksum_col),
                        );
                        ui.separator();
                        ui.label(
                            RichText::new(format!("{}: {}", t.buffer, Self::format_size(self.buffer.len())))
                                .size(12.5)
                                .color(th.muted),
                        );
                        ui.separator();
                        let prog_label = if self.progress_text.is_empty() {
                            t.ready.to_string()
                        } else {
                            self.progress_text.clone()
                        };
                        ui.add(
                            egui::ProgressBar::new(self.progress)
                                .text(prog_label)
                                .desired_width(ui.available_width().max(120.0)),
                        );
                    });
                });

                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t.console).strong().size(12.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(t.clear_log).clicked() {
                            self.logs.clear();
                        }
                    });
                });
                ui.add_space(3.0);

                Frame::none()
                    .fill(th.card_bg)
                    .stroke(Stroke::new(1.0_f32, th.border))
                    .rounding(Rounding::same(4.0))
                    .inner_margin(Margin::symmetric(8.0, 4.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for line in &self.logs {
                                    let color = if line.starts_with("[OK]") {
                                        th.ok_col
                                    } else if line.starts_with("[ERR]") {
                                        th.err_col
                                    } else {
                                        th.log_col
                                    };
                                    ui.label(RichText::new(line).font(FontId::monospace(12.0)).color(color));
                                }
                            });
                    });
            });

        // 3. Left Sidebar: Device Card + Sorted Chip Selector + Chip Details
        egui::SidePanel::left("left_panel")
            .default_width(288.0)
            .min_width(250.0)
            .max_width(380.0)
            .resizable(true)
            .frame(Frame::none().fill(th.bg).inner_margin(Margin::same(10.0)))
            .show(ctx, |ui| {
                // Card 1: Device Status
                th.card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t.device_box).strong().size(13.5));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(!self.busy, egui::Button::new(t.reconnect).small()).clicked() {
                                self.try_connect();
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let (dot_col, txt) = if self.dev_info.is_some() {
                            (th.ok_col, t.connected)
                        } else {
                            (th.err_col, t.disconnected)
                        };
                        ui.label(RichText::new("●").color(dot_col).size(14.0));
                        ui.label(RichText::new(txt).strong().color(dot_col));
                    });

                    if let Some(info) = &self.dev_info {
                        ui.add_space(3.0);
                        egui::Grid::new("dev_meta").num_columns(2).spacing([8.0, 2.0]).show(ui, |ui| {
                            ui.label(RichText::new("FW").color(th.muted).size(12.0));
                            ui.label(RichText::new(&info.name).monospace().size(12.0));
                            ui.end_row();
                            ui.label(RichText::new("HW").color(th.muted).size(12.0));
                            ui.label(RichText::new(&info.hw_version).monospace().size(12.0));
                            ui.end_row();
                            ui.label(RichText::new("S/N").color(th.muted).size(12.0));
                            ui.label(RichText::new(&info.serial).monospace().size(12.0));
                            ui.end_row();
                        });
                    }

                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t.spi_speed).size(12.5));
                        egui::ComboBox::from_id_salt("spi_speed")
                            .width(136.0)
                            .selected_text(SPEEDS[self.selected_speed].0)
                            .show_ui(ui, |ui| {
                                for (idx, (label, _)) in SPEEDS.iter().enumerate() {
                                    ui.selectable_value(&mut self.selected_speed, idx, *label);
                                }
                            });
                    });
                });

                ui.add_space(8.0);

                let details_h = 178.0;
                let list_card_h = (ui.available_height() - details_h - 10.0).max(145.0);

                // Card 2: Sorted Chip Selector + Integrated Chip DB Manager (+Add / Edit / Delete)
                th.card().show(ui, |ui| {
                    ui.set_min_height(list_card_h);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t.chip_select).strong().size(13.5));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{}{}", self.filtered_indices.len(), t.count_suffix))
                                    .size(11.5)
                                    .color(th.muted),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    ui.add_enabled_ui(!self.busy, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button(t.add_chip).clicked() {
                                self.open_add_chip_modal();
                            }
                            let has_sel = self.selected_chip.is_some();
                            if ui.add_enabled(has_sel, egui::Button::new(t.edit_chip).small()).clicked() {
                                self.open_edit_chip_modal();
                            }
                            if ui.add_enabled(has_sel, egui::Button::new(t.delete_chip).small()).clicked() {
                                self.confirm_delete = true;
                            }
                        });
                    });
                    ui.add_space(5.0);

                    let cur_vendor_label = if self.selected_vendor.is_empty() {
                        t.all_vendors
                    } else {
                        self.selected_vendor.as_str()
                    };
                    egui::ComboBox::from_id_salt("vendor_combo")
                        .width(ui.available_width())
                        .selected_text(cur_vendor_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.selected_vendor, String::new(), t.all_vendors);
                            for v in &self.vendors {
                                ui.selectable_value(&mut self.selected_vendor, v.clone(), v);
                            }
                        });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let w = ui.available_width() - 26.0;
                        ui.add(
                            egui::TextEdit::singleline(&mut self.search_query)
                                .hint_text(t.search_hint)
                                .desired_width(w.max(100.0)),
                        );
                        if ui.small_button("×").clicked() {
                            self.search_query.clear();
                        }
                    });

                    ui.add_space(5.0);
                    let scroll_h = (list_card_h - 116.0).max(70.0);
                    let row_h = 20.0;
                    let total_items = self.filtered_indices.len();
                    Frame::none()
                        .fill(th.sub_bg)
                        .stroke(Stroke::new(1.0_f32, th.border))
                        .rounding(Rounding::same(4.0))
                        .inner_margin(Margin::symmetric(4.0, 2.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(scroll_h)
                                .auto_shrink([false, false])
                                .show_rows(ui, row_h, total_items, |ui, range| {
                                    for idx in range {
                                        let chip = &self.db.chips[self.filtered_indices[idx]];
                                        let is_sel = self
                                            .selected_chip
                                            .as_ref()
                                            .map(|s| s.name == chip.name && s.manuf == chip.manuf)
                                            .unwrap_or(false);

                                        let label = if self.selected_vendor.is_empty() {
                                            format!("{}  {}", chip.manuf, chip.name)
                                        } else {
                                            chip.name.clone()
                                        };
                                        ui.horizontal(|ui| {
                                            if ui.selectable_label(is_sel, label).clicked() {
                                                self.selected_chip = Some(chip.clone());
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(chip.capacity_label())
                                                            .size(11.0)
                                                            .color(th.muted),
                                                    );
                                                },
                                            );
                                        });
                                    }
                                });
                        });
                });

                ui.add_space(8.0);

                // Card 3: Selected Chip Details
                th.card().show(ui, |ui| {
                    ui.label(RichText::new(t.chip_details).strong().size(13.5));
                    ui.add_space(4.0);
                    if let Some(c) = &self.selected_chip {
                        egui::Grid::new("chip_details")
                            .num_columns(2)
                            .spacing([12.0, 3.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new(t.vendor).color(th.muted));
                                ui.strong(&c.manuf);
                                ui.end_row();
                                ui.label(RichText::new(t.model).color(th.muted));
                                ui.strong(&c.name);
                                ui.end_row();
                                ui.label(RichText::new(t.capacity).color(th.muted));
                                ui.label(c.capacity_label());
                                ui.end_row();
                                ui.label(RichText::new(t.page_size).color(th.muted));
                                ui.label(format!("{} B", c.page_size));
                                ui.end_row();
                                ui.label(RichText::new(t.voltage).color(th.muted));
                                ui.label(c.voltage_label());
                                ui.end_row();
                                ui.label(RichText::new(t.jedec_id).color(th.muted));
                                ui.label(RichText::new(c.jedec_hex()).font(FontId::monospace(12.5)));
                                ui.end_row();
                            });
                    }
                });
            });

        // 4. Center Panel: High-Performance HxD-Style Hex Viewer (1 LayoutJob per row!)
        egui::CentralPanel::default()
            .frame(
                Frame::none().fill(th.bg).inner_margin(Margin {
                    left: 0.0,
                    right: 10.0,
                    top: 10.0,
                    bottom: 10.0,
                }),
            )
            .show(ctx, |ui| {
                th.card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t.goto_addr).size(12.5));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.goto_input)
                                .hint_text("00000000")
                                .font(FontId::monospace(13.0))
                                .desired_width(92.0),
                        );
                        if ui.button(t.go).clicked()
                            || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            let clean = self
                                .goto_input
                                .trim()
                                .trim_start_matches("0x")
                                .trim_start_matches("0X");
                            if let Ok(addr) = usize::from_str_radix(clean, 16) {
                                self.scroll_to_row = Some(addr / 16);
                            }
                        }
                    });

                    ui.add_space(6.0);

                    let hex_font = FontId::monospace(13.5);
                    Frame::none()
                        .fill(th.header_bg)
                        .stroke(Stroke::new(1.0_f32, th.border))
                        .inner_margin(Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new(
                                    "Offset (h)  00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F   Decoded text",
                                )
                                .font(hex_font.clone())
                                .color(th.offset_col),
                            );
                        });

                    Frame::none()
                        .fill(th.card_bg)
                        .stroke(Stroke::new(1.0_f32, th.border))
                        .inner_margin(Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            let total_rows = (self.buffer.len() + 15) / 16;
                            let row_height = 18.0;
                            let row_stride = row_height + ui.spacing().item_spacing.y;
                            let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
                            if let Some(target_row) = self.scroll_to_row.take() {
                                let clamped = target_row.min(total_rows.saturating_sub(1));
                                scroll = scroll.vertical_scroll_offset(clamped as f32 * row_stride);
                            }

                            let fmt_off = TextFormat::simple(hex_font.clone(), th.offset_col);
                            let fmt_ff = TextFormat::simple(hex_font.clone(), th.byte_ff);
                            let fmt_00 = TextFormat::simple(hex_font.clone(), th.byte_00);
                            let fmt_data = TextFormat::simple(hex_font.clone(), th.byte_data);
                            let fmt_ascii = TextFormat::simple(hex_font.clone(), th.ascii_col);

                            scroll.show_rows(ui, row_height, total_rows, |ui, row_range| {
                                let mut ascii_line = String::with_capacity(22);
                                let mut tmp = String::with_capacity(16);
                                for row in row_range {
                                    let offset = row * 16;
                                    let end = (offset + 16).min(self.buffer.len());
                                    ascii_line.clear();
                                    ascii_line.push_str("  ");

                                    let mut job = LayoutJob::default();
                                    tmp.clear();
                                    let _ = write!(tmp, "{:08X}    ", offset);
                                    job.append(&tmp, 0.0, fmt_off.clone());

                                    // Batch adjacent bytes of the same color class for minimal spans
                                    let mut run_text = String::with_capacity(56);
                                    let mut run_kind: u8 = 255; // 0=ff, 1=00, 2=data

                                    let flush_run = |job: &mut LayoutJob, text: &mut String, kind: u8| {
                                        if !text.is_empty() {
                                            let fmt = match kind {
                                                0 => fmt_ff.clone(),
                                                1 => fmt_00.clone(),
                                                _ => fmt_data.clone(),
                                            };
                                            job.append(text, 0.0, fmt);
                                            text.clear();
                                        }
                                    };

                                    for i in 0..16 {
                                        if i == 8 {
                                            run_text.push(' ');
                                        }
                                        if offset + i < end {
                                            let b = self.buffer[offset + i];
                                            let kind = match b {
                                                0xFF => 0,
                                                0x00 => 1,
                                                _ => 2,
                                            };
                                            if kind != run_kind {
                                                flush_run(&mut job, &mut run_text, run_kind);
                                                run_kind = kind;
                                            }
                                            let _ = write!(run_text, "{:02X} ", b);
                                            ascii_line.push(if (0x20..=0x7E).contains(&b) {
                                                b as char
                                            } else {
                                                '.'
                                            });
                                        } else {
                                            run_text.push_str("   ");
                                            ascii_line.push(' ');
                                        }
                                    }
                                    flush_run(&mut job, &mut run_text, run_kind);
                                    job.append(&ascii_line, 0.0, fmt_ascii.clone());

                                    let row_bg = if row % 2 == 1 { th.zebra_bg } else { th.card_bg };
                                    Frame::none().fill(row_bg).show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(job);
                                    });
                                }
                            });
                        });
                });
            });

        // 5. Integrated Chip DB Add/Edit Modal
        let mut save_clicked = false;
        let mut cancel_clicked = false;
        let detected_jedec = self.last_detected_jedec;
        if let Some(ed) = self.chip_editor.as_mut() {
            let title = if ed.editing_key.is_some() {
                t.edit_chip_title
            } else {
                t.add_chip_title
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(360.0);
                    egui::Grid::new("chip_editor_grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(t.vendor);
                            ui.add(
                                egui::TextEdit::singleline(&mut ed.manuf)
                                    .hint_text("WINBOND")
                                    .char_limit(15)
                                    .desired_width(210.0),
                            );
                            ui.end_row();

                            ui.label(t.model);
                            ui.add(
                                egui::TextEdit::singleline(&mut ed.name)
                                    .hint_text("W25Q128JV")
                                    .char_limit(15)
                                    .desired_width(210.0),
                            );
                            ui.end_row();

                            ui.label(t.capacity);
                            let cap_label = CAPACITIES
                                .iter()
                                .find(|(_, c)| *c == ed.capacity)
                                .map(|(l, _)| *l)
                                .unwrap_or("Custom");
                            egui::ComboBox::from_id_salt("ed_cap")
                                .width(210.0)
                                .selected_text(cap_label)
                                .show_ui(ui, |ui| {
                                    for (lbl, bytes) in CAPACITIES {
                                        ui.selectable_value(&mut ed.capacity, *bytes, *lbl);
                                    }
                                });
                            ui.end_row();

                            ui.label(t.page_size);
                            egui::ComboBox::from_id_salt("ed_page")
                                .width(210.0)
                                .selected_text(format!("{} B", ed.page_size))
                                .show_ui(ui, |ui| {
                                    for &ps in PAGE_SIZES {
                                        ui.selectable_value(&mut ed.page_size, ps, format!("{} B", ps));
                                    }
                                });
                            ui.end_row();

                            ui.label(t.voltage);
                            let v_label = VOLTAGES
                                .iter()
                                .find(|(_, mv)| *mv == ed.voltage_mv)
                                .map(|(l, _)| *l)
                                .unwrap_or("3.3V (3300 mV)");
                            egui::ComboBox::from_id_salt("ed_volt")
                                .width(210.0)
                                .selected_text(v_label)
                                .show_ui(ui, |ui| {
                                    for (lbl, mv) in VOLTAGES {
                                        ui.selectable_value(&mut ed.voltage_mv, *mv, *lbl);
                                    }
                                });
                            ui.end_row();

                            ui.label(t.jedec_id);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut ed.jedec_hex)
                                        .hint_text("EF 40 18")
                                        .font(FontId::monospace(13.0))
                                        .desired_width(96.0),
                                );
                                if let Some(j) = detected_jedec {
                                    if ui.small_button(t.use_detected).clicked() {
                                        ed.jedec_hex = format!("{:02X} {:02X} {:02X}", j[0], j[1], j[2]);
                                        ed.capacity = ChipRecord::generic_25_from_jedec(j).capacity;
                                    }
                                }
                            });
                            ui.end_row();
                        });

                    ui.add_space(6.0);
                    ui.label(RichText::new(t.addr_4byte_note).size(11.5).color(th.muted));
                    if let Some(err) = &ed.error {
                        ui.add_space(4.0);
                        ui.label(RichText::new(err).color(th.err_col));
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t.save_db).clicked() {
                                save_clicked = true;
                            }
                            if ui.button(t.cancel).clicked() {
                                cancel_clicked = true;
                            }
                        });
                    });
                });
        }
        if save_clicked {
            self.save_chip_from_editor();
        } else if cancel_clicked {
            self.chip_editor = None;
        }

        // 6. Delete Confirmation Modal
        if self.confirm_delete {
            let mut do_delete = false;
            let mut do_cancel = false;
            let target_label = self
                .selected_chip
                .as_ref()
                .map(|c| format!("{} {}", c.manuf, c.name))
                .unwrap_or_default();
            egui::Window::new(t.delete_confirm_title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(t.delete_confirm_msg);
                    ui.add_space(4.0);
                    ui.strong(target_label);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(RichText::new(t.confirm_delete).color(th.err_col))
                                .clicked()
                            {
                                do_delete = true;
                            }
                            if ui.button(t.cancel).clicked() {
                                do_cancel = true;
                            }
                        });
                    });
                });
            if do_delete {
                self.confirm_delete = false;
                self.delete_selected_chip();
            } else if do_cancel {
                self.confirm_delete = false;
            }
        }
    }
}

fn apply_visuals(ctx: &egui::Context, dark: bool) {
    let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.window_rounding = Rounding::same(6.0);
    visuals.widgets.inactive.rounding = Rounding::same(4.0);
    visuals.widgets.hovered.rounding = Rounding::same(4.0);
    visuals.widgets.active.rounding = Rounding::same(4.0);
    visuals.panel_fill = if dark {
        Color32::from_rgb(24, 26, 31)
    } else {
        Color32::from_rgb(243, 245, 249)
    };
    ctx.set_visuals(visuals);
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let font_dir = PathBuf::from(windir).join("Fonts");

    if let Ok(bytes) = std::fs::read(font_dir.join("malgun.ttf")) {
        fonts.font_data.insert("malgun".into(), FontData::from_owned(bytes));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "malgun".into());
    }

    if let Ok(bytes) = std::fs::read(font_dir.join("cour.ttf")) {
        fonts.font_data.insert("courier".into(), FontData::from_owned(bytes));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "courier".into());
    }

    ctx.set_fonts(fonts);
    ctx.style_mut(|s| {
        s.spacing.button_padding = Vec2::new(8.0, 4.0);
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
    });
}

fn main() -> eframe::Result<()> {
    let icon = egui::IconData {
        rgba: include_bytes!("../assets/icon_64x64.rgba").to_vec(),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 800.0])
            .with_min_inner_size([980.0, 640.0])
            .with_icon(icon)
            .with_title("OpenXTW5 - High-Speed ROM Programmer (Rust)"),
        ..Default::default()
    };
    eframe::run_native(
        "OpenXTW5",
        options,
        Box::new(|cc| Ok(Box::new(OpenXtw5App::new(cc)))),
    )
}
