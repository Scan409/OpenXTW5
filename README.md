# OpenXTW5

[한국어 (Korean)](README_KO.md)

A fast, standalone, open-source Rust GUI programmer for the Yaojie **XTW-5** USB SPI Flash programmer (`VID_1A86&PID_1001`, WinUSB), written from scratch with zero external DLL dependencies (~3.5 MB single `.exe`).

## Screenshots

| English UI | Korean UI (한국어) |
| :---: | :---: |
| ![OpenXTW5 English UI](assets/screenshots/openxtw5-en.jpg) | ![OpenXTW5 Korean UI](assets/screenshots/openxtw5-ko.jpg) |

## Features

- **Native Windows WinUSB (`windows-sys`)**: Talks directly to the XTW-5 USB interface (`{F1347262-9770-2022-1013-103410341034}`) on Windows 10/11 — no Zadig, `libusb`, or external runtime DLLs required.
- **Full 25-Series SPI Flash Workflow**:
  - **Detect** (JEDEC ID auto-identification with generic fallback if not in DB)
  - **Read**, **Blank Check**, **Chip Erase**, **Write**, **Verify**, and **Stop** (cancel mid-operation)
  - **Customizable Auto Flash**: Individual checkboxes for **Erase**, **Blank**, **Write**, **Verify**, and **Skip 0xFF (Fast)** (automatically restricted to runs where Erase or Blank precedes Write)
- **SOP8 Clip Stability**:
  - Selectable SPI clock: `9 MHz`, `4.5 MHz`, `2.25 MHz (SOP8)`, `1.125 MHz (SOP8)`
  - Automatic `WinUsb_FlushPipe` and up to 2 chunk retries on transient read/write errors
- **HxD-Style Hex Viewer**:
  - Monospace `Courier New` view with 8-byte midpoint split, zebra striping, and `0xFF` / `0x00` / data byte coloring
  - **Go To (HEX)** address jump and a right-aligned, non-clipping 32-bit additive `CheckSum`
- **Modern Bilingual UI**:
  - DPI-independent custom vector icon toolbar (`egui`)
  - **Dark / Light** theme toggle and live **English / 한국어** switching
- **XTW-5 Chip Database Support**:
  - Decrypts XTW-5's `data/mdb.yg` (3DES-ECB) at startup, filters to 25-series SPI Flash (**1,418 models across 63 vendors**), and sorts naturally (`W25Q16` < `W25Q32` < `W25Q64` < `W25Q128` < `W25Q256`) with vendor filter and instant search
  - See the full list in **[Supported Chips (`SUPPORTED_CHIPS.md`)](SUPPORTED_CHIPS.md)**

## Setup & Usage

1. Download `OpenXTW5-v0.1.1-win64.zip` from [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases) and extract it (includes `OpenXTW5.exe`, the cleaned & natural-sorted `data/mdb.yg`, and `SUPPORTED_CHIPS.md`).
   ```text
   OpenXTW5.exe
   data/
   └── mdb.yg
   ```
   > **Note:** If you build from source, place `data/mdb.yg` next to `OpenXTW5.exe`. Without `data/mdb.yg`, **Detect** still works via generic JEDEC capacity inference.
2. Connect your XTW-5 programmer over USB and launch `OpenXTW5.exe` (Windows 10/11 uses the built-in WinUSB driver automatically).

## Build from Source

`build.rs` embeds `assets/app.rc` / `assets/app.ico` via `x86_64-w64-mingw32-windres`, so `mingw-w64` is required when targeting Windows.

### WSL / Linux (Cross-Compile to Windows)

```bash
sudo apt update && sudo apt install -y mingw-w64
rustup target add x86_64-pc-windows-gnu

cargo build --release --target x86_64-pc-windows-gnu
```

Output binary: `target/x86_64-pc-windows-gnu/release/open-xtw5.exe`

### Windows Native

Install the GNU Rust target and `mingw-w64` (e.g., via MSYS2 with `x86_64-w64-mingw32-windres` in `PATH`):

```powershell
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

*(If using the `msvc` toolchain, ensure `x86_64-w64-mingw32-windres` is available in `PATH` for `build.rs`.)*

## XTW-5 Hardware Protocol Summary

Packets use big-endian length and CRC-16/Modbus:

```text
[0x02 (STX)] [Opcode] [0x00] [0x01 (Flag)] [Len_H] [Len_L] [Payload...] [CRC16_H] [CRC16_L]
```

| Opcode | Description | Notes |
|---|---|---|
| `0x10..0x12` | Device info | `0x10` model/FW (`BOOT*` indicates bootloader), `0x11` serial, `0x12` HW version |
| `0x20` | LED / Work state | `0` = idle/OK, `1` = busy, `3` = error |
| `0x31` | Detect chip | Returns chip family, 3-byte JEDEC ID, and channel status |
| `0x32` | Chip erase | Init (`0xFF`) → start (`0x00`) → poll (`0x01`) until `0x55` |
| `0x34` | Read memory | Streams raw Bulk IN bytes; **max 4096 B (4 KB) per request** |
| `0x35` | Write memory | **1024 B (1 KB) per request** + packet ACK |
| `0x39` | Set chip params | Type, voltage (`0`=3.3V, `1`=1.8V, `2`=5.0V), flags, page size, capacity |
| `0x3A` | Set SPI clock | `2` = 9 MHz, `3` = 4.5 MHz, `4` = 2.25 MHz, `5` = 1.125 MHz |

> **WARNING:** **NEVER send read (`0x34`) requests larger than 4096 bytes (4 KB).** Always cap read chunk sizes at `4096` bytes (`4 KB`).

## Disclaimer

OpenXTW5 is an independent open-source project and is not affiliated with or endorsed by Yaojie. Always verify chip model, operating voltage (`3.3V` vs `1.8V`), and buffer contents before erasing or flashing hardware. Use at your own risk.

## License

Licensed under the [MIT License](LICENSE).
