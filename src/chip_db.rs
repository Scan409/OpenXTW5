//! XTW-5 Chip Database (`data/mdb.yg`) 3DES-ECB reader/writer and natural-sorted record manager.

use cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use des::TdesEde3;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const TDES_KEY: [u8; 24] = [
    0x20, 0x78, 0x15, 0x49, 0x57, 0x28, 0x72, 0xEE,
    0xC3, 0x4A, 0x25, 0x38, 0xD6, 0x50, 0x23, 0x6F,
    0xBB, 0x51, 0x0F, 0x6A, 0x52, 0x4C, 0x69, 0xA7,
];
/// Copy of the release `data/mdb.yg` (empty in source-only builds, see build.rs).
static EMBEDDED_DB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mdb.yg"));
const HEADER_MAGIC: u32 = 0x55AA_AA55;
const HEADER_SIZE: usize = 96; // 0x60 (verified from XTW-5.exe 0x43EE02)
const RECORD_SIZE: usize = 96; // 0x60 (verified from XTW-5.exe 0x43F276)
const FOOTER_SIZE: usize = 128; // 0x80 trailing block preserved for XTW-5.exe compatibility

#[derive(Clone, Debug)]
pub struct ChipRecord {
    pub manuf: String,
    pub name: String,
    pub capacity: u32,
    pub page_size: u16,
    pub voltage_mv: u16,
    pub chip_type: u8, // 1=25 FLASH, 2=24 EEPROM, 4=AT45, 8=93/NAND
    pub p1: u8,        // flags[5]: 0x04 = 4-byte addressing (>= 32MB)
    pub p2: u8,        // flags[6]
    pub jedec: Option<[u8; 3]>,
    /// Original 96-byte raw record preserved for round-trip compatibility with XTW-5.exe.
    raw: [u8; RECORD_SIZE],
}

impl ChipRecord {
    /// Construct a new 25-series SPI Flash chip record with validated parameters.
    pub fn new_spi25(
        manuf: &str,
        name: &str,
        capacity: u32,
        page_size: u16,
        voltage_mv: u16,
        jedec: Option<[u8; 3]>,
    ) -> Result<Self, String> {
        let manuf = manuf.trim().to_uppercase();
        let name = name.trim().to_string();
        if manuf.is_empty() || name.is_empty() {
            return Err("Vendor and Model name are required".into());
        }
        if manuf.len() > 15 || name.len() > 15 {
            return Err("Vendor and Model name must be 15 ASCII characters or fewer".into());
        }
        if !manuf.bytes().all(|b| (0x20..=0x7E).contains(&b))
            || !name.bytes().all(|b| (0x20..=0x7E).contains(&b))
        {
            return Err("Vendor and Model name must contain printable ASCII characters only".into());
        }
        if capacity < 512 || capacity > 512 * 1024 * 1024 {
            return Err("Capacity out of valid range (512 B .. 512 MB)".into());
        }
        if page_size < 16 || page_size > 4096 {
            return Err("Page size out of valid range (16 .. 4096 B)".into());
        }

        let p1 = if capacity >= 32 * 1024 * 1024 { 0x04 } else { 0x00 };
        let mut raw = [0u8; RECORD_SIZE];
        raw[36..40].copy_from_slice(&4096u32.to_le_bytes()); // standard 4KB erase sector
        raw[59] = 0xFF;
        raw[60..64].copy_from_slice(&100_000u32.to_le_bytes()); // standard SPI Flash timeout
        raw[64..96].fill(0xFF);

        let mut rec = Self {
            manuf,
            name,
            capacity,
            page_size,
            voltage_mv,
            chip_type: 1,
            p1,
            p2: 0,
            jedec,
            raw,
        };
        rec.sync_raw();
        Ok(rec)
    }

