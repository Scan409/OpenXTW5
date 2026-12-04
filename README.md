# OpenXTW5

[한국어 (Korean)](README_KO.md)

A fast, standalone open-source Rust GUI programmer for the Yaojie **XTW-5** USB SPI Flash programmer — zero external DLL dependencies, single executable.

## Screenshots

| English UI | Korean UI (한국어) |
| :---: | :---: |
| ![OpenXTW5 English UI](assets/screenshots/openxtw5-en.jpg) | ![OpenXTW5 Korean UI](assets/screenshots/openxtw5-ko.jpg) |

## Features

- **Plug-and-Play Windows WinUSB**: Works directly on Windows 10/11 with the built-in WinUSB driver — no Zadig or extra DLLs needed.
- **Complete 25-Series SPI Flash Workflow**:
  - **Detect**: JEDEC ID auto-identification with primary-vendor priority, a **Compatible IC Picker** popup for shared IDs, `1.8V`/`3.3V` voltage warnings, and generic capacity fallback.
  - **Read / Blank Check / Erase / Write / Verify / Stop**: Supports partial-buffer verification and mid-operation cancellation.
  - **Customizable Auto Flash**: Toggle **Erase**, **Blank**, **Write**, **Verify**, and **Skip 0xFF (Fast)** individually, with safety prompts before erasing or flashing mismatched/empty buffers.
- **SOP8 Clip Stability**: Live SPI clock control (`9 / 4.5 / 2.25 / 1.125 MHz`) and **Read x2 Verify (SOP8)** cross-checking before updating the buffer.
- **Hex Viewer & Buffer Tools**: HxD-style hex/ASCII view, **Go To (HEX)**, **Find (HEX / ASCII)**, **Compare File**, `CheckSum` & click-to-copy `CRC32`, drag-and-drop `.bin` / `.rom` / `.cap` loading, `<Model>@<Capacity>.bin` default dump names, and automatic ASUS/AMI UEFI Capsule (`.cap`) header stripping.
- **Built-in Chip Database (`data/mdb.yg`)**: Includes **920 SPI25 models across 46 vendors** ([Supported Chips](SUPPORTED_CHIPS.md)) with vendor filtering, instant search, and in-app **Add / Edit / Delete**.
- **Clean Bilingual UI**: **Dark / Light** themes and live **English / 한국어** switching.

## Setup & Usage

1. Download the latest release ZIP from [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases) and extract it (`OpenXTW5.exe`, `data/mdb.yg`, `SUPPORTED_CHIPS.md`).
2. Connect your XTW-5 programmer over USB and run `OpenXTW5.exe`.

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

## Disclaimer

OpenXTW5 is an independent open-source project and is not affiliated with Yaojie. Always verify the chip model, operating voltage (`3.3V` vs `1.8V`), and buffer contents before erasing or writing. Use at your own risk.

## License

Licensed under the [MIT License](LICENSE).
