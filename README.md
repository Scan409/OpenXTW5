## OpenXTW5

<img align="right" width="160" src="assets/logo.png" alt="OpenXTW5 Logo">

[한국어 (Korean)](README_KO.md)

* [Requirements & Installation](#requirements--installation)
* [How to Use](#how-to-use)
* [Supported Chips](#supported-chips)
* [Build from Source](#build-from-source)
* [Licensing & References](#licensing--references)

**OpenXTW5** is a fast, standalone open-source Rust GUI programmer for the Yaojie **XTW-5** USB SPI Flash programmer on Windows — zero external DLL dependencies, single executable.

![OpenXTW5 Main UI](assets/screenshots/openxtw5-en.jpg)

---

## Requirements & Installation

- **OS**: Windows 10 / Windows 11 (64-bit)
- **Hardware**: Yaojie **XTW-5** USB SPI Flash programmer
- **Driver**: Uses Windows' built-in WinUSB driver automatically (no Zadig or extra DLLs needed)

1. Download the latest release ZIP from [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases) and extract it (`OpenXTW5.exe`, `data/mdb.yg`, `SUPPORTED_CHIPS.md`).
2. Connect the XTW-5 programmer to a USB port and launch `OpenXTW5.exe`.

---

## How to Use

### 1. Toolbar & Auto Flash Options

![Toolbar and Options](assets/screenshots/toolbar-en.jpg)

| Control | Function |
|---|---|
| **Open / Save** | Open `.bin`, `.rom`, or `.cap` files (auto-strips ASUS/AMI `.cap` headers) or save as `<Model>@<Capacity>.bin` |
| **Detect** | Reads the chip's JEDEC ID, prioritizes primary manufacturers, and opens a **Compatible IC Picker** when multiple models match |
| **Read / Blank** | Reads the full chip to the buffer (or verifies all `0xFF` bytes) |
| **Erase / Write / Verify** | Erases chip, writes buffer (`Verify` reads only the needed range for partial buffers), with safety prompts before destructive actions |
| **Auto / Stop** | Runs checked steps in sequence (`Erase`, `Blank`, `Write`, `Verify`, `Skip 0xFF (Fast)`), or safely cancels a running job (a chip erase cannot be interrupted, so Stop waits until the chip has finished) |
| **Read x2 Verify (SOP8)** | Reads the chip twice and cross-checks byte-for-byte before accepting the dump (for noisy SOP8 clips) |
| **Dark/Light · 한국어\|English** | Instant theme and UI language switching |

### 2. Device Status, SPI Speed & Chip Selection

![Sidebar Controls](assets/screenshots/sidebar-en.jpg)

- **Device Status & SPI Speed**: Shows connection state, firmware/hardware version, serial number, and a **Reconnect** button. Change **SPI Speed** (`9 / 4.5 / 2.25 / 1.125 MHz`) live at any time — use `2.25` or `1.125 MHz` when using long SOP8 test clips.
- **25 FLASH Chip Select**: Filter by vendor or search by model name, vendor, or JEDEC ID. Use **`+ Add`**, **`Edit`**, and **`Delete`** to manage entries directly in `data/mdb.yg` (auto-enables 4-byte addressing for `>= 32 MB`).
- **Selected Chip Details**: Displays manufacturer, model, capacity, page size, operating voltage, and JEDEC ID.
- **Voltage box**: Uses the DB value by default; pick `1.8V` / `3.3V` by hand to override it. Raising the voltage above the DB value asks for confirmation, and the manual choice is cleared whenever the chip changes or **Detect** runs again. Chips not in the DB cannot be read, erased, or written until a voltage is picked.
- **Mounted chip check**: Every operation first reads the mounted chip's JEDEC ID and stops if it is not the selected chip. No chip is selected at startup. Some 1.8V and 3.3V chips share one ID, so check the marking on the chip as well.

### 3. Hex Viewer & Buffer Tools

![Hex Viewer](assets/screenshots/hexviewer-en.jpg)

- **Hex / ASCII View**: HxD-style layout with 8-byte column grouping, alternating row shading, and color-coded `0xFF` / `0x00` / data bytes.
- **Go To & Find**: Jump to any hex address or search repeatedly (`Find`) by **HEX** bytes (e.g. `5A A5 F0 0F`) or **ASCII** text.
- **Compare File**: Compares the current buffer against any `.bin`, `.rom`, or `.cap` file and jumps directly to the first mismatch. Drag-and-drop any file onto the window to open it immediately.

### 4. Status Bar & Console Log

![Status Bar and Console Log](assets/screenshots/statusbar-en.jpg)

- Displays live progress/speed (`KB/s`), current buffer size, clickable IEEE **`CRC32`** (copies to clipboard on click), and 32-bit additive **`CheckSum`**.
- **Console Log** records detection details, `1.8V`/`3.3V` mixed-ID warnings, `0xFF` skip counts, and errors.

---

## Supported Chips

Bundled `data/mdb.yg` includes **1,241 SPI25 NOR Flash models across 54 vendors** with natural sorting and verified Bulk Erase / 4-byte addressing parameters.

See the complete list in **[Supported Chips (`SUPPORTED_CHIPS.md`)](SUPPORTED_CHIPS.md)**.

---

## Build from Source

**Windows:**

```powershell
cargo build --release
```

**WSL / Linux (cross-compile to Windows):**

```bash
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

---

## Licensing & References

### Software License

- **OpenXTW5 Source Code**: Released under the [MIT License](LICENSE). Written from scratch in Rust without copying external programmer source code.
- **Rust Crate Dependencies**:
  - `eframe` / `egui` — MIT OR Apache-2.0
  - `windows-sys` — MIT OR Apache-2.0
  - `des` / `cipher` — MIT OR Apache-2.0
  - `rfd` — MIT

### Chip Database, Protocols & Design References

| Project / Source | License / Type | How It Was Referenced |
|---|---|---|
| **Yaojie XTW-5 (`V0.5.0.T0`)** | Proprietary (Yaojie) | Reference for `data/mdb.yg` binary database compatibility and baseline SPI25 chip records (`data/mdb.yg` is not included in the Git repository source tree; bundled in releases). |
| **AsProgrammer** ([nofeletru/UsbAsp-flash](https://github.com/nofeletru/UsbAsp-flash)) | GPL-3.0 | Cross-referenced SPI25 IC parameters (JEDEC IDs, voltages, erase commands, 4-byte addressing flags); inspired the **Compatible IC Picker** popup workflow. |
| **IMSProg** ([bigbigmdm/IMSProg](https://github.com/bigbigmdm/IMSProg)) | GPL-3.0 | Cross-referenced SPI25 IC database entries; inspired the structure and documentation style of this README. |
| **XGecu / Xgpro** | Proprietary (Haikou Xingong Electronics) | Cross-referenced SPI25 chip model names, JEDEC IDs, capacities, and operating voltages. |
| **Chip Manufacturer Datasheets** | Public Technical Specs | Verified factual hardware specifications (`0xC7` Bulk Erase, 4-byte addressing `>= 32 MB`, `1.8V`/`3.3V` rails) for ST, Numonyx, Spansion, Intel, Winbond, MXIC, GigaDevice, etc. |
| **HxD** | Freeware (Maël Hörz) | Inspired the 16-byte Hex/ASCII viewer layout with 8-byte grouping and byte-value highlighting. |

### Disclaimer

OpenXTW5 is an independent open-source project and is not affiliated with Yaojie, XGecu, or any chip manufacturer. Always verify chip model, operating voltage (`3.3V` vs `1.8V`), and buffer contents before erasing or flashing. Use at your own risk.