    /// Update editable fields in-place while preserving existing low-level timing bytes.
    pub fn update_spi25(
        &mut self,
        manuf: &str,
        name: &str,
        capacity: u32,
        page_size: u16,
        voltage_mv: u16,
        jedec: Option<[u8; 3]>,
    ) -> Result<(), String> {
        let validated = Self::new_spi25(manuf, name, capacity, page_size, voltage_mv, jedec)?;
        self.manuf = validated.manuf;
        self.name = validated.name;
        self.capacity = validated.capacity;
        self.page_size = validated.page_size;
        self.voltage_mv = validated.voltage_mv;
        self.jedec = validated.jedec;
        if capacity >= 32 * 1024 * 1024 {
            self.p1 |= 0x04;
        } else {
            self.p1 &= !0x04;
        }
        self.sync_raw();
        Ok(())
    }

    fn sync_raw(&mut self) {
        self.raw[0..16].fill(0);
        let nb = self.name.as_bytes();
        let nlen = nb.len().min(16); // some shipped records fill all 16 bytes
        self.raw[0..nlen].copy_from_slice(&nb[..nlen]);

        self.raw[16..32].fill(0);
        let mb = self.manuf.as_bytes();
        let mlen = mb.len().min(16);
        self.raw[16..16 + mlen].copy_from_slice(&mb[..mlen]);

        self.raw[32..36].copy_from_slice(&self.capacity.to_le_bytes());
        self.raw[48..52].fill(0);
        if let Some([m, t, c]) = self.jedec {
            // mdb.yg stores 3-byte JEDEC reversed as [cap, type, manuf, 0]
            self.raw[48] = c;
            self.raw[49] = t;
            self.raw[50] = m;
            self.raw[51] = 0;
        }
        self.raw[52..54].copy_from_slice(&self.voltage_mv.to_le_bytes());
        self.raw[54..56].copy_from_slice(&self.page_size.to_le_bytes());
        self.raw[56] = self.chip_type;
        self.raw[57] = self.p1;
        self.raw[58] = self.p2;
    }

    pub fn to_raw(&self) -> [u8; RECORD_SIZE] {
        let mut copy = self.clone();
        copy.sync_raw();
        copy.raw
    }

    /// Hardware voltage code for Opcode 0x39 (verified from XTW-5.exe 0x416B2F):
    /// 0 = 3.3V, 1 = 1.8V (also safely catches <=2.2V parts like 1.3V Puya), 2 = 5.0V
    pub fn voltage_code(&self) -> u8 {
        if self.voltage_mv > 0 && self.voltage_mv <= 2200 {
            1
        } else if self.voltage_mv >= 4200 {
            2
        } else {
            0
        }
    }

    pub fn voltage_label(&self) -> &'static str {
        voltage_text(self.voltage_mv)
    }

    pub fn jedec_hex(&self) -> String {
        match self.jedec {
            Some([m, t, c]) => format!("{:02X} {:02X} {:02X}", m, t, c),
            None => "-".to_string(),
        }
    }

    pub fn capacity_label(&self) -> String {
        if self.capacity == 0 {
            "unknown size".to_string()
        } else if self.capacity >= 1024 * 1024 {
            format!("{} MB", self.capacity / (1024 * 1024))
        } else if self.capacity >= 1024 {
            format!("{} KB", self.capacity / 1024)
        } else {
            format!("{} B", self.capacity)
        }
    }

    /// Default dump filename such as `W25Q64FV@8MB.bin`.
    pub fn default_dump_filename(&self) -> String {
        let safe_name: String = self
            .name
            .chars()
            .map(|ch| match ch {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                _ => ch,
            })
            .collect();
        let cap = self.capacity_label().replace(' ', "");
        format!("{}@{}.bin", safe_name, cap)
    }

    /// Placeholder for a JEDEC ID missing from the DB. The real voltage is unknown, so use the
    /// lowest rail: 1.8V cannot damage a 3.3V chip, but 3.3V can destroy a 1.8V one.
    /// Capacity is 0 (unknown) when the ID does not follow a known size code.
    pub fn generic_25_from_jedec(jedec: [u8; 3]) -> Self {
        let cap: u32 = match jedec[2] {
            0x10..=0x1C => 1u32 << jedec[2],          // 64 KB .. 256 MB
            0x30..=0x3C => 1u32 << (jedec[2] - 0x20), // same sizes, second series
            0x20 => 64 * 1024 * 1024,        // 512 Mbit (standard Micron/Winbond/MXIC)
            0x21 => 128 * 1024 * 1024,       // 1 Gbit
            0x22 => 256 * 1024 * 1024,       // 2 Gbit
            _ => 0,
        };
        let mut rec = Self::new_spi25(
            "UNKNOWN",
            &format!("SPI25_{:02X}{:02X}{:02X}", jedec[0], jedec[1], jedec[2]),
            cap.max(512),
            256,
            1800,
            Some(jedec),
        )
        .unwrap();
        rec.capacity = cap;
        rec
    }
}

