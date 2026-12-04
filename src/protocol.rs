//! XTW-5 USB packet framing, table-driven CRC-16 Modbus / CRC-32 IEEE,
//! UEFI Capsule header stripping, and binary pattern search.

pub const STX: u8 = 0x02;
pub const FLAG_DEFAULT: u8 = 0x01;

/// AMI Aptio UEFI Capsule GUID (`4A3CA68B-7723-48FB-803D-578CCC C1F4B6`) in little-endian bytes.
const APTIO_CAPSULE_GUID: [u8; 16] = [
    0x8B, 0xA6, 0x3C, 0x4A, 0x23, 0x77, 0xFB, 0x48,
    0x80, 0x3D, 0x57, 0x8C, 0xCC, 0xC1, 0xF4, 0xB6,
];

pub mod op {
    pub const DEV_INFO: u8 = 0x10;
    pub const HW_VERSION: u8 = 0x11;
    pub const DEV_SERIAL: u8 = 0x12;
    pub const WORK_STATE: u8 = 0x20;
    pub const DETECT_CHIP: u8 = 0x31;
    pub const CHIP_ERASE: u8 = 0x32;
    pub const READ_MEM: u8 = 0x34;
    pub const WRITE_MEM: u8 = 0x35;
    pub const SET_CHIP_PARAMS: u8 = 0x39;
    pub const SET_SPI_SPEED: u8 = 0x3A;
}

const CRC16_TABLE: [u16; 256] = {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u16;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

#[inline]
pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        let idx = ((crc as u8) ^ b) as usize;
        crc = (crc >> 8) ^ CRC16_TABLE[idx];
    }
    crc
}

#[inline]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        let idx = ((crc as u8) ^ b) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

/// Detect and strip a standard 2,048-byte (0x800) ASUS/AMI UEFI Capsule header
/// so flashing a `.cap` BIOS update writes the raw ROM starting at offset 0.
pub fn strip_aptio_capsule(data: &[u8]) -> Option<&[u8]> {
    const CAP_HDR: usize = 2048;
    if data.len() < CAP_HDR + 65536 {
        return None;
    }
    let body_len = data.len() - CAP_HDR;
    if !body_len.is_power_of_two() {
        return None;
    }
    let has_guid = data[..16] == APTIO_CAPSULE_GUID;
    let has_ifd = data.len() >= CAP_HDR + 0x14
        && data[CAP_HDR + 0x10..CAP_HDR + 0x14] == [0x5A, 0xA5, 0xF0, 0x0F];
    if has_guid || has_ifd {
        Some(&data[CAP_HDR..])
    } else {
        None
    }
}

/// Find the first occurrence of `needle` in `haystack` starting at `start` (wrapping once if needed).
pub fn find_pattern(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let s = start.min(haystack.len());
    if let Some(pos) = haystack[s..].windows(needle.len()).position(|w| w == needle) {
        return Some(s + pos);
    }
    if s > 0 {
        let end = (s + needle.len().saturating_sub(1)).min(haystack.len());
        if let Some(pos) = haystack[..end].windows(needle.len()).position(|w| w == needle) {
            return Some(pos);
        }
    }
    None
}

/// Parse a user-entered hex search string like `"5A A5 F0 0F"` or `"5aa5f00f"`.
pub fn parse_hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    let hex: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if hex.is_empty() {
        return Err("Search pattern is empty".into());
    }
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Enter an even number of valid HEX digits (e.g. 5A A5 F0 0F)".into());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        out.push(u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Writes a framed packet into a caller-owned reusable buffer (zero heap allocations in loops).
pub fn write_packet_into(out: &mut Vec<u8>, opcode: u8, payload: &[u8]) {
    let len = payload.len();
    out.clear();
    out.reserve(len + 8);
    out.push(STX);
    out.push(opcode);
    out.push(0x00);
    out.push(FLAG_DEFAULT);
    out.push(((len >> 8) & 0xFF) as u8);
    out.push((len & 0xFF) as u8);
    out.extend_from_slice(payload);
    let crc = crc16_modbus(&out[1..]);
    out.push(((crc >> 8) & 0xFF) as u8);
    out.push((crc & 0xFF) as u8);
}

