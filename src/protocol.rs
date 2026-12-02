//! XTW-5 USB packet framing & fast table-driven CRC-16 Modbus (Big-Endian).
//! Verified against XTW-5.exe disassembly and live MX25L12873F hardware.

pub const STX: u8 = 0x02;
pub const FLAG_DEFAULT: u8 = 0x01;

#[allow(dead_code)]
pub mod op {
    pub const DEV_INFO: u8 = 0x10;
    pub const HW_VERSION: u8 = 0x11;
    pub const DEV_SERIAL: u8 = 0x12;
    pub const FW_STATUS: u8 = 0x13;
    pub const WORK_STATE: u8 = 0x20;
    pub const DETECT_CHIP: u8 = 0x31;
    pub const CHIP_ERASE: u8 = 0x32;
    pub const READ_MEM: u8 = 0x34;
    pub const WRITE_MEM: u8 = 0x35;
    pub const SOCKET_STATUS: u8 = 0x38;
    pub const SET_CHIP_PARAMS: u8 = 0x39;
    pub const SET_SPI_SPEED: u8 = 0x3A;
    pub const SET_SPI_DMA: u8 = 0x3C;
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

#[inline]
pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        let idx = ((crc as u8) ^ b) as usize;
        crc = (crc >> 8) ^ CRC16_TABLE[idx];
    }
    crc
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
}