/// Label of the supply rail used for `mv` (same thresholds as `voltage_code`).
pub fn voltage_text(mv: u16) -> &'static str {
    match mv {
        1..=2200 => "1.8V",
        4200.. => "5.0V",
        _ => "3.3V",
    }
}

pub struct ChipDb {
    pub chips: Vec<ChipRecord>,
    /// Preserved non-SPI25 raw records (24/93/AT45) so saving never drops them.
    other_records: Vec<[u8; RECORD_SIZE]>,
    header_raw: [u8; HEADER_SIZE],
    footer_raw: [u8; FOOTER_SIZE],
}

impl ChipDb {
    pub fn empty() -> Self {
        let mut header_raw = [0u8; HEADER_SIZE];
        header_raw[0..4].copy_from_slice(&HEADER_MAGIC.to_le_bytes());
        header_raw[8..12].copy_from_slice(&(FOOTER_SIZE as u32).to_le_bytes());
        Self {
            chips: Vec::new(),
            other_records: Vec::new(),
            header_raw,
            footer_raw: [0xFFu8; FOOTER_SIZE],
        }
    }

    pub fn default_save_path() -> PathBuf {
        if let Some(existing) = Self::find_default_path() {
            return existing;
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(p) = exe.parent() {
                return p.join("data").join("mdb.yg");
            }
        }
        PathBuf::from("data").join("mdb.yg")
    }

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
        Self::from_bytes(std::fs::read(path).map_err(|e| format!("Failed to read {:?}: {}", path, e))?)
    }

    pub fn load_embedded() -> Result<Self, String> {
        Self::from_bytes(EMBEDDED_DB.to_vec())
    }

    fn from_bytes(raw: Vec<u8>) -> Result<Self, String> {
        if raw.len() < HEADER_SIZE || raw.len() % 8 != 0 {
            return Err("Invalid mdb.yg size".into());
        }
        let cipher = TdesEde3::new_from_slice(&TDES_KEY).map_err(|e| e.to_string())?;
        let mut dec = raw;
        for block in dec.chunks_exact_mut(8) {
            cipher.decrypt_block(GenericArray::from_mut_slice(block));
        }

        let magic = u32::from_le_bytes([dec[0], dec[1], dec[2], dec[3]]);
        if magic != HEADER_MAGIC {
            return Err(format!("Invalid mdb.yg header magic: 0x{:08X}", magic));
        }

        let mut header_raw = [0u8; HEADER_SIZE];
        header_raw.copy_from_slice(&dec[..HEADER_SIZE]);

        let declared_count = u32::from_le_bytes([dec[4], dec[5], dec[6], dec[7]]) as usize;
        let max_records = (dec.len() - HEADER_SIZE) / RECORD_SIZE;
        let count = declared_count.min(max_records);

        let mut footer_raw = [0xFFu8; FOOTER_SIZE];
        let footer_off = HEADER_SIZE + count * RECORD_SIZE;
        if dec.len() >= footer_off + FOOTER_SIZE {
            footer_raw.copy_from_slice(&dec[footer_off..footer_off + FOOTER_SIZE]);
        }

        let mut chips = Vec::new();
        let mut other_records = Vec::new();

        for chunk in dec[HEADER_SIZE..footer_off].chunks_exact(RECORD_SIZE) {
            let mut rec_raw = [0u8; RECORD_SIZE];
            rec_raw.copy_from_slice(chunk);

            let chip_type = chunk[56];
            if chip_type != 1 {
                other_records.push(rec_raw);
                continue;
            }

            let name = parse_ascii(&chunk[0..16]);
            let manuf = parse_ascii(&chunk[16..32]).to_uppercase();
            if name.is_empty()
                || manuf.is_empty()
                || !name.bytes().all(|b| (0x20..=0x7E).contains(&b))
                || !manuf.bytes().all(|b| (0x20..=0x7E).contains(&b))
            {
                continue;
            }
            let capacity = u32::from_le_bytes([chunk[32], chunk[33], chunk[34], chunk[35]]);
            let voltage_mv = u16::from_le_bytes([chunk[52], chunk[53]]);
            let mut page_size = u16::from_le_bytes([chunk[54], chunk[55]]);
            if page_size == 0 {
                page_size = 256;
            }
            let p1 = chunk[57];
            let p2 = chunk[58];
            // mdb.yg stores JEDEC as [cap, type, manuf, 0]
            let jedec = if chunk[50] != 0 || chunk[49] != 0 || chunk[48] != 0 {
                Some([chunk[50], chunk[49], chunk[48]])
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
                raw: rec_raw,
            });
        }

        let mut db = Self {
            chips,
            other_records,
            header_raw,
            footer_raw,
        };
        db.sort_chips();
        Ok(db)
    }

    pub fn sort_chips(&mut self) {
        self.chips.sort_by(|a, b| {
            a.chip_type
                .cmp(&b.chip_type)
                .then_with(|| a.manuf.cmp(&b.manuf))
                .then_with(|| natural_cmp(&a.name, &b.name))
                .then_with(|| a.capacity.cmp(&b.capacity))
        });
    }

    pub fn total_count(&self) -> usize {
        self.chips.len() + self.other_records.len()
    }

    /// Encrypt and atomically save back to `mdb.yg` (preserving non-SPI25 records and header).
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        self.sort_chips();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create directory {:?}: {}", parent, e))?;
            }
        }
        // Create one-time backup on first modification
        if path.exists() {
            let bak = path.with_extension("yg.bak");
            if !bak.exists() {
                let _ = std::fs::copy(path, &bak);
            }
        }

        let total = self.chips.len() + self.other_records.len();
        let body_size = (HEADER_SIZE + total * RECORD_SIZE) as u32;

        let mut plain = Vec::with_capacity(HEADER_SIZE + total * RECORD_SIZE + FOOTER_SIZE);
        let mut hdr = self.header_raw;
        hdr[0..4].copy_from_slice(&HEADER_MAGIC.to_le_bytes());
        hdr[4..8].copy_from_slice(&(total as u32).to_le_bytes());
        hdr[8..12].copy_from_slice(&(FOOTER_SIZE as u32).to_le_bytes());
        hdr[12..16].copy_from_slice(&body_size.to_le_bytes());
        plain.extend_from_slice(&hdr);

        for c in &self.chips {
            plain.extend_from_slice(&c.to_raw());
        }
        for r in &self.other_records {
            plain.extend_from_slice(r);
        }
        plain.extend_from_slice(&self.footer_raw);

        let cipher = TdesEde3::new_from_slice(&TDES_KEY).map_err(|e| e.to_string())?;
        for block in plain.chunks_exact_mut(8) {
            cipher.encrypt_block(GenericArray::from_mut_slice(block));
        }

        let tmp = path.with_extension("yg.tmp");
        std::fs::write(&tmp, &plain).map_err(|e| format!("Failed to write temp DB: {}", e))?;
        if std::fs::rename(&tmp, path).is_err() {
            // Fallback for Windows filesystems where rename over existing fails
            std::fs::copy(&tmp, path).map_err(|e| format!("Failed to replace DB: {}", e))?;
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(())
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

/// Official JEDEC manufacturer ID (byte 0) -> original manufacturer names to prioritize
/// over OEM-rebadged parts (e.g. Winbond 0xEF vs Spansion S25FLxxxK rebadge).
pub fn jedec_primary_vendors(manuf_id: u8) -> &'static [&'static str] {
    match manuf_id {
        0xEF => &["WINBOND"],
        0xC2 => &["MXIC", "MACRONIX"],
        0xC8 => &["GIGADEVICE"],
        0x01 => &["SPANSION", "CYPRESS", "INFINEON"],
        0x1C => &["EON"],
        0xBF => &["SST", "MICROCHIP"],
        0x85 => &["PUYA"],
        0x68 => &["BOYA"],
        0xA1 => &["FUDAN"],
        0x1F => &["ADESTO", "ATMEL"],
        0x9D => &["ISSI", "PMC"],
        0x20 => &["XMC", "MICRON", "NUMONYX", "ST"],
        0x0B => &["XTX"],
        0x5E => &["ZBIT"],
        0x37 => &["AMIC"],
        0x7F => &["PMC"],
        0x8C => &["ESMT"],
        0xE0 => &["PARAGON"],
        _ => &[],
    }
}

