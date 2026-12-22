#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chip_db;
mod i18n;
mod icons;
mod protocol;
mod usb;

use chip_db::{
    default_voltage_for_jedec, has_mixed_voltage, parse_jedec_input, pick_best_jedec_match, rank_jedec_match_indices, voltage_text, ChipDb, ChipRecord,
};
use eframe::egui::{
    self, text::LayoutJob, Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Rounding, Stroke, TextFormat, TextStyle, Vec2,
};
use i18n::Lang;
use icons::{icon_button, IconKind};
use protocol::{
    crc32_ieee, extract_json_string, find_pattern, is_newer_version, parse_hex_bytes,
    strip_aptio_capsule,
};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;
use usb::{DeviceInfo, Xtw5Device};

const SPEEDS: &[(&str, u8)] = &[
    ("9 MHz", 2),
    ("4.5 MHz", 3),
    ("2.25 MHz (SOP8)", 4),
    ("1.125 MHz (SOP8)", 5),
];

const CAPACITIES: &[(&str, u32)] = &[
    ("4 KB (32 Kbit)", 4 * 1024),
    ("8 KB (64 Kbit)", 8 * 1024),
    ("16 KB (128 Kbit)", 16 * 1024),
    ("32 KB (256 Kbit)", 32 * 1024),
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

// The programmer has no 2.5V rail: XTW-5.exe sends anything but 1800/5000 mV as 3.3V.
const VOLTAGES: &[(&str, u16)] = &[
    ("1.8V (1800 mV)", 1800),
    ("3.3V (3300 mV)", 3300),
];

const PAGE_SIZES: &[u16] = &[32, 64, 128, 256, 512];

struct ChipEditorState {
    /// None = Add new chip, Some(db_index) = Edit existing chip at index
    editing_idx: Option<usize>,
    manuf: String,
    name: String,
    capacity: u32,
    page_size: u16,
    voltage_mv: u16,
    jedec_hex: String,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum PendingAction {
    Erase,
    Write,
    Auto,
    SetVoltage(u16),
    Quit,
}

struct DetectPickerState {
    jedec: [u8; 3],
    candidates: Vec<usize>,
    picked: usize,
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ThemeMode {
    System,
    Light,
    Dark,
}

impl ThemeMode {
    fn next(self) -> Self {
        match self {
            ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::System,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            _ => ThemeMode::System,
        }
    }

    fn is_dark(self, ctx: &egui::Context) -> bool {
        match self {
            ThemeMode::System => {
                matches!(ctx.input(|i| i.raw.system_theme), Some(egui::Theme::Dark))
            }
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        }
    }
}

fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("openxtw5.ini");
        }
    }
    PathBuf::from("openxtw5.ini")
}

fn parse_config(text: &str) -> (ThemeMode, Lang) {
    let mut theme = ThemeMode::System;
    let mut lang = Lang::Ko;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "theme" => theme = ThemeMode::from_str(v),
                "lang" => {
                    lang = match v.trim().to_ascii_lowercase().as_str() {
                        "en" => Lang::En,
                        _ => Lang::Ko,
                    };
                }
                _ => {}
            }
        }
    }
    (theme, lang)
}

fn format_config(theme: ThemeMode, lang: Lang) -> String {
    let lang_str = match lang {
        Lang::Ko => "ko",
        Lang::En => "en",
    };
    format!("theme={}\nlang={}\n", theme.as_str(), lang_str)
}

fn load_config() -> (ThemeMode, Lang) {
    match std::fs::read_to_string(config_path()) {
        Ok(text) => parse_config(&text),
        Err(_) => (ThemeMode::System, Lang::Ko),
    }
}

fn save_config(theme: ThemeMode, lang: Lang) {
    let _ = std::fs::write(config_path(), format_config(theme, lang));
}

enum WorkerMsg {
    Progress(f32, String),
    Log(String),
    Detected(ChipRecord, [u8; 3]),
    ReadDone(Vec<u8>),
    Done(Result<String, String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UsbAction {
    None,
    Disconnect,
    Connect,
}

fn next_usb_action(
    event: Option<bool>,
    connected: bool,
    busy: bool,
    pending_reconnect: &mut bool,
    present_now: impl FnOnce() -> bool,
) -> UsbAction {
    match event {
        Some(false) => {
            *pending_reconnect = false;
            if connected {
                UsbAction::Disconnect
            } else {
                UsbAction::None
            }
        }
        Some(true) => {
            if busy {
                *pending_reconnect = true;
                UsbAction::None
            } else if !connected {
                UsbAction::Connect
            } else {
                UsbAction::None
            }
        }
        None => {
            if *pending_reconnect && !busy {
                *pending_reconnect = false;
                if !connected && present_now() {
                    return UsbAction::Connect;
                }
            }
            UsbAction::None
        }
    }
}

/// Stop before any voltage is applied when the mounted chip is not the selected one.
fn check_chip_id(chip: &ChipRecord, mounted: [u8; 3], lang: Lang) -> Result<(), String> {
    if chip.jedec.map_or(true, |id| id == mounted) {
        return Ok(());
    }
    let m = format!("{:02X} {:02X} {:02X}", mounted[0], mounted[1], mounted[2]);
    Err(match lang {
        Lang::Ko => format!(
            "중단: 장착된 칩({})이 선택한 {} {}({})과 다릅니다. 칩 감지를 다시 실행하세요.",
            m, chip.manuf, chip.name, chip.jedec_hex()
        ),
        Lang::En => format!(
            "Stopped: the mounted chip ({}) is not the selected {} {} ({}). Run Detect again.",
            m, chip.manuf, chip.name, chip.jedec_hex()
        ),
    })
}

/// Open the programmer for a hardware operation on `chip`.
fn open_for_chip(chip: &ChipRecord, speed: u8, lang: Lang, tx: &mpsc::Sender<WorkerMsg>) -> Result<Xtw5Device, String> {
    let dev = Xtw5Device::open()?;
    let _ = dev.set_spi_speed(speed);
    if chip.jedec.is_some() {
        check_chip_id(chip, dev.detect_chip()?.jedec, lang)?;
    } else {
        let _ = tx.send(WorkerMsg::Log(match lang {
            Lang::Ko => "[WARN] 선택한 칩에 JEDEC ID가 없어 장착된 칩과 같은지 확인하지 못했습니다.".into(),
            Lang::En => "[WARN] The selected chip has no JEDEC ID, so the mounted chip was not checked.".into(),
        }));
    }
    Ok(dev)
}

enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Error(String),
}

struct OpenXtw5App {
    lang: Lang,
    theme_mode: ThemeMode,
    applied_dark: bool,
    auto_opts: AutoOptions,
    safe_read_x2: bool,

    db: ChipDb,
    db_path: PathBuf,
    vendors: Vec<String>,
    selected_vendor: String,
    search_query: String,
    filtered_indices: Vec<usize>,
    last_filter_key: (String, String),
    selected_chip_idx: Option<usize>,
    generic_chip: Option<ChipRecord>,
    /// Supply voltage (mV) picked by hand; dropped whenever the chip changes or is detected again.
    voltage_override: Option<u16>,
    voltage_key: String,
    last_detected_jedec: Option<[u8; 3]>,
    chip_editor: Option<ChipEditorState>,
    detect_picker: Option<DetectPickerState>,
    show_info: bool,
    logo_tex: Option<egui::TextureHandle>,
    update_state: UpdateState,
    update_rx: Option<mpsc::Receiver<Result<String, String>>>,
    confirm_delete: bool,
    pending_confirm: Option<(PendingAction, String)>,
    /// Quit was confirmed during an operation: close as soon as the worker has stopped.
    close_when_idle: bool,
    selected_speed: usize,