pub fn build_packet(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(payload.len() + 8);
    write_packet_into(&mut pkt, opcode, payload);
    pkt
}

pub fn parse_packet(raw: &[u8]) -> Result<(u8, &[u8]), String> {
    if raw.len() < 8 {
        return Err(format!("Packet too short ({} bytes)", raw.len()));
    }
    if raw[0] != STX {
        return Err(format!("Invalid STX: 0x{:02X}", raw[0]));
    }
    let opcode = raw[1];
    let plen = ((raw[4] as usize) << 8) | (raw[5] as usize);
    if raw.len() < plen + 8 {
        return Err(format!("Incomplete packet: expected {}, got {}", plen + 8, raw.len()));
    }
    let recv_crc = ((raw[6 + plen] as u16) << 8) | (raw[7 + plen] as u16);
    if recv_crc != 0 {
        let calc = crc16_modbus(&raw[1..6 + plen]);
        if recv_crc != calc {
            return Err(format!("CRC mismatch: expected 0x{:04X}, got 0x{:04X}", calc, recv_crc));
        }
    }
    Ok((opcode, &raw[6..6 + plen]))
}

/// Extract a string field value from simple JSON responses (used for GitHub API `tag_name`).
pub fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let idx = json.find(&needle)?;
    let mut rest = json[idx + needle.len()..].trim_start();
    rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch_str = parts.next()?.split(['-', '+']).next()?;
    let patch = patch_str.parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    matches!((parse_semver(current), parse_semver(latest)), (Some(c), Some(l)) if l > c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_op10_packet_matches_xtw5_binary() {
        let p = build_packet(op::DEV_INFO, &[]);
        assert_eq!(p, vec![0x02, 0x10, 0x00, 0x01, 0x00, 0x00, 0x03, 0xB4]);
    }

    #[test]
    fn test_parse_zero_crc_response() {
        let rx = [0x02, 0x31, 0x00, 0x01, 0x00, 0x06, 0x25, 0xC2, 0x20, 0x18, 0x00, 0xFF, 0x00, 0x00];
        let (code, payload) = parse_packet(&rx).unwrap();
        assert_eq!(code, 0x31);
        assert_eq!(payload, &[0x25, 0xC2, 0x20, 0x18, 0x00, 0xFF]);
    }

    #[test]
    fn test_crc32_standard_vector() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn test_strip_aptio_capsule() {
        let mut cap = vec![0xFFu8; 2048 + 65536];
        cap[..16].copy_from_slice(&APTIO_CAPSULE_GUID);
        cap[2048 + 0x10..2048 + 0x14].copy_from_slice(&[0x5A, 0xA5, 0xF0, 0x0F]);
        let stripped = strip_aptio_capsule(&cap).unwrap();
        assert_eq!(stripped.len(), 65536);
        assert_eq!(&stripped[0x10..0x14], &[0x5A, 0xA5, 0xF0, 0x0F]);

        // Plain power-of-2 ROM should NOT be stripped
        assert!(strip_aptio_capsule(stripped).is_none());
    }

    #[test]
    fn test_find_pattern_wrap() {
        let buf = b"hello 5A world 5A end";
        assert_eq!(find_pattern(buf, b"5A", 0), Some(6));
        assert_eq!(find_pattern(buf, b"5A", 7), Some(15));
        assert_eq!(find_pattern(buf, b"5A", 16), Some(6));
    }

    #[test]
    fn test_update_version_parsing() {
        let sample = r#"{"url":"https://api.github.com/","tag_name": "v0.3.8", "name":"OpenXTW5 \"next\""}"#;
        assert_eq!(extract_json_string(sample, "tag_name").as_deref(), Some("v0.3.8"));
        assert!(is_newer_version("0.3.7", "v0.3.8"));
        assert!(!is_newer_version("0.3.7", "v0.3.7"));
        assert!(!is_newer_version("0.3.7", "v0.3.6"));
        assert!(is_newer_version("0.3.9", "v0.4.0"));
    }
}