/// True when chips sharing one JEDEC ID need different supply rails.
pub fn has_mixed_voltage(matches: &[&ChipRecord]) -> bool {
    matches.iter().any(|c| c.voltage_code() != matches[0].voltage_code())
}

/// Choose the best matching chip for a detected JEDEC ID
/// (only 1.8V candidates when the ID is shared by 1.8V and higher-voltage chips):
/// 1) Currently selected chip if its JEDEC matches AND (it is a primary vendor OR no primary vendor exists in matches)
/// 2) First match belonging to the official JEDEC primary manufacturer
/// 3) First match overall
pub fn pick_best_jedec_match<'a>(
    matches: &[&'a ChipRecord],
    jedec: [u8; 3],
    current: Option<&ChipRecord>,
) -> Option<&'a ChipRecord> {
    if matches.is_empty() {
        return None;
    }
    let safe: Vec<&ChipRecord>;
    let matches = if has_mixed_voltage(matches) && matches.iter().any(|c| c.voltage_code() == 1) {
        safe = matches.iter().copied().filter(|c| c.voltage_code() == 1).collect();
        &safe[..]
    } else {
        matches
    };
    let primary = jedec_primary_vendors(jedec[0]);
    let is_primary = |c: &ChipRecord| primary.iter().any(|&v| c.manuf.eq_ignore_ascii_case(v));
    let any_primary = matches.iter().any(|c| is_primary(c));

    if let Some(cur) = current {
        if let Some(&found) = matches.iter().find(|c| {
            c.manuf == cur.manuf && c.name == cur.name && c.capacity == cur.capacity
        }) {
            if !any_primary || is_primary(found) {
                return Some(found);
            }
        }
    }
    if any_primary {
        if let Some(&best) = matches.iter().find(|c| is_primary(c)) {
            return Some(best);
        }
    }
    matches.first().copied()
}

