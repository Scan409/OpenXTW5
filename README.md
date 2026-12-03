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
  - **Detect**: JEDEC ID auto-identification with primary-manufacturer priority, an AsProgrammer-style **Compatible IC Picker** dialog when multiple models share a JEDEC ID, `1.8V`/`3.3V` collision warnings, and generic capacity inference if not in DB
  - **Read**, **Blank Check**, **Chip Erase**, **Write**, **Verify** (partial-buffer Verify reads only the needed bytes via `read_range`), and **Stop** (cancel mid-operation)
  - **Customizable Auto Flash**: Individual checkboxes for **Erase**, **Blank**, **Write**, **Verify**, and **Skip 0xFF (Fast)** (automatically restricted to runs where Erase or Blank precedes Write)
  - **Destructive Operation Safety Confirmations**: Confirms before **Erase**, protects against flashing the default 4 KB `0xFF` placeholder buffer, and warns when buffer size is smaller than chip capacity
  - **File I/O & Drag-and-Drop**: Opens or **drag-and-drops** `.bin`, `.rom`, and `.cap` images, saves dumps as `<Model>@<Capacity>.bin` (e.g. `W25Q64FV@8MB.bin`), and **automatically strips the 2,048-byte (`0x800`) ASUS/AMI UEFI Aptio Capsule header** so raw ROM starts at offset `0`
- **SOP8 Clip Stability & Live SPI Clock**:
  - **Live SPI Clock Sync**: Queries the programmer's persisted clock on connect (`Op 0x3A 0x0A`) and applies speed changes (`9 MHz`, `4.5 MHz`, `2.25 MHz (SOP8)`, `1.125 MHz (SOP8)`) immediately
  - **Safe Read x2 (`Read x2 Verify (SOP8)`)**: Reads the chip twice and cross-checks byte-for-byte for 0 mismatches before committing to the buffer
  - Automatic `WinUsb_FlushPipe` and up to 2 chunk retries on transient read/write errors
- **HxD-Style Hex Viewer & Buffer Tools**:
  - Monospace `Courier New` view with 8-byte midpoint split, zebra striping, and `0xFF` / `0x00` / data byte coloring
  - **Go To (HEX)** address jump and **Find (HEX / ASCII)** pattern search (`5A A5 F0 0F` or ASCII text) with wrap-around Find Next
  - **Compare File**: Compares the current buffer against any `.bin`, `.rom`, or `.cap` file (auto-stripping Aptio `.cap` headers), logs the differing byte count, and jumps to the first mismatch
  - Right-aligned, non-clipping IEEE `CRC32` (click to copy) displayed beside the 32-bit additive `CheckSum`
- **Modern Bilingual UI**:
  - DPI-independent custom vector icon toolbar (`egui`)
  - **Dark / Light** theme toggle and live **English / 한국어** switching
- **Integrated Chip DB Manager (`data/mdb.yg`)**:
  - Decrypts XTW-5's `data/mdb.yg` (3DES-ECB) at startup and filters to 25-series SPI Flash (**1,331 models across 63 vendors** in the bundled DB, after re-tagging 87 non-NOR SPI-NAND entries out of the SPI25 list and fixing 7 truncated `_1.8` `1.8V` entries), sorted naturally (`W25Q16` < `W25Q32` < `W25Q64` < `W25Q128` < `W25Q256`) with vendor filter and instant model/vendor/JEDEC search
  - **Add / Edit / Delete (`+ Add` / `Edit` / `Delete`)**: Index-based edit and delete (safe for duplicate model names) saved back to `data/mdb.yg` (preserving non-SPI25 records and creating a one-time `data/mdb.yg.bak` backup on first edit)
  - **Use Detected ID & Auto Addressing**: Pre-fill JEDEC ID and capacity from a detected chip, select `4 KB` .. `256 MB` capacities, `32 / 64 / 128 / 256 / 512 B` page sizes, and `1.8V` / `3.3V` / `5.0V` voltages, with automatic 4-byte addressing (`0x04`) for `>= 32 MB`
  - *(Direct `data/mdb.yg` editing only — no external-program DB import is included)*
  - See the bundled chip list in **[Supported Chips (`SUPPORTED_CHIPS.md`)](SUPPORTED_CHIPS.md)**

## Setup & Usage