    dev_info: Option<DeviceInfo>,
    usb_rx: mpsc::Receiver<bool>,
    pending_reconnect: bool,
    buffer: Vec<u8>,
    buffer_loaded: bool,
    checksum: u32,
    crc32: u32,
    goto_input: String,
    find_input: String,
    find_ascii: bool,
    last_find_offset: Option<usize>,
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
        let (theme_mode, lang) = load_config();
        let applied_dark = theme_mode.is_dark(&cc.egui_ctx);
        setup_fonts(&cc.egui_ctx);
        apply_visuals(&cc.egui_ctx, applied_dark);

        let mut logs = Vec::new();
        let db_path = ChipDb::default_save_path();
        let file_db = ChipDb::find_default_path().and_then(|path| {
            ChipDb::load(&path)
                .map_err(|e| logs.push(format!("[ERR] DB load error: {}", e)))
                .ok()
        });
        let source = if file_db.is_some() { "data/mdb.yg" } else { "built-in" };
        let db = file_db.unwrap_or_else(|| {
            ChipDb::load_embedded().unwrap_or_else(|_| {
                logs.push("[WARN] No chip DB found — use '+ Add' to create your chip DB".into());
                ChipDb::empty()
            })
        });
        logs.push(format!("DB loaded: {} chips ({} SPI25, {})", db.total_count(), db.chips.len(), source));

        let vendor_set: BTreeSet<String> = db.chips.iter().map(|c| c.manuf.clone()).collect();
        let vendors: Vec<String> = vendor_set.into_iter().collect();
        let filtered_indices: Vec<usize> = (0..db.chips.len()).collect();

        let init_buf = vec![0xFF; 4096];
        let init_crc32 = crc32_ieee(&init_buf);
        let (usb_tx, usb_rx) = mpsc::channel();

        let mut app = Self {
            lang,
            theme_mode,
            applied_dark,
            auto_opts: AutoOptions::default(),
            safe_read_x2: false,
            db,
            db_path,
            filtered_indices,
            vendors,
            selected_vendor: String::new(),
            search_query: String::new(),
            last_filter_key: (String::new(), String::new()),
            selected_chip_idx: None,
            generic_chip: None,
            voltage_override: None,
            voltage_key: String::new(),
            last_detected_jedec: None,
            chip_editor: None,
            detect_picker: None,
            show_info: false,
            logo_tex: None,
            update_state: UpdateState::Idle,
            update_rx: None,
            confirm_delete: false,
            pending_confirm: None,
            close_when_idle: false,
            selected_speed: 0, // 9 MHz default
            dev_info: None,
            usb_rx,
            pending_reconnect: false,
            buffer: init_buf,
            buffer_loaded: false,
            checksum: 0x000FF000,
            crc32: init_crc32,
            goto_input: String::new(),
            find_input: String::new(),
            find_ascii: false,
            last_find_offset: None,
            scroll_to_row: None,
            busy: false,
            progress: 0.0,
            progress_text: String::new(),
            logs,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            rx: None,
        };
        app.try_connect();
        let initial_present = app.dev_info.is_some() || Xtw5Device::is_present();
        let usb_ctx = cc.egui_ctx.clone();
        thread::spawn(move || {
            let mut last = initial_present;
            loop {
                thread::sleep(Duration::from_millis(300));
                let mut now = Xtw5Device::is_present();
                if now != last {
                    // Brief settle delay on arrival so WinUSB finishes enumeration before querying device info.
                    if now {
                        thread::sleep(Duration::from_millis(150));
                        now = Xtw5Device::is_present();
                        if now == last {
                            continue;
                        }
                    }
                    last = now;
                    if usb_tx.send(now).is_err() {
                        break;
                    }
                    usb_ctx.request_repaint();
                }
            }
        });
        app
    }

    fn current_chip(&self) -> Option<&ChipRecord> {
        self.selected_chip_idx
            .and_then(|i| self.db.chips.get(i))
            .or(self.generic_chip.as_ref())
    }

    /// Forget a hand-picked voltage and any open confirmation once they belong to another chip.
    fn sync_voltage_override(&mut self) {
        let key = self
            .current_chip()
            .map(|c| format!("{}|{}|{}|{:?}|{}", c.manuf, c.name, c.capacity, c.jedec, c.voltage_mv))
            .unwrap_or_default();
        if key != self.voltage_key {
            self.voltage_key = key;
            self.voltage_override = None;
            self.pending_confirm = None;
        }
    }

    /// Voltages above the DB value (or any above 1.8V for an unlisted chip) need a confirmation.
    fn request_voltage(&mut self, mv: u16) {
        let Some(chip) = self.current_chip().cloned() else {
            return;
        };
        if mv <= chip.voltage_mv {
            self.set_voltage(mv);
            return;
        }
        let v = voltage_text(mv);
        let msg = match self.lang {
            Lang::Ko => format!(
                "{} {}에 {}를 인가합니다.\n칩의 정격 전압이 이보다 낮으면 칩이 손상될 수 있습니다.\n데이터시트에서 전압을 확인하셨습니까?",
                chip.manuf, chip.name, v
            ),
            Lang::En => format!(
                "{} will be applied to {} {}.\nThis can destroy the chip if it is rated for a lower voltage.\nHave you checked the datasheet?",
                v, chip.manuf, chip.name
            ),
        };
        self.pending_confirm = Some((PendingAction::SetVoltage(mv), msg));
    }

    fn set_voltage(&mut self, mv: u16) {
        let Some(chip) = self.current_chip().cloned() else {
            return;
        };
        let is_db_value = self.selected_chip_idx.is_some() && mv == chip.voltage_mv;
        self.voltage_override = if is_db_value { None } else { Some(mv) };
        let tag = if is_db_value { "[OK]" } else { "[WARN]" };
        let origin = if is_db_value { "DB" } else { "manual" };
        self.log(format!("{} Voltage for {} {}: {} ({})", tag, chip.manuf, chip.name, voltage_text(mv), origin));
    }

    /// Chip for a hardware operation, with the hand-picked voltage applied.
    /// Refuses chips missing from the DB until a voltage is picked: theirs is unknown.
    fn chip_for_operation(&mut self) -> Option<ChipRecord> {
        self.sync_voltage_override();
        if self.selected_chip_idx.is_none() && self.generic_chip.is_some() && self.voltage_override.is_none() {
            self.log(match self.lang {
                Lang::Ko => "[ERR] DB에 없는 칩이라 동작 전압을 알 수 없어 중단했습니다. 데이터시트에서 전압을 확인한 뒤 전압을 선택하거나 '+ 추가'로 등록하세요.",
                Lang::En => "[ERR] Stopped: this chip is not in the DB, so its voltage is unknown. Check the datasheet, then pick the voltage or register it with '+ Add'.",
            });
            return None;
        }
        let Some(mut chip) = self.current_chip().cloned() else {
            self.log("[ERR] Select or detect a chip first.");
            return None;
        };
        if chip.capacity == 0 {
            self.log(match self.lang {
                Lang::Ko => "[ERR] 칩 용량을 알 수 없어 중단했습니다. 데이터시트에서 용량과 전압을 확인한 뒤 '+ 추가'로 등록하세요.",
                Lang::En => "[ERR] Stopped: the chip capacity is unknown. Check capacity and voltage in the datasheet, then register the chip with '+ Add'.",
            });
            return None;
        }
        if let Some(mv) = self.voltage_override {
            chip.voltage_mv = mv;
        }
        Some(chip)
    }