/// Return all DB indices matching `jedec`, ordered with official JEDEC primary
/// manufacturer models first (preserving natural order within each group).
pub fn rank_jedec_match_indices(chips: &[ChipRecord], jedec: [u8; 3]) -> Vec<usize> {
    let primary = jedec_primary_vendors(jedec[0]);
    let mut prim_idx = Vec::new();
    let mut other_idx = Vec::new();
    for (i, c) in chips.iter().enumerate() {
        if c.jedec == Some(jedec) {
            if primary.iter().any(|&v| c.manuf.eq_ignore_ascii_case(v)) {
                prim_idx.push(i);
            } else {
                other_idx.push(i);
            }
        }
    }
    prim_idx.extend(other_idx);
    prim_idx
}

/// Default voltage for registering a detected chip: 1.8V unless every listed chip with this ID runs higher.
pub fn default_voltage_for_jedec(chips: &[ChipRecord], jedec: [u8; 3]) -> u16 {
    let matches = rank_jedec_match_indices(chips, jedec);
    if matches.is_empty() || matches.iter().any(|&i| chips[i].voltage_code() == 1) {
        1800
    } else {
        3300
    }
}

pub fn parse_jedec_input(s: &str) -> Result<Option<[u8; 3]>, String> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.is_empty() {
        return Ok(None);
    }
    if hex.len() != 6 {
        return Err("JEDEC ID must be 6 hex digits (e.g. EF 40 18) or empty".into());
    }
    let b0 = u8::from_str_radix(&hex[0..2], 16).map_err(|e| e.to_string())?;
    let b1 = u8::from_str_radix(&hex[2..4], 16).map_err(|e| e.to_string())?;
    let b2 = u8::from_str_radix(&hex[4..6], 16).map_err(|e| e.to_string())?;
    Ok(Some([b0, b1, b2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mdb_save_and_load() {
        let mut db = ChipDb::empty();
        // Preserve a dummy 24-series EEPROM record
        let mut eep = [0u8; RECORD_SIZE];
        eep[56] = 2;
        db.other_records.push(eep);

        let c1 = ChipRecord::new_spi25("winbond", "W25Q256JV", 32 * 1024 * 1024, 256, 3300, Some([0xEF, 0x40, 0x19])).unwrap();
        let c2 = ChipRecord::new_spi25("puya", "PY25Q16H", 2 * 1024 * 1024, 256, 1800, Some([0x85, 0x60, 0x15])).unwrap();
        assert_eq!(c1.p1, 0x04);
        assert_eq!(c2.voltage_code(), 1);
        db.chips.push(c1);
        db.chips.push(c2);

        let tmp = std::env::temp_dir().join("openxtw5_test_mdb.yg");
        db.save(&tmp).unwrap();
        assert_eq!(std::fs::metadata(&tmp).unwrap().len() as usize, HEADER_SIZE + 3 * RECORD_SIZE + FOOTER_SIZE);

        let loaded = ChipDb::load(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(loaded.chips.len(), 2);
        assert_eq!(loaded.other_records.len(), 1);
        assert_eq!(loaded.chips[0].manuf, "PUYA");
        assert_eq!(loaded.chips[0].voltage_code(), 1);
        assert_eq!(loaded.chips[1].name, "W25Q256JV");
        assert_eq!(loaded.chips[1].p1, 0x04);
        assert_eq!(loaded.chips[1].jedec, Some([0xEF, 0x40, 0x19]));
    }

    #[test]
    fn embedded_db_has_safe_voltages() {
        if EMBEDDED_DB.is_empty() {
            return; // source-only checkout without data/mdb.yg
        }
        let db = ChipDb::load_embedded().unwrap();
        assert!(db.chips.len() >= 1241, "chip DB shrank to {} chips", db.chips.len());
        let xm = db.chips.iter().find(|c| c.name == "XM25QU256C_1.8V").expect("XM25QU256C_1.8V missing");
        assert_eq!((xm.capacity, xm.voltage_mv, xm.p1), (32 * 1024 * 1024, 1800, 0x04));
        assert_eq!(xm.jedec, Some([0x20, 0x41, 0x19]));
        for c in &db.chips {
            if ["_1.8V", "_1.8", "_18"].iter().any(|s| c.name.ends_with(s)) {
                assert_eq!(c.voltage_code(), 1, "{} must be 1.8V", c.name);
            }
        }
    }

    #[test]
    fn saving_keeps_full_16_char_names() {
        if EMBEDDED_DB.is_empty() {
            return; // source-only checkout without data/mdb.yg
        }
        let db = ChipDb::load_embedded().unwrap();
        let mut long = 0;
        for c in &db.chips {
            assert_eq!(parse_ascii(&c.to_raw()[0..16]), c.name);
            long += (c.name.len() == 16) as u32;
        }
        assert!(long >= 2);
    }

    #[test]
    fn unknown_or_ambiguous_voltage_defaults_to_1v8() {
        assert_eq!(ChipRecord::generic_25_from_jedec([0x20, 0x41, 0x19]).voltage_code(), 1);
        let id = [0x85, 0x60, 0x15];
        let hi = ChipRecord::new_spi25("PUYA", "PY25Q16H", 2 << 20, 256, 3300, Some(id)).unwrap();
        let lo = ChipRecord::new_spi25("PUYA", "P25Q16L", 2 << 20, 256, 1800, Some(id)).unwrap();
        let best = pick_best_jedec_match(&[&hi, &lo], id, Some(&hi)).unwrap();
        assert_eq!(best.name, "P25Q16L");
    }

    #[test]
    fn detected_chip_default_voltage() {
        let id = [0x85, 0x60, 0x15];
        let hi = ChipRecord::new_spi25("PUYA", "PY25Q16H", 2 << 20, 256, 3300, Some(id)).unwrap();
        let lo = ChipRecord::new_spi25("PUYA", "P25Q16L", 2 << 20, 256, 1800, Some(id)).unwrap();
        assert_eq!(default_voltage_for_jedec(&[hi.clone()], id), 3300);
        assert_eq!(default_voltage_for_jedec(&[hi.clone(), lo], id), 1800); // shared ID: lowest rail
        assert_eq!(default_voltage_for_jedec(&[hi], [0xEF, 0x60, 0x19]), 1800); // unlisted
    }

    #[test]
    fn generic_jedec_large_capacities() {
        let c64 = ChipRecord::generic_25_from_jedec([0xEF, 0x40, 0x20]);
        assert_eq!(c64.capacity, 64 * 1024 * 1024);
        assert_eq!(c64.p1, 0x04);
        for (code, mb) in [(0x1A, 64), (0x1C, 256), (0x36, 4), (0x3A, 64)] {
            let c = ChipRecord::generic_25_from_jedec([0xC2, 0x20, code]);
            assert_eq!(c.capacity, mb << 20, "size code {code:02X}");
        }
        assert_eq!(ChipRecord::generic_25_from_jedec([0xC2, 0x20, 0x7E]).capacity, 0); // unknown, never guessed
    }

    #[test]
    fn jedec_primary_vendor_priority_and_dump_filename() {
        let sp = ChipRecord::new_spi25("SPANSION", "S25FL064K", 8 * 1024 * 1024, 256, 3300, Some([0xEF, 0x40, 0x17])).unwrap();
        let wb = ChipRecord::new_spi25("WINBOND", "W25Q64FV", 8 * 1024 * 1024, 256, 3300, Some([0xEF, 0x40, 0x17])).unwrap();
        let best = pick_best_jedec_match(&[&sp, &wb], [0xEF, 0x40, 0x17], None).unwrap();
        assert_eq!(best.manuf, "WINBOND");
        assert_eq!(best.name, "W25Q64FV");
        assert_eq!(best.default_dump_filename(), "W25Q64FV@8MB.bin");

        let ranked = rank_jedec_match_indices(&[sp, wb], [0xEF, 0x40, 0x17]);
        assert_eq!(ranked, vec![1, 0]); // WINBOND (idx 1) ranked ahead of SPANSION (idx 0)
    }

    #[test]
    fn update_spi25_preserves_other_p1_flags() {
        let mut rec = ChipRecord::new_spi25(
            "SPANSION",
            "S25FL256S",
            32 * 1024 * 1024,
            256,
            3300,
            Some([0x01, 0x02, 0x19]),
        )
        .unwrap();
        rec.p1 |= 0x20; // 0x24 = 4-byte addr + 0xC7 bulk erase
        rec.update_spi25(
            "SPANSION",
            "S25FL256S",
            32 * 1024 * 1024,
            256,
            3300,
            Some([0x01, 0x02, 0x19]),
        )
        .unwrap();
        assert_eq!(rec.p1, 0x24);
        assert_eq!(rec.to_raw()[57], 0x24);

        rec.update_spi25(
            "SPANSION",
            "S25FL128S",
            16 * 1024 * 1024,
            256,
            3300,
            Some([0x01, 0x20, 0x18]),
        )
        .unwrap();
        assert_eq!(rec.p1, 0x20);
        assert_eq!(rec.to_raw()[57], 0x20);

        rec.update_spi25(
            "SPANSION",
            "S25FL512S",
            64 * 1024 * 1024,
            256,
            3300,
            Some([0x01, 0x02, 0x20]),
        )
        .unwrap();
        assert_eq!(rec.p1, 0x24);
    }
}