1. Download `OpenXTW5-v0.3.3-win64.zip` from [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases) and extract it (includes `OpenXTW5.exe`, `data/mdb.yg`, and `SUPPORTED_CHIPS.md`).
   ```text
   OpenXTW5.exe
   data/
   └── mdb.yg
   ```
   > **Note:** If you build from source, place `data/mdb.yg` next to `OpenXTW5.exe` (or use **`+ Add`** in the app to create a new `data/mdb.yg`). Without `data/mdb.yg`, **Detect** still works via generic JEDEC capacity inference.
2. Connect your XTW-5 programmer over USB and launch `OpenXTW5.exe` (Windows 10/11 uses the built-in WinUSB driver automatically).

## Build from Source

`windows-sys` is target-gated under `[target.'cfg(windows)'.dependencies]` in `Cargo.toml`. When targeting Windows, `build.rs` auto-detects `rc.exe` (`msvc`) or `x86_64-w64-mingw32-windres` / `windres` (`gnu`) to embed `assets/app.rc` / `assets/app.ico`, and degrades gracefully with a warning if absent.

### Windows Native (MSVC or GNU)

```powershell
cargo build --release
```

- **MSVC toolchain** (default on Windows): embeds the icon with `rc.exe` when available, or warns and builds without the icon if absent. Output: `target/release/open-xtw5.exe`.
- **GNU toolchain** (`x86_64-pc-windows-gnu`): embeds the icon with `x86_64-w64-mingw32-windres` or `windres` when available in `PATH`. Output (with `--target x86_64-pc-windows-gnu`): `target/x86_64-pc-windows-gnu/release/open-xtw5.exe`.

### WSL / Linux (Cross-Compile to Windows)

```bash
sudo apt update && sudo apt install -y mingw-w64
rustup target add x86_64-pc-windows-gnu

cargo build --release --target x86_64-pc-windows-gnu
```

Output binary: `target/x86_64-pc-windows-gnu/release/open-xtw5.exe`

## XTW-5 Hardware Protocol Summary

Packets use big-endian length and CRC-16/Modbus:

```text
[0x02 (STX)] [Opcode] [0x00] [0x01 (Flag)] [Len_H] [Len_L] [Payload...] [CRC16_H] [CRC16_L]
```

| Opcode | Description | Notes |
|---|---|---|
| `0x10` | Device model / FW (`DEV_INFO`) | `BOOT*` prefix indicates bootloader mode |
| `0x11` | HW version (`HW_VERSION`) | Null-terminated / trimmed ASCII string |
| `0x12` | Device serial (`DEV_SERIAL`) | Null-terminated / trimmed ASCII string |
| `0x20` | LED / Work state (`WORK_STATE`) | `0` = idle/OK, `1` = busy, `3` = error |
| `0x31` | Detect chip (`DETECT_CHIP`) | Returns chip family, 3-byte JEDEC ID, and channel status |
| `0x32` | Chip erase (`CHIP_ERASE`) | Init (`0xFF`) → start (`0x00`) → poll (`0x01`) until `0x55` |
| `0x34` | Read memory (`READ_MEM`) | Streams raw Bulk IN bytes; **max 4096 B (4 KB) per request** |
| `0x35` | Write memory (`WRITE_MEM`) | **1024 B (1 KB) per request** + packet ACK |
| `0x39` | Set chip params (`SET_CHIP_PARAMS`) | Type, voltage (`0`=3.3V, `1`=1.8V, `2`=5.0V), flags (`0x04` = 4-byte addr for `>= 32 MB`), page size, capacity |
| `0x3A` | Set / query SPI clock (`SET_SPI_SPEED`) | `2` = 9 MHz, `3` = 4.5 MHz, `4` = 2.25 MHz, `5` = 1.125 MHz; `0x0A` = query persisted clock |

> **WARNING:** **NEVER send read (`0x34`) requests larger than 4096 bytes (4 KB).** Always cap read chunk sizes at `4096` bytes (`4 KB`).

## Disclaimer

OpenXTW5 is an independent open-source project and is not affiliated with or endorsed by Yaojie. Always verify chip model, operating voltage (`3.3V` vs `1.8V`), and buffer contents before erasing or flashing hardware. Use at your own risk.

## License

Licensed under the [MIT License](LICENSE).