    fn rebuild_db_views(&mut self) {
        let vendor_set: BTreeSet<String> = self.db.chips.iter().map(|c| c.manuf.clone()).collect();
        self.vendors = vendor_set.into_iter().collect();
        if !self.selected_vendor.is_empty() && !self.vendors.contains(&self.selected_vendor) {
            self.selected_vendor.clear();
        }
        self.last_filter_key = ("\x00".into(), "\x00".into());
        self.refresh_filter_if_needed();
    }

    fn open_add_chip_modal(&mut self) {
        self.detect_picker = None;
        self.confirm_delete = false;
        let default_manuf = self.selected_vendor.clone();
        let default_jedec = self
            .last_detected_jedec
            .map(|j| format!("{:02X} {:02X} {:02X}", j[0], j[1], j[2]))
            .unwrap_or_default();
        let default_cap = self
            .last_detected_jedec
            .map(|j| ChipRecord::generic_25_from_jedec(j).capacity)
            .unwrap_or(16 * 1024 * 1024);
        self.chip_editor = Some(ChipEditorState {
            editing_idx: None,
            manuf: default_manuf,
            name: String::new(),
            capacity: default_cap,
            page_size: 256,
            voltage_mv: self
                .last_detected_jedec
                .map_or(3300, |j| default_voltage_for_jedec(&self.db.chips, j)),
            jedec_hex: default_jedec,
            error: None,
        });
    }

