//! XTW-5 Chip Database (`data/mdb.yg`) 3DES-ECB decryptor and natural-sorted record parser.

use cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit};
use des::TdesEde3;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const TDES_KEY: [u8; 24] = [
    0x20, 0x78, 0x15, 0x49, 0x57, 0x28, 0x72, 0xEE,
    0xC3, 0x4A, 0x25, 0x38, 0xD6, 0x50, 0x23, 0x6F,
    0xBB, 0x51, 0x0F, 0x6A, 0x52, 0x4C, 0x69, 0xA7,
];
const HEADER_SIZE: usize = 128;
const RECORD_SIZE: usize = 96;

#[derive(Clone, Debug)]
pub struct ChipRecord {
    pub manuf: String,
    pub name: String,
    pub capacity: u32,
    pub page_size: u16,
    pub voltage_mv: u16,
    pub chip_type: u8, // 1=25 FLASH, 2=24 EEPROM, 4=AT45, 8=93/NAND
    pub p1: u8,        // flags[5]
    pub p2: u8,        // flags[6]
    pub jedec: Option<[u8; 3]>,
}

impl ChipRecord {
    /// Hardware voltage code for Opcode 0x39 (verified from XTW-5.exe 0x416B2F):
    /// 0 = 3.3V, 1 = 1.8V, 2 = 5.0V
    pub fn voltage_code(&self) -> u8 {
        match self.voltage_mv {
            1800 => 1,
            5000 => 2,
            _ => 0,
        }
    }

    pub fn voltage_label(&self) -> &'static str {
        match self.voltage_code() {
            1 => "1.8V",
            2 => "5.0V",
            _ => "3.3V",
        }
    }

    pub fn jedec_hex(&self) -> String {
        match self.jedec {
            Some([m, t, c]) => format!("{:02X} {:02X} {:02X}", m, t, c),
            None => "-".to_string(),
        }
    }

    pub fn capacity_label(&self) -> String {
        if self.capacity >= 1024 * 1024 {
            format!("{} MB", self.capacity / (1024 * 1024))
        } else if self.capacity >= 1024 {
            format!("{} KB", self.capacity / 1024)
        } else {
            format!("{} B", self.capacity)
        }
    }

    pub fn generic_25_from_jedec(jedec: [u8; 3]) -> Self {
        let cap = if (10..=28).contains(&jedec[2]) {
            1u32 << jedec[2]
        } else {
            16 * 1024 * 1024
        };
        Self {
            manuf: "UNKNOWN".into(),
            name: format!("SPI25_{:02X}{:02X}{:02X}", jedec[0], jedec[1], jedec[2]),
            capacity: cap,
            page_size: 256,
            voltage_mv: 3300,
            chip_type: 1,
            p1: 0,
            p2: 0,
            jedec: Some(jedec),
        }
    }
}

pub struct ChipDb {
    pub chips: Vec<ChipRecord>,
}

impl ChipDb {
    pub fn find_default_path() -> Option<PathBuf> {
        let mut dirs = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(p) = exe.parent() {
                dirs.push(p.to_path_buf());
                if let Some(gp) = p.parent() {
                    dirs.push(gp.to_path_buf());
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd.clone());
            if let Some(p) = cwd.parent() {
                dirs.push(p.to_path_buf());
            }
        }
        for d in dirs {
            let cand = d.join("data").join("mdb.yg");
            if cand.exists() {
                return Some(cand);
            }
        }
        None
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|e| format!("Failed to read {:?}: {}", path, e))?;
        if raw.len() <= HEADER_SIZE {
            return Err("mdb.yg too small".into());
        }
        let cipher = TdesEde3::new_from_slice(&TDES_KEY).map_err(|e| e.to_string())?;
        let mut dec = raw[HEADER_SIZE..].to_vec();
        let blocks = dec.len() / 8;
        for i in 0..blocks {
            let block = GenericArray::from_mut_slice(&mut dec[i * 8..(i + 1) * 8]);
            cipher.decrypt_block(block);
        }

        let mut chips = Vec::with_capacity(dec.len() / RECORD_SIZE);
        for chunk in dec.chunks_exact(RECORD_SIZE) {
            let name = parse_ascii(&chunk[64..80]);
            let manuf = parse_ascii(&chunk[80..96]).to_uppercase();
            if name.is_empty()
                || manuf.is_empty()
                || !name.bytes().all(|b| (0x20..=0x7E).contains(&b))
                || !manuf.bytes().all(|b| (0x20..=0x7E).contains(&b))
            {
                continue;
            }
            let capacity = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let voltage_mv = u16::from_le_bytes([chunk[20], chunk[21]]);
            let mut page_size = u16::from_le_bytes([chunk[22], chunk[23]]);
            if page_size == 0 {
                page_size = 256;
            }
            let chip_type = chunk[24];
            let p1 = chunk[25];
            let p2 = chunk[26];
            // mdb.yg stores JEDEC as [cap, type, manuf, 0]
            let jedec = if chunk[18] != 0 || chunk[17] != 0 || chunk[16] != 0 {
                Some([chunk[18], chunk[17], chunk[16]])
            } else {
                None
            };
            chips.push(ChipRecord {
                manuf,
                name,
                capacity,
                page_size,
                voltage_mv,
                chip_type,
                p1,
                p2,
                jedec,
            });
        }

        // Natural sort: chip_type -> vendor (A-Z) -> natural(model name) -> capacity
        chips.sort_by(|a, b| {
            a.chip_type
                .cmp(&b.chip_type)
                .then_with(|| a.manuf.cmp(&b.manuf))
                .then_with(|| natural_cmp(&a.name, &b.name))
                .then_with(|| a.capacity.cmp(&b.capacity))
        });

        Ok(Self { chips })
    }
}

/// Natural string comparison so W25Q16 < W25Q32 < W25Q64 < W25Q128 < W25Q256.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let (mut i, mut j) = (0usize, 0usize);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let i0 = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let j0 = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let na: u64 = a[i0..i].parse().unwrap_or(0);
            let nb: u64 = b[j0..j].parse().unwrap_or(0);
            match na.cmp(&nb) {
                Ordering::Equal => match (i - i0).cmp(&(j - j0)) {
                    Ordering::Equal => {}
                    ord => return ord,
                },
                ord => return ord,
            }
        } else {
            match ab[i].to_ascii_uppercase().cmp(&bb[j].to_ascii_uppercase()) {
                Ordering::Equal => {
                    i += 1;
                    j += 1;
                }
                ord => return ord,
            }
        }
    }
    ab.len().cmp(&bb.len())
}

fn parse_ascii(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}