    fn open_edit_chip_modal(&mut self) {
        let Some(idx) = self.selected_chip_idx else {
            return;
        };
        self.detect_picker = None;
        self.confirm_delete = false;
        let Some(c) = self.db.chips.get(idx).cloned() else {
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
            editing_idx: Some(idx),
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
        let editing_idx = ed.editing_idx;

        let prev_chips: Vec<ChipRecord>;
        let updated_chip = if let Some(idx) = editing_idx {
            let snapshot = self.db.chips.clone();
            if let Some(existing) = self.db.chips.get_mut(idx) {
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
                prev_chips = snapshot;
                existing.clone()
            } else {
                return;
            }
        } else {
            // Prevent exact duplicate (manuf, name, capacity, jedec) on Add
            let dup = self.db.chips.iter().any(|c| {
                c.manuf.eq_ignore_ascii_case(&new_manuf)
                    && c.name.eq_ignore_ascii_case(&new_name)
                    && c.capacity == ed.capacity
                    && c.jedec == jedec
            });
            if dup {
                ed.error = Some(format!("Identical entry {} {} already exists", new_manuf, new_name));
                return;
            }
            match ChipRecord::new_spi25(
                &new_manuf,
                &new_name,
                ed.capacity,
                ed.page_size,
                ed.voltage_mv,
                jedec,
            ) {
                Ok(rec) => {
                    prev_chips = self.db.chips.clone();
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
            self.db.chips = prev_chips;
            if let Some(ed) = self.chip_editor.as_mut() {
                ed.error = Some(e);
            }
            return;
        }

        self.chip_editor = None;
        self.detect_picker = None;
        self.generic_chip = None;
        self.selected_vendor = updated_chip.manuf.clone();
        self.search_query.clear();
        self.selected_chip_idx = self.db.chips.iter().position(|c| {
            c.manuf == updated_chip.manuf
                && c.name == updated_chip.name
                && c.capacity == updated_chip.capacity
                && c.jedec == updated_chip.jedec
        });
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
        let Some(idx) = self.selected_chip_idx else {
            return;
        };
        if idx >= self.db.chips.len() {
            return;
        }
        let prev_chips = self.db.chips.clone();
        let removed = self.db.chips.remove(idx);
        if let Err(e) = self.db.save(&self.db_path) {
            self.db.chips = prev_chips;
            self.log(format!("[ERR] DB save failed: {}", e));
            return;
        }
        self.detect_picker = None;
        self.chip_editor = None;
        self.selected_chip_idx = None; // never fall through to a neighbour with another voltage
        self.rebuild_db_views();
        self.log(format!(
            "[OK] Deleted from DB: {} {} ({})",
            removed.manuf,
            removed.name,
            removed.capacity_label()
        ));
    }

    fn load_rom_file(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(mut data) => {
                let fname = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                if let Some(stripped) = strip_aptio_capsule(&data) {
                    let raw_len = data.len();
                    let body = stripped.to_vec();
                    self.log(format!(
                        "[OK] Stripped 2048 B UEFI Capsule header from {} ({} -> {} bytes)",
                        fname,
                        raw_len,
                        body.len()
                    ));
                    data = body;
                } else {
                    self.log(format!("[OK] Opened: {} ({} bytes)", fname, data.len()));
                }
                self.set_buffer(data, true);
            }
            Err(e) => self.log(format!("[ERR] Open error: {}", e)),
        }
    }

    fn compare_with_file(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(mut other) => {
                let fname = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                if let Some(stripped) = strip_aptio_capsule(&other) {
                    other = stripped.to_vec();
                }
                let min_len = self.buffer.len().min(other.len());
                let mut diff_count = self.buffer.len().abs_diff(other.len());
                let mut first_diff: Option<usize> = None;
                for i in 0..min_len {
                    if self.buffer[i] != other[i] {
                        if first_diff.is_none() {
                            first_diff = Some(i);
                        }
                        diff_count += 1;
                    }
                }
                if first_diff.is_none() && self.buffer.len() != other.len() {
                    first_diff = Some(min_len);
                }
                if diff_count == 0 {
                    self.log(format!(
                        "[OK] Compare PASSED: 100% identical to {} ({} B, CRC32 {:08X})",
                        fname,
                        other.len(),
                        crc32_ieee(&other)
                    ));
                } else {
                    let off = first_diff.unwrap_or(0);
                    self.scroll_to_row = Some(off / 16);
                    self.log(format!(
                        "[WARN] Compare DIFF vs {}: {} byte(s) differ (buf={} B, file={} B, first diff @ 0x{:08X})",
                        fname,
                        diff_count,
                        self.buffer.len(),
                        other.len(),
                        off
                    ));
                }
            }
            Err(e) => self.log(format!("[ERR] Compare read error: {}", e)),
        }
    }

    fn do_find(&mut self) {
        let needle = if self.find_ascii {
            if self.find_input.is_empty() {
                self.log("[ERR] Search text is empty.");
                return;
            }
            self.find_input.as_bytes().to_vec()
        } else {
            match parse_hex_bytes(&self.find_input) {
                Ok(v) => v,
                Err(e) => {
                    self.log(format!("[ERR] {}", e));
                    return;
                }
            }
        };
        let start = self.last_find_offset.map(|o| o + 1).unwrap_or(0);
        if let Some(pos) = find_pattern(&self.buffer, &needle, start) {
            self.last_find_offset = Some(pos);
            self.scroll_to_row = Some(pos / 16);
            self.log(format!("[OK] Found match at 0x{:08X}", pos));
        } else {
            self.last_find_offset = None;
            self.log("[WARN] Pattern not found in buffer.");
        }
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

    fn set_buffer(&mut self, data: Vec<u8>, loaded: bool) {
        let mut sum: u32 = 0;
        for &b in &data {
            sum = sum.wrapping_add(b as u32);
        }
        self.checksum = sum;
        self.crc32 = crc32_ieee(&data);
        self.buffer = data;
        self.buffer_loaded = loaded;
        self.last_find_offset = None;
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
                    // Sync UI SPI clock with device's persisted setting (Op 0x3A 0x0A)
                    if let Ok(hw_spd) = dev.get_spi_speed() {
                        if let Some(idx) = SPEEDS.iter().position(|(_, code)| *code == hw_spd) {
                            self.selected_speed = idx;
                        }
                    }
                    self.log(format!(
                        "[OK] Connected: {} (HW: {}, S/N: {}, SPI: {})",
                        info.name,
                        info.hw_version,
                        info.serial,
                        SPEEDS[self.selected_speed].0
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

    fn apply_spi_speed_now(&mut self) {
        if self.dev_info.is_none() || self.busy {
            return;
        }
        let (label, code) = SPEEDS[self.selected_speed];
        match Xtw5Device::open().and_then(|d| d.set_spi_speed(code)) {
            Ok(()) => self.log(format!("[OK] SPI speed set to {}", label)),
            Err(e) => {
                if e.contains("not found") || e.contains("WritePipe") || e.contains("ReadPipe") {
                    self.dev_info = None;
                }
                self.log(format!("[ERR] SPI speed change failed: {}", e));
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
        let cur_sel = self.current_chip().cloned();
        let speed = SPEEDS[self.selected_speed].1;
        self.spawn_task(ctx, move |tx, _| {
            let res = (|| -> Result<String, String> {
                let dev = Xtw5Device::open()?;
                let _ = dev.set_spi_speed(speed);
                let det = dev.detect_chip()?;
                let matches: Vec<&ChipRecord> =
                    db_clone.iter().filter(|c| c.jedec == Some(det.jedec)).collect();
                if matches.is_empty() {
                    let _ = tx.send(WorkerMsg::Log(format!(
                        "[WARN] JEDEC {:02X} {:02X} {:02X} is not in the chip DB — voltage unknown, pick it by hand or register the chip with '+ Add' first!",
                        det.jedec[0], det.jedec[1], det.jedec[2]
                    )));
                }
                if has_mixed_voltage(&matches) {
                    let _ = tx.send(WorkerMsg::Log(format!(
                        "[WARN] JEDEC {:02X} {:02X} {:02X} has both 1.8V and 3.3V variants (1.8V preselected) — verify chip voltage before Write/Erase!",
                        det.jedec[0], det.jedec[1], det.jedec[2]
                    )));
                }
                let chip = pick_best_jedec_match(&matches, det.jedec, cur_sel.as_ref())
                    .cloned()
                    .unwrap_or_else(|| ChipRecord::generic_25_from_jedec(det.jedec));
                if matches.is_empty() && chip.capacity > 0 {
                    let _ = tx.send(WorkerMsg::Log(format!(
                        "[WARN] Capacity {} is only estimated from the ID — check the datasheet.",
                        chip.capacity_label()
                    )));
                }
                let _ = dev.set_chip_params(&chip);
                if matches.len() > 1 {
                    let others: Vec<String> = matches
                        .iter()
                        .filter(|c| !(c.manuf == chip.manuf && c.name == chip.name))
                        .take(5)
                        .map(|c| format!("{} {}", c.manuf, c.name))
                        .collect();
                    if !others.is_empty() {
                        let extra = matches.len().saturating_sub(1 + others.len());
                        let suffix = if extra > 0 { format!(" (+{} more)", extra) } else { String::new() };
                        let _ = tx.send(WorkerMsg::Log(format!(
                            "[INFO] Compatible models: {}{}",
                            others.join(", "),
                            suffix
                        )));
                    }
                }
                let msg = format!(
                    "Detected: {} {} [JEDEC {:02X} {:02X} {:02X}] {} ({})",
                    chip.manuf,
                    chip.name,
                    det.jedec[0],
                    det.jedec[1],
                    det.jedec[2],
                    chip.capacity_label(),
                    if matches.is_empty() { "voltage unknown" } else { chip.voltage_label() }
                );
                let _ = tx.send(WorkerMsg::Detected(chip, det.jedec));
                Ok(msg)
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_read(&mut self, ctx: egui::Context) {
        let Some(chip) = self.chip_for_operation() else {
            return;
        };
        let speed = SPEEDS[self.selected_speed].1;
        let lang = self.lang;
        let verify_x2 = self.safe_read_x2;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = open_for_chip(&chip, speed, lang, &tx)?;
                if verify_x2 {
                    let _ = tx.send(WorkerMsg::Log("[Safe Read] Pass 1/2 reading...".into()));
                    let pass1 = dev.read_chip(&chip, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(p * 0.5, format!("Read 1/2: {}", s)));
                        ctx.request_repaint();
                    })?;
                    let _ = tx.send(WorkerMsg::Log("[Safe Read] Pass 2/2 cross-checking...".into()));
                    let pass2 = dev.read_chip(&chip, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(0.5 + p * 0.5, format!("Read 2/2: {}", s)));
                        ctx.request_repaint();
                    })?;
                    if let Some(idx) = pass1.iter().zip(pass2.iter()).position(|(a, b)| a != b) {
                        return Err(format!(
                            "Safe Read x2 MISMATCH at 0x{:08X} (pass1=0x{:02X}, pass2=0x{:02X}) — check SOP8 clip or lower SPI clock!",
                            idx, pass1[idx], pass2[idx]
                        ));
                    }
                    let len = pass1.len();
                    let crc = crc32_ieee(&pass1);
                    let _ = tx.send(WorkerMsg::ReadDone(pass1));
                    Ok(format!(
                        "Safe Read x2 PASSED ({} KB, 0 mismatches, CRC32 {:08X})",
                        len / 1024,
                        crc
                    ))
                } else {
                    let data = dev.read_chip(&chip, &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(p, format!("Read: {}", s)));
                        ctx.request_repaint();
                    })?;
                    let len = data.len();
                    let crc = crc32_ieee(&data);
                    let _ = tx.send(WorkerMsg::ReadDone(data));
                    Ok(format!("Read complete ({} KB, CRC32 {:08X})", len / 1024, crc))
                }
            })();
            let _ = tx.send(WorkerMsg::Done(res));
        });
    }

    fn start_blank_check(&mut self, ctx: egui::Context) {
        let Some(chip) = self.chip_for_operation() else {
            return;
        };
        let speed = SPEEDS[self.selected_speed].1;
        let lang = self.lang;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = open_for_chip(&chip, speed, lang, &tx)?;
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

    fn request_destructive(&mut self, action: PendingAction, ctx: egui::Context) {
        let Some(chip) = self.chip_for_operation() else {
            return;
        };
        let ko = self.lang == Lang::Ko;
        let needs_buf =
            matches!(action, PendingAction::Write) || self.auto_opts.write || self.auto_opts.verify;
        let auto_erase_only = matches!(action, PendingAction::Auto) && self.auto_opts.erase && !needs_buf;
        let msg = match action {
            PendingAction::SetVoltage(_) | PendingAction::Quit => return,
            _ if auto_erase_only || matches!(action, PendingAction::Erase) => {
                if ko {
                    format!("{} {} ({}) 칩 전체를 지우시겠습니까?", chip.manuf, chip.name, chip.capacity_label())
                } else {
                    format!("Erase entire chip {} {} ({})?", chip.manuf, chip.name, chip.capacity_label())
                }
            }
            _ => {
                if needs_buf && !self.buffer_loaded {
                    if ko {
                        "파일을 열거나 칩을 읽지 않은 기본 빈 버퍼(4 KB 0xFF) 상태입니다.\n정말 그대로 진행하시겠습니까?".into()
                    } else {
                        "Buffer still holds the default 4 KB 0xFF placeholder (no file opened).\nProceed anyway?".into()
                    }
                } else if needs_buf && self.buffer.len() != chip.capacity as usize {
                    if self.buffer.len() > chip.capacity as usize {
                        self.log(format!(
                            "[ERR] Buffer ({} B) exceeds chip capacity ({} B).",
                            self.buffer.len(),
                            chip.capacity
                        ));
                        return;
                    }
                    if ko {
                        format!(
                            "버퍼 크기({} B)가 칩 용량({} B)보다 작습니다.\n앞부분만 기록/검증합니다. 계속하시겠습니까?",
                            self.buffer.len(),
                            chip.capacity
                        )
                    } else {
                        format!(
                            "Buffer size ({} B) is smaller than chip capacity ({} B).\nOnly the leading region will be written/verified. Continue?",
                            self.buffer.len(),
                            chip.capacity
                        )
                    }
                } else {
                    // Exact capacity match on a loaded file -> execute immediately without extra click
                    match action {
                        PendingAction::Write => self.start_write(ctx),
                        PendingAction::Auto => self.start_auto(ctx),
                        PendingAction::Erase => self.start_erase(ctx),
                        PendingAction::SetVoltage(_) | PendingAction::Quit => {}
                    }
                    return;
                }
            }
        };
        self.pending_confirm = Some((action, msg));
    }

    fn start_erase(&mut self, ctx: egui::Context) {
        let Some(chip) = self.chip_for_operation() else {
            return;
        };
        let speed = SPEEDS[self.selected_speed].1;
        let lang = self.lang;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = open_for_chip(&chip, speed, lang, &tx)?;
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
        let Some(chip) = self.chip_for_operation() else {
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
        let lang = self.lang;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = open_for_chip(&chip, speed, lang, &tx)?;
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
        let Some(chip) = self.chip_for_operation() else {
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
        let lang = self.lang;
        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = open_for_chip(&chip, speed, lang, &tx)?;
                let actual = dev.read_range(&chip, expected.len(), &cancel, |p, s| {
                    let _ = tx.send(WorkerMsg::Progress(p, format!("Verify: {}", s)));
                    ctx.request_repaint();
                })?;
                if expected.len() > actual.len() {
                    return Err(format!(
                        "Verify FAILED: buffer ({} B) > read ({} B)",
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
        let Some(chip) = self.chip_for_operation() else {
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
        let lang = self.lang;

        self.spawn_task(ctx.clone(), move |tx, cancel| {
            let res = (|| -> Result<String, String> {
                let dev = open_for_chip(&chip, speed, lang, &tx)?;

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
                    let actual = dev.read_range(&chip, expected.len(), &cancel, |p, s| {
                        let _ = tx.send(WorkerMsg::Progress(base + p * step_weight, format!("Verify: {}", s)));
                        ctx.request_repaint();
                    })?;
                    if expected.len() > actual.len() {
                        return Err(format!(
                            "Verify FAILED: buffer ({} B) > read ({} B)",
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
                        self.voltage_key.clear(); // may be another physical chip: drop the manual voltage
                        if let Some(idx) = self.db.chips.iter().position(|c| {
                            c.manuf == chip.manuf
                                && c.name == chip.name
                                && c.capacity == chip.capacity
                                && c.jedec == chip.jedec
                        }) {
                            self.selected_chip_idx = Some(idx);
                            self.generic_chip = None;
                            self.selected_vendor = chip.manuf.clone();
                        } else {
                            self.selected_chip_idx = None;
                            self.generic_chip = Some(chip);
                            self.selected_vendor.clear();
                        }
                        self.search_query.clear();

                        let candidates = rank_jedec_match_indices(&self.db.chips, jedec);
                        self.detect_picker = (candidates.len() > 1).then(|| DetectPickerState {
                            jedec,
                            picked: self
                                .selected_chip_idx
                                .filter(|idx| candidates.contains(idx))
                                .unwrap_or(candidates[0]),
                            candidates,
                        });
                    }
                    WorkerMsg::ReadDone(data) => {
                        let mut sum: u32 = 0;
                        for &b in &data {
                            sum = sum.wrapping_add(b as u32);
                        }
                        self.checksum = sum;
                        self.crc32 = crc32_ieee(&data);
                        self.buffer = data;
                        self.buffer_loaded = true;
                        self.last_find_offset = None;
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
                                if e.contains("not found")
                                    || e.contains("WritePipe")
                                    || e.contains("ReadPipe")
                                {
                                    self.dev_info = None;
                                }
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
        if let Some(urx) = &self.update_rx {
            if let Ok(res) = urx.try_recv() {
                self.update_rx = None;
                self.update_state = match res {
                    Ok(tag) => {
                        if is_newer_version(env!("CARGO_PKG_VERSION"), &tag) {
                            UpdateState::Available(tag)
                        } else {
                            UpdateState::UpToDate
                        }
                    }
                    Err(e) => UpdateState::Error(e),
                };
            }
        }
    }

    fn poll_usb_presence(&mut self) {
        let mut latest: Option<bool> = None;
        while let Ok(present) = self.usb_rx.try_recv() {
            latest = Some(present);
        }
        match next_usb_action(
            latest,
            self.dev_info.is_some(),
            self.busy,
            &mut self.pending_reconnect,
            Xtw5Device::is_present,
        ) {
            UsbAction::None => {}
            UsbAction::Disconnect => {
                self.dev_info = None;
                self.log("[WARN] XTW-5 USB device disconnected");
            }
            UsbAction::Connect => {
                self.try_connect();
            }
        }
    }
}

impl eframe::App for OpenXtw5App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let th = if self.applied_dark { Theme::dark() } else { Theme::light() };
        [
            th.bg.r() as f32 / 255.0,
            th.bg.g() as f32 / 255.0,
            th.bg.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let is_dark = self.theme_mode.is_dark(ctx);
        if is_dark != self.applied_dark {
            self.applied_dark = is_dark;
            apply_visuals(ctx, is_dark);
        }
        self.poll_worker();
        self.sync_voltage_override();
        self.poll_usb_presence();
        self.refresh_filter_if_needed();

        // Closing the window mid-operation would kill the worker and leave the chip half written
        if self.close_when_idle {
            if !self.busy {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if self.busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_confirm = Some((
                PendingAction::Quit,
                match self.lang {
                    Lang::Ko => "작업이 진행 중입니다.\n지우기나 쓰기 도중에 종료하면 칩 내용이 불완전하게 남습니다.\n작업을 중지하고 종료하시겠습니까?",
                    Lang::En => "An operation is still running.\nQuitting during an erase or write leaves the chip incomplete.\nStop the operation and quit?",
                }
                .to_string(),
            ));
        }

        // Lock everything behind an open dialog: its chip, options and buffer must not change
        let dialog_open = self.pending_confirm.is_some()
            || self.confirm_delete
            || self.chip_editor.is_some()
            || self.detect_picker.is_some();

        // Drag-and-drop ROM/BIOS file loading (.bin / .rom / .cap)
        if !self.busy && !dialog_open {
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect()
            });
            if let Some(first) = dropped.first() {
                self.load_rom_file(first);
            }
        }

        let t = self.lang.t();
        let th = if self.applied_dark { Theme::dark() } else { Theme::light() };

        // 1. Top Icon Toolbar + Options Strip
        egui::TopBottomPanel::top("toolbar")
            .frame(
                Frame::none()
                    .fill(th.bg)
                    .stroke(Stroke::new(1.0_f32, th.border))
                    .inner_margin(Margin::symmetric(12.0, 8.0)),
            )
            .show(ctx, |ui| {
                if dialog_open {
                    ui.disable();
                }
                // Row 1: Graphical Icon Buttons + Theme/Lang toggles
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    if icon_button(ui, IconKind::Open, t.open, !self.busy, th.dark, None).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("ROM/Binary", &["bin", "rom", "cap"])
                            .pick_file()
                        {
                            self.load_rom_file(&path);
                        }
                    }
                    if icon_button(ui, IconKind::Save, t.save, !self.busy, th.dark, None).clicked() {
                        let default_name = self
                            .current_chip()
                            .map(|c| c.default_dump_filename())
                            .unwrap_or_else(|| "dump.bin".to_string());
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(&default_name)
                            .add_filter("Binary", &["bin"])
                            .save_file()
                        {
                            match std::fs::write(&path, &self.buffer) {
                                Ok(()) => self.log(format!(
                                    "[OK] Saved: {} ({} bytes)",
                                    path.file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_else(|| path.display().to_string()),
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
                        self.request_destructive(PendingAction::Erase, ctx.clone());
                    }
                    if icon_button(ui, IconKind::Write, t.write, !self.busy, th.dark, None).clicked() {
                        self.request_destructive(PendingAction::Write, ctx.clone());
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
                        self.request_destructive(PendingAction::Auto, ctx.clone());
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

                    // Right side: Theme mode toggle + Language toggle + Info button
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.selectable_label(self.lang == Lang::En, "English").clicked() {
                            self.lang = Lang::En;
                            save_config(self.theme_mode, self.lang);
                        }
                        ui.label(RichText::new("|").color(th.muted));
                        if ui.selectable_label(self.lang == Lang::Ko, "한국어").clicked() {
                            self.lang = Lang::Ko;
                            save_config(self.theme_mode, self.lang);
                        }
                        ui.separator();
                        let mode_lbl = match self.theme_mode {
                            ThemeMode::System => t.system_mode,
                            ThemeMode::Light => t.light_mode,
                            ThemeMode::Dark => t.dark_mode,
                        };
                        if ui.button(mode_lbl).clicked() {
                            self.theme_mode = self.theme_mode.next();
                            save_config(self.theme_mode, self.lang);
                            let is_dark = self.theme_mode.is_dark(ctx);
                            if is_dark != self.applied_dark {
                                self.applied_dark = is_dark;
                                apply_visuals(ctx, is_dark);
                            }
                        }
                        if ui.button(t.info_btn).clicked() {
                            self.show_info = true;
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
                                ui.separator();
                                ui.checkbox(&mut self.safe_read_x2, t.safe_read_x2);
                            });
                        });
                    });
            });

        // 2. Bottom Status Bar + Console Log (CheckSum right-aligned FIRST -> never clips!)
        egui::TopBottomPanel::bottom("bottom_panel")
            .exact_height(145.0)
            .resizable(false)
            .show_separator_line(false)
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
                                .font(FontId::monospace(12.5))
                                .strong()
                                .color(th.checksum_col),
                        );
                        ui.separator();
                        let crc_resp = ui.add(
                            egui::Label::new(
                                RichText::new(format!("CRC32: {:08X}", self.crc32))
                                    .font(FontId::monospace(12.5))
                                    .color(th.checksum_col),
                            )
                            .sense(egui::Sense::click()),
                        );
                        if crc_resp.clicked() {
                            ctx.copy_text(format!("{:08X}", self.crc32));
                            self.log(format!("[OK] Copied CRC32 {:08X} to clipboard", self.crc32));
                        }
                        crc_resp.on_hover_text("Click to copy CRC32");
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
                                    } else if line.starts_with("[WARN]") {
                                        Color32::from_rgb(220, 150, 20)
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
            .exact_width(316.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::none().fill(th.bg).inner_margin(Margin::same(10.0)))
            .show(ctx, |ui| {
                ui.set_max_width(292.0);
                if dialog_open {
                    ui.disable();
                }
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
                    let prev_speed = self.selected_speed;
                    ui.add_enabled_ui(!self.busy, |ui| {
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
                    if self.selected_speed != prev_speed {
                        self.apply_spi_speed_now();
                    }
                });

                ui.add_space(8.0);

                let details_h = 188.0;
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
                            let has_db_sel = self.selected_chip_idx.is_some();
                            if ui.add_enabled(has_db_sel, egui::Button::new(t.edit_chip).small()).clicked() {
                                self.open_edit_chip_modal();
                            }
                            if ui.add_enabled(has_db_sel, egui::Button::new(t.delete_chip).small()).clicked() {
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
                        .width((ui.available_width() - 8.0).max(120.0))
                        .selected_text(cur_vendor_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.selected_vendor, String::new(), t.all_vendors);
                            for v in &self.vendors {
                                ui.selectable_value(&mut self.selected_vendor, v.clone(), v);
                            }
                        });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 42.0).max(100.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.search_query)
                                .hint_text(t.search_hint)
                                .desired_width(w),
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
                            ui.set_max_width(258.0);
                            egui::ScrollArea::vertical()
                                .max_height(scroll_h)
                                .auto_shrink([false, false])
                                .show_rows(ui, row_h, total_items, |ui, range| {
                                    for idx in range {
                                        let db_idx = self.filtered_indices[idx];
                                        let chip = &self.db.chips[db_idx];
                                        let is_sel = self.selected_chip_idx == Some(db_idx);

                                        let label = if self.selected_vendor.is_empty() {
                                            format!("{}  {}", chip.manuf, chip.name)
                                        } else {
                                            chip.name.clone()
                                        };
                                        ui.horizontal(|ui| {
                                            if ui.selectable_label(is_sel, label).clicked() {
                                                self.selected_chip_idx = Some(db_idx);
                                                self.generic_chip = None;
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(4.0);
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
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(t.chip_details).strong().size(13.5));
                    ui.add_space(4.0);
                    if let Some(c) = self.current_chip().cloned() {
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
                                ui.label(format!("{}  ({} {} B)", c.capacity_label(), t.page_size, c.page_size));
                                ui.end_row();
                                ui.label(RichText::new(t.voltage).color(th.muted));
                                let in_db = self.selected_chip_idx.is_some();
                                let text = match self.voltage_override {
                                    Some(mv) => RichText::new(format!("{} ({})", voltage_text(mv), t.manual))
                                        .strong()
                                        .color(if mv > c.voltage_mv { th.err_col } else { Color32::from_rgb(230, 145, 20) }),
                                    None if in_db => RichText::new(format!("{} (DB)", c.voltage_label())),
                                    None => RichText::new(t.pick_voltage).strong().color(th.err_col),
                                };
                                let mut picked = None;
                                ui.add_enabled_ui(!self.busy, |ui| {
                                    egui::ComboBox::from_id_salt("chip_voltage")
                                        .width(130.0)
                                        .selected_text(text)
                                        .show_ui(ui, |ui| {
                                            for (_, mv) in VOLTAGES {
                                                // Reuse the exact DB value (e.g. 1.3V parts run on the 1.8V rail)
                                                let is_db = in_db && voltage_text(*mv) == c.voltage_label();
                                                let mv = if is_db { c.voltage_mv } else { *mv };
                                                let selected = self.voltage_override.map_or(is_db, |o| o == mv);
                                                let label = if is_db {
                                                    format!("{} (DB)", c.voltage_label())
                                                } else {
                                                    voltage_text(mv).to_string()
                                                };
                                                if ui.selectable_label(selected, label).clicked() {
                                                    picked = Some(mv);
                                                }
                                            }
                                        });
                                });
                                if let Some(mv) = picked {
                                    self.request_voltage(mv);
                                }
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
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t.goto_addr).size(12.5));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.goto_input)
                                .hint_text("00000000")
                                .font(FontId::monospace(12.5))
                                .desired_width(78.0),
                        );
                        if ui.small_button(t.go).clicked()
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

                        ui.separator();

                        ui.label(RichText::new(t.find).size(12.5));
                        let hint = if self.find_ascii { "BIOS" } else { "5A A5 F0 0F" };
                        let f_resp = ui.add(
                            egui::TextEdit::singleline(&mut self.find_input)
                                .hint_text(hint)
                                .font(FontId::monospace(12.5))
                                .desired_width(116.0),
                        );
                        if f_resp.changed() {
                            self.last_find_offset = None;
                        }
                        if ui.selectable_label(!self.find_ascii, "HEX").clicked() {
                            self.find_ascii = false;
                            self.last_find_offset = None;
                        }
                        if ui.selectable_label(self.find_ascii, "ASCII").clicked() {
                            self.find_ascii = true;
                            self.last_find_offset = None;
                        }
                        if ui.small_button(t.find_next).clicked()
                            || (f_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            self.do_find();
                        }

                        ui.separator();

                        if ui.add_enabled(!self.busy, egui::Button::new(t.compare_file).small()).clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("ROM/Binary", &["bin", "rom", "cap"])
                                .pick_file()
                            {
                                self.compare_with_file(&path);
                            }
                        }
                    });

                    ui.add_space(6.0);

                    let hex_font = FontId::monospace(13.5);
                    egui::ScrollArea::horizontal()
                        .id_salt("hex_hscroll")
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let hex_w = (ui.available_width() - 18.0).max(640.0);
                            Frame::none()
                                .fill(th.header_bg)
                                .stroke(Stroke::new(1.0_f32, th.border))
                                .inner_margin(Margin::symmetric(8.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(hex_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Offset (h)  00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F   Decoded text",
                                            )
                                            .font(hex_font.clone())
                                            .color(th.offset_col),
                                        )
                                        .extend(),
                                    );
                                });

                            Frame::none()
                                .fill(th.card_bg)
                                .stroke(Stroke::new(1.0_f32, th.border))
                                .inner_margin(Margin::symmetric(8.0, 4.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(hex_w);
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    let total_rows = (self.buffer.len() + 15) / 16;
                                    let row_height = 18.0;
                                    let mut scroll =
                                        egui::ScrollArea::vertical().auto_shrink([false, false]);
                                    if let Some(target_row) = self.scroll_to_row.take() {
                                        let clamped = target_row.min(total_rows.saturating_sub(1));
                                        scroll = scroll
                                            .vertical_scroll_offset(clamped as f32 * row_height);
                                    }

                                    let fmt_off =
                                        TextFormat::simple(hex_font.clone(), th.offset_col);
                                    let fmt_ff = TextFormat::simple(hex_font.clone(), th.byte_ff);
                                    let fmt_00 = TextFormat::simple(hex_font.clone(), th.byte_00);
                                    let fmt_data =
                                        TextFormat::simple(hex_font.clone(), th.byte_data);
                                    let fmt_ascii =
                                        TextFormat::simple(hex_font.clone(), th.ascii_col);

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

                                            let flush_run =
                                                |job: &mut LayoutJob, text: &mut String, kind: u8| {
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
                                                        flush_run(
                                                            &mut job,
                                                            &mut run_text,
                                                            run_kind,
                                                        );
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

                                            let row_bg = if row % 2 == 1 {
                                                th.zebra_bg
                                            } else {
                                                th.card_bg
                                            };
                                            Frame::none().fill(row_bg).show(ui, |ui| {
                                                ui.allocate_ui_with_layout(
                                                    Vec2::new(hex_w, row_height),
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |ui| {
                                                        ui.add(egui::Label::new(job).extend());
                                                    },
                                                );
                                            });
                                        }
                                    });
                                });
                        });
                });
            });

        // 5. Integrated Chip DB Add/Edit Modal
        let mut save_clicked = false;
        let mut cancel_clicked = false;
        let detected_jedec = self.last_detected_jedec;
        if let Some(ed) = self.chip_editor.as_mut() {
            let title = if ed.editing_idx.is_some() {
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
                                .unwrap_or(voltage_text(ed.voltage_mv));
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
                .current_chip()
                .map(|c| format!("{} {} ({})", c.manuf, c.name, c.capacity_label()))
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

        // 7. Destructive / Mismatch Safety Confirmation Modal
        if let Some((action, msg)) = self.pending_confirm.clone() {
            let mut do_proceed = false;
            let mut do_cancel = false;
            egui::Window::new(t.confirm_title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(320.0);
                    ui.label(msg);
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(RichText::new(t.proceed).color(th.err_col).strong())
                                .clicked()
                            {
                                do_proceed = true;
                            }
                            if ui.button(t.cancel).clicked() {
                                do_cancel = true;
                            }
                        });
                    });
                });
            if do_proceed {
                self.pending_confirm = None;
                match action {
                    PendingAction::Erase => self.start_erase(ctx.clone()),
                    PendingAction::Write => self.start_write(ctx.clone()),
                    PendingAction::Auto => self.start_auto(ctx.clone()),
                    PendingAction::SetVoltage(mv) => self.set_voltage(mv),
                    PendingAction::Quit => {
                        self.cancel_flag.store(true, Ordering::Relaxed);
                        self.close_when_idle = true;
                        ctx.request_repaint();
                    }
                }
            } else if do_cancel {
                self.pending_confirm = None;
            }
        }

        // 8. AsProgrammer-Style Compatible IC Picker Modal (when Detect matches >= 2 models)
        let mut confirmed_pick: Option<usize> = None;
        let mut cancel_pick = false;
        if let Some(picker) = self.detect_picker.as_mut() {
            let j = picker.jedec;
            let title = format!(
                "{} — JEDEC {:02X} {:02X} {:02X} ({})",
                t.select_ic_title,
                j[0],
                j[1],
                j[2],
                picker.candidates.len()
            );
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(450.0);
                    ui.label(RichText::new(t.select_ic_hint).size(12.0).color(th.muted));
                    ui.add_space(6.0);
                    Frame::none()
                        .fill(th.sub_bg)
                        .stroke(Stroke::new(1.0_f32, th.border))
                        .rounding(Rounding::same(4.0))
                        .inner_margin(Margin::same(6.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(260.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for &db_idx in &picker.candidates {
                                        let Some(c) = self.db.chips.get(db_idx) else {
                                            continue;
                                        };
                                        let is_sel = picker.picked == db_idx;
                                        let row_resp = ui.horizontal(|ui| {
                                            let label = format!("{:<12}  {}", c.manuf, c.name);
                                            let resp = ui.selectable_label(
                                                is_sel,
                                                RichText::new(label).font(FontId::monospace(13.0)),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(4.0);
                                                    let v_col = if c.voltage_code() == 1 {
                                                        Color32::from_rgb(230, 145, 20)
                                                    } else {
                                                        th.muted
                                                    };
                                                    ui.label(
                                                        RichText::new(c.voltage_label())
                                                            .size(12.0)
                                                            .strong()
                                                            .color(v_col),
                                                    );
                                                    ui.add_space(10.0);
                                                    ui.label(
                                                        RichText::new(c.capacity_label())
                                                            .size(12.0)
                                                            .color(th.muted),
                                                    );
                                                },
                                            );
                                            resp
                                        });
                                        if row_resp.inner.clicked() {
                                            picker.picked = db_idx;
                                        }
                                        if row_resp.inner.double_clicked() {
                                            picker.picked = db_idx;
                                            confirmed_pick = Some(db_idx);
                                        }
                                    }
                                });
                        });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t.cancel).clicked() {
                                cancel_pick = true;
                            }
                            if ui.button(RichText::new(t.select_btn).strong()).clicked() {
                                confirmed_pick = Some(picker.picked);
                            }
                        });
                    });
                });
        }
        if let Some(db_idx) = confirmed_pick {
            self.detect_picker = None;
            if let Some(c) = self.db.chips.get(db_idx).cloned() {
                self.selected_chip_idx = Some(db_idx);
                self.generic_chip = None;
                self.selected_vendor = c.manuf.clone();
                self.search_query.clear();
                let _ = Xtw5Device::open().and_then(|d| d.set_chip_params(&c));
                self.log(format!(
                    "[OK] Selected IC: {} {} ({}, {})",
                    c.manuf,
                    c.name,
                    c.capacity_label(),
                    c.voltage_label()
                ));
            }
        } else if cancel_pick {
            self.detect_picker = None;
        }

        // 9. Info Modal
        if self.show_info {
            let tex = self.logo_tex.get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [128, 128],
                    include_bytes!("../assets/icon_128x128.rgba"),
                );
                ctx.load_texture("openxtw5_info_logo", img, egui::TextureOptions::LINEAR)
            });
            let tex_id = tex.id();
            let mut close_info = false;
            egui::Window::new(t.info_title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(340.0);
                    ui.vertical_centered(|ui| {
                        ui.add_space(6.0);
                        ui.image((tex_id, Vec2::splat(128.0)));
                        ui.add_space(8.0);
                        ui.label(RichText::new("OpenXTW5").strong().size(20.0));
                        ui.label(RichText::new(t.info_subtitle).size(12.5).color(th.muted));
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    egui::Grid::new("info_meta")
                        .num_columns(2)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new(t.info_version).color(th.muted));
                            ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).strong());
                            ui.end_row();

                            ui.label(RichText::new(t.info_author).color(th.muted));
                            ui.label("Scan409");
                            ui.end_row();

                            ui.label(RichText::new(t.info_license).color(th.muted));
                            ui.label("MIT License");
                            ui.end_row();

                            ui.label(RichText::new(t.info_github).color(th.muted));
                            ui.hyperlink_to(
                                "https://github.com/Scan409/OpenXTW5",
                                "https://github.com/Scan409/OpenXTW5",
                            );
                            ui.end_row();
                        });
                    ui.add_space(8.0);
                    match &self.update_state {
                        UpdateState::Idle => {}
                        UpdateState::Checking => {
                            ui.label(RichText::new(t.checking_update).size(12.0).color(th.muted));
                        }
                        UpdateState::UpToDate => {
                            ui.label(RichText::new(t.up_to_date).size(12.5).color(th.ok_col));
                        }
                        UpdateState::Available(tag) => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{}: {}", t.update_available, tag))
                                        .strong()
                                        .color(th.ok_col),
                                );
                                ui.hyperlink_to(
                                    t.download_update,
                                    "https://github.com/Scan409/OpenXTW5/releases/latest",
                                );
                            });
                        }
                        UpdateState::Error(err) => {
                            ui.label(RichText::new(err).size(12.0).color(th.err_col));
                        }
                    }
                    ui.add_space(10.0);
                    let is_checking = matches!(self.update_state, UpdateState::Checking);
                    let mut start_check = false;
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!is_checking, egui::Button::new(t.check_update)).clicked() {
                            start_check = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t.close).clicked() {
                                close_info = true;
                            }
                        });
                    });
                    if start_check {
                        self.update_state = UpdateState::Checking;
                        let (tx, rx) = mpsc::channel();
                        self.update_rx = Some(rx);
                        let ctx_clone = ctx.clone();
                        thread::spawn(move || {
                            let _ = tx.send(fetch_latest_github_tag());
                            ctx_clone.request_repaint();
                        });
                    }
                });
            if close_info {
                self.show_info = false;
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
    visuals.window_fill = visuals.panel_fill;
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
        // Last-resort fallback so Korean log messages do not render as boxes
        fonts.families.entry(FontFamily::Monospace).or_default().push("malgun".into());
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
        s.spacing.scroll = egui::style::ScrollStyle::solid();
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
            .with_title("OpenXTW5 - High-Speed ROM Programmer"),
        ..Default::default()
    };
    eframe::run_native(
        "OpenXTW5",
        options,
        Box::new(|cc| Ok(Box::new(OpenXtw5App::new(cc)))),
    )
}

fn fetch_latest_github_tag() -> Result<String, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    };

    struct HandleGuard(*mut std::ffi::c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    let ua = to_wide("OpenXTW5-UpdateCheck/1.0");
    let host = to_wide("api.github.com");
    let verb = to_wide("GET");
    let path = to_wide("/repos/Scan409/OpenXTW5/releases/latest");
    let hdr = to_wide("Accept: application/vnd.github+json\r\n");

    unsafe {
        let session = HandleGuard(WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000);

        let conn = HandleGuard(WinHttpConnect(session.0, host.as_ptr(), 443, 0));
        if conn.0.is_null() {
            return Err("Failed to connect to GitHub API".into());
        }

        let req = HandleGuard(WinHttpOpenRequest(
            conn.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null_mut(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }

        if WinHttpSendRequest(req.0, hdr.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 {
            return Err("GitHub request failed (check network)".into());
        }
        if WinHttpReceiveResponse(req.0, null_mut()) == 0 {
            return Err("GitHub response failed".into());
        }

        let mut body = Vec::with_capacity(8192);
        let mut buf = [0u8; 4096];
        while body.len() < 65536 {
            let mut read: u32 = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read) == 0 {
                return Err("WinHttpReadData failed".into());
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
        }

        let text = String::from_utf8_lossy(&body);
        extract_json_string(&text, "tag_name")
            .ok_or_else(|| "Latest release tag not found in GitHub response".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_roundtrip() {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            for lang in [Lang::Ko, Lang::En] {
                let s = format_config(mode, lang);
                let (parsed_mode, parsed_lang) = parse_config(&s);
                assert_eq!(parsed_mode, mode);
                assert!(parsed_lang == lang);
            }
        }
    }

    #[test]
    fn test_chip_id_mismatch_stops() {
        let chip = |id| ChipRecord::new_spi25("MXIC", "TEST", 1 << 24, 256, 3300, id).unwrap();
        for lang in [Lang::Ko, Lang::En] {
            assert!(check_chip_id(&chip(Some([0xC2, 0x20, 0x18])), [0xC2, 0x20, 0x18], lang).is_ok());
            assert!(check_chip_id(&chip(Some([0xC2, 0x20, 0x18])), [0x20, 0x41, 0x19], lang).is_err());
            assert!(check_chip_id(&chip(None), [0x20, 0x41, 0x19], lang).is_ok());
        }
    }

    #[test]
    fn test_usb_presence_transitions() {
        let mut pending = false;
        assert_eq!(next_usb_action(Some(false), true, false, &mut pending, || false), UsbAction::Disconnect);
        assert_eq!(next_usb_action(Some(false), false, false, &mut pending, || false), UsbAction::None);
        assert_eq!(next_usb_action(Some(true), false, false, &mut pending, || true), UsbAction::Connect);
        assert_eq!(next_usb_action(Some(true), true, false, &mut pending, || true), UsbAction::None);

        // Arrival while busy defers reconnect until idle and still present.
        assert_eq!(next_usb_action(Some(true), false, true, &mut pending, || true), UsbAction::None);
        assert!(pending);
        assert_eq!(next_usb_action(None, false, false, &mut pending, || true), UsbAction::Connect);
        assert!(!pending);

        // Disconnect while busy clears pending reconnect and disconnects immediately.
        pending = true;
        assert_eq!(next_usb_action(Some(false), true, true, &mut pending, || false), UsbAction::Disconnect);
        assert!(!pending);
    }
}
